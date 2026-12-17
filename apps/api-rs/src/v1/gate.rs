//! Cloud sign-in safety: a shared invite code and rate limits for `POST /auth/dev`.
//! Both are off unless `VIETMEET_DEV_INVITE_CODE` is set (Compose and CI keep the open behaviour).
use std::{
    collections::{HashMap, VecDeque},
    net::{IpAddr, SocketAddr},
    sync::Mutex,
    time::{Duration, Instant},
};

use axum::http::HeaderMap;
use subtle::ConstantTimeEq;

const WINDOW: Duration = Duration::from_secs(60);
/// Attempts per window for one IP and for one email.
const MAX_ATTEMPTS: usize = 10;
/// Entries kept before expired ones are swept.
const SWEEP_AT: usize = 4096;

pub(crate) struct SignInGate {
    invite_code: Option<String>,
    /// How many proxies in front of the API append to `X-Forwarded-For`; 0 trusts only the socket.
    proxy_hops: usize,
    attempts: Mutex<HashMap<String, VecDeque<Instant>>>,
}

impl SignInGate {
    pub(crate) fn new(invite_code: Option<String>, proxy_hops: usize) -> Self {
        Self {
            invite_code: invite_code.filter(|code| !code.is_empty()),
            proxy_hops,
            attempts: Mutex::default(),
        }
    }

    pub(crate) fn from_env() -> Self {
        Self::new(
            std::env::var("VIETMEET_DEV_INVITE_CODE").ok(),
            std::env::var("VIETMEET_TRUSTED_PROXY_HOPS")
                .ok()
                .and_then(|hops| hops.parse().ok())
                .unwrap_or(0),
        )
    }

    pub(crate) fn enabled(&self) -> bool {
        self.invite_code.is_some()
    }

    /// Constant-time comparison of the offered code with the configured one.
    pub(crate) fn code_matches(&self, offered: Option<&str>) -> bool {
        match (&self.invite_code, offered) {
            (Some(expected), Some(offered)) => {
                // Length differences are not secret enough to matter; the bytes are compared
                // without an early exit.
                let (expected, offered) = (expected.as_bytes(), offered.as_bytes());
                expected.len() == offered.len() && bool::from(expected.ct_eq(offered))
            }
            _ => false,
        }
    }

    /// The client address used as the rate-limit key.
    pub(crate) fn client_ip(&self, peer: SocketAddr, headers: &HeaderMap) -> IpAddr {
        if self.proxy_hops == 0 {
            return peer.ip();
        }
        headers
            .get_all("x-forwarded-for")
            .iter()
            .filter_map(|value| value.to_str().ok())
            .flat_map(|value| value.split(','))
            .map(str::trim)
            .collect::<Vec<_>>()
            .iter()
            .rev()
            .nth(self.proxy_hops - 1)
            .and_then(|ip| ip.parse().ok())
            .unwrap_or_else(|| peer.ip())
    }

    /// Count one attempt for `key`; `false` once the key used up its attempts in the last minute.
    pub(crate) fn allow(&self, key: &str) -> bool {
        self.allow_at(key, Instant::now())
    }

    fn allow_at(&self, key: &str, now: Instant) -> bool {
        let mut attempts = self.attempts.lock().unwrap();
        if attempts.len() >= SWEEP_AT {
            attempts.retain(|_, times| {
                times
                    .back()
                    .is_some_and(|last| now.duration_since(*last) < WINDOW)
            });
        }
        let times = attempts.entry(key.to_owned()).or_default();
        while times
            .front()
            .is_some_and(|first| now.duration_since(*first) >= WINDOW)
        {
            times.pop_front();
        }
        if times.len() >= MAX_ATTEMPTS {
            return false;
        }
        times.push_back(now);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_is_compared_exactly() {
        let gate = SignInGate::new(Some("s3cret".into()), 0);
        assert!(gate.code_matches(Some("s3cret")));
        assert!(!gate.code_matches(Some("s3cre")));
        assert!(!gate.code_matches(Some("s3cretx")));
        assert!(!gate.code_matches(Some("")));
        assert!(!gate.code_matches(None));
        let open = SignInGate::new(Some(String::new()), 0);
        assert!(!open.enabled());
        assert!(!open.code_matches(Some("")));
    }

    #[test]
    fn window_slides() {
        let gate = SignInGate::new(Some("x".into()), 0);
        let start = Instant::now();
        for _ in 0..MAX_ATTEMPTS {
            assert!(gate.allow_at("ip", start));
        }
        assert!(!gate.allow_at("ip", start + Duration::from_secs(30)));
        assert!(gate.allow_at("other", start + Duration::from_secs(30)));
        assert!(gate.allow_at("ip", start + WINDOW));
    }

    #[test]
    fn forwarded_for_uses_the_trusted_hop() {
        let peer: SocketAddr = "10.0.0.9:1234".parse().unwrap();
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-forwarded-for",
            "6.6.6.6, 1.2.3.4, 10.1.1.1".parse().unwrap(),
        );
        assert_eq!(
            SignInGate::new(None, 0).client_ip(peer, &headers),
            peer.ip()
        );
        // With one trusted proxy, the last entry is the address that proxy saw.
        assert_eq!(
            SignInGate::new(None, 1)
                .client_ip(peer, &headers)
                .to_string(),
            "10.1.1.1"
        );
        assert_eq!(
            SignInGate::new(None, 2)
                .client_ip(peer, &headers)
                .to_string(),
            "1.2.3.4"
        );
        assert_eq!(
            SignInGate::new(None, 9).client_ip(peer, &headers),
            peer.ip()
        );
    }
}

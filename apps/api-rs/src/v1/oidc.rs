//! F-Eco sign-in as a standard OpenID Connect client (V-Eco: Ory Hydra behind `veco-server`).
//!
//! The server is the OAuth client; the desktop only opens the browser and relays the code.
//! Everything is read from OIDC discovery (`{issuer}/.well-known/openid-configuration`): the
//! authorization, token and JWKS endpoints. The ID token is verified here (signature through the
//! JWKS, issuer, audience, expiry and, for the browser flow, the nonce) before its `sub` is trusted.
//!
//! The launch code F-Launcher passes to the app is redeemed the way V-Eco documents it
//! (integration guide §10): `POST {server}/v1/launch-codes/exchange` returns an authorization code
//! for the PKCE challenge the server sent, and the server then redeems that code at the token
//! endpoint with the verifier like any other authorization code.
use std::{
    collections::HashSet,
    sync::Arc,
    time::{Duration, Instant},
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use jsonwebtoken::{
    Algorithm, DecodingKey, Validation, decode, decode_header,
    jwk::{Jwk, JwkSet},
};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::Mutex;
use vietmeet_core::v1::{FecoConfig, FecoExchange, FecoIdentity};

/// The scopes VietMeet asks V-Eco for: the person's name and email.
pub(crate) const SCOPE: &str = "openid profile email";
/// Where the launch-code flow redirects (V-Eco registers it for desktop clients; loopback
/// addresses match any port). Only the redirect URI sent to the token endpoint must match it.
const DEFAULT_REDIRECT: &str = "http://127.0.0.1:47280/callback";
const DISCOVERY_TTL: Duration = Duration::from_secs(600);
const JWKS_TTL: Duration = Duration::from_secs(600);
/// An unknown `kid` refreshes the JWKS, but not more often than this.
const JWKS_REFRESH_GAP: Duration = Duration::from_secs(10);
const CLOCK_LEEWAY_SECONDS: u64 = 60;
/// Asymmetric algorithms only: a token signed with `none` or a shared secret is never accepted.
const ALGORITHMS: [Algorithm; 8] = [
    Algorithm::RS256,
    Algorithm::RS384,
    Algorithm::RS512,
    Algorithm::PS256,
    Algorithm::PS384,
    Algorithm::PS512,
    Algorithm::ES256,
    Algorithm::ES384,
];

/// Why the issuer's answer could not be used.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    /// The code or token is wrong, expired, used, or the identity cannot be vouched for.
    Refused,
    /// The issuer cannot be reached or is misconfigured: not the user's fault, retry later.
    Unavailable,
}

/// Settings from the environment (`VIETMEET_FECO_*`, see docs/feco-oidc.md).
#[derive(Debug, Clone)]
pub(crate) struct Settings {
    pub issuer: String,
    pub client_id: String,
    /// `None` for a public client: PKCE only.
    pub client_secret: Option<String>,
    pub redirect_uri: String,
    /// Base URL of the V-Eco API (`/v1/launch-codes/exchange`, `/v1/me`); defaults to the issuer.
    pub server_url: String,
    pub org_name: String,
    /// Verified emails that become VietMeet administrators.
    pub admin_emails: HashSet<String>,
}

impl Settings {
    pub(crate) fn from_env() -> Option<Self> {
        let var = |name: &str| std::env::var(name).ok().filter(|v| !v.trim().is_empty());
        let issuer = var("VIETMEET_FECO_ISSUER")?;
        let Some(client_id) = var("VIETMEET_FECO_CLIENT_ID") else {
            eprintln!(
                "VIETMEET_FECO_ISSUER is set but VIETMEET_FECO_CLIENT_ID is not: F-Eco sign-in stays off"
            );
            return None;
        };
        Some(Self {
            server_url: var("VIETMEET_FECO_SERVER_URL").unwrap_or_else(|| issuer.clone()),
            issuer,
            client_id,
            client_secret: var("VIETMEET_FECO_CLIENT_SECRET"),
            redirect_uri: var("VIETMEET_FECO_REDIRECT_URI")
                .unwrap_or_else(|| DEFAULT_REDIRECT.into()),
            org_name: var("VIETMEET_FECO_ORG_NAME").unwrap_or_else(|| "V-Eco".into()),
            admin_emails: var("VIETMEET_FECO_ADMIN_EMAILS")
                .unwrap_or_default()
                .split(',')
                .map(|email| email.trim().to_lowercase())
                .filter(|email| !email.is_empty())
                .collect(),
        })
    }
}

#[derive(Debug, Deserialize)]
struct Discovery {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
    jwks_uri: String,
    #[serde(default)]
    userinfo_endpoint: Option<String>,
    #[serde(default)]
    id_token_signing_alg_values_supported: Option<Vec<String>>,
}

#[derive(Default)]
struct Cache {
    discovery: Option<(Instant, Arc<Discovery>)>,
    jwks: Option<(Instant, Arc<JwkSet>)>,
}

pub(crate) struct Oidc {
    settings: Settings,
    http: reqwest::Client,
    cache: Mutex<Cache>,
}

/// RFC 3986 unreserved characters stay, everything else is percent-encoded (also what RFC 6749
/// §2.3.1 asks for the client id and secret before they go into HTTP Basic).
fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'0'..=b'9' | b'a'..=b'z' | b'A'..=b'Z' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// The S256 challenge of a PKCE verifier. The browser flow also uses it as the ID token nonce, so
/// the desktop needs no extra field: it sends `nonce=<challenge>` and the server recomputes it.
pub(crate) fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

fn unavailable(what: &str, error: impl std::fmt::Display) -> Failure {
    eprintln!("F-Eco issuer: {what}: {error}");
    Failure::Unavailable
}

impl Oidc {
    pub(crate) fn new(settings: Settings) -> Self {
        Self {
            settings,
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(10))
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .expect("HTTP client"),
            cache: Mutex::default(),
        }
    }

    /// What `GET /auth/config` shows: the browser sign-in page, from discovery.
    pub(crate) async fn config(&self) -> FecoConfig {
        FecoConfig {
            authorize_url: self
                .discovery()
                .await
                .ok()
                .map(|doc| doc.authorization_endpoint.clone()),
            client_id: Some(self.settings.client_id.clone()),
        }
    }

    async fn discovery(&self) -> Result<Arc<Discovery>, Failure> {
        let mut cache = self.cache.lock().await;
        if let Some((at, doc)) = &cache.discovery
            && at.elapsed() < DISCOVERY_TTL
        {
            return Ok(doc.clone());
        }
        let url = format!(
            "{}/.well-known/openid-configuration",
            self.settings.issuer.trim_end_matches('/')
        );
        let response = self
            .http
            .get(&url)
            .send()
            .await
            .map_err(|e| unavailable("discovery", e))?;
        if !response.status().is_success() {
            return Err(unavailable("discovery", response.status()));
        }
        let doc: Discovery = response
            .json()
            .await
            .map_err(|e| unavailable("discovery", e))?;
        // A document of another issuer must never make us trust that issuer's keys.
        if doc.issuer != self.settings.issuer {
            return Err(unavailable(
                "discovery",
                format!("issuer {:?} is not the configured one", doc.issuer),
            ));
        }
        let doc = Arc::new(doc);
        cache.discovery = Some((Instant::now(), doc.clone()));
        Ok(doc)
    }

    /// The key with this `kid` (or the only key when the token names none).
    async fn key(&self, doc: &Discovery, kid: Option<&str>) -> Result<Jwk, Failure> {
        let mut cache = self.cache.lock().await;
        for attempt in 0..2 {
            let fresh = cache.jwks.as_ref().is_some_and(|(at, _)| {
                at.elapsed()
                    < if attempt == 0 {
                        JWKS_TTL
                    } else {
                        JWKS_REFRESH_GAP
                    }
            });
            if !fresh {
                let set: JwkSet = async {
                    let response = self.http.get(&doc.jwks_uri).send().await?;
                    response.error_for_status()?.json().await
                }
                .await
                .map_err(|e| unavailable("jwks", e))?;
                cache.jwks = Some((Instant::now(), Arc::new(set)));
            }
            let set = &cache.jwks.as_ref().expect("just filled").1;
            let found = match kid {
                Some(kid) => set.find(kid),
                None if set.keys.len() == 1 => set.keys.first(),
                None => None,
            };
            if let Some(jwk) = found {
                return Ok(jwk.clone());
            }
        }
        Err(Failure::Refused)
    }

    /// Verify an ID token and return its claims. `nonce`: what the browser flow sent.
    async fn verify(
        &self,
        doc: &Discovery,
        token: &str,
        nonce: Option<&str>,
    ) -> Result<Map<String, Value>, Failure> {
        let header = decode_header(token).map_err(|_| Failure::Refused)?;
        let listed = |alg: Algorithm| {
            doc.id_token_signing_alg_values_supported
                .as_ref()
                .is_none_or(|algs| algs.iter().any(|a| a == &format!("{alg:?}")))
        };
        if !ALGORITHMS.contains(&header.alg) || !listed(header.alg) {
            return Err(Failure::Refused);
        }
        let jwk = self.key(doc, header.kid.as_deref()).await?;
        let key = DecodingKey::from_jwk(&jwk).map_err(|_| Failure::Refused)?;
        let mut validation = Validation::new(header.alg);
        validation.set_issuer(&[&self.settings.issuer]);
        validation.set_audience(&[&self.settings.client_id]);
        validation.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
        validation.leeway = CLOCK_LEEWAY_SECONDS;
        validation.validate_nbf = true;
        let claims = decode::<Map<String, Value>>(token, &key, &validation)
            .map_err(|error| {
                // The reason (not the token) helps whoever configures the provider.
                eprintln!("F-Eco issuer: ID token refused: {error}");
                Failure::Refused
            })?
            .claims;
        // OIDC Core 3.1.3.7: an `azp` must be us, and with several audiences it must be present
        // (Hydra, like many providers, leaves it out when there is one audience).
        let azp = claims.get("azp").and_then(Value::as_str);
        let several = claims
            .get("aud")
            .and_then(Value::as_array)
            .is_some_and(|aud| aud.len() > 1);
        if azp.is_some_and(|azp| azp != self.settings.client_id) || (several && azp.is_none()) {
            return Err(Failure::Refused);
        }
        if let Some(nonce) = nonce
            && claims.get("nonce").and_then(Value::as_str) != Some(nonce)
        {
            return Err(Failure::Refused);
        }
        if claims
            .get("sub")
            .and_then(Value::as_str)
            .is_none_or(str::is_empty)
        {
            return Err(Failure::Refused);
        }
        Ok(claims)
    }

    /// A launch code becomes an authorization code through V-Eco, bound to a verifier only we know.
    async fn launch(&self, launch_code: &str) -> Result<(String, String), Failure> {
        let verifier = format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        let response = self
            .http
            .post(format!(
                "{}/v1/launch-codes/exchange",
                self.settings.server_url.trim_end_matches('/')
            ))
            .json(&json!({
                "code": launch_code,
                "client_id": self.settings.client_id,
                "redirect_uri": self.settings.redirect_uri,
                "code_challenge": challenge(&verifier),
                "scope": SCOPE,
            }))
            .send()
            .await
            .map_err(|e| unavailable("launch code", e))?;
        let status = response.status();
        if status.is_success() {
            let body: Value = response
                .json()
                .await
                .map_err(|e| unavailable("launch code", e))?;
            let code = body["authorization_code"]
                .as_str()
                .filter(|code| !code.is_empty())
                .ok_or_else(|| unavailable("launch code", "no authorization_code"))?;
            return Ok((code.to_owned(), verifier));
        }
        // Wrong, expired or used code, or the person has not consented yet: browser sign-in.
        // 404: this V-Eco has no launch-code exchange, which the browser flow also covers.
        if matches!(status.as_u16(), 400 | 403 | 404) {
            if status.as_u16() == 404 {
                eprintln!(
                    "F-Eco issuer: launch-code exchange not found at {}",
                    self.settings.server_url
                );
            }
            return Err(Failure::Refused);
        }
        Err(unavailable("launch code", status))
    }

    /// Redeem an authorization code at the token endpoint; returns `(id_token, access_token)`.
    async fn redeem(
        &self,
        doc: &Discovery,
        code: &str,
        verifier: &str,
        redirect_uri: &str,
    ) -> Result<(String, String), Failure> {
        let mut form = vec![
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", redirect_uri),
            ("code_verifier", verifier),
        ];
        let mut request = self.http.post(&doc.token_endpoint);
        match &self.settings.client_secret {
            Some(secret) => {
                request =
                    request.basic_auth(encode(&self.settings.client_id), Some(encode(secret)));
            }
            None => form.push(("client_id", &self.settings.client_id)),
        }
        let response = request
            .form(&form)
            .send()
            .await
            .map_err(|e| unavailable("token", e))?;
        let status = response.status();
        if !status.is_success() {
            let error = response
                .json::<Value>()
                .await
                .ok()
                .and_then(|body| body["error"].as_str().map(str::to_owned));
            // Only the issuer refusing the code is the user's problem; a wrong client secret or
            // redirect URI is ours to fix, so the user is not told their code was bad.
            if error.as_deref() == Some("invalid_grant") {
                return Err(Failure::Refused);
            }
            return Err(unavailable(
                "token",
                format!("{status} {}", error.unwrap_or_default()),
            ));
        }
        let body: Value = response.json().await.map_err(|e| unavailable("token", e))?;
        let text = |name: &str| {
            body[name]
                .as_str()
                .filter(|t| !t.is_empty())
                .map(str::to_owned)
        };
        match (text("id_token"), text("access_token")) {
            (Some(id), Some(access)) => Ok((id, access)),
            _ => Err(Failure::Refused),
        }
    }

    /// Fill `claims` from a JSON profile where they are missing.
    fn merge(claims: &mut Map<String, Value>, profile: Map<String, Value>) {
        for (name, value) in profile {
            if name != "sub" && !value.is_null() && claims.get(&name).is_none_or(Value::is_null) {
                claims.insert(name, value);
            }
        }
    }

    async fn profile(&self, url: &str, access: &str, sub: &str) -> Option<Map<String, Value>> {
        let response = self.http.get(url).bearer_auth(access).send().await.ok()?;
        let Value::Object(profile) = response.error_for_status().ok()?.json().await.ok()? else {
            return None;
        };
        // OIDC Core 5.3.2: the profile of somebody else is not ours.
        (profile
            .get("sub")
            .and_then(Value::as_str)
            .is_none_or(|s| s == sub))
        .then_some(profile)
    }

    /// Name and email come from the ID token when it has them, else from the userinfo endpoint,
    /// else from V-Eco's `GET /v1/me` (Hydra's ID token carries only `sub`).
    async fn complete(&self, doc: &Discovery, claims: &mut Map<String, Value>, access: &str) {
        let missing = |claims: &Map<String, Value>| {
            ["name", "email"].iter().any(|k| {
                claims
                    .get(*k)
                    .and_then(Value::as_str)
                    .is_none_or(str::is_empty)
            })
        };
        let sub = claims["sub"].as_str().unwrap_or_default().to_owned();
        let me = format!("{}/v1/me", self.settings.server_url.trim_end_matches('/'));
        for url in [doc.userinfo_endpoint.clone(), Some(me)]
            .into_iter()
            .flatten()
        {
            if !missing(claims) {
                break;
            }
            if let Some(profile) = self.profile(&url, access, &sub).await {
                Self::merge(claims, profile);
            }
        }
    }

    fn identity(&self, claims: &Map<String, Value>) -> Option<FecoIdentity> {
        let text = |name: &str| {
            claims
                .get(name)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|t| !t.is_empty())
        };
        // An address the issuer says is not verified is not an identity.
        if claims.get("email_verified") == Some(&Value::Bool(false)) {
            return None;
        }
        let email = text("email")?;
        let admin = claims.get("admin") == Some(&Value::Bool(true))
            || self.settings.admin_emails.contains(&email.to_lowercase());
        Some(FecoIdentity {
            // V-Eco has one user directory, so it is one organisation unless the issuer says more.
            org_id: text("org_id").unwrap_or(&self.settings.issuer).to_owned(),
            org_name: Some(
                text("org_name")
                    .unwrap_or(&self.settings.org_name)
                    .to_owned(),
            ),
            sub: text("sub")?.to_owned(),
            name: text("name")
                .or_else(|| text("preferred_username"))?
                .to_owned(),
            email: email.to_owned(),
            admin,
            nonce: None,
        })
    }

    pub(crate) async fn sign_in(&self, request: &FecoExchange) -> Result<FecoIdentity, Failure> {
        let doc = self.discovery().await?;
        let (code, verifier, redirect, nonce) = match request {
            FecoExchange::LaunchCode { launch_code } => {
                let (code, verifier) = self.launch(launch_code).await?;
                // V-Eco's launch-code exchange takes no nonce; the PKCE verifier only we
                // hold ties the code to this request.
                (code, verifier, self.settings.redirect_uri.clone(), None)
            }
            FecoExchange::AuthorizationCode {
                code,
                code_verifier,
                redirect_uri,
            } => (
                code.clone(),
                code_verifier.clone(),
                redirect_uri.clone(),
                Some(challenge(code_verifier)),
            ),
        };
        let (id_token, access) = self.redeem(&doc, &code, &verifier, &redirect).await?;
        let mut claims = self.verify(&doc, &id_token, nonce.as_deref()).await?;
        self.complete(&doc, &mut claims, &access).await;
        self.identity(&claims).ok_or(Failure::Refused)
    }
}

#[cfg(test)]
mod tests;

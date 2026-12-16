//! LiveKit access tokens (design.md §3.8).
//! All configuration comes from the environment (`LIVEKIT_PUBLIC_URL`, `LIVEKIT_API_KEY`,
//! `LIVEKIT_API_SECRET`).
use std::time::{SystemTime, UNIX_EPOCH};

use jsonwebtoken::{EncodingKey, Header, encode};
use serde::Serialize;
use vietmeet_core::v1::MeetingRole;

use crate::Error;

/// Token lifetime. The client connects right after receiving it.
const TOKEN_TTL_SECS: u64 = 300;

pub(crate) struct LiveKit {
    pub public_url: String,
    api_key: String,
    signing_key: EncodingKey,
}

#[derive(Serialize)]
struct Claims<'a> {
    iss: &'a str,
    sub: &'a str,
    name: &'a str,
    nbf: u64,
    exp: u64,
    video: VideoGrant<'a>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct VideoGrant<'a> {
    room: &'a str,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    room_join: bool,
    can_publish: bool,
    can_subscribe: bool,
    can_publish_data: bool,
    can_publish_sources: Vec<&'static str>,
}

/// Sources a role may publish, as the lowercase names in access tokens.
fn token_sources(role: MeetingRole) -> Vec<&'static str> {
    let mut sources = vec!["camera", "microphone"];
    if role.can_share() {
        sources.extend(["screen_share", "screen_share_audio"]);
    }
    sources
}

fn now() -> Result<u64, Error> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .map_err(|_| Error::INTERNAL)
}

impl LiveKit {
    pub(crate) fn from_env() -> Result<Self, Box<dyn std::error::Error>> {
        let var = |name: &str| std::env::var(name).map_err(|_| format!("{name} is not set"));
        let public_url = var("LIVEKIT_PUBLIC_URL")?;
        Ok(Self {
            public_url,
            api_key: var("LIVEKIT_API_KEY")?,
            signing_key: EncodingKey::from_secret(var("LIVEKIT_API_SECRET")?.as_bytes()),
        })
    }

    fn sign(&self, claims: &Claims) -> Result<String, Error> {
        encode(&Header::default(), claims, &self.signing_key).map_err(|_| Error::INTERNAL)
    }

    /// A join token for one device of an admitted participant, with grants by role.
    pub(crate) fn token(
        &self,
        room: &str,
        identity: &str,
        name: &str,
        role: MeetingRole,
    ) -> Result<String, Error> {
        let now = now()?;
        self.sign(&Claims {
            iss: &self.api_key,
            sub: identity,
            name,
            nbf: now,
            exp: now + TOKEN_TTL_SECS,
            video: VideoGrant {
                room,
                room_join: true,
                can_publish: true,
                can_subscribe: true,
                can_publish_data: false,
                can_publish_sources: token_sources(role),
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_presenting_roles_may_share() {
        assert_eq!(
            token_sources(MeetingRole::Attendee),
            ["camera", "microphone"]
        );
        for role in [
            MeetingRole::Organizer,
            MeetingRole::Cohost,
            MeetingRole::Presenter,
        ] {
            assert!(token_sources(role).contains(&"screen_share"));
        }
    }
}

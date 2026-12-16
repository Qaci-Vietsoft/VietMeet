//! LiveKit: access tokens and the room-service calls the API makes (design.md §3.8).
//! All configuration comes from the environment (`LIVEKIT_PUBLIC_URL`, `LIVEKIT_API_KEY`,
//! `LIVEKIT_API_SECRET`, optional `LIVEKIT_URL` for the API's own route to the server).
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation, decode, encode};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use vietmeet_core::v1::MeetingRole;

use crate::Error;

/// Token lifetime. The client connects right after receiving it.
const TOKEN_TTL_SECS: u64 = 120;
const ADMIN_TTL_SECS: u64 = 60;

pub(crate) struct LiveKit {
    pub public_url: String,
    api_url: String,
    api_key: String,
    signing_key: EncodingKey,
    verification_key: DecodingKey,
    http: reqwest::Client,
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
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    room_admin: bool,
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

/// The same set as the enum names of the room-service protocol.
fn service_sources(role: MeetingRole) -> Vec<&'static str> {
    let mut sources = vec!["CAMERA", "MICROPHONE"];
    if role.can_share() {
        sources.extend(["SCREEN_SHARE", "SCREEN_SHARE_AUDIO"]);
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
        // The API may reach the server on another address than clients do (Compose).
        let api_url = std::env::var("LIVEKIT_URL").unwrap_or_else(|_| public_url.clone());
        let api_url = api_url
            .replacen("wss://", "https://", 1)
            .replacen("ws://", "http://", 1)
            .trim_end_matches('/')
            .to_owned();
        let secret = var("LIVEKIT_API_SECRET")?;
        Ok(Self {
            public_url,
            api_url,
            api_key: var("LIVEKIT_API_KEY")?,
            signing_key: EncodingKey::from_secret(secret.as_bytes()),
            verification_key: DecodingKey::from_secret(secret.as_bytes()),
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(5))
                .redirect(reqwest::redirect::Policy::none())
                .build()?,
        })
    }

    pub(crate) fn verify_webhook(&self, token: &str, body: &[u8]) -> Result<(), Error> {
        #[derive(Deserialize)]
        struct WebhookClaims {
            sha256: String,
        }

        let invalid = || {
            Error(
                axum::http::StatusCode::UNAUTHORIZED,
                vietmeet_core::v1::codes::INVALID_TOKEN,
            )
        };
        let mut checks = Validation::new(Algorithm::HS256);
        checks.set_issuer(&[&self.api_key]);
        checks.set_required_spec_claims(&["iss", "exp"]);
        checks.validate_nbf = true;
        let token = token.strip_prefix("Bearer ").unwrap_or(token);
        let claims = decode::<WebhookClaims>(token, &self.verification_key, &checks)
            .map_err(|_| invalid())?
            .claims;
        let expected = STANDARD.encode(Sha256::digest(body));
        if !bool::from(expected.as_bytes().ct_eq(claims.sha256.as_bytes())) {
            return Err(invalid());
        }
        Ok(())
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
                room_admin: false,
                can_publish: true,
                can_subscribe: true,
                can_publish_data: false,
                can_publish_sources: token_sources(role),
            },
        })
    }

    async fn call(&self, method: &str, room: &str, body: serde_json::Value) -> Result<(), Error> {
        let now = now()?;
        let token = self.sign(&Claims {
            iss: &self.api_key,
            sub: "vietmeet-api",
            name: "",
            nbf: now,
            exp: now + ADMIN_TTL_SECS,
            video: VideoGrant {
                room,
                room_join: false,
                room_admin: true,
                can_publish: false,
                can_subscribe: false,
                can_publish_data: false,
                can_publish_sources: Vec::new(),
            },
        })?;
        let response = self
            .http
            .post(format!(
                "{}/twirp/livekit.RoomService/{method}",
                self.api_url
            ))
            .bearer_auth(token)
            .json(&body)
            .send()
            .await
            .map_err(|_| {
                eprintln!("LiveKit {method} could not be sent");
                Error::INTERNAL
            })?;
        let status = response.status();
        // A device that is not connected (yet) is not an error.
        if status.is_success() || status == reqwest::StatusCode::NOT_FOUND {
            return Ok(());
        }
        eprintln!("LiveKit {method} failed ({status})");
        Err(Error::INTERNAL)
    }

    /// Apply a new role to a connected device: a demoted presenter stops sharing.
    pub(crate) async fn set_role(
        &self,
        room: &str,
        identity: &str,
        role: MeetingRole,
    ) -> Result<(), Error> {
        self.call(
            "UpdateParticipant",
            room,
            json!({
                "room": room,
                "identity": identity,
                "permission": {
                    "can_subscribe": true,
                    "can_publish": true,
                    "can_publish_data": false,
                    "can_publish_sources": service_sources(role),
                },
            }),
        )
        .await
    }

    /// Disconnect a device.
    pub(crate) async fn remove(&self, room: &str, identity: &str) -> Result<(), Error> {
        self.call(
            "RemoveParticipant",
            room,
            json!({ "room": room, "identity": identity }),
        )
        .await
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
            assert!(service_sources(role).contains(&"SCREEN_SHARE"));
        }
        assert!(!service_sources(MeetingRole::Attendee).contains(&"SCREEN_SHARE_AUDIO"));
    }
}

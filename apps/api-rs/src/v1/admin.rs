//! M17: organisation policies and F-Eco lifecycle webhooks (design.md §3.13).
use axum::{
    Json,
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode},
};
use hmac::{Hmac, Mac};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use sqlx::PgConnection;
use uuid::Uuid;
use vietmeet_core::v1::*;

use super::{
    Body, FORBIDDEN, INVALID_TOKEN,
    identity::Auth,
    socket::{Hub, Push},
};
use crate::{App, Error};

/// The policies of `org`, with defaults for whatever was never set.
pub(super) async fn load(db: &mut PgConnection, org: Uuid) -> Result<Policies, Error> {
    let stored: serde_json::Value = sqlx::query_scalar("SELECT policies FROM orgs WHERE id = $1")
        .bind(org)
        .fetch_one(db)
        .await?;
    let defaults = Policies::default();
    Ok(Policies {
        lobby_default: stored
            .get("lobby_default")
            .and_then(|value| serde_json::from_value(value.clone()).ok())
            .unwrap_or(defaults.lobby_default),
        recording_allowed: stored
            .get("recording_allowed")
            .and_then(serde_json::Value::as_bool)
            .unwrap_or(defaults.recording_allowed),
        max_file_mb: stored
            .get("max_file_mb")
            .and_then(serde_json::Value::as_u64)
            .and_then(|value| u32::try_from(value).ok())
            .unwrap_or(defaults.max_file_mb),
        quota_gb: stored
            .get("quota_gb")
            .and_then(serde_json::Value::as_f64)
            .unwrap_or(defaults.quota_gb),
    })
}

fn administrator(auth: &Auth) -> Result<(), Error> {
    if auth.user.is_admin {
        Ok(())
    } else {
        Err(FORBIDDEN)
    }
}

pub(super) async fn get(State(app): State<App>, auth: Auth) -> Result<Json<Policies>, Error> {
    administrator(&auth)?;
    let mut db = app.pool.acquire().await?;
    Ok(Json(load(&mut db, auth.org_id).await?))
}

pub(super) async fn put(
    State(app): State<App>,
    auth: Auth,
    Body(request): Body<Policies>,
) -> Result<Json<Policies>, Error> {
    administrator(&auth)?;
    if !request.is_valid() {
        return Err(Error::INVALID_REQUEST);
    }
    // Keep keys other features store in the same document.
    sqlx::query("UPDATE orgs SET policies = policies || $2 WHERE id = $1")
        .bind(auth.org_id)
        .bind(serde_json::to_value(request).map_err(|_| Error::INTERNAL)?)
        .execute(&app.pool)
        .await?;
    Ok(Json(request))
}

/// What a signed webhook says, whichever format carried it.
struct Event {
    /// Idempotency key: an event is acted on once.
    id: String,
    kind: String,
    /// `None` for V-Eco, which has one user directory and names only the pairwise `sub`.
    org_id: Option<String>,
    sub: String,
}

/// V-Eco's body: `{"event", "client_id", "sub", "occurred_at"}`. It has no event id; a retry of the
/// same event is byte for byte the same body, so the body's hash identifies the event.
#[derive(Deserialize)]
struct VEcoBody {
    event: String,
    #[serde(default)]
    client_id: Option<String>,
    sub: String,
}

/// The format before V-Eco's was known, kept for development servers only (the Compose tests).
#[derive(Deserialize)]
struct LegacyBody {
    event_id: String,
    #[serde(rename = "type")]
    kind: String,
    org_id: String,
    sub: String,
}

/// How far a signature's timestamp may be from our clock, either way (as V-Eco's V-SDK).
const TOLERANCE_SECONDS: i64 = 300;

/// `V-Eco-Signature: t=<unix seconds>,v1=<hex>`, where `v1` is the HMAC-SHA256 of
/// `"<t>.<raw body>"` with the app's signing key. The timestamp must be within
/// [`TOLERANCE_SECONDS`] of `now`, which with the one-time event id stops replays.
fn verify_v_eco(secret: &str, header: &str, body: &[u8], now: i64) -> bool {
    let (mut t, mut v1) = (None, None);
    for part in header.split(',') {
        match part.trim().split_once('=') {
            Some(("t", value)) => t = value.parse::<i64>().ok(),
            Some(("v1", value)) => v1 = decode_hex(value),
            _ => {}
        }
    }
    let (Some(t), Some(v1)) = (t, v1) else {
        return false;
    };
    if now.abs_diff(t) > TOLERANCE_SECONDS as u64 {
        return false;
    }
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("any key length");
    mac.update(t.to_string().as_bytes());
    mac.update(b".");
    mac.update(body);
    mac.verify_slice(&v1).is_ok()
}

/// Legacy `X-FEco-Signature: sha256=<hex HMAC-SHA256 of the raw body>`.
fn signed_legacy(secret: &str, given: &str, body: &[u8]) -> bool {
    let Some(bytes) = given.strip_prefix("sha256=").and_then(decode_hex) else {
        return false;
    };
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("any key length");
    mac.update(body);
    mac.verify_slice(&bytes).is_ok()
}

fn decode_hex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&text[at..at + 2], 16).ok())
        .collect()
}

fn header<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|value| value.to_str().ok())
}

/// Check the signature and read the event.
fn read_event(app: &App, secret: &str, headers: &HeaderMap, body: &[u8]) -> Result<Event, Error> {
    if let Some(given) = header(headers, "v-eco-signature") {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs() as i64);
        if !verify_v_eco(secret, given, body, now) {
            return Err(INVALID_TOKEN);
        }
        let event: VEcoBody = serde_json::from_slice(body).map_err(|_| Error::INVALID_REQUEST)?;
        // An event signed for another client of V-Eco is not about our users.
        let ours = std::env::var("VIETMEET_FECO_CLIENT_ID").ok();
        if ours.is_some_and(|ours| event.client_id.as_deref() != Some(&ours)) {
            return Err(Error::INVALID_REQUEST);
        }
        let digest: String = Sha256::digest(body)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        return Ok(Event {
            id: format!("v-eco:{digest}"),
            kind: event.event,
            org_id: None,
            sub: event.sub,
        });
    }
    // Development servers (Compose tests) still take the old format.
    let legacy = header(headers, "x-feco-signature");
    if !app.dev_auth || !legacy.is_some_and(|given| signed_legacy(secret, given, body)) {
        return Err(INVALID_TOKEN);
    }
    let event: LegacyBody = serde_json::from_slice(body).map_err(|_| Error::INVALID_REQUEST)?;
    Ok(Event {
        id: event.event_id,
        kind: event.kind,
        org_id: Some(event.org_id),
        sub: event.sub,
    })
}

pub(super) async fn webhook(
    State(app): State<App>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<WebhookAck>, Error> {
    let Some(secret) = app.webhook_secret.as_deref() else {
        return Err(Error(StatusCode::NOT_FOUND, codes::NOT_FOUND));
    };
    let event = read_event(&app, secret, &headers, &body)?;
    if event.id.is_empty() || event.id.len() > 200 {
        return Err(Error::INVALID_REQUEST);
    }
    let _write = app.chat_writes.lock().await;
    let mut tx = app.pool.begin().await?;
    let fresh = sqlx::query(
        "INSERT INTO webhook_events (event_id, type) VALUES ($1, $2) ON CONFLICT DO NOTHING",
    )
    .bind(&event.id)
    .bind(&event.kind)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if fresh == 0 {
        return Ok(Json(WebhookAck { duplicate: true }));
    }
    let user: Option<Uuid> = sqlx::query_scalar(
        "SELECT u.id FROM users u JOIN orgs o ON o.id = u.org_id
         WHERE ($1::text IS NULL OR o.feco_org_id = $1) AND u.feco_sub = $2",
    )
    .bind(&event.org_id)
    .bind(&event.sub)
    .fetch_optional(&mut *tx)
    .await?;
    let mut revoked = Vec::new();
    if let Some(user) = user
        && matches!(
            event.kind.as_str(),
            "consent.revoked" | "user.revoked" | "user.deleted"
        )
    {
        revoked = sqlx::query_scalar::<_, Vec<u8>>(
            "UPDATE sessions SET revoked_at = now() WHERE user_id = $1 AND revoked_at IS NULL
             RETURNING token_hash",
        )
        .bind(user)
        .fetch_all(&mut *tx)
        .await?;
        if event.kind == "user.deleted" {
            sqlx::query(
                "UPDATE users SET deleted_at = coalesce(deleted_at, now()), display_name = $2,
                        email = 'deleted-' || id || '@deleted.invalid'
                 WHERE id = $1",
            )
            .bind(user)
            .bind(DELETED_USER_NAME)
            .execute(&mut *tx)
            .await?;
        }
    }
    tx.commit().await?;
    // Close the sockets of the revoked sessions.
    if let Some(user) = user {
        for hash in revoked {
            app.hub.publish(user, Push::Revoked(hash));
        }
    }
    Ok(Json(WebhookAck { duplicate: false }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: &str = "whsec-test";
    const BODY: &[u8] = br#"{"event":"user.revoked","client_id":"c","sub":"s","occurred_at":"2026-12-21T08:00:00Z"}"#;

    fn header_for(secret: &str, t: i64, body: &[u8]) -> String {
        let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(format!("{t}.").as_bytes());
        mac.update(body);
        let hex: String = mac
            .finalize()
            .into_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        format!("t={t},v1={hex}")
    }

    #[test]
    fn a_valid_v_eco_signature_passes() {
        let now = 1_800_000_000;
        assert!(verify_v_eco(
            SECRET,
            &header_for(SECRET, now, BODY),
            BODY,
            now
        ));
        // Spaces after the commas, as some senders write them.
        let spaced = header_for(SECRET, now, BODY).replace(',', ", ");
        assert!(verify_v_eco(SECRET, &spaced, BODY, now));
    }

    #[test]
    fn a_wrong_secret_or_tampered_body_fails() {
        let now = 1_800_000_000;
        let good = header_for(SECRET, now, BODY);
        assert!(!verify_v_eco("other", &good, BODY, now));
        let mut changed = BODY.to_vec();
        changed[10] ^= 1;
        assert!(!verify_v_eco(SECRET, &good, &changed, now));
        // The timestamp is signed too: moving it invalidates the signature.
        let moved = good.replacen(&format!("t={now}"), &format!("t={}", now + 1), 1);
        assert!(!verify_v_eco(SECRET, &moved, BODY, now));
    }

    #[test]
    fn the_timestamp_must_be_within_five_minutes_either_way() {
        let t = 1_800_000_000;
        let h = header_for(SECRET, t, BODY);
        assert!(verify_v_eco(SECRET, &h, BODY, t + 300));
        assert!(verify_v_eco(SECRET, &h, BODY, t - 300));
        assert!(!verify_v_eco(SECRET, &h, BODY, t + 301));
        assert!(!verify_v_eco(SECRET, &h, BODY, t - 301));
        assert!(!verify_v_eco(SECRET, &h, BODY, i64::MIN));
    }

    #[test]
    fn malformed_headers_fail() {
        let now = 1_800_000_000;
        let good = header_for(SECRET, now, BODY);
        let v1 = good.split("v1=").nth(1).unwrap();
        for bad in [
            "".to_owned(),
            "nonsense".into(),
            format!("v1={v1}"),
            format!("t={now}"),
            format!("t=abc,v1={v1}"),
            format!("t={now},v1=zz"),
            format!("t={now},v1={}", &v1[1..]),
            format!("t={now},v1="),
            format!("sha256={v1}"),
        ] {
            assert!(!verify_v_eco(SECRET, &bad, BODY, now), "{bad}");
        }
    }

    #[test]
    fn the_legacy_signature_is_only_the_old_format() {
        let mut mac = Hmac::<Sha256>::new_from_slice(SECRET.as_bytes()).unwrap();
        mac.update(BODY);
        let hex: String = mac
            .finalize()
            .into_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert!(signed_legacy(SECRET, &format!("sha256={hex}"), BODY));
        assert!(!signed_legacy("other", &format!("sha256={hex}"), BODY));
        assert!(!signed_legacy(SECRET, "sha256=zz", BODY));
        // A V-Eco header is not a legacy signature.
        assert!(!verify_v_eco(SECRET, &format!("sha256={hex}"), BODY, 0));
    }
}

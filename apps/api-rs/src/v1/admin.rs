//! M17: organisation policies and F-Eco lifecycle webhooks (design.md §3.13).
use axum::{
    Json,
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode},
};
use hmac::{Hmac, Mac};
use serde::Deserialize;
use sha2::Sha256;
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

#[derive(Deserialize)]
struct Event {
    event_id: String,
    #[serde(rename = "type")]
    kind: String,
    org_id: String,
    sub: String,
}

/// `X-FEco-Signature: sha256=<hex HMAC-SHA256 of the raw body>` with the shared secret.
fn signed(secret: &str, headers: &HeaderMap, body: &[u8]) -> bool {
    let Some(given) = headers
        .get("x-feco-signature")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("sha256="))
    else {
        return false;
    };
    let Some(bytes) = decode_hex(given) else {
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

pub(super) async fn webhook(
    State(app): State<App>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<WebhookAck>, Error> {
    let Some(secret) = app.webhook_secret.as_deref() else {
        return Err(Error(StatusCode::NOT_FOUND, codes::NOT_FOUND));
    };
    if !signed(secret, &headers, &body) {
        return Err(INVALID_TOKEN);
    }
    let event: Event = serde_json::from_slice(&body).map_err(|_| Error::INVALID_REQUEST)?;
    if event.event_id.is_empty() || event.event_id.len() > 200 {
        return Err(Error::INVALID_REQUEST);
    }
    let _write = app.chat_writes.lock().await;
    let mut tx = app.pool.begin().await?;
    let fresh = sqlx::query(
        "INSERT INTO webhook_events (event_id, type) VALUES ($1, $2) ON CONFLICT DO NOTHING",
    )
    .bind(&event.event_id)
    .bind(&event.kind)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if fresh == 0 {
        return Ok(Json(WebhookAck { duplicate: true }));
    }
    let user: Option<Uuid> = sqlx::query_scalar(
        "SELECT u.id FROM users u JOIN orgs o ON o.id = u.org_id
         WHERE o.feco_org_id = $1 AND u.feco_sub = $2",
    )
    .bind(&event.org_id)
    .bind(&event.sub)
    .fetch_optional(&mut *tx)
    .await?;
    let mut revoked = Vec::new();
    if let Some(user) = user
        && matches!(event.kind.as_str(), "consent.revoked" | "user.deleted")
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

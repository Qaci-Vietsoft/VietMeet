//! M15: forward Activity items to F-Eco notifications while the user has no device connected
//! (design.md §3.12). The F-Eco notification API is not known yet (design.md §6), so delivery
//! goes through [`Forwarder`], a stub that accepts every notification.
use std::time::Duration;

use axum::{Json, extract::State, http::StatusCode};
use sqlx::types::Json as SqlJson;
use uuid::Uuid;
use vietmeet_core::v1::*;

use super::identity::Auth;
use crate::{App, Error};

const TICK: Duration = Duration::from_secs(1);
const BATCH: i64 = 20;
const MAX_ATTEMPTS: i32 = 10;

pub(crate) struct Forwarder {
    /// Reject the first attempt of every notification (`VIETMEET_FECO_NOTIFY_FAIL_FIRST=1`),
    /// so tests can see a retry. Never set in production.
    fail_first: bool,
    /// Wait before the second attempt, doubling afterwards (`VIETMEET_NOTIFY_RETRY_SECONDS`).
    retry: Duration,
}

impl Default for Forwarder {
    fn default() -> Self {
        Self {
            fail_first: false,
            retry: Duration::from_secs(60),
        }
    }
}

impl Forwarder {
    pub(crate) fn from_env() -> Self {
        let retry = std::env::var("VIETMEET_NOTIFY_RETRY_SECONDS")
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
            .filter(|&value| (1..=3600).contains(&value))
            .unwrap_or(60);
        Self {
            fail_first: std::env::var("VIETMEET_FECO_NOTIFY_FAIL_FIRST").as_deref() == Ok("1"),
            retry: Duration::from_secs(retry),
        }
    }

    /// Deliver one notification. The stub accepts it unless asked to fail the first attempt.
    async fn deliver(&self, attempts: i32) -> Result<(), ()> {
        if self.fail_first && attempts == 0 {
            Err(())
        } else {
            Ok(())
        }
    }
}

/// Queue forwards for Activity items created since the last scan whose user has no open socket.
/// Only items from the last five minutes qualify, so a restart never sends old news.
async fn enqueue(app: &App) -> Result<(), Error> {
    let connected = app.hub.connected_users();
    sqlx::query(
        "WITH cursor AS (SELECT last_seq FROM notification_cursor FOR UPDATE),
              batch AS (SELECT a.* FROM activity a, cursor WHERE a.seq > cursor.last_seq
                        ORDER BY a.seq LIMIT 500),
              queued AS (
                INSERT INTO notification_outbox (user_id, kind, activity_id, payload)
                SELECT b.user_id, b.kind, b.id,
                       jsonb_strip_nulls(jsonb_build_object(
                           'actor', (SELECT display_name FROM users WHERE id = b.actor_id),
                           'conversation_id', b.conversation_id, 'meeting_code', b.meeting_code,
                           'call_id', b.call_id))
                FROM batch b
                WHERE b.kind IN ('mention', 'missed_call', 'meeting_invite')
                  AND b.read_at IS NULL AND b.user_id <> ALL($1)
                  AND b.created_at > clock_timestamp() - interval '5 minutes'
                ON CONFLICT DO NOTHING RETURNING 1)
         UPDATE notification_cursor SET last_seq = greatest(last_seq, coalesce((SELECT max(seq) FROM batch), last_seq))",
    )
    .bind(&connected)
    .execute(&app.pool)
    .await?;
    Ok(())
}

async fn send_due(app: &App) -> Result<(), Error> {
    let mut tx = app.pool.begin().await?;
    let due: Vec<(Uuid, i32)> = sqlx::query_as(
        "SELECT id, attempts FROM notification_outbox
         WHERE sent_at IS NULL AND attempts < $2 AND next_attempt_at <= clock_timestamp()
         ORDER BY next_attempt_at LIMIT $1 FOR UPDATE SKIP LOCKED",
    )
    .bind(BATCH)
    .bind(MAX_ATTEMPTS)
    .fetch_all(&mut *tx)
    .await?;
    for (id, attempts) in due {
        if app.forwarder.deliver(attempts).await.is_ok() {
            sqlx::query("UPDATE notification_outbox SET sent_at = clock_timestamp(), attempts = attempts + 1 WHERE id = $1")
                .bind(id)
                .execute(&mut *tx)
                .await?;
        } else {
            let wait = app.forwarder.retry.as_secs_f64() * 2f64.powi(attempts.min(10));
            sqlx::query(
                "UPDATE notification_outbox SET attempts = attempts + 1,
                        next_attempt_at = clock_timestamp() + make_interval(secs => LEAST($2, 3600))
                 WHERE id = $1",
            )
            .bind(id)
            .bind(wait)
            .execute(&mut *tx)
            .await?;
        }
    }
    tx.commit().await?;
    Ok(())
}

pub(crate) async fn sweep(app: App) {
    let mut interval = tokio::time::interval(TICK);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        interval.tick().await;
        if enqueue(&app).await.is_err() || send_due(&app).await.is_err() {
            eprintln!("Notification forwarding failed");
        }
    }
}

/// `GET /dev/notifications`: the caller's forwards, for tests. It only exists while dev sign-in
/// is on; the payload never leaves the server otherwise.
pub(super) async fn dev_list(
    State(app): State<App>,
    auth: Auth,
) -> Result<Json<Vec<ForwardedNotification>>, Error> {
    if !app.dev_auth {
        return Err(Error(StatusCode::NOT_FOUND, codes::NOT_FOUND));
    }
    let rows = sqlx::query_scalar::<_, SqlJson<ForwardedNotification>>(
        "SELECT jsonb_build_object('kind', kind, 'attempts', attempts, 'sent', sent_at IS NOT NULL)
         FROM notification_outbox WHERE user_id = $1 ORDER BY seq",
    )
    .bind(auth.user_id)
    .fetch_all(&app.pool)
    .await?;
    Ok(Json(rows.into_iter().map(|row| row.0).collect()))
}

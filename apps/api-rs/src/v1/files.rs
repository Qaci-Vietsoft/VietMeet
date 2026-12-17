mod comments;
mod storage;

use std::{
    collections::HashSet,
    time::{Duration, SystemTime},
};

use axum::{
    Json,
    body::{Body as TransferBody, to_bytes},
    extract::{Path, Request, State},
    http::{Method, StatusCode, header},
    response::{IntoResponse, Response},
};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use sqlx::{PgConnection, types::Json as SqlJson};
use subtle::ConstantTimeEq;
use uuid::Uuid;
use vietmeet_core::v1::*;

use super::{Body, Params, RATE_LIMITED, chat, identity::Auth, parse_id};
use crate::{App, Error};

pub(super) use comments::{add as add_comment, list as comments, versions};
pub(crate) use storage::Storage;
use storage::{STORE_TIMEOUT, UNAVAILABLE, digest};

const NOT_FOUND: Error = Error(StatusCode::NOT_FOUND, codes::FILE_NOT_FOUND);
const QUOTA: Error = Error(StatusCode::UNPROCESSABLE_ENTITY, codes::QUOTA_EXCEEDED);
const TOO_LARGE: Error = Error(StatusCode::PAYLOAD_TOO_LARGE, codes::PAYLOAD_TOO_LARGE);
const INCOMPLETE: Error = Error(StatusCode::CONFLICT, codes::UPLOAD_INCOMPLETE);

pub(super) const SUMMARY: &str = "jsonb_build_object(
    'id', f.id, 'name', f.name, 'current_version', v.version,
    'size', v.size, 'mime', v.mime, 'updated_at', v.ready_at,
    'uploaded_by', jsonb_build_object('id', u.id, 'display_name', u.display_name))";

pub(super) const CURRENT_FILES: &str = "
    FROM files f JOIN LATERAL (
        SELECT * FROM file_versions
        WHERE file_id = f.id AND state = 'ready' AND cleanup_at > now()
          AND EXISTS (SELECT 1 FROM message_attachments a JOIN chat.messages m ON m.id = a.message_id
                      WHERE a.file_id = file_versions.file_id AND a.version = file_versions.version
                        AND m.deleted_at IS NULL)
        ORDER BY version DESC LIMIT 1
    ) v ON true JOIN users u ON u.id = v.uploaded_by";

#[derive(sqlx::FromRow)]
struct Version {
    object_key: String,
    version: i32,
    size: i64,
    sha256: String,
    uploaded_by: Uuid,
    state: String,
    expires_at: i64,
}

#[derive(Deserialize)]
pub(super) struct DownloadQuery {
    version: Option<u32>,
}

#[derive(Deserialize)]
pub(super) struct Ticket {
    expires: i64,
    signature: String,
}

fn now() -> i64 {
    DateTime::<Utc>::from(SystemTime::now()).timestamp()
}

fn timestamp(seconds: i64) -> String {
    DateTime::<Utc>::from_timestamp(seconds, 0)
        .expect("short-lived timestamp")
        .to_rfc3339()
}

fn path(id: Uuid, version: i32, action: &str) -> String {
    format!("/api/v1/files/{id}/versions/{version}/{action}")
}

fn ticket_url(store: &Storage, path: &str, user: Uuid, expires: i64) -> String {
    let signature = store.sign_link(path, user, expires);
    format!("{path}?expires={expires}&signature={signature}")
}

fn validate_ticket(store: &Storage, path: &str, user: Uuid, ticket: &Ticket) -> Result<(), Error> {
    let expected = store.sign_link(path, user, ticket.expires);
    if ticket.expires <= now()
        || !bool::from(ticket.signature.as_bytes().ct_eq(expected.as_bytes()))
    {
        return Err(NOT_FOUND);
    }
    Ok(())
}

fn version_number(version: u32) -> Result<i32, Error> {
    i32::try_from(version)
        .ok()
        .filter(|&value| value > 0)
        .ok_or(NOT_FOUND)
}

async fn lookup(
    db: &mut PgConnection,
    auth: &Auth,
    file: Uuid,
    version: Option<i32>,
    owner: bool,
) -> Result<Version, Error> {
    let conversation = sqlx::query_scalar("SELECT conversation_id FROM files WHERE id = $1")
        .bind(file)
        .fetch_optional(&mut *db)
        .await?
        .ok_or(NOT_FOUND)?;
    chat::access(db, auth, conversation, false)
        .await
        .map_err(|error| {
            if error.0 == StatusCode::NOT_FOUND {
                NOT_FOUND
            } else {
                error
            }
        })?;
    sqlx::query_as::<_, Version>(
        "SELECT v.object_key, v.version, v.size, v.sha256, v.uploaded_by, v.state, v.expires_at
         FROM files f JOIN file_versions v ON v.file_id = f.id
         WHERE f.id = $1 AND ($2::integer IS NULL OR v.version = $2)
           AND ($3 OR (v.state = 'ready' AND v.cleanup_at > clock_timestamp()))
         ORDER BY v.version DESC LIMIT 1 FOR UPDATE OF v",
    )
    .bind(file)
    .bind(version)
    .bind(owner)
    .fetch_optional(db)
    .await?
    .filter(|v| {
        !owner
            || (v.uploaded_by == auth.user_id && !matches!(v.state.as_str(), "expired" | "purging"))
    })
    .ok_or(NOT_FOUND)
}

pub(super) async fn begin(
    State(app): State<App>,
    auth: Auth,
    Body(input): Body<BeginFileUpload>,
) -> Result<impl IntoResponse, Error> {
    let store = app.storage.as_deref().ok_or(UNAVAILABLE)?;
    let conversation = chat::conversation_id(&input.conversation_id)?;
    let mut tx = app.pool.begin().await?;
    let member = chat::access(&mut tx, &auth, conversation, false).await?;
    let size = i64::try_from(input.size).map_err(|_| TOO_LARGE)?;
    // The organisation's limit (M17) can only be stricter than the hard cap.
    let policies = super::admin::load(&mut tx, auth.org_id).await?;
    if size > store.max_file.min(policies.max_file_bytes()) {
        return Err(TOO_LARGE);
    }
    let name = input.name.trim();
    let mime = input.mime.trim();
    if size == 0
        || name.is_empty()
        || name.len() > 255
        || name
            .chars()
            .any(|c| c.is_control() || matches!(c, '/' | '\\'))
        || matches!(name, "." | "..")
        || mime.is_empty()
        || mime.len() > 127
        || mime.parse::<mime::Mime>().is_err()
        || input.sha256.len() != 64
        || !input.sha256.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return Err(Error::INVALID_REQUEST);
    }
    // One reservation lock across all conversations, orgs and API instances.
    sqlx::query("SELECT pg_advisory_xact_lock(952013)")
        .execute(&mut *tx)
        .await?;
    let attempts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM file_upload_attempts
         WHERE user_id = $1 AND attempted_at > clock_timestamp() - interval '1 minute'",
    )
    .bind(auth.user_id)
    .fetch_one(&mut *tx)
    .await?;
    if attempts >= store.upload_rate {
        return Err(RATE_LIMITED);
    }
    let (user_fits, global_fits): (bool, bool) = sqlx::query_as(
        "SELECT coalesce(sum(size) FILTER (WHERE uploaded_by = $1), 0) + $2 <= $3,
                coalesce(sum(size), 0) + $2 <= $4
         FROM file_versions WHERE state <> 'expired'",
    )
    .bind(auth.user_id)
    .bind(size)
    .bind(store.user_bytes)
    .bind(store.global_bytes)
    .fetch_one(&mut *tx)
    .await?;
    let org_fits: bool = sqlx::query_scalar(
        "SELECT coalesce(sum(v.size), 0) + $2 <= $3
         FROM file_versions v JOIN users u ON u.id = v.uploaded_by
         WHERE u.org_id = $1 AND v.state <> 'expired'",
    )
    .bind(auth.org_id)
    .bind(size)
    .bind(policies.quota_bytes())
    .fetch_one(&mut *tx)
    .await?;
    if !user_fits || !global_fits || !org_fits {
        return Err(QUOTA);
    }
    sqlx::query("INSERT INTO file_upload_attempts (user_id) VALUES ($1)")
        .bind(auth.user_id)
        .execute(&mut *tx)
        .await?;
    let file: Uuid = sqlx::query_scalar(
        "INSERT INTO files (conversation_id, name, name_key)
         VALUES ($1, $2, CASE WHEN $3 THEN lower(normalize($2)) END)
         ON CONFLICT (conversation_id, name_key) DO UPDATE SET name_key = EXCLUDED.name_key
         RETURNING id",
    )
    .bind(conversation)
    .bind(name)
    .bind(member.kind == "channel")
    .fetch_one(&mut *tx)
    .await?;
    let expires = now() + store.ttl;
    let version: i32 = sqlx::query_scalar(
        "INSERT INTO file_versions (file_id, version, object_key, size, mime, sha256, uploaded_by, expires_at, cleanup_at)
         SELECT $1, next_version, $2 || next_version, $3, $4, $5, $6, $7, to_timestamp($7::bigint)
         FROM (SELECT coalesce(max(version), 0) + 1 AS next_version FROM file_versions WHERE file_id = $1) n
         RETURNING version",
    ).bind(file).bind(format!("org/{}/file/{file}/v", auth.org_id))
        .bind(size).bind(mime).bind(input.sha256.to_ascii_lowercase()).bind(auth.user_id)
        .bind(expires).fetch_one(&mut *tx).await?;
    store.reserve_put(&mut tx, file, version).await?;
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        [(header::CACHE_CONTROL, "private, no-store")],
        Json(FileUpload {
            file_id: file.to_string(),
            version: version as u32,
            upload_url: ticket_url(store, &path(file, version, "upload"), auth.user_id, expires),
            expires_at: timestamp(expires),
        }),
    ))
}

pub(super) async fn upload(
    State(app): State<App>,
    auth: Auth,
    Path((file, version)): Path<(Uuid, i32)>,
    Params(ticket): Params<Ticket>,
    request: Request,
) -> Result<StatusCode, Error> {
    let store = app.storage.as_deref().ok_or(UNAVAILABLE)?;
    validate_ticket(store, &path(file, version, "upload"), auth.user_id, &ticket)?;
    let _slot = store.transfers.try_acquire().map_err(|_| RATE_LIMITED)?;
    let mut tx = app.pool.begin().await?;
    let target = lookup(&mut tx, &auth, file, Some(version), true).await?;
    if target.state != "pending" {
        return Ok(StatusCode::NO_CONTENT);
    }
    if target.size > store.max_file {
        return Err(TOO_LARGE);
    }
    // Slow clients must not hold conversation or file locks while sending bytes.
    tx.commit().await?;
    let body = tokio::time::timeout(
        STORE_TIMEOUT,
        to_bytes(request.into_body(), target.size as usize),
    )
    .await
    .map_err(|_| Error(StatusCode::REQUEST_TIMEOUT, codes::INVALID_REQUEST))?
    .map_err(|error| {
        if std::error::Error::source(&error)
            .is_some_and(|e| e.is::<http_body_util::LengthLimitError>())
        {
            TOO_LARGE
        } else {
            Error::INVALID_REQUEST
        }
    })?;
    if body.len() != target.size as usize || digest(&body) != target.sha256 {
        return Err(Error::INVALID_REQUEST);
    }
    let mut tx = app.pool.begin().await?;
    let target = lookup(&mut tx, &auth, file, Some(version), true).await?;
    validate_ticket(store, &path(file, version, "upload"), auth.user_id, &ticket)?;
    if target.state != "pending" {
        return Ok(StatusCode::NO_CONTENT);
    }
    let response = store.put(file, version, &target.object_key, body).await?;
    if !response.status().is_success() {
        return Err(UNAVAILABLE);
    }
    sqlx::query("UPDATE file_versions SET state = 'uploaded' WHERE file_id = $1 AND version = $2")
        .bind(file)
        .bind(version)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn summary(db: &mut PgConnection, file: Uuid, version: i32) -> Result<FileSummary, Error> {
    let sql = format!(
        "SELECT {SUMMARY} FROM files f JOIN file_versions v ON v.file_id = f.id
                       JOIN users u ON u.id = v.uploaded_by WHERE f.id = $1 AND v.version = $2"
    );
    let SqlJson(summary) = sqlx::query_scalar(&sql)
        .bind(file)
        .bind(version)
        .fetch_one(db)
        .await?;
    Ok(summary)
}

pub(super) async fn complete(
    State(app): State<App>,
    auth: Auth,
    Path((file, version)): Path<(Uuid, i32)>,
) -> Result<Json<FileSummary>, Error> {
    let store = app.storage.as_deref().ok_or(UNAVAILABLE)?;
    let mut tx = app.pool.begin().await?;
    let target = lookup(&mut tx, &auth, file, Some(version), true).await?;
    if target.state == "ready" {
        return Ok(Json(summary(&mut tx, file, version).await?));
    }
    if target.expires_at <= now() {
        return Err(NOT_FOUND);
    }
    if target.state != "uploaded" {
        return Err(INCOMPLETE);
    }
    let response = store.request(Method::HEAD, &target.object_key).await?;
    if response.status() == StatusCode::NOT_FOUND {
        return Err(INCOMPLETE);
    }
    if !response.status().is_success() {
        return Err(UNAVAILABLE);
    }
    let size = response
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<i64>().ok())
        .ok_or(UNAVAILABLE)?;
    if size != target.size || size > store.max_file {
        set_cleanup(&mut tx, file, version).await?;
        if delete_object(store, &target.object_key).await.is_ok() {
            expire(&mut tx, file, version).await?;
        }
        tx.commit().await?;
        return Err(if size > target.size || size > store.max_file {
            TOO_LARGE
        } else {
            INCOMPLETE
        });
    }
    sqlx::query(
        "UPDATE file_versions SET state = 'ready', ready_at = clock_timestamp(),
                cleanup_at = clock_timestamp() + interval '30 days'
         WHERE file_id = $1 AND version = $2",
    )
    .bind(file)
    .bind(version)
    .execute(&mut *tx)
    .await?;
    let summary = summary(&mut tx, file, version).await?;
    tx.commit().await?;
    Ok(Json(summary))
}

pub(super) async fn abort(
    State(app): State<App>,
    auth: Auth,
    Path((file, version)): Path<(Uuid, i32)>,
) -> Result<StatusCode, Error> {
    let store = app.storage.as_deref().ok_or(UNAVAILABLE)?;
    let mut tx = app.pool.begin().await?;
    let target = lookup(&mut tx, &auth, file, Some(version), true).await?;
    if target.state == "ready" {
        return Err(Error::INVALID_REQUEST);
    }
    // A timed-out PUT may still be settling at the object store.
    set_cleanup(&mut tx, file, version).await?;
    let unused: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM file_put_reservations WHERE file_id = $1 AND version = $2)",
    )
    .bind(file)
    .bind(version)
    .fetch_one(&mut *tx)
    .await?;
    if (unused || target.state == "uploaded")
        && delete_object(store, &target.object_key).await.is_ok()
    {
        expire(&mut tx, file, version).await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn download(
    State(app): State<App>,
    auth: Auth,
    Path(file): Path<Uuid>,
    Params(query): Params<DownloadQuery>,
) -> Result<impl IntoResponse, Error> {
    let store = app.storage.as_deref().ok_or(UNAVAILABLE)?;
    let mut tx = app.pool.begin().await?;
    let target = lookup(
        &mut tx,
        &auth,
        file,
        query.version.map(version_number).transpose()?,
        false,
    )
    .await?;
    store.check_read_available().await?;
    let expires = now() + store.ttl;
    Ok((
        [(header::CACHE_CONTROL, "private, no-store")],
        Json(FileDownload {
            url: ticket_url(
                store,
                &path(file, target.version, "content"),
                auth.user_id,
                expires,
            ),
            expires_at: timestamp(expires),
        }),
    ))
}

pub(super) async fn content(
    State(app): State<App>,
    auth: Auth,
    Path((file, version)): Path<(Uuid, i32)>,
    Params(ticket): Params<Ticket>,
) -> Result<Response, Error> {
    let store = app.storage.as_deref().ok_or(UNAVAILABLE)?;
    validate_ticket(
        store,
        &path(file, version, "content"),
        auth.user_id,
        &ticket,
    )?;
    let slot = store
        .transfers
        .clone()
        .try_acquire_owned()
        .map_err(|_| RATE_LIMITED)?;
    let mut tx = app.pool.begin().await?;
    let target = lookup(&mut tx, &auth, file, Some(version), false).await?;
    validate_ticket(
        store,
        &path(file, version, "content"),
        auth.user_id,
        &ticket,
    )?;
    let response = store.request(Method::GET, &target.object_key).await?;
    tx.commit().await?;
    if response.status() == StatusCode::NOT_FOUND {
        return Err(NOT_FOUND);
    }
    if !response.status().is_success() {
        return Err(UNAVAILABLE);
    }
    let bytes = futures_util::stream::try_unfold(
        (response, target.size as usize, slot),
        |(mut response, remaining, slot)| async move {
            let chunk = response.chunk().await.map_err(std::io::Error::other)?;
            match chunk {
                Some(chunk) if chunk.len() <= remaining => {
                    let left = remaining - chunk.len();
                    Ok(Some((chunk, (response, left, slot))))
                }
                None if remaining == 0 => Ok(None),
                _ => Err(std::io::Error::other("unexpected object length")),
            }
        },
    );
    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream".to_owned()),
            (header::CONTENT_DISPOSITION, "attachment".to_owned()),
            (header::CONTENT_LENGTH, target.size.to_string()),
            (header::CACHE_CONTROL, "private, no-store".to_owned()),
        ],
        TransferBody::from_stream(bytes),
    )
        .into_response())
}

pub(super) async fn list(
    State(app): State<App>,
    auth: Auth,
    Path(id): Path<String>,
) -> Result<Json<Vec<FileSummary>>, Error> {
    let id = chat::conversation_id(&id)?;
    let mut tx = app.pool.begin().await?;
    chat::access(&mut tx, &auth, id, false).await?;
    let sql = format!(
        "SELECT {SUMMARY} {CURRENT_FILES} WHERE f.conversation_id = $1 ORDER BY v.ready_at DESC, f.id"
    );
    let rows = sqlx::query_scalar::<_, SqlJson<FileSummary>>(&sql)
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;
    Ok(Json(rows.into_iter().map(|row| row.0).collect()))
}

pub(super) async fn attach(
    db: &mut PgConnection,
    conversation: Uuid,
    message: Uuid,
    refs: &[AttachmentRef],
) -> Result<(), Error> {
    let mut seen = HashSet::new();
    for (position, attachment) in refs.iter().enumerate() {
        let id = parse_id(&attachment.file_id, NOT_FOUND)?;
        let version = version_number(attachment.version)?;
        if !seen.insert((id, version)) {
            return Err(Error::INVALID_REQUEST);
        }
        let inserted = sqlx::query(
            "INSERT INTO message_attachments (message_id, position, file_id, version)
             SELECT $1, $2, f.id, v.version FROM files f JOIN file_versions v ON v.file_id = f.id
             WHERE f.id = $3 AND v.version = $4 AND f.conversation_id = $5 AND v.state = 'ready'
               AND v.cleanup_at > clock_timestamp() FOR SHARE OF v",
        )
        .bind(message)
        .bind(position as i32)
        .bind(id)
        .bind(version)
        .bind(conversation)
        .execute(&mut *db)
        .await?;
        if inserted.rows_affected() == 0 {
            return Err(NOT_FOUND);
        }
    }
    Ok(())
}

async fn set_cleanup(db: &mut PgConnection, id: Uuid, version: i32) -> Result<(), Error> {
    sqlx::query(
        "UPDATE file_versions SET state = 'purging', cleanup_at = clock_timestamp() + interval '60 seconds'
         WHERE file_id = $1 AND version = $2",
    ).bind(id).bind(version).execute(db).await?;
    Ok(())
}

async fn expire(db: &mut PgConnection, id: Uuid, version: i32) -> Result<(), Error> {
    // Refund a slot only if no request claimed it. Claimed slots remain counted even on failure.
    sqlx::query(
        "WITH unused AS (DELETE FROM file_put_reservations WHERE file_id = $1 AND version = $2 RETURNING month)
         UPDATE file_storage_operations SET count = count - 1
         WHERE class = 'a' AND month = (SELECT month FROM unused)",
    ).bind(id).bind(version).execute(&mut *db).await?;
    sqlx::query("UPDATE file_versions SET state = 'expired' WHERE file_id = $1 AND version = $2")
        .bind(id)
        .bind(version)
        .execute(db)
        .await?;
    Ok(())
}

async fn delete_object(store: &Storage, key: &str) -> Result<(), Error> {
    let response = store.request(Method::DELETE, key).await?;
    if response.status().is_success() {
        Ok(())
    } else {
        Err(UNAVAILABLE)
    }
}

async fn sweep_batch(app: &App, store: &Storage) -> Result<(), Error> {
    sqlx::query("DELETE FROM file_upload_attempts WHERE attempted_at <= clock_timestamp() - interval '1 minute'")
        .execute(&app.pool).await?;
    for _ in 0..32 {
        let mut tx = app.pool.begin().await?;
        let target: Option<(Uuid, i32, String)> = sqlx::query_as(
            "SELECT file_id, version, object_key FROM file_versions
             WHERE cleanup_at <= clock_timestamp() AND state <> 'expired'
               AND (state <> 'pending' OR cleanup_at + interval '60 seconds' <= clock_timestamp()
                    OR EXISTS (SELECT 1 FROM file_put_reservations r
                               WHERE r.file_id = file_versions.file_id AND r.version = file_versions.version))
             ORDER BY cleanup_at LIMIT 1 FOR UPDATE SKIP LOCKED",
        )
        .fetch_optional(&mut *tx)
        .await?;
        let Some((id, version, key)) = target else {
            break;
        };
        if delete_object(store, &key).await.is_ok() {
            expire(&mut tx, id, version).await?;
        } else {
            set_cleanup(&mut tx, id, version).await?;
        }
        tx.commit().await?;
    }
    Ok(())
}

pub(crate) async fn sweep(app: App) {
    let Some(store) = app.storage.as_deref() else {
        return;
    };
    let mut interval = tokio::time::interval(Duration::from_secs(15));
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        interval.tick().await;
        if sweep_batch(&app, store).await.is_err() {
            eprintln!("File storage cleanup transaction failed");
        }
    }
}

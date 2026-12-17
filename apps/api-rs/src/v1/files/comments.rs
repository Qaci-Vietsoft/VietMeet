//! M14: versions and comments of a file (design.md §3.11).
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use sqlx::{PgConnection, types::Json as SqlJson};
use uuid::Uuid;
use vietmeet_core::v1::*;

use super::{CURRENT_FILES, NOT_FOUND};
use crate::{
    App, Error,
    v1::{
        Body, activity,
        chat::{access, active_members, begin_write, fan_out, record_quiet},
        identity::Auth,
    },
};

const DELETED: Error = Error(StatusCode::GONE, codes::FILE_DELETED);

/// Check that the caller is a member of the file's conversation and return that conversation.
/// A file whose shared versions are all gone answers `410 file_deleted`; one that was never
/// shared answers `404`.
async fn visible(
    db: &mut PgConnection,
    auth: &Auth,
    file: Uuid,
    write: bool,
) -> Result<Uuid, Error> {
    let conversation: Uuid = sqlx::query_scalar("SELECT conversation_id FROM files WHERE id = $1")
        .bind(file)
        .fetch_optional(&mut *db)
        .await?
        .ok_or(NOT_FOUND)?;
    access(db, auth, conversation, write)
        .await
        .map_err(|error| {
            if error.0 == StatusCode::NOT_FOUND {
                NOT_FOUND
            } else {
                error
            }
        })?;
    let live: bool = sqlx::query_scalar(&format!(
        "SELECT EXISTS (SELECT 1 {CURRENT_FILES} WHERE f.id = $1)"
    ))
    .bind(file)
    .fetch_one(&mut *db)
    .await?;
    if live {
        return Ok(conversation);
    }
    let shared: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM message_attachments WHERE file_id = $1)")
            .bind(file)
            .fetch_one(db)
            .await?;
    Err(if shared { DELETED } else { NOT_FOUND })
}

pub(in crate::v1) async fn versions(
    State(app): State<App>,
    auth: Auth,
    Path(file): Path<Uuid>,
) -> Result<Json<Vec<FileVersionInfo>>, Error> {
    let mut tx = app.pool.begin().await?;
    visible(&mut tx, &auth, file, false).await?;
    let rows = sqlx::query_scalar::<_, SqlJson<FileVersionInfo>>(
        "SELECT jsonb_build_object('version', v.version, 'size', v.size, 'mime', v.mime,
             'uploaded_by', jsonb_build_object('id', u.id, 'display_name', u.display_name),
             'created_at', v.ready_at)
         FROM file_versions v JOIN users u ON u.id = v.uploaded_by
         WHERE v.file_id = $1 AND v.state = 'ready' AND v.cleanup_at > now()
           AND EXISTS (SELECT 1 FROM message_attachments a JOIN chat.messages m ON m.id = a.message_id
                       WHERE a.file_id = v.file_id AND a.version = v.version AND m.deleted_at IS NULL)
         ORDER BY v.version DESC",
    )
    .bind(file)
    .fetch_all(&mut *tx)
    .await?;
    Ok(Json(rows.into_iter().map(|row| row.0).collect()))
}

const COMMENT: &str = "jsonb_build_object('id', c.id, 'file_id', c.file_id,
    'author', jsonb_build_object('id', u.id, 'display_name', u.display_name),
    'body', c.body, 'created_at', c.created_at)";

pub(in crate::v1) async fn list(
    State(app): State<App>,
    auth: Auth,
    Path(file): Path<Uuid>,
) -> Result<Json<Vec<FileComment>>, Error> {
    let mut tx = app.pool.begin().await?;
    visible(&mut tx, &auth, file, false).await?;
    let sql = format!(
        "SELECT {COMMENT} FROM file_comments c JOIN users u ON u.id = c.author_id
         WHERE c.file_id = $1 AND c.deleted_at IS NULL ORDER BY c.seq"
    );
    let rows = sqlx::query_scalar::<_, SqlJson<FileComment>>(&sql)
        .bind(file)
        .fetch_all(&mut *tx)
        .await?;
    Ok(Json(rows.into_iter().map(|row| row.0).collect()))
}

pub(in crate::v1) async fn add(
    State(app): State<App>,
    auth: Auth,
    Path(file): Path<Uuid>,
    Body(request): Body<AddFileComment>,
) -> Result<(StatusCode, Json<FileComment>), Error> {
    let body = request.cleaned().ok_or(Error::INVALID_REQUEST)?;
    let (_write, mut tx) = begin_write(&app, &auth).await?;
    let conversation = visible(&mut tx, &auth, file, true).await?;
    let sql = format!(
        "WITH c AS (INSERT INTO file_comments (file_id, author_id, body) VALUES ($1, $2, $3)
                    RETURNING *)
         SELECT {COMMENT} FROM c JOIN users u ON u.id = c.author_id"
    );
    let SqlJson(comment) = sqlx::query_scalar::<_, SqlJson<FileComment>>(&sql)
        .bind(file)
        .bind(auth.user_id)
        .bind(body)
        .fetch_one(&mut *tx)
        .await?;
    let event = record_quiet(
        &mut tx,
        conversation,
        ConversationEvent::FileComment {
            file_id: file.to_string(),
            comment: Box::new(comment.clone()),
        },
    )
    .await?;
    // The newest shared version's uploader hears about it while still a member.
    let uploader: Option<Uuid> = sqlx::query_scalar(&format!(
        "SELECT v.uploaded_by {CURRENT_FILES} WHERE f.id = $1
           AND EXISTS (SELECT 1 FROM conversation_members cm
                       WHERE cm.conversation_id = f.conversation_id
                         AND cm.user_id = v.uploaded_by AND cm.left_at IS NULL)"
    ))
    .bind(file)
    .fetch_optional(&mut *tx)
    .await?;
    let mut pushed = Vec::new();
    if let Some(uploader) = uploader {
        pushed = activity::file_comment(&mut tx, uploader, auth.user_id, conversation, file, body)
            .await?;
    }
    let members = active_members(&mut tx, conversation).await?;
    tx.commit().await?;
    fan_out(&app, members, event);
    activity::publish(&app, pushed);
    Ok((StatusCode::CREATED, Json(comment)))
}

//! M3: edit and delete a message (design.md §3.4).
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde::Deserialize;
use vietmeet_core::v1::*;

use super::{
    Body, FORBIDDEN, MESSAGE_NOT_FOUND, VERSION_CONFLICT, activity,
    chat::{active_members, begin_write, fan_out, load_message, record_quiet},
    identity::Auth,
    parse_id, posts,
    rich::target,
};
use crate::{App, Error};

/// `PATCH /messages/{id}`: a new `body` (M3) or `replies_locked` (M7), not both.
#[derive(Deserialize)]
pub(super) struct Patch {
    body: Option<String>,
    replies_locked: Option<bool>,
}

pub(super) async fn patch(
    State(app): State<App>,
    auth: Auth,
    Path(id): Path<String>,
    Body(request): Body<Patch>,
) -> Result<Json<Message>, Error> {
    match request {
        Patch {
            body: Some(body),
            replies_locked: None,
        } => edit(app, auth, id, EditMessage { body }).await,
        Patch {
            body: None,
            replies_locked: Some(locked),
        } => posts::lock(app, auth, id, locked).await,
        _ => Err(Error::INVALID_REQUEST),
    }
}

async fn edit(
    app: App,
    auth: Auth,
    id: String,
    request: EditMessage,
) -> Result<Json<Message>, Error> {
    let (_write, mut tx) = begin_write(&app, &auth).await?;
    let (target, _) = target(&mut tx, &auth, &id).await?;
    let message_id = parse_id(&id, MESSAGE_NOT_FOUND)?;
    if target.author != auth.user_id {
        return Err(FORBIDDEN);
    }
    if target.deleted {
        return Err(VERSION_CONFLICT);
    }
    if !request.is_valid() {
        return Err(Error::INVALID_REQUEST);
    }
    let changed = sqlx::query(
        "UPDATE chat.messages SET body = $2, edited_at = clock_timestamp()
         WHERE id = $1 AND body IS DISTINCT FROM $2",
    )
    .bind(message_id)
    .bind(&request.body)
    .execute(&mut *tx)
    .await?
    .rows_affected()
        != 0;
    let message = load_message(&mut tx, auth.user_id, target.conversation, message_id).await?;
    if !changed {
        // Saving the same text is not an edit.
        return Ok(Json(message));
    }
    activity::set_preview(&mut tx, message_id, &request.body).await?;
    let edited_at = message.edited_at.clone().ok_or(Error::INTERNAL)?;
    let event = record_quiet(
        &mut tx,
        target.conversation,
        ConversationEvent::MessageEdited {
            message_id: id,
            body: request.body,
            edited_at,
        },
    )
    .await?;
    let members = active_members(&mut tx, target.conversation).await?;
    tx.commit().await?;
    fan_out(&app, members, event);
    Ok(Json(message))
}

pub(super) async fn delete(
    State(app): State<App>,
    auth: Auth,
    Path(id): Path<String>,
) -> Result<StatusCode, Error> {
    let (_write, mut tx) = begin_write(&app, &auth).await?;
    let (target, _) = target(&mut tx, &auth, &id).await?;
    let message_id = parse_id(&id, MESSAGE_NOT_FOUND)?;
    if target.author != auth.user_id {
        return Err(FORBIDDEN);
    }
    if target.deleted {
        return Ok(StatusCode::NO_CONTENT);
    }
    sqlx::query("UPDATE chat.messages SET deleted_at = clock_timestamp(), body = '' WHERE id = $1")
        .bind(message_id)
        .execute(&mut *tx)
        .await?;
    for table in ["message_reactions", "message_mentions", "message_pins"] {
        sqlx::query(&format!("DELETE FROM {table} WHERE message_id = $1"))
            .bind(message_id)
            .execute(&mut *tx)
            .await?;
    }
    activity::set_preview(&mut tx, message_id, "").await?;
    // The stored events must not keep the text: catch-up would hand it out again.
    sqlx::query(
        "UPDATE conversation_events SET payload = jsonb_set(payload, '{message}',
             (payload -> 'message') || jsonb_build_object(
                 'body', '', 'mentions', '[]'::jsonb, 'reactions', '[]'::jsonb,
                 'attachments', '[]'::jsonb, 'announcement_headline', null, 'deleted', true))
         WHERE conversation_id = $1 AND kind = 'message_created' AND payload #>> '{message,id}' = $2",
    )
    .bind(target.conversation)
    .bind(&id)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE conversation_events SET payload = jsonb_set(payload, '{body}', '\"\"')
         WHERE conversation_id = $1 AND kind = 'message_edited' AND payload ->> 'message_id' = $2",
    )
    .bind(target.conversation)
    .bind(&id)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE conversation_events SET payload = jsonb_set(payload, '{message,reply_to}',
             (payload #> '{message,reply_to}') || '{\"excerpt\": \"\", \"deleted\": true}'::jsonb)
         WHERE conversation_id = $1 AND kind = 'message_created'
           AND payload #>> '{message,reply_to,message_id}' = $2",
    )
    .bind(target.conversation)
    .bind(&id)
    .execute(&mut *tx)
    .await?;
    let event = record_quiet(
        &mut tx,
        target.conversation,
        ConversationEvent::MessageDeleted { message_id: id },
    )
    .await?;
    let members = active_members(&mut tx, target.conversation).await?;
    tx.commit().await?;
    fan_out(&app, members, event);
    Ok(StatusCode::NO_CONTENT)
}

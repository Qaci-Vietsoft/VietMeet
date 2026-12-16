//! M2: reactions, pins and the pinned list (design.md §3.3).
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use sqlx::{PgConnection, types::Json as SqlJson};
use uuid::Uuid;
use vietmeet_core::v1::*;

use super::{
    LIMIT_REACHED, MESSAGE_NOT_FOUND, activity,
    chat::{
        MESSAGE, MemberAccess, access, active_members, begin_write, conversation_id, fan_out,
        record_quiet,
    },
    identity::Auth,
    parse_id,
};
use crate::{App, Error};

pub(super) struct Target {
    pub conversation: Uuid,
    pub deleted: bool,
    pub author: Uuid,
}

/// Find a message the caller can see. Messages of chats the caller is not in are `404`, as if absent.
pub(super) async fn target(
    db: &mut PgConnection,
    auth: &Auth,
    id: &str,
) -> Result<(Target, MemberAccess), Error> {
    let message = parse_id(id, MESSAGE_NOT_FOUND)?;
    let conversation: Uuid =
        sqlx::query_scalar("SELECT conversation_id FROM chat.messages WHERE id = $1")
            .bind(message)
            .fetch_optional(&mut *db)
            .await?
            .ok_or(MESSAGE_NOT_FOUND)?;
    let member = access(db, auth, conversation, true)
        .await
        .map_err(|_| MESSAGE_NOT_FOUND)?;
    // Read again after the conversation lock: a concurrent delete has committed by now.
    let (deleted, author): (bool, Uuid) =
        sqlx::query_as("SELECT deleted_at IS NOT NULL, author_id FROM chat.messages WHERE id = $1")
            .bind(message)
            .fetch_one(&mut *db)
            .await?;
    Ok((
        Target {
            conversation,
            deleted,
            author,
        },
        member,
    ))
}

pub(super) async fn react(
    State(app): State<App>,
    auth: Auth,
    Path((id, emoji)): Path<(String, String)>,
) -> Result<StatusCode, Error> {
    change_reaction(app, auth, id, emoji, true).await
}

pub(super) async fn unreact(
    State(app): State<App>,
    auth: Auth,
    Path((id, emoji)): Path<(String, String)>,
) -> Result<StatusCode, Error> {
    change_reaction(app, auth, id, emoji, false).await
}

async fn change_reaction(
    app: App,
    auth: Auth,
    id: String,
    emoji: String,
    added: bool,
) -> Result<StatusCode, Error> {
    if !is_reaction_emoji(&emoji) {
        return Err(Error::INVALID_REQUEST);
    }
    let (_write, mut tx) = begin_write(&app, &auth).await?;
    let (target, _) = target(&mut tx, &auth, &id).await?;
    let message = parse_id(&id, MESSAGE_NOT_FOUND)?;
    if target.deleted {
        // Nothing to remove from a deleted message; adding to it is an error.
        return if added {
            Err(MESSAGE_NOT_FOUND)
        } else {
            Ok(StatusCode::NO_CONTENT)
        };
    }
    let changed = if added {
        sqlx::query(
            "INSERT INTO message_reactions (message_id, user_id, emoji) VALUES ($1, $2, $3)
             ON CONFLICT DO NOTHING",
        )
    } else {
        sqlx::query(
            "DELETE FROM message_reactions WHERE message_id = $1 AND user_id = $2 AND emoji = $3",
        )
    }
    .bind(message)
    .bind(auth.user_id)
    .bind(&emoji)
    .execute(&mut *tx)
    .await?
    .rows_affected()
        != 0;
    if !changed {
        return Ok(StatusCode::NO_CONTENT);
    }
    let notifications = if added && target.author != auth.user_id {
        let body: String = sqlx::query_scalar("SELECT body FROM chat.messages WHERE id = $1")
            .bind(message)
            .fetch_one(&mut *tx)
            .await?;
        let still_member = active_members(&mut tx, target.conversation)
            .await?
            .contains(&target.author);
        let items = if still_member {
            vec![activity::New {
                user: target.author,
                kind: ActivityKind::Reaction,
                actor: auth.user_id,
                conversation: target.conversation,
                message,
                emoji: Some(&emoji),
                body: &body,
            }]
        } else {
            Vec::new()
        };
        activity::create(&mut tx, items).await?
    } else {
        Vec::new()
    };
    let event = record_quiet(
        &mut tx,
        target.conversation,
        ConversationEvent::ReactionChanged {
            message_id: message.to_string(),
            emoji,
            user_id: auth.user_id.to_string(),
            added,
        },
    )
    .await?;
    let members = active_members(&mut tx, target.conversation).await?;
    tx.commit().await?;
    fan_out(&app, members, event);
    activity::publish(&app, notifications);
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn pin(
    State(app): State<App>,
    auth: Auth,
    Path(id): Path<String>,
) -> Result<StatusCode, Error> {
    change_pin(app, auth, id, true).await
}

pub(super) async fn unpin(
    State(app): State<App>,
    auth: Auth,
    Path(id): Path<String>,
) -> Result<StatusCode, Error> {
    change_pin(app, auth, id, false).await
}

async fn change_pin(app: App, auth: Auth, id: String, pinned: bool) -> Result<StatusCode, Error> {
    let (_write, mut tx) = begin_write(&app, &auth).await?;
    let (target, _) = target(&mut tx, &auth, &id).await?;
    let message = parse_id(&id, MESSAGE_NOT_FOUND)?;
    if target.deleted {
        return if pinned {
            Err(MESSAGE_NOT_FOUND)
        } else {
            Ok(StatusCode::NO_CONTENT)
        };
    }
    let changed = if pinned {
        let count: i64 =
            sqlx::query_scalar("SELECT count(*) FROM message_pins WHERE conversation_id = $1")
                .bind(target.conversation)
                .fetch_one(&mut *tx)
                .await?;
        let already: bool =
            sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM message_pins WHERE message_id = $1)")
                .bind(message)
                .fetch_one(&mut *tx)
                .await?;
        if !already && count as usize >= MAX_PINS {
            return Err(LIMIT_REACHED);
        }
        sqlx::query(
            "INSERT INTO message_pins (conversation_id, message_id, pinned_by) VALUES ($1, $2, $3)
             ON CONFLICT DO NOTHING",
        )
        .bind(target.conversation)
        .bind(message)
        .bind(auth.user_id)
        .execute(&mut *tx)
        .await?
    } else {
        sqlx::query("DELETE FROM message_pins WHERE message_id = $1")
            .bind(message)
            .execute(&mut *tx)
            .await?
    }
    .rows_affected()
        != 0;
    if !changed {
        return Ok(StatusCode::NO_CONTENT);
    }
    let event = record_quiet(
        &mut tx,
        target.conversation,
        ConversationEvent::PinChanged {
            message_id: message.to_string(),
            pinned,
            by: auth.user_id.to_string(),
        },
    )
    .await?;
    let members = active_members(&mut tx, target.conversation).await?;
    tx.commit().await?;
    fan_out(&app, members, event);
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn pins(
    State(app): State<App>,
    auth: Auth,
    Path(id): Path<String>,
) -> Result<Json<Vec<Message>>, Error> {
    let id = conversation_id(&id)?;
    let mut tx = app.pool.begin().await?;
    access(&mut tx, &auth, id, false).await?;
    let sql = format!(
        "{MESSAGE} AND m.deleted_at IS NULL AND EXISTS (SELECT 1 FROM message_pins p WHERE p.message_id = m.id)
         ORDER BY (SELECT p.pinned_at FROM message_pins p WHERE p.message_id = m.id) DESC, m.seq DESC"
    );
    let rows = sqlx::query_scalar::<_, SqlJson<Message>>(&sql)
        .bind(auth.user_id)
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;
    Ok(Json(rows.into_iter().map(|row| row.0).collect()))
}

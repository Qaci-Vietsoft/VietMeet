//! M5: Activity feed (design.md §3.6).
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde::Deserialize;
use sqlx::{PgConnection, types::Json as SqlJson};
use uuid::Uuid;
use vietmeet_core::v1::*;

use super::{
    Params,
    identity::Auth,
    limit,
    socket::{Hub, Push},
};
use crate::{App, Error};

const NOT_FOUND: Error = Error(StatusCode::NOT_FOUND, codes::NOT_FOUND);
const PREVIEW_CHARS: usize = 160;

/// Items of one user. `$1` is the viewer. The preview is hidden once the user left the chat.
const ITEM: &str = "
    SELECT jsonb_build_object(
        'id', a.id, 'kind', a.kind,
        'actor', jsonb_build_object('id', u.id, 'display_name', u.display_name),
        'conversation_id', a.conversation_id, 'message_id', a.message_id,
        'file_id', a.file_id, 'call_id', a.call_id, 'meeting_code', a.meeting_code,
        'emoji', a.emoji,
        'preview', CASE WHEN a.conversation_id IS NULL OR EXISTS (
                SELECT 1 FROM conversation_members cm WHERE cm.conversation_id = a.conversation_id
                AND cm.user_id = a.user_id AND cm.left_at IS NULL)
            THEN a.preview ELSE '' END,
        'read', a.read_at IS NOT NULL, 'created_at', a.created_at)
    FROM activity a JOIN users u ON u.id = a.actor_id
    WHERE a.user_id = $1";

/// An item to add in the transaction of its source event.
pub(super) struct New<'a> {
    pub user: Uuid,
    pub kind: ActivityKind,
    pub actor: Uuid,
    pub conversation: Uuid,
    pub message: Uuid,
    pub emoji: Option<&'a str>,
    pub body: &'a str,
}

pub(super) fn preview(body: &str) -> String {
    body.chars().take(PREVIEW_CHARS).collect()
}

fn kind_name(kind: ActivityKind) -> &'static str {
    match kind {
        ActivityKind::Mention => "mention",
        ActivityKind::Reply => "reply",
        ActivityKind::Reaction => "reaction",
        ActivityKind::MissedCall => "missed_call",
        ActivityKind::FileComment => "file_comment",
        ActivityKind::MeetingInvite => "meeting_invite",
        ActivityKind::MeetingChanged => "meeting_changed",
    }
}

/// Insert items (never for the actor themselves) and return the events to publish after commit.
pub(super) async fn create(
    db: &mut PgConnection,
    items: Vec<New<'_>>,
) -> Result<Vec<(Uuid, ServerEvent)>, Error> {
    let mut events = Vec::new();
    for new in items.into_iter().filter(|new| new.user != new.actor) {
        let id: Option<Uuid> = sqlx::query_scalar(
            "INSERT INTO activity (user_id, kind, actor_id, conversation_id, message_id, emoji, preview)
             VALUES ($1, $2, $3, $4, $5, $6, $7) ON CONFLICT DO NOTHING RETURNING id",
        )
        .bind(new.user)
        .bind(kind_name(new.kind))
        .bind(new.actor)
        .bind(new.conversation)
        .bind(new.message)
        .bind(new.emoji)
        .bind(preview(new.body))
        .fetch_optional(&mut *db)
        .await?;
        if let Some(id) = id {
            let item = load(db, new.user, id).await?;
            events.push((
                new.user,
                ServerEvent::ActivityCreated {
                    item: Box::new(item),
                },
            ));
        }
    }
    Ok(events)
}

/// Meeting items (`meeting_invite`, `meeting_changed`) for `users`, never for the actor.
pub(super) async fn create_meeting(
    db: &mut PgConnection,
    users: &[Uuid],
    kind: ActivityKind,
    actor: Uuid,
    code: &str,
    title: &str,
) -> Result<Vec<(Uuid, ServerEvent)>, Error> {
    let mut events = Vec::new();
    for &user in users.iter().filter(|&&user| user != actor) {
        let id: Uuid = sqlx::query_scalar(
            "INSERT INTO activity (user_id, kind, actor_id, meeting_code, preview)
             VALUES ($1, $2, $3, $4, $5) RETURNING id",
        )
        .bind(user)
        .bind(kind_name(kind))
        .bind(actor)
        .bind(code)
        .bind(preview(title))
        .fetch_one(&mut *db)
        .await?;
        let item = load(db, user, id).await?;
        events.push((
            user,
            ServerEvent::ActivityCreated {
                item: Box::new(item),
            },
        ));
    }
    Ok(events)
}

pub(super) async fn missed_call(
    db: &mut PgConnection,
    user: Uuid,
    actor: Uuid,
    call: Uuid,
    conversation: Option<Uuid>,
    meeting_code: &str,
) -> Result<Option<ServerEvent>, Error> {
    let id: Option<Uuid> = sqlx::query_scalar(
        "INSERT INTO activity (user_id, kind, actor_id, call_id, conversation_id, meeting_code)
         VALUES ($1, 'missed_call', $2, $3, $4, $5) ON CONFLICT DO NOTHING RETURNING id",
    )
    .bind(user)
    .bind(actor)
    .bind(call)
    .bind(conversation)
    .bind(meeting_code)
    .fetch_optional(&mut *db)
    .await?;
    match id {
        Some(id) => Ok(Some(ServerEvent::ActivityCreated {
            item: Box::new(load(db, user, id).await?),
        })),
        None => Ok(None),
    }
}

/// A `file_comment` item for the uploader of the commented file, never for the commenter.
pub(super) async fn file_comment(
    db: &mut PgConnection,
    user: Uuid,
    actor: Uuid,
    conversation: Uuid,
    file: Uuid,
    body: &str,
) -> Result<Vec<(Uuid, ServerEvent)>, Error> {
    if user == actor {
        return Ok(Vec::new());
    }
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO activity (user_id, kind, actor_id, conversation_id, file_id, preview)
         VALUES ($1, 'file_comment', $2, $3, $4, $5) RETURNING id",
    )
    .bind(user)
    .bind(actor)
    .bind(conversation)
    .bind(file)
    .bind(preview(body))
    .fetch_one(&mut *db)
    .await?;
    let item = load(db, user, id).await?;
    Ok(vec![(
        user,
        ServerEvent::ActivityCreated {
            item: Box::new(item),
        },
    )])
}

pub(super) fn publish(app: &App, events: Vec<(Uuid, ServerEvent)>) {
    for (user, event) in events {
        app.hub.publish(user, Push::from(event));
    }
}

/// The text of a message changed: keep the previews in step. A deleted message has no text left.
pub(super) async fn set_preview(
    db: &mut PgConnection,
    message: Uuid,
    body: &str,
) -> Result<(), Error> {
    sqlx::query("UPDATE activity SET preview = $2 WHERE message_id = $1")
        .bind(message)
        .bind(preview(body))
        .execute(db)
        .await?;
    Ok(())
}

async fn load(db: &mut PgConnection, user: Uuid, id: Uuid) -> Result<ActivityItem, Error> {
    let sql = format!("{ITEM} AND a.id = $2");
    let SqlJson(item) = sqlx::query_scalar::<_, SqlJson<ActivityItem>>(&sql)
        .bind(user)
        .bind(id)
        .fetch_one(db)
        .await?;
    Ok(item)
}

#[derive(Deserialize)]
pub(super) struct Query {
    filter: Option<ActivityFilter>,
    before: Option<String>,
    limit: Option<u32>,
}

pub(super) async fn list(
    State(app): State<App>,
    auth: Auth,
    Params(query): Params<Query>,
) -> Result<Json<Vec<ActivityItem>>, Error> {
    let filter = match query.filter.unwrap_or_default() {
        ActivityFilter::All => "",
        ActivityFilter::Unread => " AND a.read_at IS NULL",
        ActivityFilter::Mentions => " AND a.kind = 'mention'",
        ActivityFilter::Replies => " AND a.kind = 'reply'",
        ActivityFilter::Reactions => " AND a.kind = 'reaction'",
        ActivityFilter::MissedCalls => " AND a.kind = 'missed_call'",
    };
    let before = match query.before {
        None => None,
        Some(id) => {
            let id = Uuid::parse_str(&id).map_err(|_| Error::INVALID_REQUEST)?;
            let seq: i64 =
                sqlx::query_scalar("SELECT seq FROM activity WHERE id = $1 AND user_id = $2")
                    .bind(id)
                    .bind(auth.user_id)
                    .fetch_optional(&app.pool)
                    .await?
                    .ok_or(Error::INVALID_REQUEST)?;
            Some(seq)
        }
    };
    let sql = format!(
        "{ITEM}{filter} AND ($2::bigint IS NULL OR a.seq < $2) ORDER BY a.seq DESC LIMIT $3"
    );
    let rows = sqlx::query_scalar::<_, SqlJson<ActivityItem>>(&sql)
        .bind(auth.user_id)
        .bind(before)
        .bind(limit(query.limit))
        .fetch_all(&app.pool)
        .await?;
    Ok(Json(rows.into_iter().map(|row| row.0).collect()))
}

pub(super) async fn unread_count(
    State(app): State<App>,
    auth: Auth,
) -> Result<Json<UnreadCount>, Error> {
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM activity WHERE user_id = $1 AND read_at IS NULL")
            .bind(auth.user_id)
            .fetch_one(&app.pool)
            .await?;
    Ok(Json(UnreadCount {
        count: u64::try_from(count).unwrap_or(0),
    }))
}

pub(super) async fn read(
    State(app): State<App>,
    auth: Auth,
    Path(id): Path<String>,
) -> Result<StatusCode, Error> {
    let id = Uuid::parse_str(&id).map_err(|_| NOT_FOUND)?;
    let changed = sqlx::query(
        "UPDATE activity SET read_at = clock_timestamp()
         WHERE id = $1 AND user_id = $2 AND read_at IS NULL",
    )
    .bind(id)
    .bind(auth.user_id)
    .execute(&app.pool)
    .await?
    .rows_affected();
    if changed == 0 {
        // Already read is fine; someone else's or an unknown item is not found.
        sqlx::query_scalar::<_, Uuid>("SELECT id FROM activity WHERE id = $1 AND user_id = $2")
            .bind(id)
            .bind(auth.user_id)
            .fetch_optional(&app.pool)
            .await?
            .ok_or(NOT_FOUND)?;
    } else {
        app.hub.publish(
            auth.user_id,
            ServerEvent::ActivityRead {
                ids: vec![id.to_string()],
                all: false,
            }
            .into(),
        );
    }
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn read_all(State(app): State<App>, auth: Auth) -> Result<StatusCode, Error> {
    let changed = sqlx::query(
        "UPDATE activity SET read_at = clock_timestamp() WHERE user_id = $1 AND read_at IS NULL",
    )
    .bind(auth.user_id)
    .execute(&app.pool)
    .await?
    .rows_affected();
    if changed != 0 {
        app.hub.publish(
            auth.user_id,
            ServerEvent::ActivityRead {
                ids: Vec::new(),
                all: true,
            }
            .into(),
        );
    }
    Ok(StatusCode::NO_CONTENT)
}

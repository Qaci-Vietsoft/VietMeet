use std::collections::BTreeSet;

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde::Deserialize;
use sqlx::{PgConnection, Postgres, Transaction, types::Json as SqlJson};
use uuid::Uuid;
use vietmeet_core::v1::*;

use super::{
    Body, CONVERSATION_NOT_FOUND, FORBIDDEN, INVALID_TOKEN, LIMIT_REACHED, Params, USER_NOT_FOUND,
    activity, cursor,
    identity::{Auth, find_user},
    limit, parse_id, posts,
    socket::{Hub, Push},
};
use crate::{App, Error};

const SUMMARY: &str = "
    SELECT m.user_id, jsonb_build_object(
        'id', c.id, 'kind', c.kind, 'title', c.title,
        'member_count', (SELECT count(*) FROM conversation_members
                         WHERE conversation_id = c.id AND left_at IS NULL),
        'last_seq', c.last_seq, 'read_seq', m.read_seq, 'muted', m.muted,
        'last_message', (
            SELECT jsonb_build_object(
                'message_id', msg.id, 'author', jsonb_build_object('id', u.id, 'display_name', u.display_name),
                'excerpt', CASE WHEN msg.deleted_at IS NULL THEN left(msg.body, 160) ELSE '' END,
                'deleted', msg.deleted_at IS NOT NULL, 'created_at', msg.created_at)
            FROM chat.messages msg JOIN users u ON u.id = msg.author_id
            WHERE msg.conversation_id = c.id ORDER BY msg.seq DESC LIMIT 1
        ))
    FROM conversations c JOIN conversation_members m ON m.conversation_id = c.id
    WHERE m.left_at IS NULL";

/// Current state of messages as the viewer in `$1` sees them, in conversation `$2`.
/// A deleted message is scrubbed here as well as at delete time.
pub(super) const MESSAGE: &str = "
    SELECT jsonb_build_object(
        'id', m.id, 'conversation_id', m.conversation_id, 'seq', m.seq, 'client_id', m.client_id,
        'author', jsonb_build_object('id', u.id, 'display_name', u.display_name),
        'body', CASE WHEN m.deleted_at IS NULL THEN m.body ELSE '' END,
        'reply_to', (
            SELECT jsonb_build_object(
                'message_id', r.id,
                'author', jsonb_build_object('id', ru.id, 'display_name', ru.display_name),
                'excerpt', CASE WHEN r.deleted_at IS NULL THEN left(r.body, 160) ELSE '' END,
                'deleted', r.deleted_at IS NOT NULL)
            FROM chat.messages r JOIN users ru ON ru.id = r.author_id WHERE r.id = m.reply_to_id),
        'thread_root_id', m.thread_root_id,
        'mentions', CASE WHEN m.deleted_at IS NULL THEN coalesce(
            (SELECT jsonb_agg(mm.user_id ORDER BY mm.user_id) FROM message_mentions mm
             WHERE mm.message_id = m.id), '[]'::jsonb) ELSE '[]'::jsonb END,
        'reactions', CASE WHEN m.deleted_at IS NULL THEN coalesce(
            (SELECT jsonb_agg(jsonb_build_object('emoji', g.emoji, 'count', g.n, 'mine', g.mine)
                              ORDER BY g.first_at, g.emoji)
             FROM (SELECT emoji, count(*) AS n, bool_or(user_id = $1) AS mine, min(created_at) AS first_at
                   FROM message_reactions WHERE message_id = m.id GROUP BY emoji) g),
            '[]'::jsonb) ELSE '[]'::jsonb END,
        'pinned', m.deleted_at IS NULL
                  AND EXISTS (SELECT 1 FROM message_pins p WHERE p.message_id = m.id),
        'attachments', CASE WHEN m.deleted_at IS NULL THEN coalesce(
            (SELECT jsonb_agg(jsonb_build_object(
                'file_id', f.id, 'version', v.version, 'name', f.name, 'size', v.size, 'mime', v.mime)
                ORDER BY a.position)
             FROM message_attachments a JOIN files f ON f.id = a.file_id
             JOIN file_versions v ON v.file_id = a.file_id AND v.version = a.version
             WHERE a.message_id = m.id), '[]'::jsonb) ELSE '[]'::jsonb END,
        'announcement_headline', CASE WHEN m.deleted_at IS NULL THEN m.announcement_headline END,
        'replies_locked', m.replies_locked, 'edited_at', m.edited_at, 'deleted', m.deleted_at IS NOT NULL,
        'created_at', m.created_at)
    FROM chat.messages m JOIN users u ON u.id = m.author_id
    WHERE m.conversation_id = $2";

#[derive(Deserialize)]
pub(super) struct Page {
    limit: Option<u32>,
}

#[derive(Deserialize)]
pub(super) struct EventPage {
    after: Option<u64>,
    limit: Option<u32>,
}

#[derive(Deserialize)]
pub(super) struct MessagePage {
    before: Option<u64>,
    limit: Option<u32>,
}

pub(super) struct MemberAccess {
    pub kind: String,
    pub role: String,
    pub last_seq: i64,
}

impl MemberAccess {
    fn group(&self) -> Result<(), Error> {
        if self.kind == "group" {
            Ok(())
        } else {
            Err(FORBIDDEN)
        }
    }
}

pub(super) async fn access(
    db: &mut PgConnection,
    auth: &Auth,
    id: Uuid,
    write: bool,
) -> Result<MemberAccess, Error> {
    // Lock the conversation first. At READ COMMITTED a separate membership lookup
    // then sees changes committed while this statement was waiting for the lock.
    let lock = if write { "FOR UPDATE" } else { "FOR SHARE" };
    let sql =
        format!("SELECT kind, last_seq FROM conversations WHERE org_id = $1 AND id = $2 {lock}");
    let (kind, last_seq): (String, i64) = sqlx::query_as(&sql)
        .bind(auth.org_id)
        .bind(id)
        .fetch_optional(&mut *db)
        .await?
        .ok_or(CONVERSATION_NOT_FOUND)?;
    let role = sqlx::query_scalar(
        "SELECT role FROM conversation_members WHERE conversation_id = $1 AND user_id = $2 AND left_at IS NULL",
    ).bind(id).bind(auth.user_id).fetch_optional(db).await?.ok_or(CONVERSATION_NOT_FOUND)?;
    Ok(MemberAccess {
        kind,
        role,
        last_seq,
    })
}

pub(super) async fn begin_write<'a>(
    app: &'a App,
    auth: &Auth,
) -> Result<
    (
        tokio::sync::MutexGuard<'a, ()>,
        Transaction<'static, Postgres>,
    ),
    Error,
> {
    // Keep commit and fan-out ordered. A later writer cannot publish ahead of
    // the committed transaction that precedes it.
    let guard = app.chat_writes.lock().await;
    if !auth.active(&app.pool).await? {
        return Err(INVALID_TOKEN);
    }
    Ok((guard, app.pool.begin().await?))
}

/// `PUT /conversations/{id}/mute`: only affects the caller's own notifications.
pub(super) async fn mute(
    State(app): State<App>,
    auth: Auth,
    Path(id): Path<String>,
    Body(request): Body<SetMuted>,
) -> Result<Json<ConversationSummary>, Error> {
    let id = conversation_id(&id)?;
    let mut tx = app.pool.begin().await?;
    access(&mut tx, &auth, id, false).await?;
    sqlx::query(
        "UPDATE conversation_members SET muted = $3
         WHERE conversation_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(id)
    .bind(auth.user_id)
    .bind(request.muted)
    .execute(&mut *tx)
    .await?;
    let summary = summary(&mut tx, id, auth.user_id).await?;
    tx.commit().await?;
    // The user's other devices learn about it too.
    app.hub.publish(
        auth.user_id,
        Push::from(ServerEvent::ConversationUpserted {
            conversation: summary.clone(),
        }),
    );
    Ok(Json(summary))
}

pub(super) fn conversation_id(id: &str) -> Result<Uuid, Error> {
    parse_id(id, CONVERSATION_NOT_FOUND)
}

pub(super) async fn summary(
    db: &mut PgConnection,
    id: Uuid,
    user: Uuid,
) -> Result<ConversationSummary, Error> {
    let sql = format!("{SUMMARY} AND m.user_id = $1 AND c.id = $2");
    let (_, SqlJson(summary)): (Uuid, SqlJson<ConversationSummary>) = sqlx::query_as(&sql)
        .bind(user)
        .bind(id)
        .fetch_optional(db)
        .await?
        .ok_or(CONVERSATION_NOT_FOUND)?;
    Ok(summary)
}

async fn detail(db: &mut PgConnection, id: Uuid, user: Uuid) -> Result<Conversation, Error> {
    let summary = summary(db, id, user).await?;
    let rows = sqlx::query_scalar::<_, SqlJson<User>>(
        "SELECT to_jsonb(u) FROM conversation_members m JOIN users u ON u.id = m.user_id
         WHERE m.conversation_id = $1 AND m.left_at IS NULL ORDER BY m.joined_at, u.id",
    )
    .bind(id)
    .fetch_all(db)
    .await?;
    Ok(Conversation {
        summary,
        members: rows.into_iter().map(|row| row.0).collect(),
    })
}

pub(super) async fn next_seq(db: &mut PgConnection, id: Uuid) -> Result<i64, Error> {
    Ok(sqlx::query_scalar(
        "UPDATE conversations SET last_seq = last_seq + 1, activity_at = clock_timestamp()
         WHERE id = $1 RETURNING last_seq",
    )
    .bind(id)
    .fetch_one(db)
    .await?)
}

pub(super) async fn append(
    db: &mut PgConnection,
    id: Uuid,
    seq: i64,
    event: ConversationEvent,
) -> Result<ServerEvent, Error> {
    let payload = serde_json::to_value(&event).map_err(|_| Error::INTERNAL)?;
    let kind = payload["kind"].as_str().ok_or(Error::INTERNAL)?;
    sqlx::query("INSERT INTO conversation_events (conversation_id, seq, kind, payload) VALUES ($1, $2, $3, $4)")
        .bind(id).bind(seq).bind(kind).bind(&payload).execute(db).await?;
    Ok(ServerEvent::ConversationEvent {
        conversation_id: id.to_string(),
        seq: seq as u64,
        event,
    })
}

/// Like [`record`] but leaves the conversation where it is in the chat list
/// (reactions, pins, edits and deletes do not count as new activity).
pub(super) async fn record_quiet(
    db: &mut PgConnection,
    id: Uuid,
    event: ConversationEvent,
) -> Result<ServerEvent, Error> {
    let seq = sqlx::query_scalar(
        "UPDATE conversations SET last_seq = last_seq + 1 WHERE id = $1 RETURNING last_seq",
    )
    .bind(id)
    .fetch_one(&mut *db)
    .await?;
    append(db, id, seq, event).await
}

/// Send `event` to every current member of the conversation.
pub(super) fn fan_out(app: &App, members: Vec<Uuid>, event: ServerEvent) {
    let push = Push::from(event);
    for user in members {
        app.hub.publish(user, push.clone());
    }
}

pub(super) async fn record(
    db: &mut PgConnection,
    id: Uuid,
    event: ConversationEvent,
) -> Result<ServerEvent, Error> {
    let seq = next_seq(db, id).await?;
    append(db, id, seq, event).await
}

pub(super) async fn active_members(db: &mut PgConnection, id: Uuid) -> Result<Vec<Uuid>, Error> {
    Ok(sqlx::query_scalar(
        "SELECT user_id FROM conversation_members WHERE conversation_id = $1 AND left_at IS NULL",
    )
    .bind(id)
    .fetch_all(db)
    .await?)
}

pub(super) async fn upserts(
    db: &mut PgConnection,
    id: Uuid,
) -> Result<Vec<(Uuid, ServerEvent)>, Error> {
    // Produce personalized summaries in a single query.
    let sql = format!("{SUMMARY} AND c.id = $1");
    let rows = sqlx::query_as::<_, (Uuid, SqlJson<ConversationSummary>)>(&sql)
        .bind(id)
        .fetch_all(db)
        .await?;
    Ok(rows
        .into_iter()
        .map(|(user, SqlJson(conversation))| {
            (user, ServerEvent::ConversationUpserted { conversation })
        })
        .collect())
}

pub(super) fn publish(app: &App, updates: Vec<(Uuid, ServerEvent)>, events: Vec<ServerEvent>) {
    // Each user receives the upsert ahead of events, then sequence order.
    let events: Vec<Push> = events.into_iter().map(Push::from).collect();
    for (user, update) in updates {
        app.hub.publish(user, update.into());
        for event in &events {
            app.hub.publish(user, event.clone());
        }
    }
}

fn member_ids(ids: Vec<String>) -> Result<BTreeSet<Uuid>, Error> {
    ids.into_iter()
        .map(|id| parse_id(&id, USER_NOT_FOUND))
        .collect()
}

pub(super) async fn join(
    db: &mut PgConnection,
    id: Uuid,
    user: Uuid,
    role: &str,
) -> Result<bool, Error> {
    let result = sqlx::query(
        "INSERT INTO conversation_members (conversation_id, user_id, role)
         VALUES ($1, $2, $3) ON CONFLICT (conversation_id, user_id)
         DO UPDATE SET left_at = NULL, joined_at = now(), role = EXCLUDED.role
         WHERE conversation_members.left_at IS NOT NULL",
    )
    .bind(id)
    .bind(user)
    .bind(role)
    .execute(db)
    .await?;
    Ok(result.rows_affected() > 0)
}

pub(super) async fn list(
    State(app): State<App>,
    auth: Auth,
    Params(page): Params<Page>,
) -> Result<Json<Vec<ConversationSummary>>, Error> {
    let sql = format!(
        "{SUMMARY} AND m.user_id = $1 AND c.org_id = $2 AND c.kind IN ('direct', 'group', 'channel', 'meeting')
         ORDER BY c.activity_at DESC, c.id LIMIT $3"
    );
    let rows = sqlx::query_as::<_, (Uuid, SqlJson<ConversationSummary>)>(&sql)
        .bind(auth.user_id)
        .bind(auth.org_id)
        // PostgreSQL treats LIMIT NULL as unbounded. Reconnect needs every chat.
        .bind(page.limit.map(|max| limit(Some(max))))
        .fetch_all(&app.pool)
        .await?;
    Ok(Json(rows.into_iter().map(|(_, row)| row.0).collect()))
}

pub(super) async fn create(
    State(app): State<App>,
    auth: Auth,
    Body(request): Body<CreateConversation>,
) -> Result<(StatusCode, Json<Conversation>), Error> {
    if request.kind == ConversationKind::Direct && request.member_ids.len() != 1 {
        return Err(Error::INVALID_REQUEST);
    }
    let mut ids = member_ids(request.member_ids)?;
    ids.remove(&auth.user_id);
    let (kind, key, title) = match request.kind {
        ConversationKind::Direct if ids.len() == 1 => {
            let mut pair = [auth.user_id, *ids.first().unwrap()];
            pair.sort();
            ("direct", Some(format!("{}/{}", pair[0], pair[1])), None)
        }
        ConversationKind::Group if ids.len() > MAX_GROUP_OTHERS => return Err(LIMIT_REACHED),
        ConversationKind::Group if ids.len() >= 2 => {
            let title = request
                .title
                .as_deref()
                .map(str::trim)
                .filter(|title| !title.is_empty());
            if title.is_some_and(|value| value.contains('\0')) {
                return Err(Error::INVALID_REQUEST);
            }
            ("group", None, title)
        }
        _ => return Err(Error::INVALID_REQUEST),
    };

    let (_write, mut tx) = begin_write(&app, &auth).await?;
    let mut members = vec![(auth.user_id, auth.user.clone())];
    for user_id in ids {
        members.push((user_id, find_user(&mut tx, auth.org_id, user_id).await?));
    }
    let id = sqlx::query_scalar::<_, Uuid>(
        "INSERT INTO conversations (org_id, kind, direct_key, title) VALUES ($1, $2, $3, $4)
         ON CONFLICT (direct_key) DO NOTHING RETURNING id",
    )
    .bind(auth.org_id)
    .bind(kind)
    .bind(&key)
    .bind(title)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(id) = id else {
        let id = sqlx::query_scalar(
            "SELECT id FROM conversations WHERE direct_key = $1 AND org_id = $2",
        )
        .bind(key)
        .bind(auth.org_id)
        .fetch_one(&mut *tx)
        .await?;
        let conversation = detail(&mut tx, id, auth.user_id).await?;
        tx.commit().await?;
        return Ok((StatusCode::OK, Json(conversation)));
    };
    let mut events = Vec::new();
    for (user_id, user) in members {
        let role = if user_id == auth.user_id {
            "owner"
        } else {
            "member"
        };
        join(&mut tx, id, user_id, role).await?;
        events.push(record(&mut tx, id, ConversationEvent::MemberAdded { user }).await?);
    }
    let conversation = detail(&mut tx, id, auth.user_id).await?;
    let updates = upserts(&mut tx, id).await?;
    tx.commit().await?;
    publish(&app, updates, events);
    Ok((StatusCode::CREATED, Json(conversation)))
}

pub(super) async fn get(
    State(app): State<App>,
    auth: Auth,
    Path(id): Path<String>,
) -> Result<Json<Conversation>, Error> {
    let id = conversation_id(&id)?;
    let mut tx = app.pool.begin().await?;
    access(&mut tx, &auth, id, false).await?;
    Ok(Json(detail(&mut tx, id, auth.user_id).await?))
}

pub(super) async fn rename(
    State(app): State<App>,
    auth: Auth,
    Path(id): Path<String>,
    Body(request): Body<UpdateConversation>,
) -> Result<Json<Conversation>, Error> {
    let id = conversation_id(&id)?;
    let (_write, mut tx) = begin_write(&app, &auth).await?;
    access(&mut tx, &auth, id, true).await?.group()?;
    let title = request.title.trim();
    if title.is_empty() || title.contains('\0') {
        return Err(Error::INVALID_REQUEST);
    }
    let changed = sqlx::query(
        "UPDATE conversations SET title = $2 WHERE id = $1 AND title IS DISTINCT FROM $2",
    )
    .bind(id)
    .bind(title)
    .execute(&mut *tx)
    .await?
    .rows_affected()
        != 0;
    let event = if changed {
        Some(
            record(
                &mut tx,
                id,
                ConversationEvent::TitleUpdated {
                    title: title.into(),
                },
            )
            .await?,
        )
    } else {
        None
    };
    let conversation = detail(&mut tx, id, auth.user_id).await?;
    let updates = if changed {
        upserts(&mut tx, id).await?
    } else {
        Vec::new()
    };
    tx.commit().await?;
    publish(&app, updates, event.into_iter().collect());
    Ok(Json(conversation))
}

pub(super) async fn add_members(
    State(app): State<App>,
    auth: Auth,
    Path(id): Path<String>,
    Body(request): Body<AddMembers>,
) -> Result<StatusCode, Error> {
    let id = conversation_id(&id)?;
    let (_write, mut tx) = begin_write(&app, &auth).await?;
    access(&mut tx, &auth, id, true).await?.group()?;
    let active = active_members(&mut tx, id).await?;
    let ids = member_ids(request.user_ids)?;
    let new_members: Vec<_> = ids
        .into_iter()
        .filter(|user| !active.contains(user))
        .collect();
    if active.len() + new_members.len() > MAX_GROUP_OTHERS + 1 {
        return Err(LIMIT_REACHED);
    }
    let mut events = Vec::new();
    for user_id in new_members {
        let user = find_user(&mut tx, auth.org_id, user_id).await?;
        if join(&mut tx, id, user_id, "member").await? {
            events.push(record(&mut tx, id, ConversationEvent::MemberAdded { user }).await?);
        }
    }
    let updates = if events.is_empty() {
        Vec::new()
    } else {
        upserts(&mut tx, id).await?
    };
    tx.commit().await?;
    publish(&app, updates, events);
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn remove_member(
    State(app): State<App>,
    auth: Auth,
    Path((id, user)): Path<(String, String)>,
) -> Result<StatusCode, Error> {
    let id = conversation_id(&id)?;
    let (_write, mut tx) = begin_write(&app, &auth).await?;
    let member = access(&mut tx, &auth, id, true).await?;
    member.group()?;
    let user_id = if user == "me" {
        auth.user_id
    } else {
        parse_id(&user, USER_NOT_FOUND)?
    };
    if user_id != auth.user_id && member.role != "owner" {
        return Err(FORBIDDEN);
    }
    let changed = sqlx::query(
        "UPDATE conversation_members SET left_at = now()
         WHERE conversation_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(id)
    .bind(user_id)
    .execute(&mut *tx)
    .await?
    .rows_affected()
        != 0;
    if !changed {
        return Ok(StatusCode::NO_CONTENT);
    }
    // A group with remaining members always has someone who can remove members.
    sqlx::query(
        "UPDATE conversation_members SET role = 'owner' WHERE conversation_id = $1
         AND user_id = (SELECT user_id FROM conversation_members
                        WHERE conversation_id = $1 AND left_at IS NULL
                        ORDER BY joined_at, user_id LIMIT 1)
         AND NOT EXISTS (SELECT 1 FROM conversation_members
                         WHERE conversation_id = $1 AND left_at IS NULL AND role = 'owner')",
    )
    .bind(id)
    .execute(&mut *tx)
    .await?;
    let event = record(
        &mut tx,
        id,
        ConversationEvent::MemberRemoved {
            user_id: user_id.to_string(),
        },
    )
    .await?;
    let updates = upserts(&mut tx, id).await?;
    tx.commit().await?;
    publish(&app, updates, vec![event]);
    app.hub.publish(
        user_id,
        ServerEvent::ConversationRemoved {
            conversation_id: id.to_string(),
        }
        .into(),
    );
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn events(
    State(app): State<App>,
    auth: Auth,
    Path(id): Path<String>,
    Params(page): Params<EventPage>,
) -> Result<Json<Vec<Event>>, Error> {
    let id = conversation_id(&id)?;
    let mut tx = app.pool.begin().await?;
    access(&mut tx, &auth, id, false).await?;
    let rows = sqlx::query_as::<_, (i64, SqlJson<ConversationEvent>)>(
        "SELECT seq, payload FROM conversation_events
         WHERE conversation_id = $1 AND seq > $2 ORDER BY seq LIMIT $3",
    )
    .bind(id)
    .bind(cursor(page.after.unwrap_or_default()))
    .bind(limit(page.limit))
    .fetch_all(&mut *tx)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|(seq, SqlJson(event))| Event {
                seq: seq as u64,
                event,
            })
            .collect(),
    ))
}

pub(super) async fn messages(
    State(app): State<App>,
    auth: Auth,
    Path(id): Path<String>,
    Params(page): Params<MessagePage>,
) -> Result<Json<Vec<Message>>, Error> {
    let id = conversation_id(&id)?;
    let mut tx = app.pool.begin().await?;
    access(&mut tx, &auth, id, false).await?;
    let before = page.before.and_then(|seq| i64::try_from(seq).ok());
    let sql =
        format!("{MESSAGE} AND ($3::bigint IS NULL OR m.seq < $3) ORDER BY m.seq DESC LIMIT $4");
    let rows = sqlx::query_scalar::<_, SqlJson<Message>>(&sql)
        .bind(auth.user_id)
        .bind(id)
        .bind(before)
        .bind(limit(page.limit))
        .fetch_all(&mut *tx)
        .await?;
    Ok(Json(rows.into_iter().map(|row| row.0).collect()))
}

pub(super) async fn send(
    State(app): State<App>,
    auth: Auth,
    Path(id): Path<String>,
    Body(request): Body<SendMessage>,
) -> Result<(StatusCode, Json<Message>), Error> {
    let id = conversation_id(&id)?;
    let (_write, mut tx) = begin_write(&app, &auth).await?;
    let member = access(&mut tx, &auth, id, true).await?;
    if !request.is_valid() {
        return Err(Error::INVALID_REQUEST);
    }
    let sql = format!("{MESSAGE} AND m.author_id = $3 AND m.client_id = $4");
    if let Some(SqlJson(message)) = sqlx::query_scalar::<_, SqlJson<Message>>(&sql)
        .bind(auth.user_id)
        .bind(id)
        .bind(auth.user_id)
        .bind(&request.client_id)
        .fetch_optional(&mut *tx)
        .await?
    {
        return Ok((StatusCode::OK, Json(message)));
    }
    let reply_to = match request.reply_to_id.as_deref() {
        None => None,
        Some(reply) => {
            let reply = parse_id(reply, Error::INVALID_REQUEST)?;
            // The quoted message must belong to this conversation.
            sqlx::query_scalar::<_, Uuid>(
                "SELECT id FROM chat.messages WHERE id = $1 AND conversation_id = $2",
            )
            .bind(reply)
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(Error::INVALID_REQUEST)?;
            Some(reply)
        }
    };
    let thread_root = posts::thread_of(&mut tx, &auth, id, &member.kind, &request).await?;
    // Ids that are not valid or not current members are dropped, not rejected.
    let mentioned: Vec<Uuid> = request
        .mentions
        .iter()
        .filter_map(|mention| Uuid::parse_str(mention).ok())
        .collect();
    let mentions: Vec<Uuid> = sqlx::query_scalar(
        "SELECT user_id FROM conversation_members
         WHERE conversation_id = $1 AND left_at IS NULL AND user_id = ANY($2)",
    )
    .bind(id)
    .bind(&mentioned)
    .fetch_all(&mut *tx)
    .await?;
    let seq = next_seq(&mut tx, id).await?;
    let message_id: Uuid = sqlx::query_scalar(
        "INSERT INTO chat.messages (conversation_id, seq, author_id, client_id, body, reply_to_id,
             thread_root_id, announcement_headline)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8) RETURNING id",
    )
    .bind(id)
    .bind(seq)
    .bind(auth.user_id)
    .bind(request.client_id)
    .bind(&request.body)
    .bind(reply_to)
    .bind(thread_root)
    .bind(request.announcement_headline.as_deref().map(str::trim))
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO message_mentions (message_id, user_id)
         SELECT $1, user_id FROM unnest($2::uuid[]) AS user_id",
    )
    .bind(message_id)
    .bind(&mentions)
    .execute(&mut *tx)
    .await?;
    super::files::attach(&mut tx, id, message_id, &request.attachments).await?;
    // Activity: a mention wins over a reply for the same person; never for the author.
    let mut items: Vec<activity::New> = mentions
        .iter()
        .map(|&user| activity::New {
            user,
            kind: ActivityKind::Mention,
            actor: auth.user_id,
            conversation: id,
            message: message_id,
            emoji: None,
            body: &request.body,
        })
        .collect();
    if let Some(reply) = reply_to {
        let replied: Option<Uuid> = sqlx::query_scalar(
            "SELECT m.author_id FROM chat.messages m
             JOIN conversation_members cm ON cm.conversation_id = m.conversation_id
                 AND cm.user_id = m.author_id AND cm.left_at IS NULL
             WHERE m.id = $1",
        )
        .bind(reply)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(user) = replied.filter(|user| !mentions.contains(user)) {
            items.push(activity::New {
                user,
                kind: ActivityKind::Reply,
                actor: auth.user_id,
                conversation: id,
                message: message_id,
                emoji: None,
                body: &request.body,
            });
        }
    }
    let notifications = activity::create(&mut tx, items).await?;
    let message = load_message(&mut tx, auth.user_id, id, message_id).await?;
    // The stored event is the same for every member, so `mine` stays false in it.
    let shared = load_message(&mut tx, Uuid::nil(), id, message_id).await?;
    let event = append(
        &mut tx,
        id,
        seq,
        ConversationEvent::MessageCreated {
            message: Box::new(shared),
        },
    )
    .await?;
    let members = active_members(&mut tx, id).await?;
    tx.commit().await?;
    fan_out(&app, members, event);
    activity::publish(&app, notifications);
    Ok((StatusCode::CREATED, Json(message)))
}

/// One message as `viewer` sees it.
pub(super) async fn load_message(
    db: &mut PgConnection,
    viewer: Uuid,
    conversation: Uuid,
    message: Uuid,
) -> Result<Message, Error> {
    let sql = format!("{MESSAGE} AND m.id = $3");
    let SqlJson(message) = sqlx::query_scalar::<_, SqlJson<Message>>(&sql)
        .bind(viewer)
        .bind(conversation)
        .bind(message)
        .fetch_one(db)
        .await?;
    Ok(message)
}

pub(super) async fn read(
    State(app): State<App>,
    auth: Auth,
    Path(id): Path<String>,
    Body(request): Body<ReadCursor>,
) -> Result<StatusCode, Error> {
    let id = conversation_id(&id)?;
    let (_write, mut tx) = begin_write(&app, &auth).await?;
    let member = access(&mut tx, &auth, id, true).await?;
    let seq = cursor(request.seq).min(member.last_seq);
    let changed = sqlx::query(
        "UPDATE conversation_members SET read_seq = $3 WHERE conversation_id = $1 AND user_id = $2 AND read_seq < $3",
    ).bind(id).bind(auth.user_id).bind(seq).execute(&mut *tx).await?.rows_affected() != 0;
    tx.commit().await?;
    if changed {
        app.hub.publish(
            auth.user_id,
            ServerEvent::ReadUpdated {
                conversation_id: id.to_string(),
                read_seq: seq as u64,
            }
            .into(),
        );
    }
    Ok(StatusCode::NO_CONTENT)
}

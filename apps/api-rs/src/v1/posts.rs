//! M7: channel posts and replies, announcements, reply lock, Notes and pinned links
//! (design.md §3.7). All of it lives in channel conversations.
use std::collections::HashMap;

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
    Body, CHANNEL_NOT_FOUND, FORBIDDEN, MESSAGE_NOT_FOUND, Params, REPLIES_LOCKED,
    VERSION_CONFLICT,
    chat::{
        MESSAGE, MemberAccess, access, active_members, begin_write, conversation_id, fan_out,
        load_message, record_quiet,
    },
    cursor,
    identity::Auth,
    limit, parse_id,
    rich::target,
};
use crate::{App, Error};

const NOT_FOUND: Error = Error(StatusCode::NOT_FOUND, codes::NOT_FOUND);

async fn is_team_owner(
    db: &mut PgConnection,
    conversation: Uuid,
    user: Uuid,
) -> Result<bool, Error> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM channels c
             JOIN team_members tm ON tm.team_id = c.team_id AND tm.user_id = $2 AND tm.role = 'owner'
             WHERE c.conversation_id = $1)",
    )
    .bind(conversation)
    .bind(user)
    .fetch_one(db)
    .await?)
}

/// Thread of a new message: the root post it belongs to, if any. Replies are only for
/// channels; replying to a reply joins the thread of that reply. Checks the reply lock.
pub(super) async fn thread_of(
    db: &mut PgConnection,
    auth: &Auth,
    conversation: Uuid,
    kind: &str,
    request: &SendMessage,
) -> Result<Option<Uuid>, Error> {
    let channel = kind == "channel";
    if !channel && (request.thread_root_id.is_some() || request.announcement_headline.is_some()) {
        return Err(Error::INVALID_REQUEST);
    }
    if !channel {
        return Ok(None);
    }
    let parse = |id: &str| parse_id(id, Error::INVALID_REQUEST);
    let explicit = request.thread_root_id.as_deref().map(parse).transpose()?;
    let quoted = request.reply_to_id.as_deref().map(parse).transpose()?;
    let mut roots = Vec::new();
    for id in explicit.into_iter().chain(quoted) {
        let row: Option<(Option<Uuid>,)> = sqlx::query_as(
            "SELECT thread_root_id FROM chat.messages WHERE id = $1 AND conversation_id = $2",
        )
        .bind(id)
        .bind(conversation)
        .fetch_optional(&mut *db)
        .await?;
        let (root,) = row.ok_or(Error::INVALID_REQUEST)?;
        roots.push(root.unwrap_or(id));
    }
    let Some(&root) = roots.first() else {
        return Ok(None);
    };
    if roots.iter().any(|other| *other != root) || request.announcement_headline.is_some() {
        return Err(Error::INVALID_REQUEST);
    }
    let (deleted, locked): (bool, bool) = sqlx::query_as(
        "SELECT deleted_at IS NOT NULL, replies_locked FROM chat.messages WHERE id = $1",
    )
    .bind(root)
    .fetch_one(&mut *db)
    .await?;
    if deleted {
        return Err(Error::INVALID_REQUEST);
    }
    if locked && !is_team_owner(db, conversation, auth.user_id).await? {
        return Err(REPLIES_LOCKED);
    }
    Ok(Some(root))
}

/// Lock or unlock replies to a post: its author or a team owner.
pub(super) async fn lock(
    app: App,
    auth: Auth,
    id: String,
    locked: bool,
) -> Result<Json<Message>, Error> {
    let (_write, mut tx) = begin_write(&app, &auth).await?;
    let (target, member) = target(&mut tx, &auth, &id).await?;
    let message_id = parse_id(&id, MESSAGE_NOT_FOUND)?;
    let is_post: bool =
        sqlx::query_scalar("SELECT thread_root_id IS NULL FROM chat.messages WHERE id = $1")
            .bind(message_id)
            .fetch_one(&mut *tx)
            .await?;
    if member.kind != "channel" || !is_post {
        return Err(Error::INVALID_REQUEST);
    }
    if target.author != auth.user_id
        && !is_team_owner(&mut tx, target.conversation, auth.user_id).await?
    {
        return Err(FORBIDDEN);
    }
    if target.deleted {
        return Err(VERSION_CONFLICT);
    }
    let changed = sqlx::query(
        "UPDATE chat.messages SET replies_locked = $2 WHERE id = $1 AND replies_locked <> $2",
    )
    .bind(message_id)
    .bind(locked)
    .execute(&mut *tx)
    .await?
    .rows_affected()
        != 0;
    let message = load_message(&mut tx, auth.user_id, target.conversation, message_id).await?;
    if !changed {
        return Ok(Json(message));
    }
    let event = record_quiet(
        &mut tx,
        target.conversation,
        ConversationEvent::PostUpdated {
            message_id: id,
            replies_locked: locked,
        },
    )
    .await?;
    let members = active_members(&mut tx, target.conversation).await?;
    tx.commit().await?;
    fan_out(&app, members, event);
    Ok(Json(message))
}

#[derive(Deserialize)]
pub(super) struct PostPage {
    before: Option<u64>,
    limit: Option<u32>,
}

#[derive(Deserialize)]
pub(super) struct ReplyPage {
    after: Option<u64>,
    limit: Option<u32>,
}

/// Messages of `ids` as `viewer` sees them, by id.
async fn load_many(
    db: &mut PgConnection,
    viewer: Uuid,
    conversation: Uuid,
    ids: &[Uuid],
) -> Result<HashMap<String, Message>, Error> {
    let sql = format!("{MESSAGE} AND m.id = ANY($3)");
    let rows = sqlx::query_scalar::<_, SqlJson<Message>>(&sql)
        .bind(viewer)
        .bind(conversation)
        .bind(ids)
        .fetch_all(db)
        .await?;
    Ok(rows
        .into_iter()
        .map(|row| (row.0.id.clone(), row.0))
        .collect())
}

pub(super) async fn posts(
    State(app): State<App>,
    auth: Auth,
    Path(id): Path<String>,
    Params(page): Params<PostPage>,
) -> Result<Json<Vec<Post>>, Error> {
    let id = conversation_id(&id)?;
    let mut tx = app.pool.begin().await?;
    if access(&mut tx, &auth, id, false).await?.kind != "channel" {
        return Err(FORBIDDEN);
    }
    // A post is as recent as its newest reply that is not deleted. A deleted post
    // stays only while it has replies.
    let threads: Vec<(Uuid, i64, i64, SqlJson<String>)> = sqlx::query_as(
        "SELECT t.root_id, t.reply_count, t.last_seq, to_jsonb(l.created_at)
         FROM (
             SELECT m.id AS root_id, m.deleted_at IS NOT NULL AS root_deleted,
                 (SELECT count(*) FROM chat.messages r
                  WHERE r.thread_root_id = m.id AND r.deleted_at IS NULL) AS reply_count,
                 GREATEST(m.seq, coalesce((SELECT max(r.seq) FROM chat.messages r
                  WHERE r.thread_root_id = m.id AND r.deleted_at IS NULL), 0)) AS last_seq
             FROM chat.messages m
             WHERE m.conversation_id = $1 AND m.thread_root_id IS NULL
         ) t JOIN chat.messages l ON l.conversation_id = $1 AND l.seq = t.last_seq
         WHERE ($2::bigint IS NULL OR t.last_seq < $2) AND (NOT t.root_deleted OR t.reply_count > 0)
         ORDER BY t.last_seq DESC LIMIT $3",
    )
    .bind(id)
    .bind(page.before.map(cursor))
    .bind(limit(page.limit))
    .fetch_all(&mut *tx)
    .await?;
    let roots: Vec<Uuid> = threads.iter().map(|thread| thread.0).collect();
    let latest: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM (
             SELECT id, row_number() OVER (PARTITION BY thread_root_id ORDER BY seq DESC) AS n
             FROM chat.messages WHERE thread_root_id = ANY($1) AND deleted_at IS NULL) r
         WHERE n <= 2",
    )
    .bind(&roots)
    .fetch_all(&mut *tx)
    .await?;
    let mut messages = load_many(&mut tx, auth.user_id, id, &roots).await?;
    let mut replies = load_many(&mut tx, auth.user_id, id, &latest).await?;
    let mut by_root: HashMap<String, Vec<Message>> = HashMap::new();
    for reply in replies.drain().map(|(_, reply)| reply) {
        if let Some(root) = reply.thread_root_id.clone() {
            by_root.entry(root).or_default().push(reply);
        }
    }
    let posts = threads
        .into_iter()
        .filter_map(|(root, count, last_seq, SqlJson(last_at))| {
            let root = messages.remove(&root.to_string())?;
            let mut last_replies = by_root.remove(&root.id).unwrap_or_default();
            last_replies.sort_by_key(|reply| reply.seq);
            Some(Post {
                root,
                reply_count: u32::try_from(count).unwrap_or(u32::MAX),
                last_replies,
                last_activity_seq: last_seq as u64,
                last_activity_at: last_at,
            })
        })
        .collect();
    Ok(Json(posts))
}

pub(super) async fn replies(
    State(app): State<App>,
    auth: Auth,
    Path((id, post)): Path<(String, String)>,
    Params(page): Params<ReplyPage>,
) -> Result<Json<Vec<Message>>, Error> {
    let id = conversation_id(&id)?;
    let post = parse_id(&post, MESSAGE_NOT_FOUND)?;
    let mut tx = app.pool.begin().await?;
    if access(&mut tx, &auth, id, false).await?.kind != "channel" {
        return Err(FORBIDDEN);
    }
    sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM chat.messages WHERE id = $1 AND conversation_id = $2 AND thread_root_id IS NULL",
    )
    .bind(post)
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(MESSAGE_NOT_FOUND)?;
    let sql = format!("{MESSAGE} AND m.thread_root_id = $3 AND m.seq > $4 ORDER BY m.seq LIMIT $5");
    let rows = sqlx::query_scalar::<_, SqlJson<Message>>(&sql)
        .bind(auth.user_id)
        .bind(id)
        .bind(post)
        .bind(cursor(page.after.unwrap_or_default()))
        .bind(limit(page.limit))
        .fetch_all(&mut *tx)
        .await?;
    Ok(Json(rows.into_iter().map(|row| row.0).collect()))
}

/// A current member of channel `id`; anyone else gets `channel_not_found`.
async fn channel(
    db: &mut PgConnection,
    auth: &Auth,
    id: &str,
    write: bool,
) -> Result<(Uuid, MemberAccess), Error> {
    let id = parse_id(id, CHANNEL_NOT_FOUND)?;
    let member = access(db, auth, id, write).await.map_err(|error| {
        if error.1 == codes::CONVERSATION_NOT_FOUND {
            CHANNEL_NOT_FOUND
        } else {
            error
        }
    })?;
    if member.kind != "channel" {
        return Err(CHANNEL_NOT_FOUND);
    }
    Ok((id, member))
}

async fn load_note(db: &mut PgConnection, channel: Uuid) -> Result<Note, Error> {
    let row: Option<(String, i64, SqlJson<UserRef>, SqlJson<String>)> = sqlx::query_as(
        "SELECT n.body, n.version,
             jsonb_build_object('id', u.id, 'display_name', u.display_name), to_jsonb(n.updated_at)
         FROM channel_notes n JOIN users u ON u.id = n.updated_by WHERE n.channel_id = $1",
    )
    .bind(channel)
    .fetch_optional(db)
    .await?;
    Ok(match row {
        Some((body, version, SqlJson(by), SqlJson(at))) => Note {
            body,
            version: version as u64,
            updated_by: Some(by),
            updated_at: Some(at),
        },
        None => Note {
            body: String::new(),
            version: 0,
            updated_by: None,
            updated_at: None,
        },
    })
}

pub(super) async fn note(
    State(app): State<App>,
    auth: Auth,
    Path(id): Path<String>,
) -> Result<Json<Note>, Error> {
    let mut tx = app.pool.begin().await?;
    let (id, _) = channel(&mut tx, &auth, &id, false).await?;
    Ok(Json(load_note(&mut tx, id).await?))
}

pub(super) async fn put_note(
    State(app): State<App>,
    auth: Auth,
    Path(id): Path<String>,
    Body(request): Body<PutNote>,
) -> Result<Json<Note>, Error> {
    let (_write, mut tx) = begin_write(&app, &auth).await?;
    let (id, _) = channel(&mut tx, &auth, &id, true).await?;
    if !request.is_valid() {
        return Err(Error::INVALID_REQUEST);
    }
    let current = load_note(&mut tx, id).await?;
    if request.base_version != current.version {
        return Err(VERSION_CONFLICT);
    }
    if current.version > 0 && current.body == request.body {
        // Saving the same text is not a new version.
        return Ok(Json(current));
    }
    let version = current.version + 1;
    sqlx::query(
        "INSERT INTO channel_notes (channel_id, body, version, updated_by) VALUES ($1, $2, $3, $4)
         ON CONFLICT (channel_id) DO UPDATE SET body = EXCLUDED.body, version = EXCLUDED.version,
             updated_by = EXCLUDED.updated_by, updated_at = now()",
    )
    .bind(id)
    .bind(&request.body)
    .bind(version as i64)
    .bind(auth.user_id)
    .execute(&mut *tx)
    .await?;
    let note = load_note(&mut tx, id).await?;
    let event = record_quiet(
        &mut tx,
        id,
        ConversationEvent::NoteUpdated {
            version,
            updated_by: auth.user_id.to_string(),
        },
    )
    .await?;
    let members = active_members(&mut tx, id).await?;
    tx.commit().await?;
    fan_out(&app, members, event);
    Ok(Json(note))
}

pub(super) async fn links(
    State(app): State<App>,
    auth: Auth,
    Path(id): Path<String>,
) -> Result<Json<Vec<ChannelLink>>, Error> {
    let mut tx = app.pool.begin().await?;
    let (id, _) = channel(&mut tx, &auth, &id, false).await?;
    let rows = sqlx::query_scalar::<_, SqlJson<ChannelLink>>(
        "SELECT jsonb_build_object('id', l.id, 'title', l.title, 'url', l.url,
             'created_by', jsonb_build_object('id', u.id, 'display_name', u.display_name),
             'created_at', l.created_at)
         FROM channel_links l JOIN users u ON u.id = l.created_by
         WHERE l.channel_id = $1 ORDER BY l.created_at, l.id",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    Ok(Json(rows.into_iter().map(|row| row.0).collect()))
}

pub(super) async fn add_link(
    State(app): State<App>,
    auth: Auth,
    Path(id): Path<String>,
    Body(request): Body<AddLink>,
) -> Result<(StatusCode, Json<ChannelLink>), Error> {
    let (title, url) = request.cleaned().ok_or(Error::INVALID_REQUEST)?;
    let (_write, mut tx) = begin_write(&app, &auth).await?;
    let (id, _) = channel(&mut tx, &auth, &id, true).await?;
    let SqlJson(link) = sqlx::query_scalar::<_, SqlJson<ChannelLink>>(
        "INSERT INTO channel_links (channel_id, title, url, created_by) VALUES ($1, $2, $3, $4)
         RETURNING jsonb_build_object('id', id, 'title', title, 'url', url,
             'created_by', jsonb_build_object('id', $4::uuid, 'display_name', $5::text),
             'created_at', created_at)",
    )
    .bind(id)
    .bind(title)
    .bind(url)
    .bind(auth.user_id)
    .bind(&auth.user.display_name)
    .fetch_one(&mut *tx)
    .await?;
    let event = record_quiet(&mut tx, id, ConversationEvent::LinksChanged).await?;
    let members = active_members(&mut tx, id).await?;
    tx.commit().await?;
    fan_out(&app, members, event);
    Ok((StatusCode::CREATED, Json(link)))
}

pub(super) async fn delete_link(
    State(app): State<App>,
    auth: Auth,
    Path((id, link)): Path<(String, String)>,
) -> Result<StatusCode, Error> {
    let link = parse_id(&link, NOT_FOUND)?;
    let (_write, mut tx) = begin_write(&app, &auth).await?;
    let (id, _) = channel(&mut tx, &auth, &id, true).await?;
    let removed = sqlx::query("DELETE FROM channel_links WHERE id = $1 AND channel_id = $2")
        .bind(link)
        .bind(id)
        .execute(&mut *tx)
        .await?
        .rows_affected();
    if removed == 0 {
        return Err(NOT_FOUND);
    }
    let event = record_quiet(&mut tx, id, ConversationEvent::LinksChanged).await?;
    let members = active_members(&mut tx, id).await?;
    tx.commit().await?;
    fan_out(&app, members, event);
    Ok(StatusCode::NO_CONTENT)
}

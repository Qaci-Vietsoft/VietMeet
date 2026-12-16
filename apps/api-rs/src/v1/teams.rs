//! M6: teams, roles and channels (design.md §3.7). A channel is a conversation of kind
//! `channel`. Standard channels have every team member as conversation member; a private
//! channel only the members chosen for it, so list, events, search and socket need no
//! special case: they already filter by conversation membership.
use std::collections::BTreeSet;

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use sqlx::{PgConnection, types::Json as SqlJson};
use uuid::Uuid;
use vietmeet_core::v1::*;

use super::{
    ALREADY_EXISTS, Body, CHANNEL_NOT_FOUND, FORBIDDEN, LAST_OWNER, TEAM_NOT_FOUND, USER_NOT_FOUND,
    chat::{self, begin_write},
    identity::{Auth, find_user},
    parse_id,
    socket::{Hub, Push},
};
use crate::{App, Error};

const TEAM: &str = "
    SELECT tm.user_id, jsonb_build_object(
        'id', t.id, 'name', t.name, 'description', t.description, 'role', tm.role,
        'member_count', (SELECT count(*) FROM team_members WHERE team_id = t.id),
        'created_at', t.created_at)
    FROM teams t JOIN team_members tm ON tm.team_id = t.id
    WHERE t.org_id = $1";

const CHANNEL: &str = "
    SELECT jsonb_build_object('id', c.conversation_id, 'team_id', c.team_id, 'name', c.name,
                              'private', c.private, 'is_general', c.is_general)
    FROM channels c";

type Room = (Vec<(Uuid, ServerEvent)>, Vec<ServerEvent>);

/// What to publish once the transaction is committed.
#[derive(Default)]
struct Outbox {
    /// Per conversation: personalized upserts and the events, for its current members.
    rooms: Vec<Room>,
    /// `(user, conversation)` pairs that lost a conversation.
    removed: Vec<(Uuid, Uuid)>,
    teams: Vec<(Uuid, ServerEvent)>,
}

impl Outbox {
    async fn room(
        &mut self,
        db: &mut PgConnection,
        id: Uuid,
        events: Vec<ServerEvent>,
    ) -> Result<(), Error> {
        if !events.is_empty() {
            self.rooms.push((chat::upserts(db, id).await?, events));
        }
        Ok(())
    }

    async fn team(&mut self, db: &mut PgConnection, org: Uuid, id: Uuid) -> Result<(), Error> {
        self.teams.extend(team_upserts(db, org, id, None).await?);
        Ok(())
    }

    /// Tell `users` that what they see of the team changed.
    async fn team_for(
        &mut self,
        db: &mut PgConnection,
        org: Uuid,
        id: Uuid,
        users: &[Uuid],
    ) -> Result<(), Error> {
        self.teams
            .extend(team_upserts(db, org, id, Some(users)).await?);
        Ok(())
    }

    fn send(self, app: &App) {
        for (updates, events) in self.rooms {
            chat::publish(app, updates, events);
        }
        for (user, conversation) in self.removed {
            app.hub.publish(
                user,
                ServerEvent::ConversationRemoved {
                    conversation_id: conversation.to_string(),
                }
                .into(),
            );
        }
        for (user, event) in self.teams {
            app.hub.publish(user, Push::from(event));
        }
    }
}

async fn team_upserts(
    db: &mut PgConnection,
    org: Uuid,
    id: Uuid,
    users: Option<&[Uuid]>,
) -> Result<Vec<(Uuid, ServerEvent)>, Error> {
    let sql = format!("{TEAM} AND t.id = $2 AND ($3::uuid[] IS NULL OR tm.user_id = ANY($3))");
    let rows = sqlx::query_as::<_, (Uuid, SqlJson<Team>)>(&sql)
        .bind(org)
        .bind(id)
        .bind(users)
        .fetch_all(db)
        .await?;
    Ok(rows
        .into_iter()
        .map(|(user, SqlJson(team))| {
            (
                user,
                ServerEvent::TeamUpserted {
                    team: Box::new(team),
                },
            )
        })
        .collect())
}

async fn team_view(db: &mut PgConnection, auth: &Auth, id: Uuid) -> Result<Team, Error> {
    let sql = format!("{TEAM} AND t.id = $2 AND tm.user_id = $3");
    let (_, SqlJson(team)) = sqlx::query_as::<_, (Uuid, SqlJson<Team>)>(&sql)
        .bind(auth.org_id)
        .bind(id)
        .bind(auth.user_id)
        .fetch_optional(db)
        .await?
        .ok_or(TEAM_NOT_FOUND)?;
    Ok(team)
}

async fn team_detail(db: &mut PgConnection, auth: &Auth, id: Uuid) -> Result<TeamDetail, Error> {
    let team = team_view(db, auth, id).await?;
    let members = sqlx::query_scalar::<_, SqlJson<TeamMember>>(
        "SELECT jsonb_build_object('user', to_jsonb(u), 'role', tm.role)
         FROM team_members tm JOIN users u ON u.id = tm.user_id
         WHERE tm.team_id = $1 ORDER BY (tm.role = 'owner') DESC, lower(u.display_name), u.id",
    )
    .bind(id)
    .fetch_all(db)
    .await?;
    Ok(TeamDetail {
        team,
        members: members.into_iter().map(|member| member.0).collect(),
    })
}

fn team_id(id: &str) -> Result<Uuid, Error> {
    parse_id(id, TEAM_NOT_FOUND)
}

fn channel_id(id: &str) -> Result<Uuid, Error> {
    parse_id(id, CHANNEL_NOT_FOUND)
}

/// The caller's role in team `id`, locking the team row.
async fn team_role(
    db: &mut PgConnection,
    auth: &Auth,
    id: Uuid,
    write: bool,
) -> Result<TeamRole, Error> {
    let lock = if write { "FOR UPDATE" } else { "FOR SHARE" };
    let sql = format!("SELECT id FROM teams WHERE org_id = $1 AND id = $2 {lock}");
    sqlx::query_scalar::<_, Uuid>(&sql)
        .bind(auth.org_id)
        .bind(id)
        .fetch_optional(&mut *db)
        .await?
        .ok_or(TEAM_NOT_FOUND)?;
    let SqlJson(role) = sqlx::query_scalar::<_, SqlJson<TeamRole>>(
        "SELECT to_jsonb(role) FROM team_members WHERE team_id = $1 AND user_id = $2",
    )
    .bind(id)
    .bind(auth.user_id)
    .fetch_optional(db)
    .await?
    .ok_or(TEAM_NOT_FOUND)?;
    Ok(role)
}

async fn owner_of(db: &mut PgConnection, auth: &Auth, id: Uuid) -> Result<(), Error> {
    match team_role(db, auth, id, true).await? {
        TeamRole::Owner => Ok(()),
        TeamRole::Member => Err(FORBIDDEN),
    }
}

fn role_text(role: TeamRole) -> &'static str {
    match role {
        TeamRole::Owner => "owner",
        TeamRole::Member => "member",
    }
}

fn description(value: &str) -> Result<Option<&str>, Error> {
    let value = value.trim();
    if value.chars().count() > MAX_DESCRIPTION_CHARS || value.contains('\0') {
        return Err(Error::INVALID_REQUEST);
    }
    Ok((!value.is_empty()).then_some(value))
}

fn name_key(name: &str) -> String {
    name.to_lowercase()
}

/// Add `user` to a channel's conversation and record it. Returns the event when they joined.
async fn join_channel(
    db: &mut PgConnection,
    channel: Uuid,
    user: User,
    role: &str,
) -> Result<Option<ServerEvent>, Error> {
    let Ok(user_id) = Uuid::parse_str(&user.id) else {
        return Err(Error::INTERNAL);
    };
    if !chat::join(db, channel, user_id, role).await? {
        return Ok(None);
    }
    Ok(Some(
        chat::record(db, channel, ConversationEvent::MemberAdded { user }).await?,
    ))
}

/// Take `user` out of a channel's conversation. The channel passes its ownership on, and a
/// private channel nobody is left in is deleted. Returns the event when they were in it.
async fn leave_channel(
    db: &mut PgConnection,
    channel: Uuid,
    user: Uuid,
) -> Result<Option<ServerEvent>, Error> {
    let changed = sqlx::query(
        "UPDATE conversation_members SET left_at = now()
         WHERE conversation_id = $1 AND user_id = $2 AND left_at IS NULL",
    )
    .bind(channel)
    .bind(user)
    .execute(&mut *db)
    .await?
    .rows_affected()
        != 0;
    if !changed {
        return Ok(None);
    }
    sqlx::query(
        "UPDATE conversation_members SET role = 'owner' WHERE conversation_id = $1
         AND user_id = (SELECT user_id FROM conversation_members
                        WHERE conversation_id = $1 AND left_at IS NULL
                        ORDER BY joined_at, user_id LIMIT 1)
         AND NOT EXISTS (SELECT 1 FROM conversation_members
                         WHERE conversation_id = $1 AND left_at IS NULL AND role = 'owner')",
    )
    .bind(channel)
    .execute(&mut *db)
    .await?;
    sqlx::query(
        "UPDATE channels SET deleted_at = now() WHERE conversation_id = $1 AND private
         AND deleted_at IS NULL AND NOT EXISTS (
             SELECT 1 FROM conversation_members WHERE conversation_id = $1 AND left_at IS NULL)",
    )
    .bind(channel)
    .execute(&mut *db)
    .await?;
    Ok(Some(
        chat::record(
            db,
            channel,
            ConversationEvent::MemberRemoved {
                user_id: user.to_string(),
            },
        )
        .await?,
    ))
}

/// Create the channel with `creator` as its owner and `others` as members.
#[allow(clippy::too_many_arguments)]
async fn new_channel(
    db: &mut PgConnection,
    out: &mut Outbox,
    auth: &Auth,
    team: Uuid,
    name: &str,
    private: bool,
    is_general: bool,
    others: &[Uuid],
) -> Result<Uuid, Error> {
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO conversations (org_id, kind, title) VALUES ($1, 'channel', $2) RETURNING id",
    )
    .bind(auth.org_id)
    .bind(name)
    .fetch_one(&mut *db)
    .await?;
    let inserted = sqlx::query(
        "INSERT INTO channels (conversation_id, team_id, name, name_key, private, is_general)
         VALUES ($1, $2, $3, $4, $5, $6)
         ON CONFLICT (team_id, name_key) WHERE deleted_at IS NULL DO NOTHING",
    )
    .bind(id)
    .bind(team)
    .bind(name)
    .bind(name_key(name))
    .bind(private)
    .bind(is_general)
    .execute(&mut *db)
    .await?
    .rows_affected();
    if inserted == 0 {
        return Err(ALREADY_EXISTS);
    }
    let mut events = Vec::new();
    events.extend(join_channel(db, id, auth.user.clone(), "owner").await?);
    for &user in others {
        let user = find_user(db, auth.org_id, user).await?;
        events.extend(join_channel(db, id, user, "member").await?);
    }
    out.room(db, id, events).await?;
    Ok(id)
}

pub(super) async fn list(State(app): State<App>, auth: Auth) -> Result<Json<Vec<Team>>, Error> {
    let sql = format!("{TEAM} AND tm.user_id = $2 ORDER BY t.created_at, t.id");
    let rows = sqlx::query_as::<_, (Uuid, SqlJson<Team>)>(&sql)
        .bind(auth.org_id)
        .bind(auth.user_id)
        .fetch_all(&app.pool)
        .await?;
    Ok(Json(rows.into_iter().map(|(_, team)| team.0).collect()))
}

pub(super) async fn create(
    State(app): State<App>,
    auth: Auth,
    Body(request): Body<CreateTeam>,
) -> Result<(StatusCode, Json<TeamDetail>), Error> {
    let name = clean_name(&request.name).ok_or(Error::INVALID_REQUEST)?;
    let description = description(request.description.as_deref().unwrap_or_default())?;
    let (_write, mut tx) = begin_write(&app, &auth).await?;
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO teams (org_id, name, description) VALUES ($1, $2, $3) RETURNING id",
    )
    .bind(auth.org_id)
    .bind(name)
    .bind(description)
    .fetch_one(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO team_members (team_id, user_id, role) VALUES ($1, $2, 'owner')")
        .bind(id)
        .bind(auth.user_id)
        .execute(&mut *tx)
        .await?;
    let mut out = Outbox::default();
    new_channel(
        &mut tx,
        &mut out,
        &auth,
        id,
        GENERAL_CHANNEL,
        false,
        true,
        &[],
    )
    .await?;
    out.team(&mut tx, auth.org_id, id).await?;
    let detail = team_detail(&mut tx, &auth, id).await?;
    tx.commit().await?;
    out.send(&app);
    Ok((StatusCode::CREATED, Json(detail)))
}

pub(super) async fn get(
    State(app): State<App>,
    auth: Auth,
    Path(id): Path<String>,
) -> Result<Json<TeamDetail>, Error> {
    let mut db = app.pool.acquire().await?;
    Ok(Json(team_detail(&mut db, &auth, team_id(&id)?).await?))
}

pub(super) async fn update(
    State(app): State<App>,
    auth: Auth,
    Path(id): Path<String>,
    Body(request): Body<UpdateTeam>,
) -> Result<Json<TeamDetail>, Error> {
    let id = team_id(&id)?;
    if request.name.is_none() && request.description.is_none() {
        return Err(Error::INVALID_REQUEST);
    }
    let name = request
        .name
        .as_deref()
        .map(|name| clean_name(name).ok_or(Error::INVALID_REQUEST))
        .transpose()?;
    let text = request
        .description
        .as_deref()
        .map(description)
        .transpose()?;
    let (_write, mut tx) = begin_write(&app, &auth).await?;
    owner_of(&mut tx, &auth, id).await?;
    sqlx::query(
        "UPDATE teams SET name = coalesce($2, name),
             description = CASE WHEN $3 THEN $4 ELSE description END WHERE id = $1",
    )
    .bind(id)
    .bind(name)
    .bind(text.is_some())
    .bind(text.flatten())
    .execute(&mut *tx)
    .await?;
    let mut out = Outbox::default();
    out.team(&mut tx, auth.org_id, id).await?;
    let detail = team_detail(&mut tx, &auth, id).await?;
    tx.commit().await?;
    out.send(&app);
    Ok(Json(detail))
}

pub(super) async fn add_member(
    State(app): State<App>,
    auth: Auth,
    Path(id): Path<String>,
    Body(request): Body<AddTeamMember>,
) -> Result<(StatusCode, Json<TeamMember>), Error> {
    let id = team_id(&id)?;
    let user_id = parse_id(&request.user_id, USER_NOT_FOUND)?;
    let (_write, mut tx) = begin_write(&app, &auth).await?;
    owner_of(&mut tx, &auth, id).await?;
    let user = find_user(&mut tx, auth.org_id, user_id).await?;
    let inserted = sqlx::query(
        "INSERT INTO team_members (team_id, user_id, role) VALUES ($1, $2, $3)
         ON CONFLICT DO NOTHING",
    )
    .bind(id)
    .bind(user_id)
    .bind(role_text(request.role))
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if inserted == 0 {
        return Err(ALREADY_EXISTS);
    }
    let mut out = Outbox::default();
    let standard: Vec<Uuid> = sqlx::query_scalar(
        "SELECT conversation_id FROM channels WHERE team_id = $1 AND NOT private
         AND deleted_at IS NULL ORDER BY is_general DESC, name_key",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    for channel in standard {
        let event = join_channel(&mut tx, channel, user.clone(), "member").await?;
        out.room(&mut tx, channel, event.into_iter().collect())
            .await?;
    }
    out.team(&mut tx, auth.org_id, id).await?;
    tx.commit().await?;
    out.send(&app);
    Ok((
        StatusCode::CREATED,
        Json(TeamMember {
            user,
            role: request.role,
        }),
    ))
}

async fn owner_count(db: &mut PgConnection, team: Uuid) -> Result<i64, Error> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM team_members WHERE team_id = $1 AND role = 'owner'",
    )
    .bind(team)
    .fetch_one(db)
    .await?)
}

async fn member_role(db: &mut PgConnection, team: Uuid, user: Uuid) -> Result<TeamRole, Error> {
    let role: Option<SqlJson<TeamRole>> = sqlx::query_scalar(
        "SELECT to_jsonb(role) FROM team_members WHERE team_id = $1 AND user_id = $2",
    )
    .bind(team)
    .bind(user)
    .fetch_optional(db)
    .await?;
    role.map(|role| role.0).ok_or(USER_NOT_FOUND)
}

pub(super) async fn set_role(
    State(app): State<App>,
    auth: Auth,
    Path((id, user)): Path<(String, String)>,
    Body(request): Body<UpdateTeamMember>,
) -> Result<Json<TeamMember>, Error> {
    let id = team_id(&id)?;
    let (_write, mut tx) = begin_write(&app, &auth).await?;
    owner_of(&mut tx, &auth, id).await?;
    let user_id = parse_id(&user, USER_NOT_FOUND)?;
    let current = member_role(&mut tx, id, user_id).await?;
    if current == TeamRole::Owner
        && request.role == TeamRole::Member
        && owner_count(&mut tx, id).await? < 2
    {
        return Err(LAST_OWNER);
    }
    let user = find_user(&mut tx, auth.org_id, user_id).await?;
    let mut out = Outbox::default();
    if current != request.role {
        sqlx::query("UPDATE team_members SET role = $3 WHERE team_id = $1 AND user_id = $2")
            .bind(id)
            .bind(user_id)
            .bind(role_text(request.role))
            .execute(&mut *tx)
            .await?;
        out.team_for(&mut tx, auth.org_id, id, &[user_id]).await?;
    }
    tx.commit().await?;
    out.send(&app);
    Ok(Json(TeamMember {
        user,
        role: request.role,
    }))
}

pub(super) async fn remove_member(
    State(app): State<App>,
    auth: Auth,
    Path((id, user)): Path<(String, String)>,
) -> Result<StatusCode, Error> {
    let id = team_id(&id)?;
    let (_write, mut tx) = begin_write(&app, &auth).await?;
    let role = team_role(&mut tx, &auth, id, true).await?;
    let user_id = if user == "me" {
        auth.user_id
    } else {
        parse_id(&user, USER_NOT_FOUND)?
    };
    if user_id != auth.user_id && role != TeamRole::Owner {
        return Err(FORBIDDEN);
    }
    let target = member_role(&mut tx, id, user_id).await?;
    if target == TeamRole::Owner && owner_count(&mut tx, id).await? < 2 {
        return Err(LAST_OWNER);
    }
    sqlx::query("DELETE FROM team_members WHERE team_id = $1 AND user_id = $2")
        .bind(id)
        .bind(user_id)
        .execute(&mut *tx)
        .await?;
    // Leaving the team means leaving every channel of it, private ones included.
    let channels: Vec<Uuid> = sqlx::query_scalar(
        "SELECT c.conversation_id FROM channels c
         JOIN conversation_members m ON m.conversation_id = c.conversation_id
         WHERE c.team_id = $1 AND m.user_id = $2 AND m.left_at IS NULL
         ORDER BY c.is_general DESC, c.name_key",
    )
    .bind(id)
    .bind(user_id)
    .fetch_all(&mut *tx)
    .await?;
    let mut out = Outbox::default();
    for channel in channels {
        let event = leave_channel(&mut tx, channel, user_id).await?;
        out.room(&mut tx, channel, event.into_iter().collect())
            .await?;
        out.removed.push((user_id, channel));
    }
    out.team(&mut tx, auth.org_id, id).await?;
    out.teams.push((
        user_id,
        ServerEvent::TeamRemoved {
            team_id: id.to_string(),
        },
    ));
    tx.commit().await?;
    out.send(&app);
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn channels(
    State(app): State<App>,
    auth: Auth,
    Path(id): Path<String>,
) -> Result<Json<Vec<Channel>>, Error> {
    let id = team_id(&id)?;
    let mut tx = app.pool.begin().await?;
    team_role(&mut tx, &auth, id, false).await?;
    let sql = format!(
        "{CHANNEL} JOIN conversation_members m ON m.conversation_id = c.conversation_id
         AND m.user_id = $2 AND m.left_at IS NULL
         WHERE c.team_id = $1 AND c.deleted_at IS NULL ORDER BY c.is_general DESC, c.name_key"
    );
    let rows = sqlx::query_scalar::<_, SqlJson<Channel>>(&sql)
        .bind(id)
        .bind(auth.user_id)
        .fetch_all(&mut *tx)
        .await?;
    Ok(Json(rows.into_iter().map(|row| row.0).collect()))
}

async fn channel_view(db: &mut PgConnection, id: Uuid) -> Result<Channel, Error> {
    let sql = format!("{CHANNEL} WHERE c.conversation_id = $1");
    let SqlJson(channel) = sqlx::query_scalar::<_, SqlJson<Channel>>(&sql)
        .bind(id)
        .fetch_one(db)
        .await?;
    Ok(channel)
}

pub(super) async fn create_channel(
    State(app): State<App>,
    auth: Auth,
    Path(id): Path<String>,
    Body(request): Body<CreateChannel>,
) -> Result<(StatusCode, Json<Channel>), Error> {
    let id = team_id(&id)?;
    let name = clean_name(&request.name).ok_or(Error::INVALID_REQUEST)?;
    let chosen: BTreeSet<Uuid> = request
        .member_ids
        .iter()
        .map(|user| parse_id(user, Error::INVALID_REQUEST))
        .collect::<Result<_, _>>()?;
    let (_write, mut tx) = begin_write(&app, &auth).await?;
    team_role(&mut tx, &auth, id, true).await?;
    let team_members: Vec<Uuid> =
        sqlx::query_scalar("SELECT user_id FROM team_members WHERE team_id = $1 ORDER BY user_id")
            .bind(id)
            .fetch_all(&mut *tx)
            .await?;
    let others: Vec<Uuid> = if request.private {
        if !chosen.iter().all(|user| team_members.contains(user)) {
            return Err(Error::INVALID_REQUEST);
        }
        chosen
            .into_iter()
            .filter(|user| *user != auth.user_id)
            .collect()
    } else {
        team_members
            .into_iter()
            .filter(|user| *user != auth.user_id)
            .collect()
    };
    let mut out = Outbox::default();
    let channel = new_channel(
        &mut tx,
        &mut out,
        &auth,
        id,
        name,
        request.private,
        false,
        &others,
    )
    .await?;
    let mut seen = others;
    seen.push(auth.user_id);
    out.team_for(&mut tx, auth.org_id, id, &seen).await?;
    let channel = channel_view(&mut tx, channel).await?;
    tx.commit().await?;
    out.send(&app);
    Ok((StatusCode::CREATED, Json(channel)))
}

struct ChannelAccess {
    team: Uuid,
    private: bool,
    is_general: bool,
    owner: bool,
    team_owner: bool,
}

impl ChannelAccess {
    /// Rename and delete: the channel's owner, or a team owner for a standard channel.
    fn manage(&self) -> Result<(), Error> {
        if self.is_general || !(self.owner || (self.team_owner && !self.private)) {
            return Err(FORBIDDEN);
        }
        Ok(())
    }

    /// Membership changes: only private channels, by their owner.
    fn manage_members(&self) -> Result<(), Error> {
        if !self.private || !self.owner {
            return Err(FORBIDDEN);
        }
        Ok(())
    }
}

/// The channel for a current member of its conversation (anyone else gets
/// `channel_not_found`, so a private channel stays invisible), locking the conversation.
async fn channel_access(
    db: &mut PgConnection,
    auth: &Auth,
    id: Uuid,
) -> Result<ChannelAccess, Error> {
    sqlx::query_scalar::<_, Uuid>(
        "SELECT id FROM conversations WHERE id = $1 AND org_id = $2 AND kind = 'channel' FOR UPDATE",
    )
    .bind(id)
    .bind(auth.org_id)
    .fetch_optional(&mut *db)
    .await?
    .ok_or(CHANNEL_NOT_FOUND)?;
    let (team, private, is_general, owner): (Uuid, bool, bool, bool) = sqlx::query_as(
        "SELECT c.team_id, c.private, c.is_general, m.role = 'owner'
             FROM channels c JOIN conversation_members m ON m.conversation_id = c.conversation_id
             WHERE c.conversation_id = $1 AND c.deleted_at IS NULL
                 AND m.user_id = $2 AND m.left_at IS NULL",
    )
    .bind(id)
    .bind(auth.user_id)
    .fetch_optional(&mut *db)
    .await?
    .ok_or(CHANNEL_NOT_FOUND)?;
    let role = team_role(db, auth, team, true)
        .await
        .map_err(|_| CHANNEL_NOT_FOUND)?;
    Ok(ChannelAccess {
        team,
        private,
        is_general,
        owner,
        team_owner: role == TeamRole::Owner,
    })
}

pub(super) async fn update_channel(
    State(app): State<App>,
    auth: Auth,
    Path(id): Path<String>,
    Body(request): Body<UpdateChannel>,
) -> Result<Json<Channel>, Error> {
    let id = channel_id(&id)?;
    let name = clean_name(&request.name).ok_or(Error::INVALID_REQUEST)?;
    let (_write, mut tx) = begin_write(&app, &auth).await?;
    let access = channel_access(&mut tx, &auth, id).await?;
    access.manage()?;
    let key = name_key(name);
    let taken = sqlx::query(
        "UPDATE channels SET name = $2, name_key = $3 WHERE conversation_id = $1 AND NOT EXISTS (
             SELECT 1 FROM channels o WHERE o.team_id = $4 AND o.name_key = $3
                 AND o.deleted_at IS NULL AND o.conversation_id <> $1)",
    )
    .bind(id)
    .bind(name)
    .bind(&key)
    .bind(access.team)
    .execute(&mut *tx)
    .await?
    .rows_affected()
        == 0;
    if taken {
        return Err(ALREADY_EXISTS);
    }
    let changed = sqlx::query(
        "UPDATE conversations SET title = $2 WHERE id = $1 AND title IS DISTINCT FROM $2",
    )
    .bind(id)
    .bind(name)
    .execute(&mut *tx)
    .await?
    .rows_affected()
        != 0;
    let mut out = Outbox::default();
    if changed {
        let event = chat::record(
            &mut tx,
            id,
            ConversationEvent::TitleUpdated { title: name.into() },
        )
        .await?;
        out.room(&mut tx, id, vec![event]).await?;
        let members = chat::active_members(&mut tx, id).await?;
        out.team_for(&mut tx, auth.org_id, access.team, &members)
            .await?;
    }
    let channel = channel_view(&mut tx, id).await?;
    tx.commit().await?;
    out.send(&app);
    Ok(Json(channel))
}

pub(super) async fn delete_channel(
    State(app): State<App>,
    auth: Auth,
    Path(id): Path<String>,
) -> Result<StatusCode, Error> {
    let id = channel_id(&id)?;
    let (_write, mut tx) = begin_write(&app, &auth).await?;
    let access = channel_access(&mut tx, &auth, id).await?;
    access.manage()?;
    let members = chat::active_members(&mut tx, id).await?;
    sqlx::query("UPDATE channels SET deleted_at = now() WHERE conversation_id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    // The conversation stays stored; nobody is a member of it any more.
    sqlx::query(
        "UPDATE conversation_members SET left_at = now()
         WHERE conversation_id = $1 AND left_at IS NULL",
    )
    .bind(id)
    .execute(&mut *tx)
    .await?;
    let mut out = Outbox::default();
    out.removed.extend(members.iter().map(|&user| (user, id)));
    out.team_for(&mut tx, auth.org_id, access.team, &members)
        .await?;
    tx.commit().await?;
    out.send(&app);
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn add_channel_members(
    State(app): State<App>,
    auth: Auth,
    Path(id): Path<String>,
    Body(request): Body<AddMembers>,
) -> Result<StatusCode, Error> {
    let id = channel_id(&id)?;
    let ids: BTreeSet<Uuid> = request
        .user_ids
        .iter()
        .map(|user| parse_id(user, USER_NOT_FOUND))
        .collect::<Result<_, _>>()?;
    let (_write, mut tx) = begin_write(&app, &auth).await?;
    let access = channel_access(&mut tx, &auth, id).await?;
    access.manage_members()?;
    let in_team: Vec<Uuid> = sqlx::query_scalar(
        "SELECT user_id FROM team_members WHERE team_id = $1 AND user_id = ANY($2)",
    )
    .bind(access.team)
    .bind(ids.iter().copied().collect::<Vec<_>>())
    .fetch_all(&mut *tx)
    .await?;
    if in_team.len() != ids.len() {
        return Err(Error::INVALID_REQUEST);
    }
    let mut out = Outbox::default();
    let mut events = Vec::new();
    let mut joined = Vec::new();
    for user_id in ids {
        let user = find_user(&mut tx, auth.org_id, user_id).await?;
        if let Some(event) = join_channel(&mut tx, id, user, "member").await? {
            events.push(event);
            joined.push(user_id);
        }
    }
    out.room(&mut tx, id, events).await?;
    out.team_for(&mut tx, auth.org_id, access.team, &joined)
        .await?;
    tx.commit().await?;
    out.send(&app);
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn remove_channel_member(
    State(app): State<App>,
    auth: Auth,
    Path((id, user)): Path<(String, String)>,
) -> Result<StatusCode, Error> {
    let id = channel_id(&id)?;
    let (_write, mut tx) = begin_write(&app, &auth).await?;
    let access = channel_access(&mut tx, &auth, id).await?;
    let user_id = if user == "me" {
        auth.user_id
    } else {
        parse_id(&user, USER_NOT_FOUND)?
    };
    if !access.private {
        return Err(FORBIDDEN);
    }
    if user_id != auth.user_id {
        access.manage_members()?;
    }
    let Some(event) = leave_channel(&mut tx, id, user_id).await? else {
        return Ok(StatusCode::NO_CONTENT);
    };
    let mut out = Outbox::default();
    out.room(&mut tx, id, vec![event]).await?;
    out.removed.push((user_id, id));
    out.team_for(&mut tx, auth.org_id, access.team, &[user_id])
        .await?;
    tx.commit().await?;
    out.send(&app);
    Ok(StatusCode::NO_CONTENT)
}

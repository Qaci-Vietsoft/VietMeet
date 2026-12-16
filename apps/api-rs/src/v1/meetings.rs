//! M8 meetings (design.md §3.8). A meeting is a row of `meetings` with a
//! conversation of kind `meeting` for its chat. The organizer and the invitees are members of that
//! conversation from the start; anyone else who enters becomes a member when admitted.
//! LiveKit grants are issued only for participants who may enter and follow the role.
use std::collections::BTreeSet;

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use chrono::{DateTime, SecondsFormat, Utc};
use serde::Deserialize;
use sqlx::{PgConnection, types::Json as SqlJson};
use uuid::Uuid;
use vietmeet_core::v1::*;

use super::{
    Body, FORBIDDEN, Params,
    activity::{self, create_meeting},
    chat::{self, begin_write},
    identity::Auth,
    socket::{Hub, Push},
};
use crate::{App, Error};

const ROOM_NOT_FOUND: Error = Error(StatusCode::NOT_FOUND, codes::ROOM_NOT_FOUND);
const MEETING_CANCELLED: Error = Error(StatusCode::CONFLICT, codes::MEETING_CANCELLED);
const MAX_LIST: i64 = 500;

/// `$1` base URL for links, `$2` org, `$3` viewer. Only people who organize or are invited see
/// the invitees.
const DETAIL: &str = "
    SELECT jsonb_build_object(
        'code', m.code, 'kind', m.kind, 'title', m.title,
        'organizer', jsonb_build_object('id', o.id, 'display_name', o.display_name),
        'invitees', CASE WHEN m.organizer_id = $3 OR EXISTS (
                SELECT 1 FROM meeting_invitees v WHERE v.meeting_id = m.id AND v.user_id = $3)
            THEN coalesce((SELECT jsonb_agg(jsonb_build_object('id', u.id, 'display_name', u.display_name)
                                            ORDER BY lower(u.display_name), u.id)
                           FROM meeting_invitees i JOIN users u ON u.id = i.user_id
                           WHERE i.meeting_id = m.id AND u.deleted_at IS NULL), '[]'::jsonb)
            ELSE '[]'::jsonb END,
        'starts_at', m.starts_at, 'ends_at', m.ends_at, 'time_zone', m.time_zone, 'lobby', m.lobby,
        'conversation_id', m.conversation_id,
        'join_url', $1 || '/m/' || m.code, 'deep_link', 'vietmeet://join/' || m.code,
        'cancelled', m.cancelled_at IS NOT NULL,
        'recording_by', (SELECT jsonb_build_object('id', r.id, 'display_name', r.display_name)
                         FROM users r WHERE r.id = m.recording_by))
    FROM meetings m JOIN users o ON o.id = m.organizer_id
    WHERE m.org_id = $2 AND m.kind IN ('instant', 'scheduled')";

const TIME: &str = "'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'";

/// The meeting as the participant handlers need it, locked for the transaction.
#[derive(sqlx::FromRow)]
struct Meeting {
    id: Uuid,
    code: String,
    organizer_id: Uuid,
    conversation_id: Uuid,
    title: String,
    kind: String,
    lobby: String,
    starts_at: Option<String>,
    ends_at: Option<String>,
    cancelled: bool,
}

async fn lock(db: &mut PgConnection, org: Uuid, code: &str) -> Result<Meeting, Error> {
    load(db, org, code, "FOR UPDATE").await
}

async fn load(db: &mut PgConnection, org: Uuid, code: &str, lock: &str) -> Result<Meeting, Error> {
    let sql = format!(
        "SELECT id, code, organizer_id, conversation_id, title, kind, lobby,
                to_char(starts_at AT TIME ZONE 'UTC', {TIME}) AS starts_at,
                to_char(ends_at AT TIME ZONE 'UTC', {TIME}) AS ends_at,
                cancelled_at IS NOT NULL AS cancelled
         FROM meetings WHERE org_id = $1 AND code = $2 AND kind IN ('instant', 'scheduled')
         {lock}"
    );
    sqlx::query_as(&sql)
        .bind(org)
        .bind(code)
        .fetch_optional(db)
        .await?
        .ok_or(ROOM_NOT_FOUND)
}

async fn detail(
    db: &mut PgConnection,
    app: &App,
    org: Uuid,
    viewer: Uuid,
    code: &str,
) -> Result<MeetingDetail, Error> {
    let sql = format!("{DETAIL} AND m.code = $4");
    let SqlJson(detail) = sqlx::query_scalar::<_, SqlJson<MeetingDetail>>(&sql)
        .bind(&*app.public_url)
        .bind(org)
        .bind(viewer)
        .bind(code)
        .fetch_optional(db)
        .await?
        .ok_or(ROOM_NOT_FOUND)?;
    Ok(detail)
}

fn role_text(role: MeetingRole) -> &'static str {
    match role {
        MeetingRole::Organizer => "organizer",
        MeetingRole::Cohost => "cohost",
        MeetingRole::Presenter => "presenter",
        MeetingRole::Attendee => "attendee",
    }
}

fn parse_role(text: &str) -> Result<MeetingRole, Error> {
    Ok(match text {
        "organizer" => MeetingRole::Organizer,
        "cohost" => MeetingRole::Cohost,
        "presenter" => MeetingRole::Presenter,
        "attendee" => MeetingRole::Attendee,
        _ => return Err(Error::INTERNAL),
    })
}

fn lobby_text(mode: LobbyMode) -> &'static str {
    match mode {
        LobbyMode::Everyone => "everyone",
        LobbyMode::InviteesBypass => "invitees_bypass",
        LobbyMode::OrgBypass => "org_bypass",
    }
}

/// The organizer and the invitees.
async fn circle(db: &mut PgConnection, meeting: &Meeting) -> Result<Vec<Uuid>, Error> {
    Ok(sqlx::query_scalar(
        "SELECT $2 UNION SELECT user_id FROM meeting_invitees WHERE meeting_id = $1",
    )
    .bind(meeting.id)
    .bind(meeting.organizer_id)
    .fetch_all(db)
    .await?)
}

type Room = (Vec<(Uuid, ServerEvent)>, Vec<ServerEvent>);

/// What to publish and do once the transaction is committed.
#[derive(Default)]
struct Outbox {
    rooms: Vec<Room>,
    removed: Vec<(Uuid, Uuid)>,
    pushes: Vec<(Uuid, ServerEvent)>,
}

impl Outbox {
    fn to(&mut self, users: &[Uuid], event: &ServerEvent) {
        for &user in users {
            self.pushes.push((user, event.clone()));
        }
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
        for (user, event) in self.pushes {
            app.hub.publish(user, Push::from(event));
        }
    }
}

fn parse_time(value: &str) -> Result<DateTime<Utc>, Error> {
    DateTime::parse_from_rfc3339(value)
        .map(|time| time.with_timezone(&Utc))
        .map_err(|_| Error::INVALID_REQUEST)
}

fn format_time(time: DateTime<Utc>) -> String {
    time.to_rfc3339_opts(SecondsFormat::Micros, true)
}

fn clean_title(value: &str) -> Result<&str, Error> {
    let title = value.trim();
    if title.is_empty() || title.contains('\0') || title.chars().count() > MAX_MEETING_TITLE_CHARS {
        return Err(Error::INVALID_REQUEST);
    }
    Ok(title)
}

async fn check_zone(db: &mut PgConnection, zone: &str) -> Result<(), Error> {
    let known: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_timezone_names WHERE name = $1)")
            .bind(zone)
            .fetch_one(db)
            .await?;
    if known {
        Ok(())
    } else {
        Err(Error::INVALID_REQUEST)
    }
}

/// Valid distinct invitees of the organization, without the organizer.
async fn check_invitees(
    db: &mut PgConnection,
    auth: &Auth,
    ids: &[String],
) -> Result<BTreeSet<Uuid>, Error> {
    if ids.len() > MAX_INVITEES {
        return Err(Error::INVALID_REQUEST);
    }
    let wanted: BTreeSet<Uuid> = ids
        .iter()
        .map(|id| Uuid::parse_str(id).map_err(|_| Error::INVALID_REQUEST))
        .collect::<Result<_, _>>()?;
    let wanted: BTreeSet<Uuid> = wanted
        .into_iter()
        .filter(|id| *id != auth.user_id)
        .collect();
    let list: Vec<Uuid> = wanted.iter().copied().collect();
    let found: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM users WHERE org_id = $1 AND id = ANY($2) AND deleted_at IS NULL",
    )
    .bind(auth.org_id)
    .bind(&list)
    .fetch_one(db)
    .await?;
    if found as usize != wanted.len() {
        return Err(Error::INVALID_REQUEST);
    }
    Ok(wanted)
}

pub(super) async fn create(
    State(app): State<App>,
    auth: Auth,
    Body(request): Body<CreateMeeting>,
) -> Result<(StatusCode, Json<MeetingDetail>), Error> {
    let title = match (&request.title, request.kind) {
        (Some(title), _) => clean_title(title)?,
        (None, MeetingKind::Instant) => "Họp ngay",
        (None, MeetingKind::Scheduled) => "Cuộc họp",
    };
    let (starts, ends) = match request.kind {
        MeetingKind::Instant => {
            if request.starts_at.is_some() || request.ends_at.is_some() {
                return Err(Error::INVALID_REQUEST);
            }
            (None, None)
        }
        MeetingKind::Scheduled => {
            let starts = parse_time(request.starts_at.as_deref().ok_or(Error::INVALID_REQUEST)?)?;
            let ends = parse_time(request.ends_at.as_deref().ok_or(Error::INVALID_REQUEST)?)?;
            if ends <= starts {
                return Err(Error::INVALID_REQUEST);
            }
            (Some(format_time(starts)), Some(format_time(ends)))
        }
    };
    let zone = request.time_zone.as_deref().unwrap_or(DEFAULT_TIME_ZONE);
    let kind = match request.kind {
        MeetingKind::Instant => "instant",
        MeetingKind::Scheduled => "scheduled",
    };
    let lobby = lobby_text(request.lobby.unwrap_or_default());

    let (write, mut tx) = begin_write(&app, &auth).await?;
    check_zone(&mut tx, zone).await?;
    let invitees = check_invitees(&mut tx, &auth, &request.invitee_ids).await?;

    let conversation: Uuid = sqlx::query_scalar(
        "INSERT INTO conversations (org_id, kind, title) VALUES ($1, 'meeting', $2) RETURNING id",
    )
    .bind(auth.org_id)
    .bind(title)
    .fetch_one(&mut *tx)
    .await?;
    let code = loop {
        let code = Uuid::new_v4().simple().to_string()[..8].to_owned();
        let inserted = sqlx::query(
            "INSERT INTO meetings (code, org_id, kind, title, organizer_id, starts_at, ends_at,
                                   time_zone, lobby, conversation_id)
             VALUES ($1, $2, $3, $4, $5,
                     CASE WHEN $3 = 'instant' THEN now() ELSE $6::timestamptz END,
                     $7::timestamptz, $8, $9, $10)
             ON CONFLICT DO NOTHING",
        )
        .bind(&code)
        .bind(auth.org_id)
        .bind(kind)
        .bind(title)
        .bind(auth.user_id)
        .bind(&starts)
        .bind(&ends)
        .bind(zone)
        .bind(lobby)
        .bind(conversation)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if inserted == 1 {
            break code;
        }
    };
    chat::join(&mut tx, conversation, auth.user_id, "owner").await?;
    for &user in &invitees {
        sqlx::query(
            "INSERT INTO meeting_invitees (meeting_id, user_id)
             SELECT id, $2 FROM meetings WHERE code = $1",
        )
        .bind(&code)
        .bind(user)
        .execute(&mut *tx)
        .await?;
        chat::join(&mut tx, conversation, user, "member").await?;
    }
    let invited: Vec<Uuid> = invitees.iter().copied().collect();
    let items = create_meeting(
        &mut tx,
        &invited,
        ActivityKind::MeetingInvite,
        auth.user_id,
        &code,
        title,
    )
    .await?;
    let created = detail(&mut tx, &app, auth.org_id, auth.user_id, &code).await?;
    let updates = chat::upserts(&mut tx, conversation).await?;
    tx.commit().await?;

    chat::publish(&app, updates, Vec::new());
    activity::publish(&app, items);
    let event = ServerEvent::MeetingUpdated {
        meeting: Box::new(created.clone()),
    };
    for user in invited {
        app.hub.publish(user, Push::from(event.clone()));
    }
    drop(write);
    Ok((StatusCode::CREATED, Json(created)))
}

#[derive(Deserialize)]
pub(super) struct Range {
    from: Option<String>,
    to: Option<String>,
}

pub(super) async fn list(
    State(app): State<App>,
    auth: Auth,
    Params(range): Params<Range>,
) -> Result<Json<Vec<MeetingDetail>>, Error> {
    let parse = |value: Option<String>| {
        value
            .map(|value| parse_time(&value).map(format_time))
            .transpose()
    };
    let (from, to) = (parse(range.from)?, parse(range.to)?);
    // Meetings overlapping [from, to); an instant meeting counts as a point at its start.
    let sql = format!(
        "{DETAIL} AND (m.organizer_id = $3 OR EXISTS (
             SELECT 1 FROM meeting_invitees v WHERE v.meeting_id = m.id AND v.user_id = $3))
         AND ($4::timestamptz IS NULL OR coalesce(m.ends_at, m.starts_at) >= $4::timestamptz)
         AND ($5::timestamptz IS NULL OR m.starts_at < $5::timestamptz)
         ORDER BY m.starts_at, m.code LIMIT $6"
    );
    let rows = sqlx::query_scalar::<_, SqlJson<MeetingDetail>>(&sql)
        .bind(&*app.public_url)
        .bind(auth.org_id)
        .bind(auth.user_id)
        .bind(from)
        .bind(to)
        .bind(MAX_LIST)
        .fetch_all(&app.pool)
        .await?;
    Ok(Json(rows.into_iter().map(|row| row.0).collect()))
}

pub(super) async fn get(
    State(app): State<App>,
    auth: Auth,
    Path(code): Path<String>,
) -> Result<Json<MeetingDetail>, Error> {
    let mut db = app.pool.acquire().await?;
    Ok(Json(
        detail(&mut db, &app, auth.org_id, auth.user_id, &code).await?,
    ))
}

pub(super) async fn update(
    State(app): State<App>,
    auth: Auth,
    Path(code): Path<String>,
    Body(request): Body<UpdateMeeting>,
) -> Result<Json<MeetingDetail>, Error> {
    if request == UpdateMeeting::default() {
        return Err(Error::INVALID_REQUEST);
    }
    let title = request.title.as_deref().map(clean_title).transpose()?;
    let (write, mut tx) = begin_write(&app, &auth).await?;
    let meeting = lock(&mut tx, auth.org_id, &code).await?;
    if meeting.organizer_id != auth.user_id {
        return Err(FORBIDDEN);
    }
    if meeting.cancelled {
        return Err(MEETING_CANCELLED);
    }
    let scheduled = meeting.kind == "scheduled";
    if !scheduled && (request.starts_at.is_some() || request.ends_at.is_some()) {
        return Err(Error::INVALID_REQUEST);
    }
    let starts = request.starts_at.as_deref().map(parse_time).transpose()?;
    let ends = request.ends_at.as_deref().map(parse_time).transpose()?;
    if starts.is_some() || ends.is_some() {
        let current = |value: &Option<String>| value.as_deref().map(parse_time).transpose();
        let starts = starts.or(current(&meeting.starts_at)?);
        let ends = ends.or(current(&meeting.ends_at)?);
        if starts >= ends {
            return Err(Error::INVALID_REQUEST);
        }
    }
    if let Some(zone) = &request.time_zone {
        check_zone(&mut tx, zone).await?;
    }
    let circle_before = circle(&mut tx, &meeting).await?;
    let invitees = match &request.invitee_ids {
        Some(ids) => Some(check_invitees(&mut tx, &auth, ids).await?),
        None => None,
    };
    sqlx::query(
        "UPDATE meetings SET title = coalesce($2, title),
             starts_at = coalesce($3::timestamptz, starts_at),
             ends_at = coalesce($4::timestamptz, ends_at),
             time_zone = coalesce($5, time_zone), lobby = coalesce($6, lobby)
         WHERE id = $1",
    )
    .bind(meeting.id)
    .bind(title)
    .bind(starts.map(format_time))
    .bind(ends.map(format_time))
    .bind(&request.time_zone)
    .bind(request.lobby.map(lobby_text))
    .execute(&mut *tx)
    .await?;

    let mut out = Outbox::default();
    let mut events = Vec::new();
    let mut items = Vec::new();
    if let Some(title) = title.filter(|title| *title != meeting.title) {
        sqlx::query("UPDATE conversations SET title = $2 WHERE id = $1")
            .bind(meeting.conversation_id)
            .bind(title)
            .execute(&mut *tx)
            .await?;
        events.push(
            chat::record(
                &mut tx,
                meeting.conversation_id,
                ConversationEvent::TitleUpdated {
                    title: title.to_owned(),
                },
            )
            .await?,
        );
    }
    let invited_before: BTreeSet<Uuid> = circle_before
        .iter()
        .copied()
        .filter(|user| *user != meeting.organizer_id)
        .collect();
    if let Some(invitees) = &invitees {
        let added: Vec<Uuid> = invitees.difference(&invited_before).copied().collect();
        let dropped: Vec<Uuid> = invited_before.difference(invitees).copied().collect();
        for &user in &added {
            sqlx::query(
                "INSERT INTO meeting_invitees (meeting_id, user_id) VALUES ($1, $2)
                 ON CONFLICT DO NOTHING",
            )
            .bind(meeting.id)
            .bind(user)
            .execute(&mut *tx)
            .await?;
            if chat::join(&mut tx, meeting.conversation_id, user, "member").await? {
                let user = super::identity::find_user(&mut tx, auth.org_id, user).await?;
                events.push(
                    chat::record(
                        &mut tx,
                        meeting.conversation_id,
                        ConversationEvent::MemberAdded { user },
                    )
                    .await?,
                );
            }
        }
        for &user in &dropped {
            sqlx::query("DELETE FROM meeting_invitees WHERE meeting_id = $1 AND user_id = $2")
                .bind(meeting.id)
                .bind(user)
                .execute(&mut *tx)
                .await?;
            // Someone who joined the call keeps reading its chat.
            let joined: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM participants
                 WHERE room_code = $1 AND user_id = $2 AND state IN ('admitted', 'left'))",
            )
            .bind(&meeting.code)
            .bind(user)
            .fetch_one(&mut *tx)
            .await?;
            if !joined {
                let left = sqlx::query(
                    "UPDATE conversation_members SET left_at = now()
                     WHERE conversation_id = $1 AND user_id = $2 AND left_at IS NULL",
                )
                .bind(meeting.conversation_id)
                .bind(user)
                .execute(&mut *tx)
                .await?
                .rows_affected()
                    != 0;
                if left {
                    events.push(
                        chat::record(
                            &mut tx,
                            meeting.conversation_id,
                            ConversationEvent::MemberRemoved {
                                user_id: user.to_string(),
                            },
                        )
                        .await?,
                    );
                    out.removed.push((user, meeting.conversation_id));
                }
            }
        }
        items.extend(
            create_meeting(
                &mut tx,
                &added,
                ActivityKind::MeetingInvite,
                auth.user_id,
                &code,
                title.unwrap_or(&meeting.title),
            )
            .await?,
        );
    }
    let timing = title.is_some_and(|title| title != meeting.title)
        || starts.is_some()
        || ends.is_some()
        || request.time_zone.is_some();
    if timing {
        let stay: Vec<Uuid> = match &invitees {
            Some(invitees) => invitees.iter().copied().collect(),
            None => invited_before.iter().copied().collect(),
        };
        let stay: Vec<Uuid> = stay
            .into_iter()
            .filter(|user| invited_before.contains(user))
            .collect();
        items.extend(
            create_meeting(
                &mut tx,
                &stay,
                ActivityKind::MeetingChanged,
                auth.user_id,
                &code,
                title.unwrap_or(&meeting.title),
            )
            .await?,
        );
    }
    let updated = detail(&mut tx, &app, auth.org_id, auth.user_id, &code).await?;
    out.rooms.push((
        chat::upserts(&mut tx, meeting.conversation_id).await?,
        events,
    ));
    let mut audience = circle_before;
    audience.extend(circle(&mut tx, &meeting).await?);
    audience.sort();
    audience.dedup();
    out.to(
        &audience,
        &ServerEvent::MeetingUpdated {
            meeting: Box::new(updated.clone()),
        },
    );
    tx.commit().await?;
    activity::publish(&app, items);
    out.send(&app);
    drop(write);
    Ok(Json(updated))
}

pub(super) async fn cancel(
    State(app): State<App>,
    auth: Auth,
    Path(code): Path<String>,
) -> Result<StatusCode, Error> {
    let (write, mut tx) = begin_write(&app, &auth).await?;
    let meeting = lock(&mut tx, auth.org_id, &code).await?;
    if meeting.organizer_id != auth.user_id {
        return Err(FORBIDDEN);
    }
    if meeting.cancelled {
        return Ok(StatusCode::NO_CONTENT);
    }
    sqlx::query("UPDATE meetings SET cancelled_at = now() WHERE id = $1")
        .bind(meeting.id)
        .execute(&mut *tx)
        .await?;
    let mut out = Outbox::default();
    sqlx::query(
        "UPDATE participants SET state = 'denied' WHERE room_code = $1 AND state = 'lobby'",
    )
    .bind(&meeting.code)
    .execute(&mut *tx)
    .await?;
    sqlx::query("DELETE FROM participant_devices WHERE room_code = $1 AND pending")
        .bind(&meeting.code)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE participants SET state = 'left' WHERE room_code = $1 AND state = 'admitted'",
    )
    .bind(&meeting.code)
    .execute(&mut *tx)
    .await?;
    let audience = circle(&mut tx, &meeting).await?;
    let invited: Vec<Uuid> = audience
        .iter()
        .copied()
        .filter(|user| *user != meeting.organizer_id)
        .collect();
    let items = create_meeting(
        &mut tx,
        &invited,
        ActivityKind::MeetingChanged,
        auth.user_id,
        &code,
        &meeting.title,
    )
    .await?;
    let cancelled = detail(&mut tx, &app, auth.org_id, auth.user_id, &code).await?;
    out.to(
        &audience,
        &ServerEvent::MeetingUpdated {
            meeting: Box::new(cancelled),
        },
    );
    tx.commit().await?;
    activity::publish(&app, items);
    out.send(&app);
    drop(write);
    Ok(StatusCode::NO_CONTENT)
}

/// Whether `user` enters without waiting under the meeting's lobby setting.
fn bypasses(lobby: &str, invited: bool) -> bool {
    match lobby {
        "org_bypass" => true,
        "invitees_bypass" => invited,
        _ => false,
    }
}

/// A new LiveKit identity for one device of the participant.
async fn new_device(
    db: &mut PgConnection,
    code: &str,
    participant_id: &str,
    pending: bool,
) -> Result<String, Error> {
    let identity = format!(
        "{participant_id}:{}",
        &Uuid::new_v4().simple().to_string()[..8]
    );
    sqlx::query(
        "INSERT INTO participant_devices (identity, room_code, participant_id, pending)
         VALUES ($1, $2, $3, $4)",
    )
    .bind(&identity)
    .bind(code)
    .bind(participant_id)
    .bind(pending)
    .execute(db)
    .await?;
    Ok(identity)
}

/// Add the user to the meeting chat when they are not in it yet.
async fn join_chat(
    db: &mut PgConnection,
    auth_org: Uuid,
    meeting: &Meeting,
    user: Uuid,
    out: &mut Outbox,
) -> Result<(), Error> {
    if chat::join(db, meeting.conversation_id, user, "member").await? {
        let user = super::identity::find_user(db, auth_org, user).await?;
        let event = chat::record(
            db,
            meeting.conversation_id,
            ConversationEvent::MemberAdded { user },
        )
        .await?;
        out.rooms.push((
            chat::upserts(db, meeting.conversation_id).await?,
            vec![event],
        ));
    }
    Ok(())
}

pub(super) async fn join(
    State(app): State<App>,
    auth: Auth,
    Path(code): Path<String>,
    Body(_): Body<JoinMeeting>,
) -> Result<Json<JoinResult>, Error> {
    let (write, mut tx) = begin_write(&app, &auth).await?;
    let meeting = lock(&mut tx, auth.org_id, &code).await?;
    if meeting.cancelled {
        return Err(MEETING_CANCELLED);
    }
    let invited: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM meeting_invitees WHERE meeting_id = $1 AND user_id = $2)",
    )
    .bind(meeting.id)
    .bind(auth.user_id)
    .fetch_one(&mut *tx)
    .await?;
    let existing: Option<(String, String, String)> = sqlx::query_as(
        "SELECT id, role, state FROM participants WHERE room_code = $1 AND user_id = $2 FOR UPDATE",
    )
    .bind(&code)
    .bind(auth.user_id)
    .fetch_optional(&mut *tx)
    .await?;
    let was = existing.as_ref().map(|(_, _, state)| state.as_str());
    let (role, admit) = if meeting.organizer_id == auth.user_id {
        (MeetingRole::Organizer, true)
    } else {
        let role = existing
            .as_ref()
            .map_or(Ok(MeetingRole::Attendee), |(_, role, _)| parse_role(role))?;
        let admit = match was {
            // Someone who was removed passes the lobby again, whatever the setting.
            Some("removed" | "lobby") => false,
            Some("admitted" | "left") => true,
            _ => bypasses(&meeting.lobby, invited),
        };
        (role, admit)
    };
    let state = if admit { "admitted" } else { "lobby" };
    let participant_id: String = sqlx::query_scalar(
        "INSERT INTO participants (room_code, id, display_name, user_id, role, state)
         VALUES ($1, $2, $3, $4, $5, $6)
         ON CONFLICT (room_code, user_id) WHERE user_id IS NOT NULL
         DO UPDATE SET state = EXCLUDED.state, role = EXCLUDED.role,
                       display_name = EXCLUDED.display_name
         RETURNING id",
    )
    .bind(&code)
    .bind(Uuid::new_v4().to_string())
    .bind(&auth.user.display_name)
    .bind(auth.user_id)
    .bind(role_text(role))
    .bind(state)
    .fetch_one(&mut *tx)
    .await?;
    // Tokens are short-lived; old device rows only matter for removal.
    sqlx::query(
        "DELETE FROM participant_devices WHERE room_code = $1 AND participant_id = $2
         AND created_at < now() - interval '1 day'",
    )
    .bind(&code)
    .bind(&participant_id)
    .execute(&mut *tx)
    .await?;

    let mut out = Outbox::default();
    let result = if admit {
        let identity = new_device(&mut tx, &code, &participant_id, false).await?;
        let livekit_token = app
            .livekit
            .token(&code, &identity, &auth.user.display_name, role)?;
        join_chat(&mut tx, auth.org_id, &meeting, auth.user_id, &mut out).await?;
        JoinResult::Admitted(Joined {
            participant_id,
            livekit_url: app.livekit.public_url.clone(),
            livekit_token,
        })
    } else {
        sqlx::query("DELETE FROM participant_devices WHERE room_code = $1 AND participant_id = $2 AND pending")
            .bind(&code)
            .bind(&participant_id)
            .execute(&mut *tx)
            .await?;
        new_device(&mut tx, &code, &participant_id, true).await?;
        JoinResult::Lobby(LobbyTicket { participant_id })
    };
    tx.commit().await?;
    out.send(&app);
    drop(write);
    Ok(Json(result))
}

/// `POST /meetings/{code}/leave`: the caller leaves or stops waiting.
pub(super) async fn leave(
    State(app): State<App>,
    auth: Auth,
    Path(code): Path<String>,
) -> Result<StatusCode, Error> {
    let (write, mut tx) = begin_write(&app, &auth).await?;
    lock(&mut tx, auth.org_id, &code).await?;
    let row: Option<(String, String)> = sqlx::query_as(
        "SELECT id, state FROM participants WHERE room_code = $1 AND user_id = $2 FOR UPDATE",
    )
    .bind(&code)
    .bind(auth.user_id)
    .fetch_optional(&mut *tx)
    .await?;
    match row {
        Some((id, state)) if state == "lobby" => {
            sqlx::query(
                "DELETE FROM participant_devices WHERE room_code = $1 AND participant_id = $2",
            )
            .bind(&code)
            .bind(&id)
            .execute(&mut *tx)
            .await?;
            sqlx::query("DELETE FROM participants WHERE room_code = $1 AND id = $2")
                .bind(&code)
                .bind(&id)
                .execute(&mut *tx)
                .await?;
        }
        Some((id, state)) if state == "admitted" => {
            sqlx::query("UPDATE participants SET state = 'left' WHERE room_code = $1 AND id = $2")
                .bind(&code)
                .bind(&id)
                .execute(&mut *tx)
                .await?;
        }
        _ => {}
    }
    tx.commit().await?;
    drop(write);
    Ok(StatusCode::NO_CONTENT)
}

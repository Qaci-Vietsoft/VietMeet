//! M8 meetings and M9 lobby and roles (design.md §3.8). A meeting is a row of `meetings` with a
//! conversation of kind `meeting` for its chat. The organizer and the invitees are members of that
//! conversation from the start; anyone else who is admitted becomes a member when admitted.
//! LiveKit grants are issued only for admitted participants and follow the role.
pub(super) mod attendance;
pub(super) mod calls;
pub(super) mod engagement;
pub(super) mod recording;

use std::{collections::BTreeSet, time::Duration};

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
const PARTICIPANT_NOT_FOUND: Error = Error(StatusCode::NOT_FOUND, codes::PARTICIPANT_NOT_FOUND);
const MEETING_CANCELLED: Error = Error(StatusCode::CONFLICT, codes::MEETING_CANCELLED);
const NOT_IN_LOBBY: Error = Error(StatusCode::CONFLICT, codes::NOT_IN_LOBBY);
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

const PARTICIPANT: &str = "
    SELECT jsonb_build_object(
        'id', p.id, 'user', jsonb_build_object('id', u.id, 'display_name', u.display_name),
        'role', p.role, 'state', p.state, 'hand_raised_at',
        to_char(p.hand_raised_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS.US\"Z\"'))
    FROM participants p JOIN users u ON u.id = p.user_id
    WHERE p.room_code = $1";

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
    recording_by: Option<Uuid>,
}

async fn lock(db: &mut PgConnection, org: Uuid, code: &str) -> Result<Meeting, Error> {
    load(db, org, code, "FOR UPDATE").await
}

async fn load(db: &mut PgConnection, org: Uuid, code: &str, lock: &str) -> Result<Meeting, Error> {
    let sql = format!(
        "SELECT id, code, organizer_id, conversation_id, title, kind, lobby,
                to_char(starts_at AT TIME ZONE 'UTC', {TIME}) AS starts_at,
                to_char(ends_at AT TIME ZONE 'UTC', {TIME}) AS ends_at,
                cancelled_at IS NOT NULL AS cancelled, recording_by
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

async fn participant(db: &mut PgConnection, code: &str, id: &str) -> Result<Participant, Error> {
    let sql = format!("{PARTICIPANT} AND p.id = $2");
    let SqlJson(participant) = sqlx::query_scalar::<_, SqlJson<Participant>>(&sql)
        .bind(code)
        .bind(id)
        .fetch_optional(db)
        .await?
        .ok_or(PARTICIPANT_NOT_FOUND)?;
    Ok(participant)
}

async fn waiting(db: &mut PgConnection, code: &str) -> Result<Vec<Participant>, Error> {
    let sql = format!("{PARTICIPANT} AND p.state = 'lobby' ORDER BY p.created_at, p.id");
    let rows = sqlx::query_scalar::<_, SqlJson<Participant>>(&sql)
        .bind(code)
        .fetch_all(db)
        .await?;
    Ok(rows.into_iter().map(|row| row.0).collect())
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

/// The caller's authority in the meeting: the organizer always, others only while admitted.
async fn role_of(
    db: &mut PgConnection,
    meeting: &Meeting,
    user: Uuid,
) -> Result<Option<MeetingRole>, Error> {
    if meeting.organizer_id == user {
        return Ok(Some(MeetingRole::Organizer));
    }
    let role: Option<String> = sqlx::query_scalar(
        "SELECT role FROM participants WHERE room_code = $1 AND user_id = $2 AND state = 'admitted'",
    )
    .bind(&meeting.code)
    .bind(user)
    .fetch_optional(db)
    .await?;
    role.as_deref().map(parse_role).transpose()
}

async fn manager_of(
    db: &mut PgConnection,
    meeting: &Meeting,
    user: Uuid,
) -> Result<MeetingRole, Error> {
    match role_of(db, meeting, user).await? {
        Some(role) if role.can_manage() => Ok(role),
        _ => Err(FORBIDDEN),
    }
}

/// The organizer and the admitted co-hosts.
async fn managers(db: &mut PgConnection, meeting: &Meeting) -> Result<Vec<Uuid>, Error> {
    Ok(sqlx::query_scalar(
        "SELECT $2 UNION SELECT user_id FROM participants
         WHERE room_code = $1 AND state = 'admitted' AND role = 'cohost'",
    )
    .bind(&meeting.code)
    .bind(meeting.organizer_id)
    .fetch_all(db)
    .await?)
}

/// The organizer and everyone admitted.
async fn present(db: &mut PgConnection, meeting: &Meeting) -> Result<Vec<Uuid>, Error> {
    Ok(sqlx::query_scalar(
        "SELECT $2 UNION SELECT user_id FROM participants
         WHERE room_code = $1 AND state = 'admitted'",
    )
    .bind(&meeting.code)
    .bind(meeting.organizer_id)
    .fetch_all(db)
    .await?)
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

/// LiveKit calls to make after the commit.
enum Op {
    SetRole {
        room: String,
        identity: String,
        role: MeetingRole,
    },
    Remove {
        room: String,
        identity: String,
    },
}

type Room = (Vec<(Uuid, ServerEvent)>, Vec<ServerEvent>);

/// What to publish and do once the transaction is committed.
#[derive(Default)]
struct Outbox {
    rooms: Vec<Room>,
    removed: Vec<(Uuid, Uuid)>,
    pushes: Vec<(Uuid, ServerEvent)>,
    ops: Vec<Op>,
}

impl Outbox {
    fn to(&mut self, users: &[Uuid], event: &ServerEvent) {
        for &user in users {
            self.pushes.push((user, event.clone()));
        }
    }

    /// Publish, then return the LiveKit calls.
    fn send(self, app: &App) -> Vec<Op> {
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
        self.ops
    }
}

/// Apply role changes and removals in LiveKit. The database is already updated, so a failure is
/// retried and then only logged: a removed device cannot rejoin because its next token needs the
/// lobby, and a token lives two minutes.
async fn run(app: &App, ops: Vec<Op>) {
    for op in ops {
        for attempt in 0..3 {
            let result = match &op {
                Op::SetRole {
                    room,
                    identity,
                    role,
                } => app.livekit.set_role(room, identity, *role).await,
                Op::Remove { room, identity } => app.livekit.remove(room, identity).await,
            };
            if result.is_ok() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(200 * (attempt + 1))).await;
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
    let (write, mut tx) = begin_write(&app, &auth).await?;
    // Without an explicit lobby the organisation's default applies (M17).
    let lobby = lobby_text(match request.lobby {
        Some(lobby) => lobby,
        None => {
            super::admin::load(&mut tx, auth.org_id)
                .await?
                .lobby_default
        }
    });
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
    run(&app, {
        let ops = out.send(&app);
        drop(write);
        ops
    })
    .await;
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
    recording::clear(
        &mut tx,
        &meeting,
        &mut out,
        None,
        Some(auth.user_id),
        "cancel",
    )
    .await?;
    // Everyone in the call is disconnected, everyone in the lobby is turned away.
    let devices: Vec<String> = sqlx::query_scalar(
        "SELECT d.identity FROM participant_devices d
         JOIN participants p ON p.room_code = d.room_code AND p.id = d.participant_id
         WHERE p.room_code = $1 AND p.state = 'admitted'",
    )
    .bind(&meeting.code)
    .fetch_all(&mut *tx)
    .await?;
    out.ops
        .extend(devices.into_iter().map(|identity| Op::Remove {
            room: meeting.code.clone(),
            identity,
        }));
    let turned_away: Vec<Uuid> = sqlx::query_scalar(
        "UPDATE participants SET state = 'denied' WHERE room_code = $1 AND state = 'lobby'
         RETURNING user_id",
    )
    .bind(&meeting.code)
    .fetch_all(&mut *tx)
    .await?;
    for user in turned_away {
        out.to(
            &[user],
            &ServerEvent::LobbyDecision {
                code: meeting.code.clone(),
                admitted: false,
                joined: None,
            },
        );
    }
    sqlx::query("DELETE FROM participant_devices WHERE room_code = $1 AND pending")
        .bind(&meeting.code)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "UPDATE participants SET state = 'left', hand_raised_at = NULL WHERE room_code = $1 AND state = 'admitted'",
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
    let ops = out.send(&app);
    drop(write);
    run(&app, ops).await;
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
        if was != Some("admitted") {
            let changed = participant(&mut tx, &code, &participant_id).await?;
            let audience = present(&mut tx, &meeting).await?;
            out.to(
                &audience,
                &ServerEvent::ParticipantChanged {
                    code: code.clone(),
                    participant: changed,
                },
            );
        }
        if role.can_manage() {
            // A manager who arrives sees who has been waiting.
            let list = waiting(&mut tx, &code).await?;
            if !list.is_empty() {
                out.to(
                    &[auth.user_id],
                    &ServerEvent::LobbyChanged {
                        code: code.clone(),
                        waiting: list,
                    },
                );
            }
        }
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
        let list = waiting(&mut tx, &code).await?;
        let audience = managers(&mut tx, &meeting).await?;
        out.to(
            &audience,
            &ServerEvent::LobbyChanged {
                code: code.clone(),
                waiting: list,
            },
        );
        JoinResult::Lobby(LobbyTicket { participant_id })
    };
    tx.commit().await?;
    let ops = out.send(&app);
    drop(write);
    run(&app, ops).await;
    Ok(Json(result))
}

/// Keeps the participant list in step with LiveKit, after a webhook was recorded: an app that
/// is closed or loses its network never calls `leave`. The recorded connections decide, not
/// the event, so repeated and late webhooks are harmless.
async fn follow_connections(app: &App, code: &str, participant_id: &str) -> Result<(), Error> {
    let write = app.chat_writes.lock().await;
    let mut tx = app.pool.begin().await?;
    let org: Uuid = sqlx::query_scalar("SELECT org_id FROM meetings WHERE code = $1")
        .bind(code)
        .fetch_one(&mut *tx)
        .await?;
    let meeting = lock(&mut tx, org, code).await?;
    if meeting.cancelled {
        return Ok(());
    }
    let connected: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM attendance WHERE meeting_id = $1 AND participant_id = $2
                        AND joined_at IS NOT NULL AND left_at IS NULL)",
    )
    .bind(meeting.id)
    .bind(participant_id)
    .fetch_one(&mut *tx)
    .await?;
    let (from, to) = if connected {
        ("left", "admitted")
    } else {
        ("admitted", "left")
    };
    let changed = sqlx::query(
        "UPDATE participants SET state = $4, hand_raised_at = NULL
         WHERE room_code = $1 AND id = $2 AND state = $3",
    )
    .bind(code)
    .bind(participant_id)
    .bind(from)
    .bind(to)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    let mut out = Outbox::default();
    if changed > 0 {
        let participant = participant(&mut tx, code, participant_id).await?;
        let audience = present(&mut tx, &meeting).await?;
        out.to(
            &audience,
            &ServerEvent::ParticipantChanged {
                code: code.to_owned(),
                participant,
            },
        );
    }
    tx.commit().await?;
    let ops = out.send(app);
    drop(write);
    run(app, ops).await;
    Ok(())
}

/// `POST /meetings/{code}/leave`: the caller leaves or stops waiting.
pub(super) async fn leave(
    State(app): State<App>,
    auth: Auth,
    Path(code): Path<String>,
) -> Result<StatusCode, Error> {
    let (write, mut tx) = begin_write(&app, &auth).await?;
    let meeting = lock(&mut tx, auth.org_id, &code).await?;
    let row: Option<(String, String)> = sqlx::query_as(
        "SELECT id, state FROM participants WHERE room_code = $1 AND user_id = $2 FOR UPDATE",
    )
    .bind(&code)
    .bind(auth.user_id)
    .fetch_optional(&mut *tx)
    .await?;
    let mut out = Outbox::default();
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
            let list = waiting(&mut tx, &code).await?;
            let audience = managers(&mut tx, &meeting).await?;
            out.to(
                &audience,
                &ServerEvent::LobbyChanged {
                    code: code.clone(),
                    waiting: list,
                },
            );
        }
        Some((id, state)) if state == "admitted" => {
            recording::clear(
                &mut tx,
                &meeting,
                &mut out,
                Some(auth.user_id),
                Some(auth.user_id),
                "leave",
            )
            .await?;
            sqlx::query("UPDATE participants SET state = 'left', hand_raised_at = NULL WHERE room_code = $1 AND id = $2")
                .bind(&code)
                .bind(&id)
                .execute(&mut *tx)
                .await?;
            let changed = participant(&mut tx, &code, &id).await?;
            let audience = present(&mut tx, &meeting).await?;
            out.to(
                &audience,
                &ServerEvent::ParticipantChanged {
                    code: code.clone(),
                    participant: changed,
                },
            );
        }
        _ => {}
    }
    tx.commit().await?;
    let ops = out.send(&app);
    drop(write);
    run(&app, ops).await;
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn participants(
    State(app): State<App>,
    auth: Auth,
    Path(code): Path<String>,
) -> Result<Json<Vec<Participant>>, Error> {
    let mut db = app.pool.acquire().await?;
    let meeting = load(&mut db, auth.org_id, &code, "").await?;
    let Some(role) = role_of(&mut db, &meeting, auth.user_id).await? else {
        return Err(FORBIDDEN);
    };
    // The lobby list is for the people who admit.
    let states = if role.can_manage() {
        "('lobby', 'admitted')"
    } else {
        "('admitted')"
    };
    let sql = format!(
        "{PARTICIPANT} AND p.state IN {states}
         ORDER BY p.hand_raised_at NULLS LAST, (p.role = 'organizer') DESC, p.created_at, p.id"
    );
    let rows = sqlx::query_scalar::<_, SqlJson<Participant>>(&sql)
        .bind(&code)
        .fetch_all(&mut *db)
        .await?;
    Ok(Json(rows.into_iter().map(|row| row.0).collect()))
}

pub(super) async fn admit(
    State(app): State<App>,
    auth: Auth,
    Path((code, id)): Path<(String, String)>,
) -> Result<Json<Participant>, Error> {
    decide(app, auth, code, id, true).await
}

pub(super) async fn deny(
    State(app): State<App>,
    auth: Auth,
    Path((code, id)): Path<(String, String)>,
) -> Result<Json<Participant>, Error> {
    decide(app, auth, code, id, false).await
}

async fn decide(
    app: App,
    auth: Auth,
    code: String,
    id: String,
    admit: bool,
) -> Result<Json<Participant>, Error> {
    let (write, mut tx) = begin_write(&app, &auth).await?;
    let meeting = lock(&mut tx, auth.org_id, &code).await?;
    manager_of(&mut tx, &meeting, auth.user_id).await?;
    if meeting.cancelled {
        return Err(MEETING_CANCELLED);
    }
    let (user, name, role, state): (Uuid, String, String, String) = sqlx::query_as(
        "SELECT user_id, display_name, role, state FROM participants
         WHERE room_code = $1 AND id = $2 FOR UPDATE",
    )
    .bind(&code)
    .bind(&id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(PARTICIPANT_NOT_FOUND)?;
    let target = if admit { "admitted" } else { "denied" };
    if state == target {
        let same = participant(&mut tx, &code, &id).await?;
        return Ok(Json(same));
    }
    if state != "lobby" {
        return Err(NOT_IN_LOBBY);
    }
    sqlx::query("UPDATE participants SET state = $3 WHERE room_code = $1 AND id = $2")
        .bind(&code)
        .bind(&id)
        .bind(target)
        .execute(&mut *tx)
        .await?;
    let pending: Option<String> = sqlx::query_scalar(
        "SELECT identity FROM participant_devices
         WHERE room_code = $1 AND participant_id = $2 AND pending
         ORDER BY created_at DESC LIMIT 1",
    )
    .bind(&code)
    .bind(&id)
    .fetch_optional(&mut *tx)
    .await?;
    sqlx::query(
        "DELETE FROM participant_devices WHERE room_code = $1 AND participant_id = $2 AND pending",
    )
    .bind(&code)
    .bind(&id)
    .execute(&mut *tx)
    .await?;
    let mut out = Outbox::default();
    let decision = if admit {
        let identity = match pending {
            Some(identity) => {
                sqlx::query(
                    "INSERT INTO participant_devices (identity, room_code, participant_id)
                     VALUES ($1, $2, $3)",
                )
                .bind(&identity)
                .bind(&code)
                .bind(&id)
                .execute(&mut *tx)
                .await?;
                identity
            }
            None => new_device(&mut tx, &code, &id, false).await?,
        };
        let token = app
            .livekit
            .token(&code, &identity, &name, parse_role(&role)?)?;
        join_chat(&mut tx, auth.org_id, &meeting, user, &mut out).await?;
        ServerEvent::LobbyDecision {
            code: code.clone(),
            admitted: true,
            joined: Some(Joined {
                participant_id: id.clone(),
                livekit_url: app.livekit.public_url.clone(),
                livekit_token: token,
            }),
        }
    } else {
        ServerEvent::LobbyDecision {
            code: code.clone(),
            admitted: false,
            joined: None,
        }
    };
    out.to(&[user], &decision);
    let list = waiting(&mut tx, &code).await?;
    let audience = managers(&mut tx, &meeting).await?;
    out.to(
        &audience,
        &ServerEvent::LobbyChanged {
            code: code.clone(),
            waiting: list,
        },
    );
    let changed = participant(&mut tx, &code, &id).await?;
    if admit {
        let audience = present(&mut tx, &meeting).await?;
        out.to(
            &audience,
            &ServerEvent::ParticipantChanged {
                code: code.clone(),
                participant: changed.clone(),
            },
        );
    }
    tx.commit().await?;
    let ops = out.send(&app);
    drop(write);
    run(&app, ops).await;
    Ok(Json(changed))
}

async fn devices(db: &mut PgConnection, code: &str, id: &str) -> Result<Vec<String>, Error> {
    Ok(sqlx::query_scalar(
        "SELECT identity FROM participant_devices
         WHERE room_code = $1 AND participant_id = $2 AND NOT pending",
    )
    .bind(code)
    .bind(id)
    .fetch_all(db)
    .await?)
}

pub(super) async fn set_role(
    State(app): State<App>,
    auth: Auth,
    Path((code, id)): Path<(String, String)>,
    Body(request): Body<SetParticipantRole>,
) -> Result<Json<Participant>, Error> {
    if request.role == MeetingRole::Organizer {
        return Err(Error::INVALID_REQUEST);
    }
    let (write, mut tx) = begin_write(&app, &auth).await?;
    let meeting = lock(&mut tx, auth.org_id, &code).await?;
    let caller = manager_of(&mut tx, &meeting, auth.user_id).await?;
    let (user, current, state): (Uuid, String, String) = sqlx::query_as(
        "SELECT user_id, role, state FROM participants WHERE room_code = $1 AND id = $2 FOR UPDATE",
    )
    .bind(&code)
    .bind(&id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(PARTICIPANT_NOT_FOUND)?;
    let current = parse_role(&current)?;
    // Only the organizer makes or unmakes co-hosts; nobody changes the organizer.
    if current == MeetingRole::Organizer
        || ((current == MeetingRole::Cohost || request.role == MeetingRole::Cohost)
            && caller != MeetingRole::Organizer)
    {
        return Err(FORBIDDEN);
    }
    let mut out = Outbox::default();
    if current != request.role {
        if !request.role.can_record() {
            recording::clear(
                &mut tx,
                &meeting,
                &mut out,
                Some(user),
                Some(auth.user_id),
                "role",
            )
            .await?;
        }
        sqlx::query("UPDATE participants SET role = $3 WHERE room_code = $1 AND id = $2")
            .bind(&code)
            .bind(&id)
            .bind(role_text(request.role))
            .execute(&mut *tx)
            .await?;
        if state == "admitted" {
            for identity in devices(&mut tx, &code, &id).await? {
                out.ops.push(Op::SetRole {
                    room: code.clone(),
                    identity,
                    role: request.role,
                });
            }
        }
    }
    let changed = participant(&mut tx, &code, &id).await?;
    if current != request.role {
        let mut audience = present(&mut tx, &meeting).await?;
        if state == "lobby" {
            audience = managers(&mut tx, &meeting).await?;
        }
        out.to(
            &audience,
            &ServerEvent::ParticipantChanged {
                code: code.clone(),
                participant: changed.clone(),
            },
        );
    }
    tx.commit().await?;
    let ops = out.send(&app);
    drop(write);
    run(&app, ops).await;
    Ok(Json(changed))
}

pub(super) async fn remove(
    State(app): State<App>,
    auth: Auth,
    Path((code, id)): Path<(String, String)>,
) -> Result<StatusCode, Error> {
    let (write, mut tx) = begin_write(&app, &auth).await?;
    let meeting = lock(&mut tx, auth.org_id, &code).await?;
    let caller = manager_of(&mut tx, &meeting, auth.user_id).await?;
    let (user, role, state): (Uuid, String, String) = sqlx::query_as(
        "SELECT user_id, role, state FROM participants WHERE room_code = $1 AND id = $2 FOR UPDATE",
    )
    .bind(&code)
    .bind(&id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(PARTICIPANT_NOT_FOUND)?;
    let role = parse_role(&role)?;
    if user == auth.user_id {
        // Leaving has its own call.
        return Err(Error::INVALID_REQUEST);
    }
    if role == MeetingRole::Organizer
        || (role == MeetingRole::Cohost && caller != MeetingRole::Organizer)
    {
        return Err(FORBIDDEN);
    }
    let mut out = Outbox::default();
    match state.as_str() {
        "admitted" => {
            recording::clear(
                &mut tx,
                &meeting,
                &mut out,
                Some(user),
                Some(auth.user_id),
                "remove",
            )
            .await?;
            sqlx::query(
                "UPDATE participants SET state = 'removed', hand_raised_at = NULL WHERE room_code = $1 AND id = $2",
            )
            .bind(&code)
            .bind(&id)
            .execute(&mut *tx)
            .await?;
            for identity in devices(&mut tx, &code, &id).await? {
                out.ops.push(Op::Remove {
                    room: code.clone(),
                    identity,
                });
            }
            let changed = participant(&mut tx, &code, &id).await?;
            let audience = present(&mut tx, &meeting).await?;
            out.to(
                &audience,
                &ServerEvent::ParticipantChanged {
                    code: code.clone(),
                    participant: changed.clone(),
                },
            );
            out.to(
                &[user],
                &ServerEvent::ParticipantChanged {
                    code: code.clone(),
                    participant: changed,
                },
            );
        }
        "lobby" => {
            // Removing someone who is waiting turns them away.
            sqlx::query(
                "UPDATE participants SET state = 'denied' WHERE room_code = $1 AND id = $2",
            )
            .bind(&code)
            .bind(&id)
            .execute(&mut *tx)
            .await?;
            sqlx::query("DELETE FROM participant_devices WHERE room_code = $1 AND participant_id = $2 AND pending")
                .bind(&code)
                .bind(&id)
                .execute(&mut *tx)
                .await?;
            out.to(
                &[user],
                &ServerEvent::LobbyDecision {
                    code: code.clone(),
                    admitted: false,
                    joined: None,
                },
            );
            let list = waiting(&mut tx, &code).await?;
            let audience = managers(&mut tx, &meeting).await?;
            out.to(
                &audience,
                &ServerEvent::LobbyChanged {
                    code: code.clone(),
                    waiting: list,
                },
            );
        }
        _ => {}
    }
    tx.commit().await?;
    let ops = out.send(&app);
    drop(write);
    run(&app, ops).await;
    Ok(StatusCode::NO_CONTENT)
}

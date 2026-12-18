use std::time::Duration;

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use sqlx::{PgConnection, types::Json as SqlJson};
use uuid::Uuid;
use vietmeet_core::v1::*;

use super::{App, Auth, Body, Error, Op, Outbox, begin_write, new_device, run};
use crate::v1::{Params, USER_NOT_FOUND, activity, chat, identity, limit, parse_id};

const NOT_FOUND: Error = Error(StatusCode::NOT_FOUND, codes::CALL_NOT_FOUND);
const UNAVAILABLE: Error = Error(StatusCode::CONFLICT, codes::UNAVAILABLE);

const VIEW: &str = "
    jsonb_build_object(
       'id', c.id, 'meeting_code', c.meeting_code, 'video', c.video, 'state', c.state,
       'end_reason', c.end_reason, 'started_at', c.started_at, 'answered_at', c.answered_at,
       'ended_at', c.ended_at,
       'caller', jsonb_build_object('id', u.id, 'display_name', u.display_name),
       'parties', coalesce((SELECT jsonb_agg(jsonb_build_object(
           'user', jsonb_build_object('id', p.user_id, 'display_name', member.display_name),
           'outcome', p.outcome, 'left_at', p.left_at) ORDER BY p.user_id)
           FROM call_parties p JOIN users member ON member.id = p.user_id WHERE p.call_id = c.id),
           '[]'::jsonb))";

const VISIBLE: &str = "(c.caller_id = $1 OR EXISTS (SELECT 1 FROM call_parties p WHERE p.call_id = c.id AND p.user_id = $1))";

#[derive(sqlx::FromRow)]
struct StoredCall {
    view: SqlJson<Call>,
    conversation_id: Option<Uuid>,
    expired: bool,
    at: String,
}

async fn load(db: &mut PgConnection, id: Uuid, viewer: Option<Uuid>) -> Result<StoredCall, Error> {
    let sql = format!(
        "SELECT {VIEW} AS view, c.conversation_id,
                coalesce(c.ring_deadline <= clock_timestamp(), false) AS expired,
                to_char(clock_timestamp() AT TIME ZONE 'UTC', {time}) AS at
         FROM calls c JOIN users u ON u.id = c.caller_id
         WHERE c.id = $2 AND ($1::uuid IS NULL OR {VISIBLE}) FOR UPDATE OF c",
        time = super::TIME,
    );
    sqlx::query_as(&sql)
        .bind(viewer)
        .bind(id)
        .fetch_optional(db)
        .await?
        .ok_or(NOT_FOUND)
}

fn user_id(text: &str) -> Result<Uuid, Error> {
    parse_id(text, USER_NOT_FOUND)
}

async fn targets(
    db: &mut PgConnection,
    auth: &Auth,
    body: &PlaceCall,
) -> Result<(Vec<Uuid>, Option<Uuid>), Error> {
    let (mut ids, conversation) = match (&body.user_ids, &body.conversation_id) {
        (Some(ids), None) if (1..=CALL_PARTY_LIMIT).contains(&ids.len()) => {
            let ids = ids
                .iter()
                .map(|id| user_id(id))
                .collect::<Result<Vec<_>, _>>()?;
            if ids.contains(&auth.user_id) {
                return Err(Error::INVALID_REQUEST);
            }
            for &id in &ids {
                identity::find_user(db, auth.org_id, id).await?;
            }
            (ids, None)
        }
        (None, Some(id)) => {
            let id = chat::conversation_id(id)?;
            let access = chat::access(db, auth, id, false).await?;
            if !matches!(access.kind.as_str(), "direct" | "group") {
                return Err(Error::INVALID_REQUEST);
            }
            let mut members = chat::active_members(db, id).await?;
            members.retain(|&member| member != auth.user_id);
            (members, Some(id))
        }
        _ => return Err(Error::INVALID_REQUEST),
    };
    ids.sort_unstable();
    ids.dedup();
    if !(1..=CALL_PARTY_LIMIT).contains(&ids.len()) {
        return Err(Error::INVALID_REQUEST);
    }
    Ok((ids, conversation))
}

pub(in crate::v1) async fn place(
    State(app): State<App>,
    auth: Auth,
    Body(body): Body<PlaceCall>,
) -> Result<(StatusCode, Json<Call>), Error> {
    let (_write, mut db) = begin_write(&app, &auth).await?;
    let (targets, conversation) = targets(&mut db, &auth, &body).await?;
    let (online, offline): (Vec<_>, Vec<_>) =
        targets.into_iter().partition(|id| app.hub.connected(*id));
    let id = Uuid::new_v4();
    let code = id.simple().to_string();
    sqlx::query(
        "INSERT INTO meetings (code, org_id, kind, organizer_id, starts_at, conversation_id, lobby)
         VALUES ($1, $2, 'call', $3, clock_timestamp(), $4, 'org_bypass')",
    )
    .bind(&code)
    .bind(auth.org_id)
    .bind(auth.user_id)
    .bind(conversation)
    .execute(&mut *db)
    .await?;
    sqlx::query(
        "INSERT INTO calls (id, meeting_code, caller_id, conversation_id, video, state, ring_deadline)
         VALUES ($1, $2, $3, $4, $5, 'ringing',
                 clock_timestamp() + $6::bigint * interval '1 second')",
    ).bind(id).bind(&code).bind(auth.user_id).bind(conversation).bind(body.video)
        .bind(app.call_ring_seconds as i64).execute(&mut *db).await?;
    sqlx::query(
        "INSERT INTO call_parties (call_id, user_id, outcome)
         SELECT $1::uuid, id, NULL::text FROM unnest($2::uuid[]) AS id
         UNION ALL SELECT $1, id, 'missed' FROM unnest($3::uuid[]) AS id",
    )
    .bind(id)
    .bind(&online)
    .bind(&offline)
    .execute(&mut *db)
    .await?;
    let stored = load(&mut db, id, None).await?;
    let mut call = stored.view.0;
    let mut out = Outbox::default();
    if online.is_empty() {
        call.close(CallEndReason::Unavailable, &stored.at);
        persist(&mut db, id, &call).await?;
    }
    missed(&mut db, &mut out, &call, id, conversation, auth.user_id).await?;
    if online.is_empty() {
        out.to(&[auth.user_id], &ServerEvent::CallUpdated { call });
        tx_finish(db, out, &app).await?;
        return Err(UNAVAILABLE);
    }
    out.to(&online, &ServerEvent::CallRinging { call: call.clone() });
    tx_finish(db, out, &app).await?;
    Ok((StatusCode::CREATED, Json(call)))
}

async fn tx_finish(
    db: sqlx::Transaction<'_, sqlx::Postgres>,
    out: Outbox,
    app: &App,
) -> Result<(), Error> {
    db.commit().await?;
    out.send(app);
    Ok(())
}

async fn persist(db: &mut PgConnection, id: Uuid, call: &Call) -> Result<(), Error> {
    sqlx::query(
        "UPDATE calls SET state = $2, end_reason = $3,
           answered_at = $4::timestamptz, ended_at = $5::timestamptz,
           ring_deadline = CASE WHEN $6 THEN ring_deadline END WHERE id = $1",
    )
    .bind(id)
    .bind(call.state.as_str())
    .bind(call.end_reason.map(CallEndReason::as_str))
    .bind(&call.answered_at)
    .bind(&call.ended_at)
    .bind(call.state != CallState::Ended && call.has_pending_callees())
    .execute(&mut *db)
    .await?;
    for party in &call.parties {
        sqlx::query(
            "UPDATE call_parties SET outcome = $3, left_at = $4::timestamptz
             WHERE call_id = $1 AND user_id = $2 AND (outcome, left_at) IS DISTINCT FROM ($3, $4::timestamptz)",
        ).bind(id).bind(user_id(&party.user.id)?).bind(party.outcome.map(CallOutcome::as_str))
            .bind(&party.left_at).execute(&mut *db).await?;
    }
    Ok(())
}

async fn missed(
    db: &mut PgConnection,
    out: &mut Outbox,
    call: &Call,
    id: Uuid,
    conversation: Option<Uuid>,
    caller: Uuid,
) -> Result<(), Error> {
    for party in &call.parties {
        if party.outcome == Some(CallOutcome::Missed) {
            let user = user_id(&party.user.id)?;
            if let Some(event) =
                activity::missed_call(db, user, caller, id, conversation, &call.meeting_code)
                    .await?
            {
                out.to(&[user], &event);
            }
        }
    }
    Ok(())
}

async fn room_access(
    db: &mut PgConnection,
    app: &App,
    auth: &Auth,
    call: &Call,
) -> Result<Joined, Error> {
    let organizer = call.caller.id == auth.user.id;
    let role = if organizer {
        MeetingRole::Organizer
    } else {
        MeetingRole::Attendee
    };
    let participant_id: String = sqlx::query_scalar(
        "INSERT INTO participants (room_code, id, display_name, user_id, role, state)
         VALUES ($1, $2, $3, $4, $5, 'admitted')
         ON CONFLICT (room_code, user_id) WHERE user_id IS NOT NULL
         DO UPDATE SET state = 'admitted' RETURNING id",
    )
    .bind(&call.meeting_code)
    .bind(Uuid::new_v4().to_string())
    .bind(&auth.user.display_name)
    .bind(auth.user_id)
    .bind(super::role_text(role))
    .fetch_one(&mut *db)
    .await?;
    let identity = new_device(db, &call.meeting_code, &participant_id, false).await?;
    Ok(Joined {
        participant_id,
        livekit_url: app.livekit.public_url.clone(),
        livekit_token: app.livekit.token(
            &call.meeting_code,
            &identity,
            &auth.user.display_name,
            role,
        )?,
    })
}

async fn disconnect(
    db: &mut PgConnection,
    out: &mut Outbox,
    call: &Call,
    attendee: Option<Uuid>,
) -> Result<(), Error> {
    let code = &call.meeting_code;
    let identities: Vec<String> = sqlx::query_scalar(
        "WITH departing AS (
             UPDATE participants SET state = 'left'
             WHERE room_code = $1 AND state = 'admitted' AND ($2::uuid IS NULL OR user_id = $2)
             RETURNING id
         )
         SELECT identity FROM participant_devices WHERE room_code = $1
         AND participant_id IN (SELECT id FROM departing)",
    )
    .bind(code)
    .bind(attendee)
    .fetch_all(db)
    .await?;
    out.ops
        .extend(identities.into_iter().map(|identity| Op::Remove {
            room: code.clone(),
            identity,
        }));
    Ok(())
}

async fn transition(
    db: &mut PgConnection,
    out: &mut Outbox,
    id: Uuid,
    stored: &mut StoredCall,
    action: CallAction<'_>,
) -> Result<(), Error> {
    let call = &mut stored.view.0;
    let changed = call.apply(action, &stored.at).map_err(|code| {
        Error(
            if code == codes::FORBIDDEN {
                StatusCode::FORBIDDEN
            } else {
                StatusCode::CONFLICT
            },
            code,
        )
    })?;
    if changed {
        persist(db, id, call).await?;
        let caller = user_id(&call.caller.id)?;
        missed(db, out, call, id, stored.conversation_id, caller).await?;
        let mut users = Vec::with_capacity(call.parties.len() + 1);
        users.push(caller);
        for party in &call.parties {
            users.push(user_id(&party.user.id)?);
        }
        out.to(&users, &ServerEvent::CallUpdated { call: call.clone() });
        if call.state == CallState::Ended {
            disconnect(db, out, call, None).await?;
        } else if let CallAction::End(user) = action {
            disconnect(db, out, call, Some(user_id(user)?)).await?;
        }
    }
    Ok(())
}

async fn act(
    app: &App,
    auth: &Auth,
    id: &str,
    action: CallAction<'_>,
) -> Result<Option<Joined>, Error> {
    let id = parse_id(id, NOT_FOUND)?;
    let (write, mut db) = begin_write(app, auth).await?;
    let mut stored = load(&mut db, id, Some(auth.user_id)).await?;
    let mut out = Outbox::default();
    if stored.expired {
        transition(&mut db, &mut out, id, &mut stored, CallAction::Timeout).await?;
    }
    let result = match transition(&mut db, &mut out, id, &mut stored, action).await {
        Ok(()) if matches!(action, CallAction::Accept(_)) => {
            Ok(Some(room_access(&mut db, app, auth, &stored.view.0).await?))
        }
        Ok(()) => Ok(None),
        // Persist a deadline reached during this request. Other failures roll the transaction back.
        Err(err)
            if stored.expired && matches!(err.0, StatusCode::CONFLICT | StatusCode::FORBIDDEN) =>
        {
            Err(err)
        }
        Err(err) => return Err(err),
    };
    db.commit().await?;
    let ops = out.send(app);
    drop(write);
    run(app, ops).await;
    result
}

pub(in crate::v1) async fn accept(
    State(app): State<App>,
    auth: Auth,
    Path(id): Path<String>,
) -> Result<Json<Joined>, Error> {
    let joined = act(&app, &auth, &id, CallAction::Accept(&auth.user.id)).await?;
    Ok(Json(joined.ok_or(Error::INTERNAL)?))
}

pub(in crate::v1) async fn decline(
    State(app): State<App>,
    auth: Auth,
    Path(id): Path<String>,
) -> Result<StatusCode, Error> {
    act(&app, &auth, &id, CallAction::Decline(&auth.user.id)).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(in crate::v1) async fn end(
    State(app): State<App>,
    auth: Auth,
    Path(id): Path<String>,
) -> Result<StatusCode, Error> {
    act(&app, &auth, &id, CallAction::End(&auth.user.id)).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(in crate::v1) async fn history(
    State(app): State<App>,
    auth: Auth,
    Params(query): Params<CallHistoryQuery>,
) -> Result<Json<Vec<Call>>, Error> {
    let mut db = app.pool.acquire().await?;
    let cursor = query
        .before
        .as_deref()
        .map(|id| parse_id(id, NOT_FOUND))
        .transpose()?;
    if let Some(id) = cursor {
        let sql = format!("SELECT EXISTS (SELECT 1 FROM calls c WHERE c.id = $2 AND {VISIBLE})");
        if !sqlx::query_scalar::<_, bool>(&sql)
            .bind(auth.user_id)
            .bind(id)
            .fetch_one(&mut *db)
            .await?
        {
            return Err(NOT_FOUND);
        }
    }
    let sql = format!(
        "SELECT {VIEW} FROM calls c JOIN users u ON u.id = c.caller_id
         WHERE {VISIBLE} AND ($2::uuid IS NULL OR (c.started_at, c.id) <
               (SELECT started_at, id FROM calls WHERE id = $2))
         ORDER BY c.started_at DESC, c.id DESC LIMIT $3",
    );
    let calls = sqlx::query_scalar::<_, SqlJson<Call>>(&sql)
        .bind(auth.user_id)
        .bind(cursor)
        .bind(limit(query.limit))
        .fetch_all(&mut *db)
        .await?;
    Ok(Json(calls.into_iter().map(|call| call.0).collect()))
}

async fn expire_due(app: &App) -> Result<(), Error> {
    // Work survives restarts because deadlines are in PostgreSQL.
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM calls WHERE ring_deadline <= clock_timestamp() ORDER BY ring_deadline LIMIT 100",
    ).fetch_all(&app.pool).await?;
    for id in ids {
        let write = app.chat_writes.lock().await;
        let mut db = app.pool.begin().await?;
        let mut stored = load(&mut db, id, None).await?;
        let mut out = Outbox::default();
        if stored.expired {
            transition(&mut db, &mut out, id, &mut stored, CallAction::Timeout).await?;
        }
        db.commit().await?;
        let ops = out.send(app);
        drop(write);
        run(app, ops).await;
    }
    Ok(())
}

pub(crate) async fn sweep(app: App) {
    let mut ticker = tokio::time::interval(Duration::from_secs(1));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        ticker.tick().await;
        if expire_due(&app).await.is_err() {
            eprintln!("Could not expire calls");
        }
    }
}

pub(in crate::v1) async fn speed_dial(
    State(app): State<App>,
    auth: Auth,
) -> Result<Json<Vec<UserRef>>, Error> {
    let users = sqlx::query_scalar::<_, SqlJson<UserRef>>(
        "SELECT jsonb_build_object('id', u.id, 'display_name', u.display_name)
         FROM speed_dial d JOIN users u ON u.id = d.target_id
         WHERE d.user_id = $1 AND u.deleted_at IS NULL ORDER BY d.position",
    )
    .bind(auth.user_id)
    .fetch_all(&app.pool)
    .await?;
    Ok(Json(users.into_iter().map(|user| user.0).collect()))
}

pub(in crate::v1) async fn add_speed_dial(
    State(app): State<App>,
    auth: Auth,
    Path(target): Path<String>,
) -> Result<StatusCode, Error> {
    let target = user_id(&target)?;
    if auth.user_id == target {
        return Err(Error::INVALID_REQUEST);
    }
    let (_write, mut db) = begin_write(&app, &auth).await?;
    identity::find_user(&mut db, auth.org_id, target).await?;
    sqlx::query("SELECT id FROM users WHERE id = $1 FOR UPDATE")
        .bind(auth.user_id)
        .execute(&mut *db)
        .await?;
    let (count, exists): (i64, bool) = sqlx::query_as(
        "SELECT count(*), coalesce(bool_or(target_id = $2), false) FROM speed_dial WHERE user_id = $1",
    ).bind(auth.user_id).bind(target).fetch_one(&mut *db).await?;
    if !exists {
        if count >= SPEED_DIAL_LIMIT as i64 {
            return Err(crate::v1::LIMIT_REACHED);
        }
        sqlx::query("INSERT INTO speed_dial (user_id, target_id) VALUES ($1, $2)")
            .bind(auth.user_id)
            .bind(target)
            .execute(&mut *db)
            .await?;
    }
    db.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

pub(in crate::v1) async fn remove_speed_dial(
    State(app): State<App>,
    auth: Auth,
    Path(target): Path<String>,
) -> Result<StatusCode, Error> {
    let target = user_id(&target)?;
    let (_write, mut db) = begin_write(&app, &auth).await?;
    sqlx::query("DELETE FROM speed_dial WHERE user_id = $1 AND target_id = $2")
        .bind(auth.user_id)
        .bind(target)
        .execute(&mut *db)
        .await?;
    db.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

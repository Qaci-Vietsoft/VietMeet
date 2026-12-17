//! M15: presence, idle and status messages (design.md §3.12).
use std::{
    collections::{HashMap, HashSet},
    sync::Mutex,
    time::{Duration, Instant},
};

use axum::{Json, extract::State, http::StatusCode};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use uuid::Uuid;
use vietmeet_core::v1::*;

use super::{
    Body, Params,
    identity::Auth,
    parse_id,
    socket::{Hub, Push},
};
use crate::{App, Error};

const TICK: Duration = Duration::from_secs(2);

/// What the API knows between requests. All of it is rebuilt from the database and the open sockets.
pub(crate) struct PresenceState {
    /// How long a user with no open socket still counts as online (`VIETMEET_PRESENCE_OFFLINE_SECONDS`).
    grace: Duration,
    offline_since: Mutex<HashMap<Uuid, Instant>>,
    /// Last published effective presence of users seen online, with their organisation.
    last: Mutex<HashMap<Uuid, (Uuid, Presence)>>,
}

impl Default for PresenceState {
    fn default() -> Self {
        Self::new(Duration::from_secs(60))
    }
}

impl PresenceState {
    pub(crate) fn new(grace: Duration) -> Self {
        Self {
            grace,
            offline_since: Mutex::default(),
            last: Mutex::default(),
        }
    }

    pub(crate) fn from_env() -> Self {
        let seconds = std::env::var("VIETMEET_PRESENCE_OFFLINE_SECONDS")
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
            .filter(|&value| value <= 3600)
            .unwrap_or(60);
        Self::new(Duration::from_secs(seconds))
    }

    fn online(&self, app: &App, user: Uuid) -> bool {
        app.hub.connected(user)
            || self
                .offline_since
                .lock()
                .unwrap()
                .get(&user)
                .is_some_and(|since| since.elapsed() < self.grace)
    }
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    org_id: Uuid,
    manual_status: Option<String>,
    message: Option<String>,
    message_expires_at: Option<String>,
    idle: bool,
    in_meeting: bool,
}

fn manual(text: &str) -> Option<PresenceStatus> {
    match text {
        "available" => Some(PresenceStatus::Available),
        "busy" => Some(PresenceStatus::Busy),
        "dnd" => Some(PresenceStatus::Dnd),
        "away" => Some(PresenceStatus::Away),
        _ => None,
    }
}

fn manual_text(status: PresenceStatus) -> &'static str {
    match status {
        PresenceStatus::Available => "available",
        PresenceStatus::Busy => "busy",
        PresenceStatus::Dnd => "dnd",
        _ => "away",
    }
}

/// Effective presence: offline without a connection, else the manual status, else busy in a
/// meeting or call, else away when idle, else available. An expired message is not shown.
async fn effective(
    app: &App,
    ids: &[Uuid],
    online: impl Fn(Uuid) -> bool,
) -> Result<Vec<(Uuid, Uuid, Presence)>, Error> {
    let rows = sqlx::query_as::<_, Row>(
        "SELECT u.id, u.org_id, p.manual_status,
                CASE WHEN p.message_expires_at IS NULL OR p.message_expires_at > clock_timestamp()
                     THEN p.message END AS message,
                CASE WHEN p.message_expires_at > clock_timestamp() THEN
                     to_char(p.message_expires_at AT TIME ZONE 'UTC', 'YYYY-MM-DD\"T\"HH24:MI:SS\"Z\"')
                END AS message_expires_at,
                coalesce(p.idle, false) AS idle,
                EXISTS (SELECT 1 FROM participants pa JOIN meetings m ON m.code = pa.room_code
                        WHERE pa.user_id = u.id AND pa.state = 'admitted'
                          AND m.cancelled_at IS NULL) AS in_meeting
         FROM users u LEFT JOIN presence p ON p.user_id = u.id
         WHERE u.id = ANY($1) AND u.deleted_at IS NULL",
    )
    .bind(ids)
    .fetch_all(&app.pool)
    .await?;
    Ok(rows
        .into_iter()
        .map(|row| {
            let status = if !online(row.id) {
                PresenceStatus::Offline
            } else if let Some(status) = row.manual_status.as_deref().and_then(manual) {
                status
            } else if row.in_meeting {
                PresenceStatus::Busy
            } else if row.idle {
                PresenceStatus::Away
            } else {
                PresenceStatus::Available
            };
            let presence = Presence {
                status,
                message: row.message,
                message_expires_at: row.message_expires_at,
            };
            (row.id, row.org_id, presence)
        })
        .collect())
}

/// Recompute `ids` plus everyone connected, publish what changed to the organisation's
/// connected users, and remember it.
async fn refresh(app: &App, ids: &[Uuid]) -> Result<(), Error> {
    let state = &app.presence;
    let connected: HashSet<Uuid> = app.hub.connected_users().into_iter().collect();
    {
        let mut since = state.offline_since.lock().unwrap();
        let last = state.last.lock().unwrap();
        since.retain(|user, _| !connected.contains(user) && last.contains_key(user));
        for user in last.keys().filter(|user| !connected.contains(user)) {
            since.entry(*user).or_insert_with(Instant::now);
        }
    }
    let mut wanted: HashSet<Uuid> = connected.iter().copied().collect();
    wanted.extend(ids);
    wanted.extend(state.last.lock().unwrap().keys());
    let wanted: Vec<Uuid> = wanted.into_iter().collect();
    let computed = effective(app, &wanted, |user| state.online(app, user)).await?;
    let mut audience: HashMap<Uuid, Vec<Uuid>> = HashMap::new();
    for (user, org, _) in &computed {
        if connected.contains(user) {
            audience.entry(*org).or_default().push(*user);
        }
    }
    let mut changes = Vec::new();
    {
        let mut last = state.last.lock().unwrap();
        for (user, org, presence) in computed {
            let previous = last.get(&user).map(|(_, presence)| presence);
            let offline = presence.status == PresenceStatus::Offline;
            if previous != Some(&presence) && !(previous.is_none() && offline) {
                changes.push((user, org, presence.clone()));
            }
            if offline {
                last.remove(&user);
            } else {
                last.insert(user, (org, presence));
            }
        }
    }
    for (user, org, presence) in changes {
        let push = Push::from(ServerEvent::PresenceChanged {
            user_id: user.to_string(),
            presence,
        });
        for viewer in audience.get(&org).into_iter().flatten() {
            app.hub.publish(*viewer, push.clone());
        }
    }
    Ok(())
}

/// Background job: connection changes, meetings and message expiry reach everyone within seconds.
pub(crate) async fn sweep(app: App) {
    let mut interval = tokio::time::interval(TICK);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        interval.tick().await;
        if refresh(&app, &[]).await.is_err() {
            eprintln!("Presence refresh failed");
        }
    }
}

pub(super) async fn put(
    State(app): State<App>,
    auth: Auth,
    Body(request): Body<SetPresence>,
) -> Result<Json<Presence>, Error> {
    let message = request.cleaned().ok_or(Error::INVALID_REQUEST)?;
    let expires: Option<String> = request
        .message_expires_at
        .as_deref()
        .map(|text| {
            DateTime::parse_from_rfc3339(text)
                .map(|time| time.with_timezone(&Utc))
                .ok()
                .filter(|time| *time > DateTime::<Utc>::from(std::time::SystemTime::now()))
                .map(|time| time.to_rfc3339())
                .ok_or(Error::INVALID_REQUEST)
        })
        .transpose()?;
    sqlx::query(
        "INSERT INTO presence (user_id, manual_status, message, message_expires_at)
         VALUES ($1, $2, $3, $4::timestamptz)
         ON CONFLICT (user_id) DO UPDATE SET manual_status = EXCLUDED.manual_status,
             message = EXCLUDED.message, message_expires_at = EXCLUDED.message_expires_at,
             updated_at = clock_timestamp()",
    )
    .bind(auth.user_id)
    .bind(request.status.map(manual_text))
    .bind(message)
    .bind(expires)
    .execute(&app.pool)
    .await?;
    refresh(&app, &[auth.user_id]).await?;
    own(&app, auth.user_id).await.map(Json)
}

pub(super) async fn idle(
    State(app): State<App>,
    auth: Auth,
    Body(request): Body<SetIdle>,
) -> Result<StatusCode, Error> {
    sqlx::query(
        "INSERT INTO presence (user_id, idle) VALUES ($1, $2)
         ON CONFLICT (user_id) DO UPDATE SET idle = EXCLUDED.idle, updated_at = clock_timestamp()",
    )
    .bind(auth.user_id)
    .bind(request.idle)
    .execute(&app.pool)
    .await?;
    refresh(&app, &[auth.user_id]).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The caller is online by definition: they are making a request.
async fn own(app: &App, user: Uuid) -> Result<Presence, Error> {
    effective(app, &[user], |_| true)
        .await?
        .pop()
        .map(|(_, _, presence)| presence)
        .ok_or(Error::INTERNAL)
}

#[derive(Deserialize)]
pub(super) struct Query {
    user_ids: String,
}

pub(super) async fn get(
    State(app): State<App>,
    auth: Auth,
    Params(query): Params<Query>,
) -> Result<Json<HashMap<String, Presence>>, Error> {
    let ids = query
        .user_ids
        .split(',')
        .filter(|id| !id.is_empty())
        .map(|id| parse_id(id, Error::INVALID_REQUEST))
        .collect::<Result<HashSet<Uuid>, _>>()?;
    if ids.len() > MAX_PRESENCE_IDS {
        return Err(Error::INVALID_REQUEST);
    }
    let ids: Vec<Uuid> = ids.into_iter().collect();
    let state = &app.presence;
    // Only people of the caller's organisation are visible.
    let visible: Vec<Uuid> =
        sqlx::query_scalar("SELECT id FROM users WHERE id = ANY($1) AND org_id = $2")
            .bind(&ids)
            .bind(auth.org_id)
            .fetch_all(&app.pool)
            .await?;
    let rows = effective(&app, &visible, |user| {
        user == auth.user_id || state.online(&app, user)
    })
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|(user, _, presence)| (user.to_string(), presence))
            .collect(),
    ))
}

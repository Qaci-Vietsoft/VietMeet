use axum::{
    body::Bytes,
    extract::{Path, State},
    http::{HeaderMap, StatusCode, header},
    response::IntoResponse,
};
use serde::Deserialize;
use sqlx::PgConnection;
use uuid::Uuid;
use vietmeet_core::v1::{AttendanceRow, attendance_csv};

use super::{FORBIDDEN, follow_connections, load};
use crate::{App, Error, v1::identity::Auth};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WebhookEvent {
    event: String,
    room: Option<Room>,
    participant: Option<Device>,
    created_at: Option<Timestamp>,
}

// Protobuf JSON encodes 64-bit integers as strings.
#[derive(Deserialize)]
#[serde(untagged)]
enum Timestamp {
    Text(String),
    Seconds(i64),
}

#[derive(Deserialize)]
struct Room {
    name: String,
}

#[derive(Deserialize)]
struct Device {
    identity: String,
    sid: String,
}

pub(crate) async fn webhook(
    State(app): State<App>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<StatusCode, Error> {
    let token = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .ok_or(crate::v1::INVALID_TOKEN)?;
    app.livekit.verify_webhook(token, &body)?;
    let event: WebhookEvent = serde_json::from_slice(&body).map_err(|_| Error::INVALID_REQUEST)?;
    let joining = match event.event.as_str() {
        "participant_joined" => true,
        "participant_left" => false,
        _ => return Ok(StatusCode::NO_CONTENT),
    };
    let (Some(room), Some(device), Some(timestamp)) =
        (event.room, event.participant, event.created_at)
    else {
        return Err(Error::INVALID_REQUEST);
    };
    let seconds = match timestamp {
        Timestamp::Text(text) => text.parse().map_err(|_| Error::INVALID_REQUEST)?,
        Timestamp::Seconds(seconds) => seconds,
    };
    if !(1..=253_402_300_799).contains(&seconds) || device.sid.is_empty() {
        return Err(Error::INVALID_REQUEST);
    }
    // Resolve the identity minted by our API in the signed room. Use the occurrence
    // time rather than delivery time. Repeated deliveries leave the same bounds.
    let write = app.chat_writes.lock().await;
    let mut tx = app.pool.begin().await?;
    let participant: Option<String> = sqlx::query_scalar(
        "WITH connection AS (
             SELECT m.id AS meeting_id, p.user_id, p.id AS participant_id
             FROM participant_devices d
             JOIN participants p ON p.room_code = d.room_code AND p.id = d.participant_id
             JOIN meetings m ON m.code = p.room_code
             WHERE d.room_code = $1 AND d.identity = $2 AND NOT d.pending
               AND p.user_id IS NOT NULL
             UNION
             SELECT a.meeting_id, a.user_id, a.participant_id
             FROM attendance a JOIN meetings m ON m.id = a.meeting_id
             WHERE m.code = $1 AND a.device_identity = $2 AND a.connection_sid = $3
         )
         INSERT INTO attendance (meeting_id, user_id, participant_id, device_identity,
                                 connection_sid, joined_at, left_at)
         SELECT meeting_id, user_id, participant_id, $2, $3,
                CASE WHEN $5 THEN to_timestamp($4::bigint) END,
                CASE WHEN NOT $5 THEN to_timestamp($4::bigint) END
         FROM connection
         ON CONFLICT (device_identity, connection_sid) DO UPDATE SET
             joined_at = LEAST(attendance.joined_at, EXCLUDED.joined_at),
             left_at = GREATEST(attendance.left_at, EXCLUDED.left_at)
         RETURNING participant_id",
    )
    .bind(&room.name)
    .bind(&device.identity)
    .bind(&device.sid)
    .bind(seconds)
    .bind(joining)
    .fetch_optional(&mut *tx)
    .await?;
    let mut out = super::Outbox::default();
    if participant.is_some() && !joining {
        // Idempotent: it only clears a recording still owned by this connection.
        super::recording::disconnected(
            &mut tx,
            &mut out,
            &room.name,
            &device.identity,
            &device.sid,
            seconds,
        )
        .await?;
    }
    tx.commit().await?;
    // follow_connections takes the chat write lock itself.
    drop(write);
    out.send(&app);
    if let Some(participant) = participant {
        follow_connections(&app, &room.name, &participant).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

async fn rows(db: &mut PgConnection, meeting_id: Uuid) -> Result<Vec<AttendanceRow>, Error> {
    // range_agg merges overlapping device connections before their durations are summed.
    let sql = format!(
        "WITH visits AS (
             SELECT user_id, min(joined_at) AS first_join,
                    CASE WHEN count(*) = count(left_at) THEN max(left_at) END AS last_leave,
                    range_agg(tstzrange(joined_at,
                        GREATEST(joined_at, coalesce(left_at, statement_timestamp())), '[)')) AS periods
             FROM attendance WHERE meeting_id = $1 AND joined_at IS NOT NULL
             GROUP BY user_id
         )
         SELECT u.display_name, u.email,
                to_char(v.first_join AT TIME ZONE 'UTC', {time}),
                to_char(v.last_leave AT TIME ZONE 'UTC', {time}),
                coalesce((SELECT sum(extract(epoch FROM upper(period) - lower(period)))
                          FROM unnest(v.periods) AS period), 0)::bigint
         FROM visits v JOIN users u ON u.id = v.user_id
         ORDER BY v.first_join, v.user_id",
        time = super::TIME,
    );
    let records: Vec<(String, String, String, Option<String>, i64)> =
        sqlx::query_as(&sql).bind(meeting_id).fetch_all(db).await?;
    Ok(records
        .into_iter()
        .map(
            |(display_name, email, joined_at, left_at, seconds)| AttendanceRow {
                display_name,
                email,
                joined_at,
                left_at,
                seconds: seconds as u64,
            },
        )
        .collect())
}

pub(in crate::v1) async fn export(
    State(app): State<App>,
    auth: Auth,
    Path(code): Path<String>,
) -> Result<impl IntoResponse, Error> {
    let mut tx = app.pool.begin().await?;
    let meeting = load(&mut tx, auth.org_id, &code, "FOR SHARE").await?;
    if meeting.organizer_id != auth.user_id {
        let cohost: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM participants WHERE room_code = $1 AND user_id = $2
                            AND role = 'cohost' AND state IN ('admitted', 'left'))",
        )
        .bind(&code)
        .bind(auth.user_id)
        .fetch_one(&mut *tx)
        .await?;
        if !cohost {
            return Err(FORBIDDEN);
        }
    }
    let csv = attendance_csv(&rows(&mut tx, meeting.id).await?);
    tx.commit().await?;
    Ok((
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8".to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=attendance-{code}.csv"),
            ),
            (header::CACHE_CONTROL, "no-store".to_owned()),
        ],
        csv,
    ))
}

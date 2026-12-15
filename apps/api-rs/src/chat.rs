use std::time::Duration;

use axum::{
    Json,
    extract::{
        Path, Query, State,
        rejection::QueryRejection,
        ws::{Message as Frame, WebSocket, WebSocketUpgrade},
    },
    http::{HeaderMap, HeaderValue, StatusCode, header},
    response::Response,
};
use serde::Deserialize;
use sqlx::PgPool;
use tokio::sync::watch;
use vietmeet_core::{ClientEvent, Message, ServerEvent};

use crate::{App, Error, room};

const PAGE_SIZE: i64 = 100;

#[derive(Deserialize)]
pub(crate) struct Cursor {
    #[serde(default)]
    after: i64,
}

fn cursor(query: Result<Query<Cursor>, QueryRejection>) -> Result<i64, Error> {
    let Query(query) = query.map_err(|_| Error::INVALID_REQUEST)?;
    if query.after < 0 {
        return Err(Error::INVALID_REQUEST);
    }
    Ok(query.after)
}

#[derive(sqlx::FromRow)]
struct Participant {
    id: String,
    display_name: String,
}

async fn authenticate(
    pool: &PgPool,
    code: &str,
    headers: &HeaderMap,
) -> Result<Participant, Error> {
    const INVALID_TOKEN: Error = Error(StatusCode::UNAUTHORIZED, "invalid_token");
    room(pool, code).await?;
    let (scheme, token) = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split_once(' '))
        .ok_or(INVALID_TOKEN)?;
    if !scheme.eq_ignore_ascii_case("bearer") {
        return Err(INVALID_TOKEN);
    }
    sqlx::query_as(
        "SELECT id, display_name FROM participants
         WHERE room_code = $1 AND chat_token_hash = sha256(convert_to($2, 'UTF8'))",
    )
    .bind(code)
    .bind(token)
    .fetch_optional(pool)
    .await?
    .ok_or(INVALID_TOKEN)
}

#[derive(sqlx::FromRow)]
struct StoredMessage {
    seq: i64,
    client_id: String,
    participant_id: String,
    display_name: String,
    text: String,
}

impl From<StoredMessage> for Message {
    fn from(row: StoredMessage) -> Self {
        Self {
            seq: row.seq as u64,
            client_id: row.client_id,
            participant_id: row.participant_id,
            display_name: row.display_name,
            text: row.text,
        }
    }
}

async fn page(pool: &PgPool, code: &str, after: i64) -> Result<Vec<StoredMessage>, Error> {
    Ok(sqlx::query_as(
        "SELECT seq, client_id, participant_id, display_name, text FROM messages
         WHERE room_code = $1 AND seq > $2 ORDER BY seq LIMIT $3",
    )
    .bind(code)
    .bind(after)
    .bind(PAGE_SIZE)
    .fetch_all(pool)
    .await?)
}

pub(crate) async fn history(
    State(app): State<App>,
    Path(code): Path<String>,
    query: Result<Query<Cursor>, QueryRejection>,
    headers: HeaderMap,
) -> Result<Json<Vec<Message>>, Error> {
    authenticate(&app.pool, &code, &headers).await?;
    let after = cursor(query)?;
    Ok(Json(
        page(&app.pool, &code, after)
            .await?
            .into_iter()
            .map(Message::from)
            .collect(),
    ))
}

async fn store(
    pool: &PgPool,
    code: &str,
    participant: &Participant,
    client_id: String,
    text: String,
) -> Result<StoredMessage, Error> {
    let mut tx = pool.begin().await?;
    // Keep the room lock through commit so a higher sequence cannot become visible first.
    sqlx::query("SELECT code FROM meetings WHERE code = $1 FOR UPDATE")
        .bind(code)
        .fetch_one(&mut *tx)
        .await?;
    let previous = sqlx::query_as(
        "SELECT seq, client_id, participant_id, display_name, text FROM messages
         WHERE room_code = $1 AND participant_id = $2 AND client_id = $3",
    )
    .bind(code)
    .bind(&participant.id)
    .bind(&client_id)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(previous) = previous {
        tx.commit().await?;
        return Ok(previous);
    }
    let seq = sqlx::query_scalar::<_, i64>(
        "UPDATE meetings SET last_seq = last_seq + 1 WHERE code = $1 RETURNING last_seq",
    )
    .bind(code)
    .fetch_one(&mut *tx)
    .await?;
    let message = sqlx::query_as(
        "INSERT INTO messages (room_code, seq, client_id, participant_id, display_name, text)
         VALUES ($1, $2, $3, $4, $5, $6)
         RETURNING seq, client_id, participant_id, display_name, text",
    )
    .bind(code)
    .bind(seq)
    .bind(client_id)
    .bind(&participant.id)
    .bind(&participant.display_name)
    .bind(text)
    .fetch_one(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(message)
}

pub(crate) async fn upgrade(
    State(app): State<App>,
    Path(code): Path<String>,
    query: Result<Query<Cursor>, QueryRejection>,
    headers: HeaderMap,
    socket: WebSocketUpgrade,
) -> Result<Response, Error> {
    let participant = authenticate(&app.pool, &code, &headers).await?;
    let after = cursor(query)?;
    let updates = app.chat_updates.subscribe();
    let identity = HeaderValue::from_str(&participant.id).map_err(|_| Error::INTERNAL)?;
    let mut response = socket
        // JSON may escape control characters using six bytes.
        .max_message_size(128 * 1024)
        .max_frame_size(128 * 1024)
        .on_upgrade(move |mut socket| async move {
            let _ = session(&mut socket, app, code, participant, after, updates).await;
        });
    response
        .headers_mut()
        .insert("x-vietmeet-participant-id", identity);
    Ok(response)
}

async fn emit(socket: &mut WebSocket, event: ServerEvent) -> Result<(), Error> {
    let frame = serde_json::to_string(&event).map_err(|_| Error::INTERNAL)?;
    socket
        .send(Frame::Text(frame.into()))
        .await
        .map_err(|_| Error::INTERNAL)
}

async fn replay(
    socket: &mut WebSocket,
    pool: &PgPool,
    code: &str,
    after: &mut i64,
) -> Result<(), Error> {
    loop {
        let batch = page(pool, code, *after).await?;
        let full = batch.len() as i64 == PAGE_SIZE;
        for message in batch {
            *after = message.seq;
            emit(
                socket,
                ServerEvent::Message {
                    message: message.into(),
                },
            )
            .await?;
        }
        if !full {
            return Ok(());
        }
    }
}

async fn session(
    socket: &mut WebSocket,
    app: App,
    code: String,
    participant: Participant,
    mut after: i64,
    mut updates: watch::Receiver<()>,
) -> Result<(), Error> {
    // A shared wakeup can coalesce commits because delivery always reads the durable cursor.
    // Periodic reads also cover commits from other processes.
    let mut refresh = tokio::time::interval(Duration::from_secs(1));
    refresh.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    replay(socket, &app.pool, &code, &mut after).await?;
    loop {
        tokio::select! {
            _ = refresh.tick() => replay(socket, &app.pool, &code, &mut after).await?,
            _ = updates.changed() => replay(socket, &app.pool, &code, &mut after).await?,
            frame = socket.recv() => {
                let Some(Ok(frame)) = frame else { return Ok(()) };
                let Frame::Text(text) = frame else {
                    if matches!(frame, Frame::Close(_)) { return Ok(()) }
                    continue;
                };
                let event = serde_json::from_str::<ClientEvent>(&text);
                let Ok(event) = event else {
                    emit(socket, ServerEvent::Error { code: "invalid_request".into() }).await?;
                    continue;
                };
                if !event.is_valid() {
                    emit(socket, ServerEvent::Error { code: "invalid_request".into() }).await?;
                    continue;
                }
                let ClientEvent::Send { client_id, text } = event;
                let message = store(&app.pool, &code, &participant, client_id, text).await?;
                if message.seq <= after {
                    emit(socket, ServerEvent::Message { message: message.into() }).await?;
                } else {
                    app.chat_updates.send_replace(());
                    replay(socket, &app.pool, &code, &mut after).await?;
                }
            }
        }
    }
}

use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use reqwest::Url;
use tokio::{
    net::TcpStream,
    sync::mpsc,
    time::{Instant, interval, sleep, sleep_until, timeout},
};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async,
    tungstenite::{
        Error as WebSocketError, Message as Frame,
        client::IntoClientRequest,
        http::{HeaderValue, StatusCode, header},
    },
};

use crate::{Chat, ClientEvent, Result, ServerEvent, http::error};

const IO_TIMEOUT: Duration = Duration::from_secs(10);
const IDLE_TIMEOUT: Duration = Duration::from_secs(30);
type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

struct Connection {
    socket: Socket,
    participant_id: String,
}

async fn connect(mut url: Url, auth: HeaderValue, after: u64) -> Result<Connection> {
    url.query_pairs_mut()
        .append_pair("after", &after.to_string());
    let mut request = url
        .as_str()
        .into_client_request()
        .map_err(|_| error("invalid_url"))?;
    request.headers_mut().insert(header::AUTHORIZATION, auth);
    let (socket, response) = timeout(IO_TIMEOUT, connect_async(request))
        .await
        .map_err(|_| error("transport_error"))?
        .map_err(|err| {
            let code = match err {
                WebSocketError::Http(response) => match response.status() {
                    StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => "invalid_token",
                    StatusCode::NOT_FOUND => "room_not_found",
                    StatusCode::BAD_REQUEST => "invalid_request",
                    _ => "transport_error",
                },
                _ => "transport_error",
            };
            error(code)
        })?;
    let participant_id = response
        .headers()
        .get("x-vietmeet-participant-id")
        .and_then(|value| value.to_str().ok())
        .filter(|value| !value.is_empty())
        .ok_or_else(|| error("invalid_response"))?
        .into();
    Ok(Connection {
        socket,
        participant_id,
    })
}

pub(crate) async fn open(url: Url, token: &str, after: u64) -> Result<Chat> {
    let mut auth =
        HeaderValue::from_str(&format!("Bearer {token}")).map_err(|_| error("invalid_token"))?;
    auth.set_sensitive(true);
    let first = connect(url.clone(), auth.clone(), after).await?;
    let (outgoing, commands) = mpsc::channel(64);
    let (events, incoming) = mpsc::channel(128);
    tokio::spawn(async move {
        tokio::select! {
            _ = events.closed() => {}
            _ = run(url, auth, after, first, commands, &events) => {}
        }
    });
    Ok(Chat { outgoing, incoming })
}

async fn run(
    url: Url,
    auth: HeaderValue,
    mut after: u64,
    mut connection: Connection,
    mut commands: mpsc::Receiver<ClientEvent>,
    events: &mpsc::Sender<ServerEvent>,
) {
    let mut pending = None;
    while follow(
        &mut connection,
        &mut after,
        &mut pending,
        &mut commands,
        events,
    )
    .await
    {
        let mut delay = Duration::from_millis(250);
        loop {
            sleep(delay).await;
            match connect(url.clone(), auth.clone(), after).await {
                Ok(next) => {
                    connection = next;
                    break;
                }
                Err(err) if err.code == "transport_error" => {
                    delay = (delay * 2).min(Duration::from_secs(5));
                }
                Err(err) => {
                    let _ = events.send(ServerEvent::Error { code: err.code }).await;
                    return;
                }
            }
        }
    }
}

async fn send(socket: &mut Socket, frame: Frame) -> bool {
    matches!(timeout(IO_TIMEOUT, socket.send(frame)).await, Ok(Ok(())))
}

async fn send_message(socket: &mut Socket, event: &ClientEvent) -> bool {
    let Ok(json) = serde_json::to_string(event) else {
        return false;
    };
    send(socket, Frame::Text(json.into())).await
}

// Retain one unacknowledged send and keep later sends in the bounded command channel.
// A successful write can be followed by a disconnect before its echo arrives.
async fn follow(
    connection: &mut Connection,
    after: &mut u64,
    pending: &mut Option<ClientEvent>,
    commands: &mut mpsc::Receiver<ClientEvent>,
    events: &mpsc::Sender<ServerEvent>,
) -> bool {
    let socket = &mut connection.socket;
    if let Some(event) = pending
        && !send_message(socket, event).await
    {
        return true;
    }
    let mut heartbeat = interval(IO_TIMEOUT);
    heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut deadline = Instant::now() + IDLE_TIMEOUT;
    loop {
        tokio::select! {
            _ = sleep_until(deadline) => return true,
            _ = heartbeat.tick() => {
                if !send(socket, Frame::Ping(Vec::new().into())).await {
                    return true;
                }
            }
            event = commands.recv(), if pending.is_none() => {
                let Some(event) = event else {
                    let _ = send(socket, Frame::Close(None)).await;
                    return false;
                };
                if !event.is_valid() {
                    if events.send(ServerEvent::Error { code: "invalid_request".into() }).await.is_err() {
                        return false;
                    }
                    continue;
                }
                *pending = Some(event);
                if !send_message(socket, pending.as_ref().expect("pending send")).await {
                    return true;
                }
            }
            frame = socket.next() => {
                let Some(Ok(frame)) = frame else { return true };
                deadline = Instant::now() + IDLE_TIMEOUT;
                let event = match frame {
                    Frame::Close(_) => return true,
                    Frame::Text(text) => match serde_json::from_str::<ServerEvent>(&text) {
                        Ok(event) => event,
                        Err(_) => {
                            let _ = events.send(ServerEvent::Error { code: "invalid_response".into() }).await;
                            return false;
                        }
                    },
                    _ => continue,
                };
                if let ServerEvent::Message { message } = &event {
                    if message.seq > *after + 1 {
                        return true;
                    }
                    if message.participant_id == connection.participant_id
                        && matches!(pending, Some(ClientEvent::Send { client_id, .. }) if *client_id == message.client_id)
                    {
                        *pending = None;
                    }
                    if message.seq <= *after {
                        continue;
                    }
                    *after = message.seq;
                } else {
                    *pending = None;
                }
                if events.send(event).await.is_err() {
                    return false;
                }
            }
        }
    }
}

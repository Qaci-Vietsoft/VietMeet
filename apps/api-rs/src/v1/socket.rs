use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use axum::{
    extract::{
        State, WebSocketUpgrade,
        ws::{CloseFrame, Message, WebSocket, rejection::WebSocketUpgradeRejection},
    },
    response::Response,
};
use tokio::{
    sync::broadcast,
    time::{Instant, interval, sleep_until, timeout},
};
use uuid::Uuid;
use vietmeet_core::v1::{CLOSE_SESSION_REVOKED, ServerEvent, codes};

use super::{
    Params,
    identity::{Auth, authenticate_socket, socket_rejection},
};
use crate::{App, Error};

#[derive(Clone)]
pub(super) enum Push {
    Event(Arc<ServerEvent>),
    Revoked(Vec<u8>),
}

impl From<ServerEvent> for Push {
    fn from(event: ServerEvent) -> Self {
        Self::Event(Arc::new(event))
    }
}

pub(super) trait Hub: Send + Sync {
    fn subscribe(&self, user: Uuid) -> broadcast::Receiver<Push>;
    fn publish(&self, user: Uuid, push: Push);
}

#[derive(Default)]
pub(crate) struct LocalHub(Mutex<HashMap<Uuid, broadcast::Sender<Push>>>);

impl LocalHub {
    pub(super) fn connected(&self, user: Uuid) -> bool {
        self.0
            .lock()
            .unwrap()
            .get(&user)
            .is_some_and(|channel| channel.receiver_count() > 0)
    }
}

impl LocalHub {
    /// Users with at least one open socket.
    pub(super) fn connected_users(&self) -> Vec<Uuid> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, channel)| channel.receiver_count() > 0)
            .map(|(user, _)| *user)
            .collect()
    }
}

impl Hub for LocalHub {
    fn subscribe(&self, user: Uuid) -> broadcast::Receiver<Push> {
        let mut senders = self.0.lock().unwrap();
        senders.retain(|_, channel| channel.receiver_count() > 0);
        senders
            .entry(user)
            .or_insert_with(|| broadcast::channel(512).0)
            .subscribe()
    }

    fn publish(&self, user: Uuid, push: Push) {
        if let Some(channel) = self.0.lock().unwrap().get(&user) {
            let _ = channel.send(push);
        }
    }
}

#[derive(serde::Deserialize)]
pub(super) struct SocketQuery {
    /// `presence=1` asks for `presence_changed` events (M15); other sockets never get them.
    presence: Option<u8>,
}

pub(super) async fn upgrade(
    State(app): State<App>,
    auth: Auth,
    Params(query): Params<SocketQuery>,
    upgrade: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Result<Response, Error> {
    let presence = query.presence == Some(1);
    let Ok(upgrade) = upgrade else {
        return Ok(socket_rejection());
    };
    let receiver = app.hub.subscribe(auth.user_id);
    // Subscribe before checking for a logout that raced the HTTP authentication.
    authenticate_socket(&auth, &app).await?;
    Ok(upgrade
        .max_message_size(64 * 1024)
        .on_upgrade(move |socket| follow(socket, app, auth, receiver, presence)))
}

const PONG_TIMEOUT: Duration = Duration::from_secs(30);
const SEND_TIMEOUT: Duration = Duration::from_secs(5);

async fn send(socket: &mut WebSocket, message: Message) -> bool {
    matches!(
        timeout(SEND_TIMEOUT, socket.send(message)).await,
        Ok(Ok(()))
    )
}

async fn push(socket: &mut WebSocket, event: &ServerEvent) -> bool {
    match serde_json::to_string(event) {
        Ok(json) => send(socket, Message::Text(json.into())).await,
        Err(_) => false,
    }
}

async fn revoked(socket: &mut WebSocket) {
    send(
        socket,
        Message::Close(Some(CloseFrame {
            code: CLOSE_SESSION_REVOKED,
            reason: codes::INVALID_TOKEN.into(),
        })),
    )
    .await;
}

async fn follow(
    mut socket: WebSocket,
    app: App,
    auth: Auth,
    mut receiver: broadcast::Receiver<Push>,
    presence: bool,
) {
    if !push(
        &mut socket,
        &ServerEvent::Hello {
            user: auth.user.clone(),
        },
    )
    .await
    {
        return;
    }
    let mut heartbeat = interval(Duration::from_secs(10));
    heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut deadline = Instant::now() + PONG_TIMEOUT;
    loop {
        tokio::select! {
            _ = sleep_until(deadline) => {
                send(&mut socket, Message::Close(Some(CloseFrame {
                    code: 1001,
                    reason: "pong_timeout".into(),
                }))).await;
                break;
            }
            _ = heartbeat.tick() => {
                match auth.active(&app.pool).await {
                    Ok(true) => {},
                    Ok(false) => { revoked(&mut socket).await; break; }
                    Err(_) => break,
                }
                if !send(&mut socket, Message::Ping(Default::default())).await { break; }
            }
            item = receiver.recv() => match item {
                Ok(Push::Revoked(hash)) if hash == auth.token_hash => {
                    revoked(&mut socket).await;
                    break;
                }
                Ok(Push::Revoked(_)) => {},
                Ok(Push::Event(event)) if !presence && matches!(*event, ServerEvent::PresenceChanged { .. }) => {}
                Ok(Push::Event(event)) => {
                    if !push(&mut socket, &event).await { break; }
                }
                Err(_) => {
                    match auth.active(&app.pool).await {
                        Ok(false) => revoked(&mut socket).await,
                        _ => { push(&mut socket, &ServerEvent::Error { code: "resync_required".into() }).await; }
                    }
                    break;
                }
            },
            frame = socket.recv() => match frame {
                Some(Ok(Message::Pong(_))) => deadline = Instant::now() + PONG_TIMEOUT,
                Some(Ok(Message::Ping(_))) => {}, // Axum replies automatically.
                Some(Ok(Message::Text(_) | Message::Binary(_))) => {
                    if !push(&mut socket, &ServerEvent::Error { code: codes::INVALID_REQUEST.into() }).await {
                        break;
                    }
                }
                _ => break,
            },
        }
    }
}

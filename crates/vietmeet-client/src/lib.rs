//! Run network futures off the egui thread. Dropping a chat closes the session.
mod http;
mod socket;
pub mod v1;

use async_trait::async_trait;
pub use http::HttpMeetingClient;
use tokio::sync::mpsc;
pub use v1::{FakeV1Client, HttpV1Client, V1Client, V1Socket};
pub use vietmeet_core::*;

pub type Result<T> = std::result::Result<T, ApiError>;

pub struct Chat {
    pub outgoing: mpsc::Sender<ClientEvent>,
    pub incoming: mpsc::Receiver<ServerEvent>,
}

#[async_trait]
pub trait MeetingClient: Send + Sync {
    async fn create(&self) -> Result<Meeting>;
    async fn get(&self, code: &str) -> Result<Meeting>;
    async fn join(&self, code: &str, request: JoinRequest) -> Result<Joined>;
    async fn history(&self, code: &str, token: &str, after: u64) -> Result<Vec<Message>>;
    async fn chat(&self, code: &str, token: &str, after: u64) -> Result<Chat>;
}

/// Single-room UI fixture. Media credentials are placeholders.
pub struct FakeClient;

#[async_trait]
impl MeetingClient for FakeClient {
    async fn create(&self) -> Result<Meeting> {
        self.get("demo-room").await
    }
    async fn get(&self, code: &str) -> Result<Meeting> {
        if code != "demo-room" {
            return Err(ApiError {
                code: "room_not_found".into(),
            });
        }
        Ok(Meeting { code: code.into() })
    }
    async fn join(&self, code: &str, request: JoinRequest) -> Result<Joined> {
        self.get(code).await?;
        if request.display_name.trim().is_empty() {
            return Err(ApiError {
                code: "invalid_request".into(),
            });
        }
        Ok(Joined {
            participant_id: "preview".into(),
            livekit_url: "ws://localhost:17880".into(),
            livekit_token: "preview".into(),
            chat_token: "preview".into(),
        })
    }
    async fn history(&self, code: &str, _: &str, after: u64) -> Result<Vec<Message>> {
        self.get(code).await?;
        Ok(if after == 0 {
            vec![Message {
                seq: 1,
                client_id: "sample".into(),
                participant_id: "guest".into(),
                display_name: "An".into(),
                text: "Xin chào!".into(),
            }]
        } else {
            vec![]
        })
    }
    async fn chat(&self, code: &str, token: &str, after: u64) -> Result<Chat> {
        let history = self.history(code, token, after).await?;
        let (outgoing, mut rx) = mpsc::channel(16);
        let (tx, incoming) = mpsc::channel(16);
        std::thread::spawn(move || {
            for message in history {
                if tx.blocking_send(ServerEvent::Message { message }).is_err() {
                    return;
                }
            }
            let mut seq = after.max(1);
            while let Some(ClientEvent::Send { client_id, text }) = rx.blocking_recv() {
                seq += 1;
                let message = Message {
                    seq,
                    client_id,
                    text,
                    participant_id: "preview".into(),
                    display_name: "Bạn".into(),
                };
                if tx.blocking_send(ServerEvent::Message { message }).is_err() {
                    break;
                }
            }
        });
        Ok(Chat { outgoing, incoming })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn fake_socket_delivers_sends_after_history_cursor() {
        let fake = FakeClient;
        let room = fake.create().await.unwrap();
        let history = fake.history(&room.code, "preview", 0).await.unwrap();
        let cursor = history.last().unwrap().seq;
        let mut chat = fake.chat(&room.code, "preview", cursor).await.unwrap();
        chat.outgoing
            .send(ClientEvent::Send {
                client_id: "one".into(),
                text: "Tiếng Việt".into(),
            })
            .await
            .unwrap();
        let Some(ServerEvent::Message { message }) = chat.incoming.recv().await else {
            panic!("expected the echoed message");
        };
        assert_eq!(message.seq, cursor + 1);
        assert_eq!(message.text, "Tiếng Việt");
    }
}

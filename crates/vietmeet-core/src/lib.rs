//! Wire types shared by the API and desktop transports.
use serde::{Deserialize, Serialize};

pub mod v1;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Meeting {
    pub code: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JoinRequest {
    pub display_name: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Joined {
    pub participant_id: String,
    pub livekit_url: String,
    pub livekit_token: String,
    pub chat_token: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Message {
    pub seq: u64,
    pub client_id: String,
    pub participant_id: String,
    pub display_name: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ClientEvent {
    Send { client_id: String, text: String },
}

impl ClientEvent {
    pub fn is_valid(&self) -> bool {
        let Self::Send { client_id, text } = self;
        !client_id.trim().is_empty()
            && client_id.len() <= 128
            && !client_id.contains('\0')
            && !text.trim().is_empty()
            && text.len() <= 16384
            && !text.contains('\0')
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerEvent {
    Message { message: Message },
    Error { code: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiError {
    pub code: String,
}

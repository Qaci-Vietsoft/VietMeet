//! Adapter for M2 rich chat endpoints (`design.md` §3.3) until `V1Client` gains
//! these methods from the backend M2 branch.
//!
//! Endpoints:
//! - `PUT /api/v1/messages/{id}/reactions/{emoji}`
//! - `DELETE /api/v1/messages/{id}/reactions/{emoji}`
//! - `PUT /api/v1/messages/{id}/pin` (`422 limit_reached` at 20 pins)
//! - `DELETE /api/v1/messages/{id}/pin`
//! - `GET /api/v1/conversations/{id}/pins`
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::Utc;
use vietmeet_client::{
    ApiError, Result,
    v1::{Message, codes},
};

/// Maximum pinned messages allowed per conversation (design.md §3.3).
pub const MAX_PINS_PER_CONVERSATION: usize = 20;

/// Allowed reaction emojis shown in the picker.
pub const REACTION_EMOJIS: &[&str] = &["👍", "❤️", "😂", "😮", "😢", "👏", "🔥", "🎉"];

#[async_trait]
pub trait RichChatClient: Send + Sync {
    async fn add_reaction(&self, token: &str, message_id: &str, emoji: &str) -> Result<()>;
    async fn remove_reaction(&self, token: &str, message_id: &str, emoji: &str) -> Result<()>;
    async fn pin_message(&self, token: &str, conversation_id: &str, message_id: &str)
    -> Result<()>;
    async fn unpin_message(
        &self,
        token: &str,
        conversation_id: &str,
        message_id: &str,
    ) -> Result<()>;
    async fn pinned_messages(&self, token: &str, conversation_id: &str) -> Result<Vec<Message>>;
    /// `PATCH /api/v1/messages/{id}` `{ "body": ... }` (M3, author only; 409 if deleted).
    /// Returns the `edited_at` timestamp (RFC 3339 UTC).
    async fn edit_message(&self, token: &str, message_id: &str, body: &str) -> Result<String>;
    /// `DELETE /api/v1/messages/{id}` (M3, idempotent, author only).
    async fn delete_message(&self, token: &str, message_id: &str) -> Result<()>;
}

/// Percent-encode a single URL path segment (RFC 3986 unreserved characters pass through).
pub fn encode_path_segment(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 3);
    for byte in input.as_bytes() {
        let unreserved = byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~');
        if unreserved {
            out.push(*byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Real HTTP implementation targeting `/api/v1/...`.
#[derive(Clone)]
pub struct HttpRichClient {
    base: String,
    http: reqwest::Client,
}

impl HttpRichClient {
    pub fn new(api_url: &str) -> Self {
        Self {
            base: api_url.trim_end_matches('/').to_owned(),
            http: reqwest::Client::new(),
        }
    }

    async fn check_empty(res: reqwest::Response) -> Result<()> {
        if res.status().is_success() {
            return Ok(());
        }
        Err(parse_error(res).await)
    }
}

async fn parse_error(res: reqwest::Response) -> ApiError {
    let status = res.status().as_u16();
    if let Ok(err) = res.json::<ApiError>().await {
        return err;
    }
    let code = match status {
        400 => codes::INVALID_REQUEST,
        401 => codes::INVALID_TOKEN,
        403 => codes::FORBIDDEN,
        404 => codes::NOT_FOUND,
        409 => codes::VERSION_CONFLICT,
        422 => codes::LIMIT_REACHED,
        429 => codes::RATE_LIMITED,
        _ => codes::INTERNAL_ERROR,
    };
    ApiError {
        code: code.to_owned(),
    }
}

fn transport_err(_: reqwest::Error) -> ApiError {
    ApiError {
        code: "transport_error".to_owned(),
    }
}

#[async_trait]
impl RichChatClient for HttpRichClient {
    async fn add_reaction(&self, token: &str, message_id: &str, emoji: &str) -> Result<()> {
        let encoded = encode_path_segment(emoji);
        let url = format!(
            "{}/api/v1/messages/{message_id}/reactions/{encoded}",
            self.base
        );
        let res = self
            .http
            .put(url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(transport_err)?;
        Self::check_empty(res).await
    }

    async fn remove_reaction(&self, token: &str, message_id: &str, emoji: &str) -> Result<()> {
        let encoded = encode_path_segment(emoji);
        let url = format!(
            "{}/api/v1/messages/{message_id}/reactions/{encoded}",
            self.base
        );
        let res = self
            .http
            .delete(url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(transport_err)?;
        Self::check_empty(res).await
    }

    async fn pin_message(
        &self,
        token: &str,
        _conversation_id: &str,
        message_id: &str,
    ) -> Result<()> {
        let url = format!("{}/api/v1/messages/{message_id}/pin", self.base);
        let res = self
            .http
            .put(url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(transport_err)?;
        Self::check_empty(res).await
    }

    async fn unpin_message(
        &self,
        token: &str,
        _conversation_id: &str,
        message_id: &str,
    ) -> Result<()> {
        let url = format!("{}/api/v1/messages/{message_id}/pin", self.base);
        let res = self
            .http
            .delete(url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(transport_err)?;
        Self::check_empty(res).await
    }

    async fn pinned_messages(&self, token: &str, conversation_id: &str) -> Result<Vec<Message>> {
        let url = format!("{}/api/v1/conversations/{conversation_id}/pins", self.base);
        let res = self
            .http
            .get(url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(transport_err)?;
        if res.status().is_success() {
            res.json::<Vec<Message>>().await.map_err(transport_err)
        } else {
            Err(parse_error(res).await)
        }
    }

    async fn edit_message(&self, token: &str, message_id: &str, body: &str) -> Result<String> {
        let url = format!("{}/api/v1/messages/{message_id}", self.base);
        let res = self
            .http
            .patch(url)
            .bearer_auth(token)
            .json(&serde_json::json!({ "body": body }))
            .send()
            .await
            .map_err(transport_err)?;
        if res.status().is_success() {
            let msg = res.json::<Message>().await.map_err(transport_err)?;
            Ok(msg.edited_at.unwrap_or_else(|| Utc::now().to_rfc3339()))
        } else {
            Err(parse_error(res).await)
        }
    }

    async fn delete_message(&self, token: &str, message_id: &str) -> Result<()> {
        let url = format!("{}/api/v1/messages/{message_id}", self.base);
        let res = self
            .http
            .delete(url)
            .bearer_auth(token)
            .send()
            .await
            .map_err(transport_err)?;
        Self::check_empty(res).await
    }
}

/// In-memory fake implementation for `VIETMEET_FAKE=1` and desktop unit tests.
#[derive(Clone, Default)]
pub struct FakeRichClient {
    state: Arc<Mutex<FakeRichState>>,
}

#[derive(Default)]
struct FakeRichState {
    /// `(message_id, emoji) -> set of user tokens`
    reactions: HashMap<(String, String), HashSet<String>>,
    /// `conversation_id -> ordered pinned message IDs`
    pins: HashMap<String, Vec<String>>,
}

#[async_trait]
impl RichChatClient for FakeRichClient {
    async fn add_reaction(&self, token: &str, message_id: &str, emoji: &str) -> Result<()> {
        if !REACTION_EMOJIS.contains(&emoji) {
            return Err(ApiError {
                code: codes::INVALID_REQUEST.to_owned(),
            });
        }
        let mut st = self.state.lock().unwrap();
        st.reactions
            .entry((message_id.to_owned(), emoji.to_owned()))
            .or_default()
            .insert(token.to_owned());
        Ok(())
    }

    async fn remove_reaction(&self, token: &str, message_id: &str, emoji: &str) -> Result<()> {
        let mut st = self.state.lock().unwrap();
        if let Some(set) = st
            .reactions
            .get_mut(&(message_id.to_owned(), emoji.to_owned()))
        {
            set.remove(token);
        }
        Ok(())
    }

    async fn pin_message(
        &self,
        _token: &str,
        conversation_id: &str,
        message_id: &str,
    ) -> Result<()> {
        let mut st = self.state.lock().unwrap();
        let list = st.pins.entry(conversation_id.to_owned()).or_default();
        if list.iter().any(|id| id == message_id) {
            return Ok(());
        }
        if list.len() >= MAX_PINS_PER_CONVERSATION {
            return Err(ApiError {
                code: codes::LIMIT_REACHED.to_owned(),
            });
        }
        list.push(message_id.to_owned());
        Ok(())
    }

    async fn unpin_message(
        &self,
        _token: &str,
        conversation_id: &str,
        message_id: &str,
    ) -> Result<()> {
        let mut st = self.state.lock().unwrap();
        if let Some(list) = st.pins.get_mut(conversation_id) {
            list.retain(|id| id != message_id);
        }
        Ok(())
    }

    async fn pinned_messages(&self, _token: &str, _conversation_id: &str) -> Result<Vec<Message>> {
        Ok(Vec::new())
    }

    async fn edit_message(&self, _token: &str, _message_id: &str, body: &str) -> Result<String> {
        if body.trim().is_empty() {
            return Err(ApiError {
                code: codes::INVALID_REQUEST.to_owned(),
            });
        }
        Ok(Utc::now().to_rfc3339())
    }

    async fn delete_message(&self, _token: &str, _message_id: &str) -> Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_emoji_for_url_path() {
        assert_eq!(encode_path_segment("👍"), "%F0%9F%91%8D");
        assert_eq!(encode_path_segment("abc-1"), "abc-1");
    }

    #[tokio::test]
    async fn fake_enforces_20_pin_limit_and_idempotency() {
        let fake = FakeRichClient::default();
        for i in 0..MAX_PINS_PER_CONVERSATION {
            fake.pin_message("tok", "c1", &format!("m-{i}"))
                .await
                .unwrap();
        }
        // Pinning an already-pinned message is idempotent.
        fake.pin_message("tok", "c1", "m-0").await.unwrap();
        // 21st distinct pin returns limit_reached.
        let err = fake.pin_message("tok", "c1", "m-extra").await.unwrap_err();
        assert_eq!(err.code, codes::LIMIT_REACHED);
        // Unpinning one frees a slot.
        fake.unpin_message("tok", "c1", "m-0").await.unwrap();
        fake.pin_message("tok", "c1", "m-extra").await.unwrap();
    }
}

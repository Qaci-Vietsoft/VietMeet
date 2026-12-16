//! Thin `/api/v1` client trait and local in-memory fake for M1 desktop development.
//!
//! Matches `vietmeet_client::v1` (`vietmeet_core::v1`) wire types and design.md §3.1–3.2.
//! Switch to `vietmeet_client::V1Client` / `FakeV1Client` once Backend's PR lands.
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};

use tokio::sync::mpsc;
use vietmeet_client::v1::{
    CLOSE_SESSION_REVOKED, Conversation, ConversationEvent, ConversationKind, ConversationSummary,
    CreateConversation, DevSignIn, Event, MAX_GROUP_OTHERS, Message, MessagePreview, SendMessage,
    ServerEvent, Session, User, UserRef, codes,
};
use vietmeet_client::{ApiError, Result};

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Frame delivered by the `/api/v1/ws` transport.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SocketFrame {
    Event(ServerEvent),
    /// Socket closed with an optional WebSocket close code (e.g. 4401 on revoke).
    Closed(Option<u16>),
}

/// Receive-only handle for the `/api/v1/ws` socket. Dropping it closes the socket.
pub struct V1Socket {
    pub incoming: mpsc::Receiver<SocketFrame>,
}

/// Transport trait for MVP `/api/v1` chat & identity endpoints (M1).
pub trait V1Client: Send + Sync {
    fn dev_sign_in(&self, req: DevSignIn) -> BoxFuture<'_, Result<Session>>;
    fn logout(&self, token: &str) -> BoxFuture<'_, Result<()>>;
    fn me(&self, token: &str) -> BoxFuture<'_, Result<User>>;
    fn list_users(
        &self,
        token: &str,
        query: &str,
        limit: Option<u32>,
    ) -> BoxFuture<'_, Result<Vec<User>>>;
    fn list_conversations(&self, token: &str) -> BoxFuture<'_, Result<Vec<ConversationSummary>>>;
    fn create_conversation(
        &self,
        token: &str,
        req: CreateConversation,
    ) -> BoxFuture<'_, Result<Conversation>>;
    fn get_conversation(&self, token: &str, id: &str) -> BoxFuture<'_, Result<Conversation>>;
    fn events(
        &self,
        token: &str,
        conversation_id: &str,
        after: u64,
        limit: Option<u32>,
    ) -> BoxFuture<'_, Result<Vec<Event>>>;
    fn messages(
        &self,
        token: &str,
        conversation_id: &str,
        before: Option<u64>,
        limit: Option<u32>,
    ) -> BoxFuture<'_, Result<Vec<Message>>>;
    fn send_message(
        &self,
        token: &str,
        conversation_id: &str,
        req: SendMessage,
    ) -> BoxFuture<'_, Result<Message>>;
    fn mark_read(&self, token: &str, conversation_id: &str, seq: u64) -> BoxFuture<'_, Result<()>>;
    fn connect_ws(&self, token: &str) -> BoxFuture<'_, Result<V1Socket>>;
}

fn api_err(code: &str) -> ApiError {
    ApiError {
        code: code.to_owned(),
    }
}

/// Fold Vietnamese diacritics (including đ/Đ) to ASCII lowercase for local search.
pub fn fold_vietnamese(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        let mapped = match ch {
            'á' | 'à' | 'ả' | 'ã' | 'ạ' | 'ă' | 'ắ' | 'ằ' | 'ẳ' | 'ẵ' | 'ặ' | 'â' | 'ấ' | 'ầ'
            | 'ẩ' | 'ẫ' | 'ậ' | 'Á' | 'À' | 'Ả' | 'Ã' | 'Ạ' | 'Ă' | 'Ắ' | 'Ằ' | 'Ẳ' | 'Ẵ' | 'Ặ'
            | 'Â' | 'Ấ' | 'Ầ' | 'Ẩ' | 'Ẫ' | 'Ậ' => 'a',
            'é' | 'è' | 'ẻ' | 'ẽ' | 'ẹ' | 'ê' | 'ế' | 'ề' | 'ể' | 'ễ' | 'ệ' | 'É' | 'È' | 'Ẻ'
            | 'Ẽ' | 'Ẹ' | 'Ê' | 'Ế' | 'Ề' | 'Ể' | 'Ễ' | 'Ệ' => 'e',
            'í' | 'ì' | 'ỉ' | 'ĩ' | 'ị' | 'Í' | 'Ì' | 'Ỉ' | 'Ĩ' | 'Ị' => 'i',
            'ó' | 'ò' | 'ỏ' | 'õ' | 'ọ' | 'ô' | 'ố' | 'ồ' | 'ổ' | 'ỗ' | 'ộ' | 'ơ' | 'ớ' | 'ờ'
            | 'ở' | 'ỡ' | 'ợ' | 'Ó' | 'Ò' | 'Ỏ' | 'Õ' | 'Ọ' | 'Ô' | 'Ố' | 'Ồ' | 'Ổ' | 'Ỗ' | 'Ộ'
            | 'Ơ' | 'Ớ' | 'Ờ' | 'Ở' | 'Ỡ' | 'Ợ' => 'o',
            'ú' | 'ù' | 'ủ' | 'ũ' | 'ụ' | 'ư' | 'ứ' | 'ừ' | 'ử' | 'ữ' | 'ự' | 'Ú' | 'Ù' | 'Ủ'
            | 'Ũ' | 'Ụ' | 'Ư' | 'Ứ' | 'Ừ' | 'Ử' | 'Ữ' | 'Ự' => 'u',
            'ý' | 'ỳ' | 'ỷ' | 'ỹ' | 'ỵ' | 'Ý' | 'Ỳ' | 'Ỷ' | 'Ỹ' | 'Ỵ' => 'y',
            'đ' | 'Đ' => 'd',
            other => {
                for lc in other.to_lowercase() {
                    out.push(lc);
                }
                continue;
            }
        };
        out.push(mapped);
    }
    out
}

fn user_ref(user: &User) -> UserRef {
    UserRef {
        id: user.id.clone(),
        display_name: user.display_name.clone(),
    }
}

fn preview_from(message: &Message) -> MessagePreview {
    let excerpt = if message.deleted {
        String::new()
    } else {
        message.body.chars().take(120).collect()
    };
    MessagePreview {
        message_id: message.id.clone(),
        author: message.author.clone(),
        excerpt,
        deleted: message.deleted,
        created_at: message.created_at.clone(),
    }
}

struct StoredConversation {
    id: String,
    kind: ConversationKind,
    title: Option<String>,
    direct_key: Option<(String, String)>,
    member_ids: Vec<String>,
    read_seqs: HashMap<String, u64>,
    last_seq: u64,
    events: Vec<Event>,
    messages: Vec<Message>,
    /// `(author_id, client_id) -> message_id` for idempotent sends.
    idempotency: HashMap<(String, String), String>,
}

impl StoredConversation {
    fn summary_for(&self, user_id: &str) -> ConversationSummary {
        ConversationSummary {
            id: self.id.clone(),
            kind: self.kind,
            title: self.title.clone(),
            member_count: self.member_ids.len() as u32,
            last_seq: self.last_seq,
            read_seq: self.read_seqs.get(user_id).copied().unwrap_or(0),
            last_message: self.messages.last().map(preview_from),
            muted: false,
        }
    }
}

struct FakeState {
    users: HashMap<String, User>,
    sessions: HashMap<String, String>,
    conversations: HashMap<String, StoredConversation>,
    /// Active sockets per user_id: `(token, sender)`.
    sockets: HashMap<String, Vec<(String, mpsc::Sender<SocketFrame>)>>,
    /// Test hooks.
    fail_send_code: Option<String>,
    events_page_cap: Option<usize>,
    /// Frames to inject right after `Hello` on the next `connect_ws`.
    pending_ws_frames: Vec<SocketFrame>,
    /// Delay before `list_conversations` returns (for buffering tests).
    list_conversations_delay_ms: u64,
}

/// In-memory fake implementing [`V1Client`] with Vietnamese org fixtures.
pub struct FakeV1Client {
    state: Arc<Mutex<FakeState>>,
    next_id: AtomicU64,
}

impl Default for FakeV1Client {
    fn default() -> Self {
        Self::new()
    }
}

impl FakeV1Client {
    pub fn new() -> Self {
        let mut users = HashMap::new();
        for (id, name, email, admin) in [
            (
                "00000000-0000-4000-8000-000000000001",
                "Trần Thị Linh",
                "linh@vietsoft.vn",
                false,
            ),
            (
                "00000000-0000-4000-8000-000000000002",
                "Lê Minh Quân",
                "quan@vietsoft.vn",
                false,
            ),
            (
                "00000000-0000-4000-8000-000000000003",
                "Phạm Thu Hà",
                "ha@vietsoft.vn",
                true,
            ),
        ] {
            users.insert(
                id.to_owned(),
                User {
                    id: id.to_owned(),
                    display_name: name.to_owned(),
                    email: email.to_owned(),
                    is_admin: admin,
                },
            );
        }
        Self {
            state: Arc::new(Mutex::new(FakeState {
                users,
                sessions: HashMap::new(),
                conversations: HashMap::new(),
                sockets: HashMap::new(),
                fail_send_code: None,
                events_page_cap: None,
                pending_ws_frames: Vec::new(),
                list_conversations_delay_ms: 0,
            })),
            next_id: AtomicU64::new(100),
        }
    }

    fn alloc_id(&self, prefix: &str) -> String {
        let n = self.next_id.fetch_add(1, Ordering::Relaxed);
        format!("{prefix}-{n:04}")
    }

    fn seed_conversations_for(&self, state: &mut FakeState, user: &User) {
        let has_any = state
            .conversations
            .values()
            .any(|c| c.member_ids.iter().any(|id| id == &user.id));
        if has_any {
            return;
        }
        let linh = state
            .users
            .get("00000000-0000-4000-8000-000000000001")
            .cloned();
        let quan = state
            .users
            .get("00000000-0000-4000-8000-000000000002")
            .cloned();
        let ha = state
            .users
            .get("00000000-0000-4000-8000-000000000003")
            .cloned();

        if let Some(linh) = linh {
            let direct_id = self.alloc_id("conv-direct");
            let mut key = [user.id.clone(), linh.id.clone()];
            key.sort();
            let msg1 = Message {
                id: self.alloc_id("msg"),
                conversation_id: direct_id.clone(),
                seq: 1,
                client_id: "seed-1".into(),
                author: user_ref(&linh),
                body: "Chào bạn! Hôm nay họp dự án lúc 14 giờ nhé.".into(),
                reply_to: None,
                thread_root_id: None,
                mentions: vec![],
                reactions: vec![],
                pinned: false,
                attachments: vec![],
                announcement_headline: None,
                replies_locked: false,
                edited_at: None,
                deleted: false,
                created_at: "2026-12-16T02:00:00Z".into(),
            };
            let ev1 = Event {
                seq: 1,
                event: ConversationEvent::MessageCreated {
                    message: Box::new(msg1.clone()),
                },
            };
            state.conversations.insert(
                direct_id.clone(),
                StoredConversation {
                    id: direct_id,
                    kind: ConversationKind::Direct,
                    title: None,
                    direct_key: Some((key[0].clone(), key[1].clone())),
                    member_ids: vec![user.id.clone(), linh.id.clone()],
                    read_seqs: HashMap::new(),
                    last_seq: 1,
                    events: vec![ev1],
                    messages: vec![msg1],
                    idempotency: HashMap::new(),
                },
            );

            if let (Some(quan), Some(ha)) = (quan, ha) {
                let group_id = self.alloc_id("conv-group");
                let msg2 = Message {
                    id: self.alloc_id("msg"),
                    conversation_id: group_id.clone(),
                    seq: 1,
                    client_id: "seed-2".into(),
                    author: user_ref(&quan),
                    body: "Mọi người xem lại kế hoạch M1 giúp mình nhé.".into(),
                    reply_to: None,
                    thread_root_id: None,
                    mentions: vec![],
                    reactions: vec![],
                    pinned: false,
                    attachments: vec![],
                    announcement_headline: None,
                    replies_locked: false,
                    edited_at: None,
                    deleted: false,
                    created_at: "2026-12-16T01:30:00Z".into(),
                };
                let ev2 = Event {
                    seq: 1,
                    event: ConversationEvent::MessageCreated {
                        message: Box::new(msg2.clone()),
                    },
                };
                state.conversations.insert(
                    group_id.clone(),
                    StoredConversation {
                        id: group_id,
                        kind: ConversationKind::Group,
                        title: Some("Dự án Sen".into()),
                        direct_key: None,
                        member_ids: vec![user.id.clone(), linh.id, quan.id, ha.id],
                        read_seqs: HashMap::from([(user.id.clone(), 1)]),
                        last_seq: 1,
                        events: vec![ev2],
                        messages: vec![msg2],
                        idempotency: HashMap::new(),
                    },
                );
            }
        }
    }

    fn auth(state: &FakeState, token: &str) -> Result<User> {
        let user_id = state
            .sessions
            .get(token)
            .ok_or_else(|| api_err(codes::INVALID_TOKEN))?;
        state
            .users
            .get(user_id)
            .cloned()
            .ok_or_else(|| api_err(codes::INVALID_TOKEN))
    }

    fn broadcast(state: &mut FakeState, member_ids: &[String], event: ServerEvent) {
        for uid in member_ids {
            if let Some(list) = state.sockets.get_mut(uid) {
                list.retain(|(_, tx)| tx.try_send(SocketFrame::Event(event.clone())).is_ok());
            }
        }
    }

    /// Test helper: commit a message from `author_id` into `conversation_id`,
    /// optionally broadcasting it on active sockets.
    pub fn inject_message(
        &self,
        conversation_id: &str,
        author_id: &str,
        body: &str,
        broadcast: bool,
    ) -> Message {
        let msg_id = self.alloc_id("msg");
        let mut state = self.state.lock().unwrap();
        let author = state
            .users
            .get(author_id)
            .cloned()
            .expect("author exists in fake");
        let conv = state
            .conversations
            .get_mut(conversation_id)
            .expect("conversation exists in fake");
        conv.last_seq += 1;
        let seq = conv.last_seq;
        let message = Message {
            id: msg_id,
            conversation_id: conversation_id.to_owned(),
            seq,
            client_id: format!("inject-{seq}"),
            author: user_ref(&author),
            body: body.to_owned(),
            reply_to: None,
            thread_root_id: None,
            mentions: vec![],
            reactions: vec![],
            pinned: false,
            attachments: vec![],
            announcement_headline: None,
            replies_locked: false,
            edited_at: None,
            deleted: false,
            created_at: format!("2026-12-16T03:00:{:02}Z", seq % 60),
        };
        let event = ConversationEvent::MessageCreated {
            message: Box::new(message.clone()),
        };
        conv.events.push(Event {
            seq,
            event: event.clone(),
        });
        conv.messages.push(message.clone());
        let members = conv.member_ids.clone();
        if broadcast {
            Self::broadcast(
                &mut state,
                &members,
                ServerEvent::ConversationEvent {
                    conversation_id: conversation_id.to_owned(),
                    seq,
                    event,
                },
            );
        }
        message
    }

    /// Test helper: push a raw `ServerEvent` onto every active socket of `user_id`.
    pub fn push_socket_event(&self, user_id: &str, event: ServerEvent) {
        let mut state = self.state.lock().unwrap();
        if let Some(list) = state.sockets.get_mut(user_id) {
            list.retain(|(_, tx)| tx.try_send(SocketFrame::Event(event.clone())).is_ok());
        }
    }

    /// Test helper: enqueue frames to be delivered immediately after `Hello` on the next `connect_ws`.
    pub fn queue_frames_after_hello(&self, frames: Vec<SocketFrame>) {
        self.state.lock().unwrap().pending_ws_frames = frames;
    }

    /// Test helper: delay `list_conversations` so WS frames arrive during catch-up.
    pub fn set_list_conversations_delay_ms(&self, ms: u64) {
        self.state.lock().unwrap().list_conversations_delay_ms = ms;
    }

    /// Test helper: cap `events` page size to verify paginated catch-up.
    pub fn set_events_page_cap(&self, cap: Option<usize>) {
        self.state.lock().unwrap().events_page_cap = cap;
    }

    /// Test helper: force `send_message` to fail with a specific error code.
    pub fn set_fail_send_code(&self, code: Option<&str>) {
        self.state.lock().unwrap().fail_send_code = code.map(str::to_owned);
    }

    /// Test helper: drop all active sockets (simulating API restart / network drop).
    pub fn disconnect_all(&self) {
        let mut state = self.state.lock().unwrap();
        for list in state.sockets.values_mut() {
            for (_, tx) in list.drain(..) {
                let _ = tx.try_send(SocketFrame::Closed(None));
            }
        }
    }
}

impl V1Client for FakeV1Client {
    fn dev_sign_in(&self, req: DevSignIn) -> BoxFuture<'_, Result<Session>> {
        Box::pin(async move {
            let name = req.display_name.trim();
            let email = req.email.trim().to_lowercase();
            if name.is_empty()
                || !email.contains('@')
                || email.starts_with('@')
                || email.ends_with('@')
            {
                return Err(api_err(codes::INVALID_REQUEST));
            }
            let mut state = self.state.lock().unwrap();
            let existing = state
                .users
                .values()
                .find(|u| u.email.eq_ignore_ascii_case(&email))
                .cloned();
            let user = if let Some(mut u) = existing {
                u.display_name = name.to_owned();
                state.users.insert(u.id.clone(), u.clone());
                u
            } else {
                let id = self.alloc_id("user");
                let u = User {
                    id: id.clone(),
                    display_name: name.to_owned(),
                    email,
                    is_admin: false,
                };
                state.users.insert(id, u.clone());
                u
            };
            self.seed_conversations_for(&mut state, &user);
            let token = self.alloc_id("tok");
            state.sessions.insert(token.clone(), user.id.clone());
            Ok(Session { token, user })
        })
    }

    fn logout(&self, token: &str) -> BoxFuture<'_, Result<()>> {
        let token = token.to_owned();
        Box::pin(async move {
            let mut state = self.state.lock().unwrap();
            if let Some(uid) = state.sessions.remove(&token)
                && let Some(list) = state.sockets.get_mut(&uid)
            {
                list.retain(|(t, tx)| {
                    if *t == token {
                        let _ = tx.try_send(SocketFrame::Closed(Some(CLOSE_SESSION_REVOKED)));
                        false
                    } else {
                        true
                    }
                });
            }
            Ok(())
        })
    }

    fn me(&self, token: &str) -> BoxFuture<'_, Result<User>> {
        let token = token.to_owned();
        Box::pin(async move {
            let state = self.state.lock().unwrap();
            Self::auth(&state, &token)
        })
    }

    fn list_users(
        &self,
        token: &str,
        query: &str,
        limit: Option<u32>,
    ) -> BoxFuture<'_, Result<Vec<User>>> {
        let token = token.to_owned();
        let query = fold_vietnamese(query.trim());
        Box::pin(async move {
            let state = self.state.lock().unwrap();
            let _me = Self::auth(&state, &token)?;
            let mut users: Vec<User> = state
                .users
                .values()
                .filter(|u| {
                    query.is_empty()
                        || fold_vietnamese(&u.display_name).contains(&query)
                        || fold_vietnamese(&u.email).contains(&query)
                })
                .cloned()
                .collect();
            users.sort_by(|a, b| a.display_name.cmp(&b.display_name));
            let lim = limit.unwrap_or(50).min(200) as usize;
            users.truncate(lim);
            Ok(users)
        })
    }

    fn list_conversations(&self, token: &str) -> BoxFuture<'_, Result<Vec<ConversationSummary>>> {
        let token = token.to_owned();
        Box::pin(async move {
            let delay_ms = self.state.lock().unwrap().list_conversations_delay_ms;
            if delay_ms > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(delay_ms)).await;
            }
            let state = self.state.lock().unwrap();
            let me = Self::auth(&state, &token)?;
            let mut list: Vec<ConversationSummary> = state
                .conversations
                .values()
                .filter(|c| c.member_ids.iter().any(|id| id == &me.id))
                .map(|c| c.summary_for(&me.id))
                .collect();
            list.sort_by(|a, b| {
                let ta = a.last_message.as_ref().map(|m| m.created_at.as_str());
                let tb = b.last_message.as_ref().map(|m| m.created_at.as_str());
                tb.cmp(&ta).then_with(|| b.last_seq.cmp(&a.last_seq))
            });
            Ok(list)
        })
    }

    fn create_conversation(
        &self,
        token: &str,
        req: CreateConversation,
    ) -> BoxFuture<'_, Result<Conversation>> {
        let token = token.to_owned();
        Box::pin(async move {
            let mut state = self.state.lock().unwrap();
            let me = Self::auth(&state, &token)?;
            let mut others: Vec<String> = req
                .member_ids
                .into_iter()
                .filter(|id| id != &me.id)
                .collect();
            others.sort();
            others.dedup();

            for uid in &others {
                if !state.users.contains_key(uid) {
                    return Err(api_err(codes::USER_NOT_FOUND));
                }
            }

            match req.kind {
                ConversationKind::Direct => {
                    if others.len() != 1 {
                        return Err(api_err(codes::INVALID_REQUEST));
                    }
                    let mut key = [me.id.clone(), others[0].clone()];
                    key.sort();
                    let pair = (key[0].clone(), key[1].clone());
                    if let Some(existing) = state
                        .conversations
                        .values()
                        .find(|c| c.direct_key.as_ref() == Some(&pair))
                    {
                        let members = existing
                            .member_ids
                            .iter()
                            .filter_map(|id| state.users.get(id).cloned())
                            .collect();
                        return Ok(Conversation {
                            summary: existing.summary_for(&me.id),
                            members,
                        });
                    }
                    let id = self.alloc_id("conv-direct");
                    let member_ids = vec![me.id.clone(), others[0].clone()];
                    let stored = StoredConversation {
                        id: id.clone(),
                        kind: ConversationKind::Direct,
                        title: None,
                        direct_key: Some(pair),
                        member_ids: member_ids.clone(),
                        read_seqs: HashMap::new(),
                        last_seq: 0,
                        events: vec![],
                        messages: vec![],
                        idempotency: HashMap::new(),
                    };
                    let summary = stored.summary_for(&me.id);
                    state.conversations.insert(id, stored);
                    Self::broadcast(
                        &mut state,
                        &member_ids,
                        ServerEvent::ConversationUpserted {
                            conversation: summary.clone(),
                        },
                    );
                    let members = member_ids
                        .iter()
                        .filter_map(|id| state.users.get(id).cloned())
                        .collect();
                    Ok(Conversation { summary, members })
                }
                ConversationKind::Group => {
                    if others.len() < 2 {
                        return Err(api_err(codes::INVALID_REQUEST));
                    }
                    if others.len() > MAX_GROUP_OTHERS {
                        return Err(api_err(codes::LIMIT_REACHED));
                    }
                    let id = self.alloc_id("conv-group");
                    let mut member_ids = vec![me.id.clone()];
                    member_ids.extend(others);
                    let title = req
                        .title
                        .map(|t| t.trim().to_owned())
                        .filter(|t| !t.is_empty());
                    let stored = StoredConversation {
                        id: id.clone(),
                        kind: ConversationKind::Group,
                        title,
                        direct_key: None,
                        member_ids: member_ids.clone(),
                        read_seqs: HashMap::new(),
                        last_seq: 0,
                        events: vec![],
                        messages: vec![],
                        idempotency: HashMap::new(),
                    };
                    let summary = stored.summary_for(&me.id);
                    state.conversations.insert(id, stored);
                    Self::broadcast(
                        &mut state,
                        &member_ids,
                        ServerEvent::ConversationUpserted {
                            conversation: summary.clone(),
                        },
                    );
                    let members = member_ids
                        .iter()
                        .filter_map(|id| state.users.get(id).cloned())
                        .collect();
                    Ok(Conversation { summary, members })
                }
                _ => Err(api_err(codes::INVALID_REQUEST)),
            }
        })
    }

    fn get_conversation(&self, token: &str, id: &str) -> BoxFuture<'_, Result<Conversation>> {
        let token = token.to_owned();
        let id = id.to_owned();
        Box::pin(async move {
            let state = self.state.lock().unwrap();
            let me = Self::auth(&state, &token)?;
            let conv = state
                .conversations
                .get(&id)
                .filter(|c| c.member_ids.iter().any(|m| m == &me.id))
                .ok_or_else(|| api_err(codes::CONVERSATION_NOT_FOUND))?;
            let members = conv
                .member_ids
                .iter()
                .filter_map(|uid| state.users.get(uid).cloned())
                .collect();
            Ok(Conversation {
                summary: conv.summary_for(&me.id),
                members,
            })
        })
    }

    fn events(
        &self,
        token: &str,
        conversation_id: &str,
        after: u64,
        limit: Option<u32>,
    ) -> BoxFuture<'_, Result<Vec<Event>>> {
        let token = token.to_owned();
        let conversation_id = conversation_id.to_owned();
        Box::pin(async move {
            let state = self.state.lock().unwrap();
            let me = Self::auth(&state, &token)?;
            let conv = state
                .conversations
                .get(&conversation_id)
                .filter(|c| c.member_ids.iter().any(|m| m == &me.id))
                .ok_or_else(|| api_err(codes::CONVERSATION_NOT_FOUND))?;
            let mut lim = limit.unwrap_or(50).min(200) as usize;
            if let Some(cap) = state.events_page_cap {
                lim = lim.min(cap);
            }
            let out: Vec<Event> = conv
                .events
                .iter()
                .filter(|e| e.seq > after)
                .take(lim)
                .cloned()
                .collect();
            Ok(out)
        })
    }

    fn messages(
        &self,
        token: &str,
        conversation_id: &str,
        before: Option<u64>,
        limit: Option<u32>,
    ) -> BoxFuture<'_, Result<Vec<Message>>> {
        let token = token.to_owned();
        let conversation_id = conversation_id.to_owned();
        Box::pin(async move {
            let state = self.state.lock().unwrap();
            let me = Self::auth(&state, &token)?;
            let conv = state
                .conversations
                .get(&conversation_id)
                .filter(|c| c.member_ids.iter().any(|m| m == &me.id))
                .ok_or_else(|| api_err(codes::CONVERSATION_NOT_FOUND))?;
            let lim = limit.unwrap_or(50).min(200) as usize;
            let out: Vec<Message> = conv
                .messages
                .iter()
                .rev()
                .filter(|m| before.is_none_or(|b| m.seq < b))
                .take(lim)
                .cloned()
                .collect();
            Ok(out)
        })
    }

    fn send_message(
        &self,
        token: &str,
        conversation_id: &str,
        req: SendMessage,
    ) -> BoxFuture<'_, Result<Message>> {
        let token = token.to_owned();
        let conversation_id = conversation_id.to_owned();
        Box::pin(async move {
            if !req.is_valid() {
                return Err(api_err(codes::INVALID_REQUEST));
            }
            let msg_id = self.alloc_id("msg");
            let mut state = self.state.lock().unwrap();
            let me = Self::auth(&state, &token)?;
            if let Some(code) = &state.fail_send_code {
                return Err(api_err(code));
            }
            let conv = state
                .conversations
                .get_mut(&conversation_id)
                .filter(|c| c.member_ids.iter().any(|m| m == &me.id))
                .ok_or_else(|| api_err(codes::CONVERSATION_NOT_FOUND))?;

            let idem_key = (me.id.clone(), req.client_id.clone());
            if let Some(existing_id) = conv.idempotency.get(&idem_key)
                && let Some(msg) = conv.messages.iter().find(|m| &m.id == existing_id)
            {
                return Ok(msg.clone());
            }

            conv.last_seq += 1;
            let seq = conv.last_seq;
            let message = Message {
                id: msg_id.clone(),
                conversation_id: conversation_id.clone(),
                seq,
                client_id: req.client_id,
                author: user_ref(&me),
                body: req.body,
                reply_to: None,
                thread_root_id: req.thread_root_id,
                mentions: vec![],
                reactions: vec![],
                pinned: false,
                attachments: vec![],
                announcement_headline: req.announcement_headline,
                replies_locked: false,
                edited_at: None,
                deleted: false,
                created_at: format!("2026-12-16T04:00:{:02}Z", seq % 60),
            };
            let event = ConversationEvent::MessageCreated {
                message: Box::new(message.clone()),
            };
            conv.events.push(Event {
                seq,
                event: event.clone(),
            });
            conv.messages.push(message.clone());
            conv.idempotency.insert(idem_key, msg_id);
            conv.read_seqs
                .entry(me.id.clone())
                .and_modify(|r| *r = (*r).max(seq))
                .or_insert(seq);
            let members = conv.member_ids.clone();
            Self::broadcast(
                &mut state,
                &members,
                ServerEvent::ConversationEvent {
                    conversation_id,
                    seq,
                    event,
                },
            );
            Ok(message)
        })
    }

    fn mark_read(&self, token: &str, conversation_id: &str, seq: u64) -> BoxFuture<'_, Result<()>> {
        let token = token.to_owned();
        let conversation_id = conversation_id.to_owned();
        Box::pin(async move {
            let mut state = self.state.lock().unwrap();
            let me = Self::auth(&state, &token)?;
            let conv = state
                .conversations
                .get_mut(&conversation_id)
                .filter(|c| c.member_ids.iter().any(|m| m == &me.id))
                .ok_or_else(|| api_err(codes::CONVERSATION_NOT_FOUND))?;
            let entry = conv.read_seqs.entry(me.id.clone()).or_insert(0);
            if seq > *entry {
                *entry = seq;
                let new_seq = *entry;
                let me_id = vec![me.id];
                Self::broadcast(
                    &mut state,
                    &me_id,
                    ServerEvent::ReadUpdated {
                        conversation_id,
                        read_seq: new_seq,
                    },
                );
            }
            Ok(())
        })
    }

    fn connect_ws(&self, token: &str) -> BoxFuture<'_, Result<V1Socket>> {
        let token = token.to_owned();
        Box::pin(async move {
            let mut state = self.state.lock().unwrap();
            let me = Self::auth(&state, &token)?;
            let (tx, rx) = mpsc::channel(128);
            let _ = tx.try_send(SocketFrame::Event(ServerEvent::Hello { user: me.clone() }));
            let queued = std::mem::take(&mut state.pending_ws_frames);
            for frame in queued {
                let _ = tx.try_send(frame);
            }
            state.sockets.entry(me.id).or_default().push((token, tx));
            Ok(V1Socket { incoming: rx })
        })
    }
}

//! In-memory chat store and sync engine implementing design.md §3.1.
//!
//! SQLite persistence replaces the in-memory store in M3; the sync algorithm
//! (connect → wait `hello` → buffer WS events → `GET /conversations` → paginated
//! `GET /events?after=<cursor>` catch-up → drain buffer dropping `seq <= cursor`
//! → gap detection on live events → FIFO outbox flush → exponential backoff with
//! jitter) stays the same.
use std::collections::HashMap;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::{runtime::Handle, sync::mpsc, task::JoinHandle};
use vietmeet_client::v1::{
    CLOSE_SESSION_REVOKED, Conversation, ConversationEvent, ConversationKind, ConversationSummary,
    Event, Message, MessagePreview, SendMessage, ServerEvent, User, codes,
};

use crate::media::session::Repaint;
use crate::v1_client::{SocketFrame, V1Client};

/// Page size used for `GET /conversations/{id}/events?after=<cursor>`.
const EVENTS_PAGE_LIMIT: u32 = 200;

/// Status of an unsent or failed local message in the conversation view.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PendingState {
    Pending,
    Failed { code: String, reason: &'static str },
}

/// A message queued locally by the current user, before server confirmation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingMessage {
    pub client_id: String,
    pub body: String,
    pub state: PendingState,
}

/// Connection state of the `/api/v1/ws` sync session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncStatus {
    Connecting,
    Online,
    Reconnecting,
    SessionRevoked,
}

/// Result of attempting to apply one live `ConversationEvent` at `seq`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApplyOutcome {
    Applied,
    Duplicate,
    /// Received `seq > cursor + 1`; caller must catch up from `after`.
    Gap {
        after: u64,
    },
}

/// Per-conversation in-memory state.
#[derive(Debug, Clone)]
pub struct ConversationState {
    pub summary: ConversationSummary,
    pub members: Vec<User>,
    /// Committed messages in ascending `seq` order.
    pub messages: Vec<Message>,
    /// Highest applied `ConversationEvent.seq`.
    pub cursor: u64,
    /// Locally queued or failed sends in FIFO order.
    pub pending: Vec<PendingMessage>,
}

impl ConversationState {
    fn from_summary(summary: ConversationSummary) -> Self {
        Self {
            summary,
            members: Vec::new(),
            messages: Vec::new(),
            cursor: 0,
            pending: Vec::new(),
        }
    }

    pub fn unread_count(&self) -> u64 {
        self.summary.last_seq.saturating_sub(self.summary.read_seq)
    }

    pub fn display_title(&self, me_id: &str) -> String {
        if let Some(title) = self.summary.title.as_deref()
            && !title.trim().is_empty()
        {
            return title.to_owned();
        }
        if self.summary.kind == ConversationKind::Direct
            && let Some(other) = self.members.iter().find(|u| u.id != me_id)
        {
            return other.display_name.clone();
        }
        if !self.members.is_empty() {
            let names: Vec<&str> = self
                .members
                .iter()
                .filter(|u| u.id != me_id)
                .map(|u| u.display_name.as_str())
                .take(4)
                .collect();
            if !names.is_empty() {
                return names.join(", ");
            }
        }
        if let Some(last) = &self.summary.last_message
            && last.author.id != me_id
        {
            return last.author.display_name.clone();
        }
        match self.summary.kind {
            ConversationKind::Direct => "Trò chuyện trực tiếp".into(),
            ConversationKind::Group => format!("Nhóm ({} thành viên)", self.summary.member_count),
            ConversationKind::Channel => "Kênh".into(),
            ConversationKind::Meeting => "Cuộc họp".into(),
        }
    }
}

/// Snapshot of all M1 chat state read by the UI thread.
#[derive(Debug, Clone)]
pub struct ChatStore {
    pub me: User,
    pub conversations: HashMap<String, ConversationState>,
    /// Conversation IDs ordered by most recent activity first.
    pub order: Vec<String>,
    pub status: SyncStatus,
}

impl ChatStore {
    pub fn new(me: User) -> Self {
        Self {
            me,
            conversations: HashMap::new(),
            order: Vec::new(),
            status: SyncStatus::Connecting,
        }
    }

    pub fn total_unread(&self) -> u64 {
        self.conversations.values().map(|c| c.unread_count()).sum()
    }

    /// Merge the list returned by `GET /conversations` and return IDs that need
    /// catch-up (`last_seq > local cursor`) plus IDs that need member details.
    pub fn apply_conversation_list(
        &mut self,
        list: Vec<ConversationSummary>,
    ) -> (Vec<(String, u64)>, Vec<String>) {
        let mut catchup = Vec::new();
        let mut need_detail = Vec::new();
        let mut seen = Vec::with_capacity(list.len());
        for summary in list {
            let id = summary.id.clone();
            seen.push(id.clone());
            let entry = self
                .conversations
                .entry(id.clone())
                .or_insert_with(|| ConversationState::from_summary(summary.clone()));
            let read_seq = entry.summary.read_seq.max(summary.read_seq);
            let last_seq = entry.summary.last_seq.max(summary.last_seq);
            entry.summary = ConversationSummary {
                read_seq,
                last_seq,
                ..summary
            };
            if entry.summary.last_seq > entry.cursor {
                catchup.push((id.clone(), entry.cursor));
            }
            if entry.members.is_empty() {
                need_detail.push(id);
            }
        }
        // Keep only conversations still returned by the server.
        self.conversations
            .retain(|id, _| seen.iter().any(|s| s == id));
        self.rebuild_order();
        (catchup, need_detail)
    }

    pub fn apply_conversation_detail(&mut self, conv: Conversation) {
        let id = conv.summary.id.clone();
        let entry = self
            .conversations
            .entry(id)
            .or_insert_with(|| ConversationState::from_summary(conv.summary.clone()));
        let read_seq = entry.summary.read_seq.max(conv.summary.read_seq);
        let last_seq = entry.summary.last_seq.max(conv.summary.last_seq);
        entry.summary = ConversationSummary {
            read_seq,
            last_seq,
            ..conv.summary
        };
        entry.members = conv.members;
        self.rebuild_order();
    }

    pub fn upsert_summary(&mut self, summary: ConversationSummary) -> (bool, bool) {
        let id = summary.id.clone();
        let entry = self
            .conversations
            .entry(id)
            .or_insert_with(|| ConversationState::from_summary(summary.clone()));
        let read_seq = entry.summary.read_seq.max(summary.read_seq);
        let last_seq = entry.summary.last_seq.max(summary.last_seq);
        entry.summary = ConversationSummary {
            read_seq,
            last_seq,
            ..summary
        };
        let need_catchup = entry.summary.last_seq > entry.cursor;
        let need_detail = entry.members.is_empty();
        self.rebuild_order();
        (need_catchup, need_detail)
    }

    pub fn remove_conversation(&mut self, conversation_id: &str) {
        self.conversations.remove(conversation_id);
        self.order.retain(|id| id != conversation_id);
    }

    pub fn update_read_seq(&mut self, conversation_id: &str, read_seq: u64) {
        if let Some(conv) = self.conversations.get_mut(conversation_id)
            && read_seq > conv.summary.read_seq
        {
            conv.summary.read_seq = read_seq;
        }
    }

    /// Apply a live `ConversationEvent` with gap detection:
    /// - `seq <= cursor` → `Duplicate` (dropped)
    /// - `seq > cursor + 1` → `Gap { after: cursor }` (caller must catch up)
    /// - `seq == cursor + 1` → applies and advances `cursor`
    pub fn apply_live_event(
        &mut self,
        conversation_id: &str,
        seq: u64,
        event: ConversationEvent,
    ) -> ApplyOutcome {
        let Some(conv) = self.conversations.get_mut(conversation_id) else {
            return ApplyOutcome::Gap { after: 0 };
        };
        if seq <= conv.cursor {
            return ApplyOutcome::Duplicate;
        }
        if seq > conv.cursor + 1 {
            return ApplyOutcome::Gap { after: conv.cursor };
        }
        apply_event_unchecked(conv, &self.me.id, seq, event);
        self.rebuild_order();
        ApplyOutcome::Applied
    }

    /// Apply a page of catch-up events from `GET /conversations/{id}/events`,
    /// ignoring any event with `seq <= cursor`.
    pub fn apply_catchup_events(&mut self, conversation_id: &str, events: Vec<Event>) -> u64 {
        let Some(conv) = self.conversations.get_mut(conversation_id) else {
            return 0;
        };
        for item in events {
            if item.seq <= conv.cursor {
                continue;
            }
            apply_event_unchecked(conv, &self.me.id, item.seq, item.event);
        }
        let cursor = conv.cursor;
        self.rebuild_order();
        cursor
    }

    pub fn enqueue_pending(&mut self, conversation_id: &str, client_id: String, body: String) {
        if let Some(conv) = self.conversations.get_mut(conversation_id) {
            conv.pending.push(PendingMessage {
                client_id,
                body,
                state: PendingState::Pending,
            });
        }
    }

    pub fn mark_send_succeeded(&mut self, conversation_id: &str, message: Message) {
        if let Some(conv) = self.conversations.get_mut(conversation_id) {
            conv.pending.retain(|p| p.client_id != message.client_id);
            if message.seq == conv.cursor + 1 {
                let seq = message.seq;
                apply_event_unchecked(
                    conv,
                    &self.me.id,
                    seq,
                    ConversationEvent::MessageCreated {
                        message: Box::new(message),
                    },
                );
            } else if !conv.messages.iter().any(|m| m.id == message.id) {
                insert_message_sorted(&mut conv.messages, message.clone());
                conv.summary.last_seq = conv.summary.last_seq.max(message.seq);
                conv.summary.read_seq = conv.summary.read_seq.max(message.seq);
                update_preview(conv);
            }
        }
        self.rebuild_order();
    }

    pub fn mark_send_failed(&mut self, conversation_id: &str, client_id: &str, code: String) {
        if let Some(conv) = self.conversations.get_mut(conversation_id)
            && let Some(item) = conv.pending.iter_mut().find(|p| p.client_id == client_id)
        {
            let reason = send_error_text(&code);
            item.state = PendingState::Failed { code, reason };
        }
    }

    pub fn retry_failed(&mut self, conversation_id: &str, client_id: &str) -> Option<String> {
        let conv = self.conversations.get_mut(conversation_id)?;
        let item = conv.pending.iter_mut().find(|p| p.client_id == client_id)?;
        item.state = PendingState::Pending;
        Some(item.body.clone())
    }

    pub fn remove_pending(&mut self, conversation_id: &str, client_id: &str) {
        if let Some(conv) = self.conversations.get_mut(conversation_id) {
            conv.pending.retain(|p| p.client_id != client_id);
        }
    }

    /// Collect all `Pending` items across conversations in FIFO order for outbox flush.
    pub fn pending_outbox(&self) -> Vec<(String, String, String)> {
        let mut out = Vec::new();
        for id in &self.order {
            if let Some(conv) = self.conversations.get(id) {
                for p in &conv.pending {
                    if p.state == PendingState::Pending {
                        out.push((id.clone(), p.client_id.clone(), p.body.clone()));
                    }
                }
            }
        }
        out
    }

    fn rebuild_order(&mut self) {
        let mut ids: Vec<String> = self.conversations.keys().cloned().collect();
        ids.sort_by(|a, b| {
            let ca = &self.conversations[a];
            let cb = &self.conversations[b];
            let ta = ca
                .summary
                .last_message
                .as_ref()
                .map(|m| m.created_at.as_str());
            let tb = cb
                .summary
                .last_message
                .as_ref()
                .map(|m| m.created_at.as_str());
            tb.cmp(&ta)
                .then_with(|| cb.summary.last_seq.cmp(&ca.summary.last_seq))
                .then_with(|| a.cmp(b))
        });
        self.order = ids;
    }
}

fn insert_message_sorted(messages: &mut Vec<Message>, msg: Message) {
    if let Some(existing) = messages.iter_mut().find(|m| m.id == msg.id) {
        *existing = msg;
        return;
    }
    let pos = messages.partition_point(|m| m.seq < msg.seq);
    messages.insert(pos, msg);
}

fn update_preview(conv: &mut ConversationState) {
    if let Some(last) = conv.messages.last() {
        conv.summary.last_message = Some(MessagePreview {
            message_id: last.id.clone(),
            author: last.author.clone(),
            excerpt: if last.deleted {
                String::new()
            } else {
                last.body.chars().take(120).collect()
            },
            deleted: last.deleted,
            created_at: last.created_at.clone(),
        });
    }
}

fn apply_event_unchecked(
    conv: &mut ConversationState,
    me_id: &str,
    seq: u64,
    event: ConversationEvent,
) {
    conv.cursor = conv.cursor.max(seq);
    conv.summary.last_seq = conv.summary.last_seq.max(seq);
    match event {
        ConversationEvent::MessageCreated { message } => {
            let msg = *message;
            if msg.author.id == me_id {
                conv.pending.retain(|p| p.client_id != msg.client_id);
                conv.summary.read_seq = conv.summary.read_seq.max(seq);
            }
            insert_message_sorted(&mut conv.messages, msg);
            update_preview(conv);
        }
        ConversationEvent::MessageEdited {
            message_id,
            body,
            edited_at,
        } => {
            if let Some(msg) = conv.messages.iter_mut().find(|m| m.id == message_id) {
                msg.body = body;
                msg.edited_at = Some(edited_at);
            }
            update_preview(conv);
        }
        ConversationEvent::MessageDeleted { message_id } => {
            if let Some(msg) = conv.messages.iter_mut().find(|m| m.id == message_id) {
                msg.body.clear();
                msg.deleted = true;
                msg.reactions.clear();
                msg.attachments.clear();
                msg.mentions.clear();
            }
            update_preview(conv);
        }
        ConversationEvent::MemberAdded { user } => {
            if !conv.members.iter().any(|m| m.id == user.id) {
                conv.members.push(user);
                conv.summary.member_count = conv.members.len() as u32;
            }
        }
        ConversationEvent::MemberRemoved { user_id } => {
            conv.members.retain(|m| m.id != user_id);
            conv.summary.member_count = conv.members.len() as u32;
        }
    }
}

pub fn send_error_text(code: &str) -> &'static str {
    match code {
        codes::FORBIDDEN | codes::CONVERSATION_NOT_FOUND => {
            "Bạn không còn quyền gửi tin trong cuộc trò chuyện này."
        }
        codes::INVALID_REQUEST => "Nội dung tin nhắn không hợp lệ.",
        codes::RATE_LIMITED => "Gửi quá nhanh. Hãy thử lại sau giây lát.",
        _ => "Không gửi được tin nhắn. Hãy thử lại.",
    }
}

/// Commands from the UI thread into [`SyncSession`].
enum SyncCommand {
    Send {
        conversation_id: String,
        client_id: String,
        body: String,
    },
    MarkRead {
        conversation_id: String,
        seq: u64,
    },
    ConversationCreated,
}

/// Live background sync session for a signed-in user.
pub struct SyncSession {
    store: Arc<Mutex<ChatStore>>,
    cmd_tx: mpsc::UnboundedSender<SyncCommand>,
    task: JoinHandle<()>,
    next_id: AtomicU64,
}

impl Drop for SyncSession {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl SyncSession {
    pub fn start(
        runtime: &Handle,
        client: Arc<dyn V1Client>,
        token: String,
        me: User,
        repaint: Repaint,
    ) -> Self {
        Self::start_with_backoff(
            runtime,
            client,
            token,
            me,
            repaint,
            BackoffConfig::default(),
        )
    }

    pub fn start_with_backoff(
        runtime: &Handle,
        client: Arc<dyn V1Client>,
        token: String,
        me: User,
        repaint: Repaint,
        backoff: BackoffConfig,
    ) -> Self {
        let store = Arc::new(Mutex::new(ChatStore::new(me)));
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let task = runtime.spawn(run_sync_loop(
            client,
            token,
            store.clone(),
            cmd_rx,
            repaint,
            backoff,
        ));
        Self {
            store,
            cmd_tx,
            task,
            next_id: AtomicU64::new(1),
        }
    }

    pub fn snapshot(&self) -> ChatStore {
        self.store.lock().unwrap().clone()
    }

    pub fn send(&self, conversation_id: &str, body: &str) -> Option<String> {
        let body = body.trim();
        if body.is_empty() {
            return None;
        }
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let client_id = format!("c-{nanos}-{}", self.next_id.fetch_add(1, Ordering::Relaxed));
        self.store.lock().unwrap().enqueue_pending(
            conversation_id,
            client_id.clone(),
            body.to_owned(),
        );
        let _ = self.cmd_tx.send(SyncCommand::Send {
            conversation_id: conversation_id.to_owned(),
            client_id: client_id.clone(),
            body: body.to_owned(),
        });
        Some(client_id)
    }

    pub fn retry(&self, conversation_id: &str, client_id: &str) {
        let body = self
            .store
            .lock()
            .unwrap()
            .retry_failed(conversation_id, client_id);
        if let Some(body) = body {
            let _ = self.cmd_tx.send(SyncCommand::Send {
                conversation_id: conversation_id.to_owned(),
                client_id: client_id.to_owned(),
                body,
            });
        }
    }

    pub fn remove_failed(&self, conversation_id: &str, client_id: &str) {
        self.store
            .lock()
            .unwrap()
            .remove_pending(conversation_id, client_id);
    }

    pub fn mark_read(&self, conversation_id: &str, seq: u64) {
        self.store
            .lock()
            .unwrap()
            .update_read_seq(conversation_id, seq);
        let _ = self.cmd_tx.send(SyncCommand::MarkRead {
            conversation_id: conversation_id.to_owned(),
            seq,
        });
    }

    pub fn register_conversation(&self, conv: Conversation) {
        self.store.lock().unwrap().apply_conversation_detail(conv);
        let _ = self.cmd_tx.send(SyncCommand::ConversationCreated);
    }
}

/// Reconnect backoff parameters (design.md §3.1: 1, 2, 4 … 30 s with jitter).
#[derive(Debug, Clone, Copy)]
pub struct BackoffConfig {
    pub initial: Duration,
    pub max: Duration,
    pub jitter_ms: u64,
}

impl Default for BackoffConfig {
    fn default() -> Self {
        Self {
            initial: Duration::from_secs(1),
            max: Duration::from_secs(30),
            jitter_ms: 400,
        }
    }
}

fn next_backoff(current: Duration, cfg: BackoffConfig, attempt: u64) -> Duration {
    let jitter = if cfg.jitter_ms > 0 {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .subsec_nanos() as u64;
        Duration::from_millis((nanos.wrapping_add(attempt * 131)) % cfg.jitter_ms)
    } else {
        Duration::ZERO
    };
    (current + jitter).min(cfg.max + Duration::from_millis(cfg.jitter_ms))
}

async fn catch_up_conversation(
    client: &Arc<dyn V1Client>,
    token: &str,
    store: &Arc<Mutex<ChatStore>>,
    conversation_id: &str,
    mut after: u64,
    repaint: &Repaint,
) {
    loop {
        match client
            .events(token, conversation_id, after, Some(EVENTS_PAGE_LIMIT))
            .await
        {
            Ok(page) if page.is_empty() => break,
            Ok(page) => {
                let last_seq = page.last().map(|e| e.seq).unwrap_or(after);
                let new_cursor = store
                    .lock()
                    .unwrap()
                    .apply_catchup_events(conversation_id, page);
                repaint();
                if last_seq <= after {
                    break;
                }
                after = new_cursor.max(last_seq);
            }
            Err(e) => {
                log::warn!("catch-up for {conversation_id} failed: {}", e.code);
                break;
            }
        }
    }
}

async fn send_one(
    client: &Arc<dyn V1Client>,
    token: &str,
    store: &Arc<Mutex<ChatStore>>,
    conversation_id: &str,
    client_id: &str,
    body: &str,
    repaint: &Repaint,
) {
    let req = SendMessage::new(client_id, body);
    match client.send_message(token, conversation_id, req).await {
        Ok(msg) => {
            store
                .lock()
                .unwrap()
                .mark_send_succeeded(conversation_id, msg);
            repaint();
        }
        Err(e) => {
            store
                .lock()
                .unwrap()
                .mark_send_failed(conversation_id, client_id, e.code);
            repaint();
        }
    }
}

async fn handle_server_event(
    client: &Arc<dyn V1Client>,
    token: &str,
    store: &Arc<Mutex<ChatStore>>,
    event: ServerEvent,
    repaint: &Repaint,
) {
    match event {
        ServerEvent::Hello { user } => {
            store.lock().unwrap().me = user;
        }
        ServerEvent::ConversationEvent {
            conversation_id,
            seq,
            event,
        } => {
            let outcome =
                store
                    .lock()
                    .unwrap()
                    .apply_live_event(&conversation_id, seq, event.clone());
            match outcome {
                ApplyOutcome::Applied => repaint(),
                ApplyOutcome::Duplicate => {}
                ApplyOutcome::Gap { after } => {
                    // Ensure the conversation exists locally if it is brand new.
                    if !store
                        .lock()
                        .unwrap()
                        .conversations
                        .contains_key(&conversation_id)
                        && let Ok(conv) = client.get_conversation(token, &conversation_id).await
                    {
                        store.lock().unwrap().apply_conversation_detail(conv);
                    }
                    catch_up_conversation(client, token, store, &conversation_id, after, repaint)
                        .await;
                    // Re-apply in case the live event was newer than the last catch-up page.
                    if store
                        .lock()
                        .unwrap()
                        .apply_live_event(&conversation_id, seq, event)
                        == ApplyOutcome::Applied
                    {
                        repaint();
                    }
                }
            }
        }
        ServerEvent::ConversationUpserted { conversation } => {
            let id = conversation.id.clone();
            let (need_catchup, need_detail) = store.lock().unwrap().upsert_summary(conversation);
            repaint();
            if need_detail && let Ok(conv) = client.get_conversation(token, &id).await {
                store.lock().unwrap().apply_conversation_detail(conv);
                repaint();
            }
            if need_catchup {
                let after = store
                    .lock()
                    .unwrap()
                    .conversations
                    .get(&id)
                    .map_or(0, |c| c.cursor);
                catch_up_conversation(client, token, store, &id, after, repaint).await;
            }
        }
        ServerEvent::ConversationRemoved { conversation_id } => {
            store.lock().unwrap().remove_conversation(&conversation_id);
            repaint();
        }
        ServerEvent::ReadUpdated {
            conversation_id,
            read_seq,
        } => {
            store
                .lock()
                .unwrap()
                .update_read_seq(&conversation_id, read_seq);
            repaint();
        }
        ServerEvent::Error { code } => {
            log::warn!("v1 socket server error: {code}");
        }
    }
}

async fn run_sync_loop(
    client: Arc<dyn V1Client>,
    token: String,
    store: Arc<Mutex<ChatStore>>,
    mut cmd_rx: mpsc::UnboundedReceiver<SyncCommand>,
    repaint: Repaint,
    backoff_cfg: BackoffConfig,
) {
    let mut delay = backoff_cfg.initial;
    let mut attempt: u64 = 0;

    loop {
        match client.connect_ws(&token).await {
            Ok(mut socket) => {
                // Step 1: Wait for `hello`.
                let mut got_hello = false;
                let mut revoked = false;
                while let Some(frame) = socket.incoming.recv().await {
                    match frame {
                        SocketFrame::Event(ServerEvent::Hello { user }) => {
                            store.lock().unwrap().me = user;
                            got_hello = true;
                            break;
                        }
                        SocketFrame::Closed(Some(code)) if code == CLOSE_SESSION_REVOKED => {
                            revoked = true;
                            break;
                        }
                        SocketFrame::Closed(_) => break,
                        SocketFrame::Event(_) => {}
                    }
                }
                if revoked {
                    store.lock().unwrap().status = SyncStatus::SessionRevoked;
                    repaint();
                    return;
                }
                if !got_hello {
                    store.lock().unwrap().status = SyncStatus::Reconnecting;
                    repaint();
                    attempt += 1;
                    tokio::time::sleep(next_backoff(delay, backoff_cfg, attempt)).await;
                    delay = (delay * 2).min(backoff_cfg.max);
                    continue;
                }

                // Step 2: Buffer incoming WS frames while fetching `/conversations` and catching up.
                let mut buffer: Vec<ServerEvent> = Vec::new();
                let mut ws_closed = false;
                let list_fut = client.list_conversations(&token);
                tokio::pin!(list_fut);
                let list_result = loop {
                    tokio::select! {
                        res = &mut list_fut => break res,
                        frame = socket.incoming.recv(), if !ws_closed => {
                            match frame {
                                Some(SocketFrame::Event(ev)) => buffer.push(ev),
                                Some(SocketFrame::Closed(Some(c))) if c == CLOSE_SESSION_REVOKED => {
                                    revoked = true;
                                    ws_closed = true;
                                }
                                Some(SocketFrame::Closed(_)) | None => {
                                    ws_closed = true;
                                }
                            }
                        }
                    }
                };
                if revoked {
                    store.lock().unwrap().status = SyncStatus::SessionRevoked;
                    repaint();
                    return;
                }

                let Ok(summaries) = list_result else {
                    if let Err(e) = list_result
                        && e.code == codes::INVALID_TOKEN
                    {
                        store.lock().unwrap().status = SyncStatus::SessionRevoked;
                        repaint();
                        return;
                    }
                    store.lock().unwrap().status = SyncStatus::Reconnecting;
                    repaint();
                    attempt += 1;
                    tokio::time::sleep(next_backoff(delay, backoff_cfg, attempt)).await;
                    delay = (delay * 2).min(backoff_cfg.max);
                    continue;
                };

                // Drain any WS frames already queued in the channel into the buffer.
                while let Ok(frame) = socket.incoming.try_recv() {
                    match frame {
                        SocketFrame::Event(ev) => buffer.push(ev),
                        SocketFrame::Closed(Some(c)) if c == CLOSE_SESSION_REVOKED => {
                            store.lock().unwrap().status = SyncStatus::SessionRevoked;
                            repaint();
                            return;
                        }
                        SocketFrame::Closed(_) => ws_closed = true,
                    }
                }

                let (catchup_list, need_detail) =
                    store.lock().unwrap().apply_conversation_list(summaries);
                repaint();

                // Step 3: Fetch member details and paginate `/events?after=<cursor>`.
                for id in need_detail {
                    if let Ok(conv) = client.get_conversation(&token, &id).await {
                        store.lock().unwrap().apply_conversation_detail(conv);
                        repaint();
                    }
                }
                for (id, after) in catchup_list {
                    catch_up_conversation(&client, &token, &store, &id, after, &repaint).await;
                }

                // Drain any additional frames that arrived during catch-up.
                while let Ok(frame) = socket.incoming.try_recv() {
                    match frame {
                        SocketFrame::Event(ev) => buffer.push(ev),
                        SocketFrame::Closed(Some(c)) if c == CLOSE_SESSION_REVOKED => {
                            store.lock().unwrap().status = SyncStatus::SessionRevoked;
                            repaint();
                            return;
                        }
                        SocketFrame::Closed(_) => ws_closed = true,
                    }
                }

                // Step 4: Apply buffered events, dropping `seq <= cursor`.
                for ev in buffer {
                    handle_server_event(&client, &token, &store, ev, &repaint).await;
                }

                // Mark online and reset backoff.
                delay = backoff_cfg.initial;
                attempt = 0;
                store.lock().unwrap().status = SyncStatus::Online;
                repaint();

                // Step 5: Flush pending outbox in FIFO order.
                let outbox = store.lock().unwrap().pending_outbox();
                for (conv_id, client_id, body) in outbox {
                    send_one(
                        &client, &token, &store, &conv_id, &client_id, &body, &repaint,
                    )
                    .await;
                }

                if ws_closed {
                    store.lock().unwrap().status = SyncStatus::Reconnecting;
                    repaint();
                    attempt += 1;
                    tokio::time::sleep(next_backoff(delay, backoff_cfg, attempt)).await;
                    delay = (delay * 2).min(backoff_cfg.max);
                    continue;
                }

                // Step 6: Steady-state live event + command loop.
                loop {
                    tokio::select! {
                        frame = socket.incoming.recv() => {
                            match frame {
                                Some(SocketFrame::Event(ev)) => {
                                    handle_server_event(&client, &token, &store, ev, &repaint).await;
                                }
                                Some(SocketFrame::Closed(Some(c))) if c == CLOSE_SESSION_REVOKED => {
                                    store.lock().unwrap().status = SyncStatus::SessionRevoked;
                                    repaint();
                                    return;
                                }
                                Some(SocketFrame::Closed(_)) | None => break,
                            }
                        }
                        cmd = cmd_rx.recv() => {
                            match cmd {
                                Some(SyncCommand::Send { conversation_id, client_id, body }) => {
                                    send_one(
                                        &client,
                                        &token,
                                        &store,
                                        &conversation_id,
                                        &client_id,
                                        &body,
                                        &repaint,
                                    ).await;
                                }
                                Some(SyncCommand::MarkRead { conversation_id, seq }) => {
                                    if let Err(e) = client.mark_read(&token, &conversation_id, seq).await {
                                        log::warn!("mark_read failed: {}", e.code);
                                    }
                                }
                                Some(SyncCommand::ConversationCreated) => {
                                    repaint();
                                }
                                None => return,
                            }
                        }
                    }
                }
            }
            Err(e) if e.code == codes::INVALID_TOKEN => {
                store.lock().unwrap().status = SyncStatus::SessionRevoked;
                repaint();
                return;
            }
            Err(e) => {
                log::warn!("v1 ws connect failed: {}", e.code);
            }
        }

        store.lock().unwrap().status = SyncStatus::Reconnecting;
        repaint();
        attempt += 1;
        tokio::time::sleep(next_backoff(delay, backoff_cfg, attempt)).await;
        delay = (delay * 2).min(backoff_cfg.max);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::v1_client::FakeV1Client;
    use vietmeet_client::v1::DevSignIn;

    fn fast_backoff() -> BackoffConfig {
        BackoffConfig {
            initial: Duration::from_millis(20),
            max: Duration::from_millis(50),
            jitter_ms: 0,
        }
    }

    async fn wait_until(mut check: impl FnMut() -> bool) {
        for _ in 0..150 {
            if check() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
        panic!("timed out waiting for sync condition");
    }

    #[tokio::test]
    async fn sync_buffers_ws_events_during_catchup_and_drops_duplicates() {
        let fake = Arc::new(FakeV1Client::new());
        let session = fake
            .dev_sign_in(DevSignIn {
                display_name: "Nguyễn Văn An".into(),
                email: "an@vietsoft.vn".into(),
            })
            .await
            .unwrap();
        let convs = fake.list_conversations(&session.token).await.unwrap();
        let conv_id = convs[0].id.clone();

        // Commit seq 2 before connecting, and also queue a duplicate of seq 2
        // plus a live seq 3 on the socket right after `Hello`, while delaying
        // `GET /conversations` so the WS frames are buffered during catch-up.
        let m2 = fake.inject_message(
            &conv_id,
            "00000000-0000-4000-8000-000000000001",
            "Tin nhắn 2",
            false,
        );
        let m3 = Message {
            id: "msg-live-3".into(),
            conversation_id: conv_id.clone(),
            seq: 3,
            client_id: "live-3".into(),
            author: m2.author.clone(),
            body: "Tin nhắn 3 (buffered)".into(),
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
            created_at: "2026-12-16T03:00:03Z".into(),
        };
        fake.set_list_conversations_delay_ms(40);
        fake.queue_frames_after_hello(vec![
            SocketFrame::Event(ServerEvent::ConversationEvent {
                conversation_id: conv_id.clone(),
                seq: 2,
                event: ConversationEvent::MessageCreated {
                    message: Box::new(m2),
                },
            }),
            SocketFrame::Event(ServerEvent::ConversationEvent {
                conversation_id: conv_id.clone(),
                seq: 3,
                event: ConversationEvent::MessageCreated {
                    message: Box::new(m3),
                },
            }),
        ]);

        let repaint: Repaint = Arc::new(|| {});
        let sync = SyncSession::start_with_backoff(
            &Handle::current(),
            fake.clone(),
            session.token.clone(),
            session.user.clone(),
            repaint,
            fast_backoff(),
        );

        wait_until(|| {
            let snap = sync.snapshot();
            snap.status == SyncStatus::Online
                && snap
                    .conversations
                    .get(&conv_id)
                    .is_some_and(|c| c.cursor == 3)
        })
        .await;

        let snap = sync.snapshot();
        let conv = &snap.conversations[&conv_id];
        let seqs: Vec<u64> = conv.messages.iter().map(|m| m.seq).collect();
        assert_eq!(
            seqs,
            vec![1, 2, 3],
            "seq 2 duplicate dropped, seq 3 applied once"
        );
        assert_eq!(conv.messages[2].body, "Tin nhắn 3 (buffered)");
    }

    #[tokio::test]
    async fn live_gap_triggers_paginated_catchup_without_duplicates() {
        let fake = Arc::new(FakeV1Client::new());
        // Force small pages (2 events per page) to exercise pagination.
        fake.set_events_page_cap(Some(2));
        let session = fake
            .dev_sign_in(DevSignIn {
                display_name: "Nguyễn Văn An".into(),
                email: "an@vietsoft.vn".into(),
            })
            .await
            .unwrap();
        let convs = fake.list_conversations(&session.token).await.unwrap();
        let conv_id = convs[0].id.clone();

        let repaint: Repaint = Arc::new(|| {});
        let sync = SyncSession::start_with_backoff(
            &Handle::current(),
            fake.clone(),
            session.token.clone(),
            session.user.clone(),
            repaint,
            fast_backoff(),
        );

        wait_until(|| {
            let snap = sync.snapshot();
            snap.status == SyncStatus::Online
                && snap
                    .conversations
                    .get(&conv_id)
                    .is_some_and(|c| c.cursor == 1)
        })
        .await;

        // Commit seq 2, 3, 4 without broadcasting, then broadcast seq 5 (a gap: 5 > 1 + 1).
        for text in ["Mất 2", "Mất 3", "Mất 4"] {
            fake.inject_message(
                &conv_id,
                "00000000-0000-4000-8000-000000000001",
                text,
                false,
            );
        }
        fake.inject_message(
            &conv_id,
            "00000000-0000-4000-8000-000000000001",
            "Tới 5",
            true,
        );

        wait_until(|| {
            sync.snapshot()
                .conversations
                .get(&conv_id)
                .is_some_and(|c| c.cursor == 5)
        })
        .await;

        let snap = sync.snapshot();
        let conv = &snap.conversations[&conv_id];
        let seqs: Vec<u64> = conv.messages.iter().map(|m| m.seq).collect();
        assert_eq!(seqs, vec![1, 2, 3, 4, 5]);
        let bodies: Vec<&str> = conv.messages[1..].iter().map(|m| m.body.as_str()).collect();
        assert_eq!(bodies, vec!["Mất 2", "Mất 3", "Mất 4", "Tới 5"]);
    }

    #[tokio::test]
    async fn reconnect_catches_up_missed_messages_once_in_order() {
        let fake = Arc::new(FakeV1Client::new());
        let session = fake
            .dev_sign_in(DevSignIn {
                display_name: "Nguyễn Văn An".into(),
                email: "an@vietsoft.vn".into(),
            })
            .await
            .unwrap();
        let convs = fake.list_conversations(&session.token).await.unwrap();
        let conv_id = convs[0].id.clone();

        let repaint: Repaint = Arc::new(|| {});
        let sync = SyncSession::start_with_backoff(
            &Handle::current(),
            fake.clone(),
            session.token.clone(),
            session.user.clone(),
            repaint,
            fast_backoff(),
        );

        wait_until(|| sync.snapshot().status == SyncStatus::Online).await;

        // Disconnect sockets and commit three messages while disconnected.
        fake.disconnect_all();
        for text in ["Lỡ 1", "Lỡ 2", "Lỡ 3"] {
            fake.inject_message(
                &conv_id,
                "00000000-0000-4000-8000-000000000001",
                text,
                false,
            );
        }

        wait_until(|| {
            let snap = sync.snapshot();
            snap.status == SyncStatus::Online
                && snap
                    .conversations
                    .get(&conv_id)
                    .is_some_and(|c| c.cursor == 4)
        })
        .await;

        let snap = sync.snapshot();
        let conv = &snap.conversations[&conv_id];
        let seqs: Vec<u64> = conv.messages.iter().map(|m| m.seq).collect();
        assert_eq!(seqs, vec![1, 2, 3, 4]);
    }

    #[tokio::test]
    async fn failed_send_can_be_retried_idempotently() {
        let fake = Arc::new(FakeV1Client::new());
        let session = fake
            .dev_sign_in(DevSignIn {
                display_name: "Nguyễn Văn An".into(),
                email: "an@vietsoft.vn".into(),
            })
            .await
            .unwrap();
        let convs = fake.list_conversations(&session.token).await.unwrap();
        let conv_id = convs[0].id.clone();

        let repaint: Repaint = Arc::new(|| {});
        let sync = SyncSession::start_with_backoff(
            &Handle::current(),
            fake.clone(),
            session.token.clone(),
            session.user.clone(),
            repaint,
            fast_backoff(),
        );
        wait_until(|| sync.snapshot().status == SyncStatus::Online).await;

        // Force send failure first.
        fake.set_fail_send_code(Some(codes::INTERNAL_ERROR));
        let cid = sync.send(&conv_id, "Xin chào mọi người").unwrap();
        wait_until(|| {
            sync.snapshot()
                .conversations
                .get(&conv_id)
                .is_some_and(|c| {
                    c.pending.iter().any(|p| {
                        p.client_id == cid && matches!(p.state, PendingState::Failed { .. })
                    })
                })
        })
        .await;

        // Clear error and retry with the same client_id.
        fake.set_fail_send_code(None);
        sync.retry(&conv_id, &cid);

        wait_until(|| {
            sync.snapshot()
                .conversations
                .get(&conv_id)
                .is_some_and(|c| c.pending.is_empty() && c.messages.len() == 2)
        })
        .await;

        let snap = sync.snapshot();
        let conv = &snap.conversations[&conv_id];
        assert_eq!(conv.messages.last().unwrap().body, "Xin chào mọi người");
        assert_eq!(conv.messages.last().unwrap().client_id, cid);
    }
}

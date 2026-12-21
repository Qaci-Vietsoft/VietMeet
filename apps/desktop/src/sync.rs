//! In-memory chat store and sync engine implementing design.md §3.1.
//!
//! SQLite persistence replaces the in-memory store in M3; the sync algorithm
//! (connect → wait `hello` → buffer WS events → `GET /conversations` → paginated
//! `GET /events?after=<cursor>` catch-up → drain buffer dropping `seq <= cursor`
//! → gap detection on live events → FIFO outbox flush → exponential backoff with
//! jitter) stays the same.
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use chrono::Utc;
use tokio::{runtime::Handle, sync::mpsc, task::JoinHandle};
use uuid::Uuid;
use vietmeet_client::v1::{ActivityFilter, ActivityQuery};
use vietmeet_client::v1::{
    CLOSE_SESSION_REVOKED, Conversation, ConversationEvent, ConversationKind, ConversationSummary,
    EditMessage, Event, Message, MessagePreview, MessageQuote, ReactionCount, ReadCursor,
    SendMessage, ServerEvent, User, V1Client, codes,
};

use crate::activity::{self, ActivityState};
use crate::local_store::LocalStore;
use crate::media::session::Repaint;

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
    pub reply_to_id: Option<String>,
    pub mentions: Vec<String>,
    pub state: PendingState,
}

impl PendingMessage {
    pub fn to_request(&self) -> SendMessage {
        let mut req = SendMessage::new(&self.client_id, &self.body);
        req.reply_to_id = self.reply_to_id.clone();
        req.mentions = self.mentions.clone();
        req
    }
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

    /// Messages from other people newer than `read_seq`. Membership, edit, reaction and
    /// delete events also take a `seq`, so `last_seq - read_seq` would count them too.
    pub fn unread_count(&self, me_id: &str) -> u64 {
        let unread = self
            .messages
            .iter()
            .rev()
            .take_while(|m| m.seq > self.summary.read_seq)
            .filter(|m| m.author.id != me_id && !m.deleted);
        unread.count() as u64
    }

    /// Whether the Trò chuyện list shows this conversation. Channels live under Nhóm only, and
    /// the chat of a meeting appears once somebody has written in it.
    pub fn in_chat_list(&self) -> bool {
        match self.summary.kind {
            ConversationKind::Direct | ConversationKind::Group => true,
            ConversationKind::Channel => false,
            ConversationKind::Meeting => {
                self.summary.last_message.is_some()
                    || !self.messages.is_empty()
                    || !self.pending.is_empty()
            }
        }
    }

    pub fn pinned_messages(&self) -> Vec<&Message> {
        self.messages
            .iter()
            .filter(|m| m.pinned && !m.deleted)
            .collect()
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

/// Snapshot of all chat state read by the UI thread.
#[derive(Debug, Clone)]
pub struct ChatStore {
    pub me: User,
    pub conversations: HashMap<String, ConversationState>,
    /// Conversation IDs ordered by most recent activity first.
    pub order: Vec<String>,
    pub status: SyncStatus,
    /// Transient notice (e.g. 20-pin limit reached) shown in the conversation pane.
    pub notice: Option<String>,
    /// Activity feed and unread count (M5).
    pub activity: ActivityState,
    /// Conversations that got an event since the UI last took them (open channels reload).
    pub dirty_conversations: HashSet<String>,
    /// A `team_upserted` or `team_removed` arrived since the UI last took it.
    pub teams_dirty: bool,
    /// Meeting socket events the UI has not handled yet.
    pub meeting_events: Vec<ServerEvent>,
    /// Socket connections made (`hello` received); a change means events may have been missed.
    pub connects: u64,
    /// `presence_changed` events the UI has not applied yet (M15), oldest first.
    pub presence_events: Vec<(String, vietmeet_client::v1::Presence)>,
    /// New messages from other people that arrived live and may deserve an OS notification (M15).
    pub notices: Vec<MessageNotice>,
}

/// A live message from someone else; the UI decides whether to show an OS notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageNotice {
    pub conversation_id: String,
    pub conversation_title: String,
    pub author: String,
    /// Plain text, cut to a notification-sized length.
    pub body: String,
    /// The message mentions the signed-in user.
    pub mention: bool,
}

/// What a notification says about a message: its text, or that it carries files.
fn notice_body(message: &Message) -> String {
    let text = crate::markdown::plain_text(&message.body);
    let text = text.trim();
    let text = if text.is_empty() && !message.attachments.is_empty() {
        "Đã gửi một tệp".to_owned()
    } else {
        text.to_owned()
    };
    text.chars().take(140).collect()
}

impl ChatStore {
    pub fn new(me: User) -> Self {
        Self {
            me,
            conversations: HashMap::new(),
            order: Vec::new(),
            status: SyncStatus::Connecting,
            notice: None,
            activity: ActivityState::default(),
            dirty_conversations: HashSet::new(),
            teams_dirty: false,
            meeting_events: Vec::new(),
            connects: 0,
            presence_events: Vec::new(),
            notices: Vec::new(),
        }
    }

    pub fn total_unread(&self) -> u64 {
        self.conversations
            .values()
            .map(|c| c.unread_count(&self.me.id))
            .sum()
    }

    /// Unread messages of the conversations the Trò chuyện list shows.
    pub fn chat_unread(&self) -> u64 {
        self.conversations
            .values()
            .filter(|c| c.in_chat_list())
            .map(|c| c.unread_count(&self.me.id))
            .sum()
    }

    /// Unread messages of team channels (badge of the Nhóm button).
    pub fn channel_unread(&self) -> u64 {
        self.conversations
            .values()
            .filter(|c| c.summary.kind == ConversationKind::Channel)
            .map(|c| c.unread_count(&self.me.id))
            .sum()
    }

    /// Ids for the Trò chuyện list, latest activity first.
    pub fn chat_list_ids(&self) -> Vec<String> {
        self.order
            .iter()
            .filter(|id| {
                self.conversations
                    .get(*id)
                    .is_some_and(|c| c.in_chat_list())
            })
            .cloned()
            .collect()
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
        self.apply_live_event_with_store(conversation_id, seq, event, None)
    }

    pub fn apply_live_event_with_store(
        &mut self,
        conversation_id: &str,
        seq: u64,
        event: ConversationEvent,
        local_store: Option<&LocalStore>,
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
        let notice = match &event {
            ConversationEvent::MessageCreated { message } if message.author.id != self.me.id => {
                Some((
                    message.author.display_name.clone(),
                    notice_body(message),
                    message.mentions.contains(&self.me.id),
                ))
            }
            _ => None,
        };
        apply_event_unchecked(conv, &self.me.id, seq, event, local_store);
        if let Some(ls) = local_store {
            ls.upsert_conversation(conv);
        }
        if let Some((author, body, mention)) = notice {
            self.notices.push(MessageNotice {
                conversation_id: conversation_id.to_owned(),
                conversation_title: conv.display_title(&self.me.id),
                author,
                body,
                mention,
            });
        }
        self.dirty_conversations.insert(conversation_id.to_owned());
        self.rebuild_order();
        ApplyOutcome::Applied
    }

    /// Apply a page of catch-up events from `GET /conversations/{id}/events`,
    /// ignoring any event with `seq <= cursor`.
    pub fn apply_catchup_events(&mut self, conversation_id: &str, events: Vec<Event>) -> u64 {
        self.apply_catchup_events_with_store(conversation_id, events, None)
    }

    pub fn apply_catchup_events_with_store(
        &mut self,
        conversation_id: &str,
        events: Vec<Event>,
        local_store: Option<&LocalStore>,
    ) -> u64 {
        let Some(conv) = self.conversations.get_mut(conversation_id) else {
            return 0;
        };
        for item in events {
            if item.seq <= conv.cursor {
                continue;
            }
            apply_event_unchecked(conv, &self.me.id, item.seq, item.event, local_store);
        }
        if let Some(ls) = local_store {
            ls.upsert_conversation(conv);
        }
        let cursor = conv.cursor;
        self.dirty_conversations.insert(conversation_id.to_owned());
        self.rebuild_order();
        cursor
    }

    pub fn enqueue_pending(&mut self, conversation_id: &str, client_id: String, body: String) {
        self.enqueue_pending_rich(conversation_id, client_id, body, None, Vec::new());
    }

    pub fn enqueue_pending_rich(
        &mut self,
        conversation_id: &str,
        client_id: String,
        body: String,
        reply_to_id: Option<String>,
        mentions: Vec<String>,
    ) {
        if let Some(conv) = self.conversations.get_mut(conversation_id) {
            conv.pending.push(PendingMessage {
                client_id,
                body,
                reply_to_id,
                mentions,
                state: PendingState::Pending,
            });
        }
    }

    pub fn mark_send_succeeded(&mut self, conversation_id: &str, mut message: Message) {
        if let Some(conv) = self.conversations.get_mut(conversation_id) {
            let pending_item = conv
                .pending
                .iter()
                .find(|p| p.client_id == message.client_id)
                .cloned();
            if let Some(pending) = pending_item {
                // Hydrate quote/mentions locally when running against the M1 FakeV1Client
                // before backend M2 populates them on the server response.
                if message.reply_to.is_none()
                    && let Some(reply_id) = &pending.reply_to_id
                    && let Some(orig) = conv.messages.iter().find(|m| &m.id == reply_id)
                {
                    message.reply_to = Some(MessageQuote {
                        message_id: orig.id.clone(),
                        author: orig.author.clone(),
                        excerpt: if orig.deleted {
                            String::new()
                        } else {
                            orig.body.chars().take(120).collect()
                        },
                        deleted: orig.deleted,
                    });
                }
                if message.mentions.is_empty() && !pending.mentions.is_empty() {
                    let member_ids: Vec<&str> =
                        conv.members.iter().map(|u| u.id.as_str()).collect();
                    if member_ids.is_empty() {
                        message.mentions = pending.mentions;
                    } else {
                        message.mentions = pending
                            .mentions
                            .into_iter()
                            .filter(|id| member_ids.iter().any(|m| m == id))
                            .collect();
                    }
                }
            }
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
                    None,
                );
            } else if !conv.messages.iter().any(|m| m.id == message.id) {
                insert_message_sorted(&mut conv.messages, message.clone());
                conv.summary.last_seq = conv.summary.last_seq.max(message.seq);
                conv.summary.read_seq = conv.summary.read_seq.max(message.seq);
                update_preview(conv);
            } else if let Some(existing) = conv.messages.iter_mut().find(|m| m.id == message.id) {
                if existing.reply_to.is_none() {
                    existing.reply_to = message.reply_to;
                }
                if existing.mentions.is_empty() {
                    existing.mentions = message.mentions;
                }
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

    pub fn retry_failed(&mut self, conversation_id: &str, client_id: &str) -> Option<SendMessage> {
        let conv = self.conversations.get_mut(conversation_id)?;
        let item = conv.pending.iter_mut().find(|p| p.client_id == client_id)?;
        item.state = PendingState::Pending;
        Some(item.to_request())
    }

    pub fn remove_pending(&mut self, conversation_id: &str, client_id: &str) {
        if let Some(conv) = self.conversations.get_mut(conversation_id) {
            conv.pending.retain(|p| p.client_id != client_id);
        }
    }

    /// Apply a reaction change locally (optimistic UI or server event).
    pub fn apply_reaction(
        &mut self,
        conversation_id: &str,
        message_id: &str,
        emoji: &str,
        added: bool,
        is_me: bool,
    ) {
        let Some(conv) = self.conversations.get_mut(conversation_id) else {
            return;
        };
        let Some(msg) = conv.messages.iter_mut().find(|m| m.id == message_id) else {
            return;
        };
        if msg.deleted {
            return;
        }
        if let Some(existing) = msg.reactions.iter_mut().find(|r| r.emoji == emoji) {
            if added {
                if !is_me || !existing.mine {
                    existing.count = existing.count.saturating_add(1);
                }
                if is_me {
                    existing.mine = true;
                }
            } else {
                if !is_me || existing.mine {
                    existing.count = existing.count.saturating_sub(1);
                }
                if is_me {
                    existing.mine = false;
                }
            }
            msg.reactions.retain(|r| r.count > 0);
        } else if added {
            msg.reactions.push(ReactionCount {
                emoji: emoji.to_owned(),
                count: 1,
                mine: is_me,
            });
        }
    }

    /// Apply a pin/unpin change locally.
    pub fn apply_pin(&mut self, conversation_id: &str, message_id: &str, pinned: bool) {
        let Some(conv) = self.conversations.get_mut(conversation_id) else {
            return;
        };
        if let Some(msg) = conv.messages.iter_mut().find(|m| m.id == message_id)
            && !msg.deleted
        {
            msg.pinned = pinned;
        }
    }

    /// Apply a local message edit (recording the old version in `local_store` if provided).
    pub fn apply_edit_local(
        &mut self,
        conversation_id: &str,
        message_id: &str,
        new_body: String,
        edited_at: String,
        local_store: Option<&LocalStore>,
    ) {
        let Some(conv) = self.conversations.get_mut(conversation_id) else {
            return;
        };
        if let Some(msg) = conv.messages.iter_mut().find(|m| m.id == message_id)
            && !msg.deleted
        {
            if msg.body != new_body {
                if let Some(ls) = local_store {
                    let old_ts = msg.edited_at.as_deref().unwrap_or(msg.created_at.as_str());
                    ls.record_message_version(&msg.id, &msg.body, old_ts);
                }
                msg.body = new_body;
                msg.edited_at = Some(edited_at);
                if let Some(ls) = local_store {
                    ls.upsert_message(msg);
                }
            }
            update_preview(conv);
            if let Some(ls) = local_store {
                ls.upsert_conversation(conv);
            }
        }
    }

    /// Apply a local message deletion (removing local version history if provided).
    pub fn apply_delete_local(
        &mut self,
        conversation_id: &str,
        message_id: &str,
        local_store: Option<&LocalStore>,
    ) {
        let Some(conv) = self.conversations.get_mut(conversation_id) else {
            return;
        };
        if let Some(ls) = local_store {
            ls.delete_message_versions(message_id);
        }
        if let Some(msg) = conv.messages.iter_mut().find(|m| m.id == message_id) {
            msg.body.clear();
            msg.deleted = true;
            msg.pinned = false;
            msg.reactions.clear();
            msg.attachments.clear();
            msg.mentions.clear();
            if let Some(ls) = local_store {
                ls.upsert_message(msg);
            }
        }
        for msg in &mut conv.messages {
            if let Some(quote) = &mut msg.reply_to
                && quote.message_id == message_id
            {
                quote.deleted = true;
                quote.excerpt.clear();
                if let Some(ls) = local_store {
                    ls.upsert_message(msg);
                }
            }
        }
        update_preview(conv);
        if let Some(ls) = local_store {
            ls.upsert_conversation(conv);
        }
    }

    /// Collect all `Pending` items across conversations in FIFO order for outbox flush.
    pub fn pending_outbox(&self) -> Vec<(String, SendMessage)> {
        let mut out = Vec::new();
        for id in &self.order {
            if let Some(conv) = self.conversations.get(id) {
                for p in &conv.pending {
                    if p.state == PendingState::Pending {
                        out.push((id.clone(), p.to_request()));
                    }
                }
            }
        }
        out
    }

    pub(crate) fn rebuild_order(&mut self) {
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
    local_store: Option<&LocalStore>,
) {
    conv.cursor = conv.cursor.max(seq);
    conv.summary.last_seq = conv.summary.last_seq.max(seq);
    match event {
        ConversationEvent::MessageCreated { message } => {
            let msg = *message;
            if msg.author.id == me_id {
                conv.pending.retain(|p| p.client_id != msg.client_id);
                conv.summary.read_seq = conv.summary.read_seq.max(seq);
                if let Some(ls) = local_store {
                    ls.delete_outbox(&msg.client_id);
                }
            }
            if let Some(ls) = local_store {
                ls.upsert_message(&msg);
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
                if msg.body != body {
                    if let Some(ls) = local_store {
                        let old_ts = msg.edited_at.as_deref().unwrap_or(msg.created_at.as_str());
                        ls.record_message_version(&msg.id, &msg.body, old_ts);
                    }
                    msg.body = body;
                }
                msg.edited_at = Some(edited_at);
                if let Some(ls) = local_store {
                    ls.upsert_message(msg);
                }
            }
            update_preview(conv);
        }
        ConversationEvent::MessageDeleted { message_id } => {
            if let Some(ls) = local_store {
                ls.delete_message_versions(&message_id);
            }
            if let Some(msg) = conv.messages.iter_mut().find(|m| m.id == message_id) {
                msg.body.clear();
                msg.deleted = true;
                msg.pinned = false;
                msg.reactions.clear();
                msg.attachments.clear();
                msg.mentions.clear();
                if let Some(ls) = local_store {
                    ls.upsert_message(msg);
                }
            }
            for msg in &mut conv.messages {
                if let Some(quote) = &mut msg.reply_to
                    && quote.message_id == message_id
                {
                    quote.deleted = true;
                    quote.excerpt.clear();
                    if let Some(ls) = local_store {
                        ls.upsert_message(msg);
                    }
                }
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
        ConversationEvent::TitleUpdated { title } => {
            conv.summary.title = Some(title);
        }
        // Keep cached messages current; the M2 interface (reaction bar, pin list) is Frontend's task 2.3.
        ConversationEvent::ReactionChanged {
            message_id,
            emoji,
            user_id,
            added,
        } => {
            if let Some(msg) = conv.messages.iter_mut().find(|m| m.id == message_id) {
                let mine = user_id == me_id;
                match msg.reactions.iter().position(|r| r.emoji == emoji) {
                    // My own change is applied optimistically; the echo must not count twice.
                    Some(at) if added => {
                        if !(mine && msg.reactions[at].mine) {
                            msg.reactions[at].count += 1;
                        }
                        msg.reactions[at].mine |= mine;
                    }
                    Some(at) if mine && !msg.reactions[at].mine => {}
                    Some(at) => {
                        msg.reactions[at].count = msg.reactions[at].count.saturating_sub(1);
                        if mine {
                            msg.reactions[at].mine = false;
                        }
                        if msg.reactions[at].count == 0 {
                            msg.reactions.remove(at);
                        }
                    }
                    None if added => msg.reactions.push(ReactionCount {
                        emoji,
                        count: 1,
                        mine,
                    }),
                    None => {}
                }
            }
        }
        ConversationEvent::PinChanged {
            message_id, pinned, ..
        } => {
            if let Some(msg) = conv.messages.iter_mut().find(|m| m.id == message_id) {
                msg.pinned = pinned;
            }
        }
        ConversationEvent::PostUpdated {
            message_id,
            replies_locked,
        } => {
            if let Some(msg) = conv.messages.iter_mut().find(|m| m.id == message_id) {
                msg.replies_locked = replies_locked;
            }
        }
        // Notes and links tabs arrive with task 7.3; file comments with task 14.3.
        ConversationEvent::NoteUpdated { .. }
        | ConversationEvent::LinksChanged
        | ConversationEvent::FileComment { .. } => {}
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
        request: SendMessage,
    },
    MarkRead {
        conversation_id: String,
        seq: u64,
    },
    ToggleReaction {
        conversation_id: String,
        message_id: String,
        emoji: String,
        add: bool,
    },
    SetPin {
        conversation_id: String,
        message_id: String,
        pin: bool,
    },
    EditMessage {
        conversation_id: String,
        message_id: String,
        body: String,
    },
    DeleteMessage {
        conversation_id: String,
        message_id: String,
    },
    ConversationCreated,
    ActivityRead {
        id: String,
    },
    ActivityReadAll,
    ActivityLoadMore,
}

/// Live background sync session for a signed-in user.
pub struct SyncSession {
    store: Arc<Mutex<ChatStore>>,
    local_store: Option<LocalStore>,
    cmd_tx: mpsc::UnboundedSender<SyncCommand>,
    task: JoinHandle<()>,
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
        Self::start_full(
            runtime,
            client,
            token,
            me,
            repaint,
            BackoffConfig::default(),
            None,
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
        Self::start_full(runtime, client, token, me, repaint, backoff, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn start_full(
        runtime: &Handle,
        client: Arc<dyn V1Client>,
        token: String,
        me: User,
        repaint: Repaint,
        backoff: BackoffConfig,
        local_store: Option<LocalStore>,
    ) -> Self {
        let mut initial = ChatStore::new(me);
        if let Some(ls) = &local_store {
            ls.load_into_chat_store(&mut initial);
        }
        let store = Arc::new(Mutex::new(initial));
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        let task = runtime.spawn(run_sync_loop(
            client,
            token,
            store.clone(),
            local_store.clone(),
            cmd_rx,
            repaint,
            backoff,
        ));
        Self {
            store,
            local_store,
            cmd_tx,
            task,
        }
    }

    pub fn local_store(&self) -> Option<&LocalStore> {
        self.local_store.as_ref()
    }

    pub fn snapshot(&self) -> ChatStore {
        self.store.lock().unwrap().clone()
    }

    /// Take what changed since the last call: conversations with events, and whether the
    /// teams changed. The UI reloads the open channel and the teams list from this.
    /// Meeting socket events since the last call, oldest first.
    pub fn take_meeting_events(&self) -> Vec<ServerEvent> {
        std::mem::take(&mut self.store.lock().unwrap().meeting_events)
    }

    /// `presence_changed` events since the last call, oldest first.
    pub fn take_presence_events(&self) -> Vec<(String, vietmeet_client::v1::Presence)> {
        std::mem::take(&mut self.store.lock().unwrap().presence_events)
    }

    /// Live messages from other people since the last call, oldest first.
    pub fn take_notices(&self) -> Vec<MessageNotice> {
        std::mem::take(&mut self.store.lock().unwrap().notices)
    }

    /// Keep the caller's own summary (for example after muting) without waiting for an event.
    pub fn apply_summary(&self, summary: vietmeet_client::v1::ConversationSummary) {
        let id = summary.id.clone();
        let mut st = self.store.lock().unwrap();
        st.upsert_summary(summary);
        if let Some(ls) = self.local_store.as_ref()
            && let Some(c) = st.conversations.get(&id)
        {
            ls.upsert_conversation(c);
        }
    }

    pub fn take_dirty(&self) -> (HashSet<String>, bool) {
        let mut store = self.store.lock().unwrap();
        (
            std::mem::take(&mut store.dirty_conversations),
            std::mem::take(&mut store.teams_dirty),
        )
    }

    pub fn set_notice(&self, text: &str) {
        self.store.lock().unwrap().notice = Some(text.to_owned());
    }

    pub fn clear_notice(&self) {
        self.store.lock().unwrap().notice = None;
    }

    pub fn send(&self, conversation_id: &str, body: &str) -> Option<String> {
        self.send_rich(conversation_id, body, None, Vec::new())
    }

    pub fn send_rich(
        &self,
        conversation_id: &str,
        body: &str,
        reply_to_id: Option<String>,
        mentions: Vec<String>,
    ) -> Option<String> {
        let body = body.trim();
        if body.is_empty() {
            return None;
        }
        let client_id = Uuid::new_v4().to_string();
        let mut request = SendMessage::new(&client_id, body);
        request.reply_to_id = reply_to_id.clone();
        request.mentions = mentions.clone();
        self.store.lock().unwrap().enqueue_pending_rich(
            conversation_id,
            client_id.clone(),
            body.to_owned(),
            reply_to_id,
            mentions,
        );
        if let Some(ls) = &self.local_store {
            let _ = ls.enqueue_outbox(conversation_id, &request);
            ls.save_draft(conversation_id, "");
        }
        let _ = self.cmd_tx.send(SyncCommand::Send {
            conversation_id: conversation_id.to_owned(),
            request,
        });
        Some(client_id)
    }

    pub fn retry(&self, conversation_id: &str, client_id: &str) {
        let request = self
            .store
            .lock()
            .unwrap()
            .retry_failed(conversation_id, client_id);
        if let Some(request) = request {
            if let Some(ls) = &self.local_store {
                ls.mark_outbox_pending(client_id);
            }
            let _ = self.cmd_tx.send(SyncCommand::Send {
                conversation_id: conversation_id.to_owned(),
                request,
            });
        }
    }

    pub fn remove_failed(&self, conversation_id: &str, client_id: &str) {
        self.store
            .lock()
            .unwrap()
            .remove_pending(conversation_id, client_id);
        if let Some(ls) = &self.local_store {
            ls.delete_outbox(client_id);
        }
    }

    pub fn edit_message(&self, conversation_id: &str, message_id: &str, body: &str) {
        let trimmed = body.trim();
        if trimmed.is_empty() {
            return;
        }
        let _ = self.cmd_tx.send(SyncCommand::EditMessage {
            conversation_id: conversation_id.to_owned(),
            message_id: message_id.to_owned(),
            body: trimmed.to_owned(),
        });
    }

    pub fn delete_message(&self, conversation_id: &str, message_id: &str) {
        let _ = self.cmd_tx.send(SyncCommand::DeleteMessage {
            conversation_id: conversation_id.to_owned(),
            message_id: message_id.to_owned(),
        });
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

    /// Mark a conversation that is on screen read, if it has unread messages.
    pub fn mark_read_if_unread(&self, conversation_id: &str) {
        let last_seq = {
            let store = self.store.lock().unwrap();
            store
                .conversations
                .get(conversation_id)
                .filter(|c| c.unread_count(&store.me.id) > 0)
                .map(|c| c.summary.last_seq)
        };
        if let Some(seq) = last_seq {
            self.mark_read(conversation_id, seq);
        }
    }

    /// Mark one Activity item read (optimistic; the server echo is idempotent).
    pub fn mark_activity_read(&self, id: &str) {
        if self.store.lock().unwrap().activity.mark_read(id) {
            let _ = self
                .cmd_tx
                .send(SyncCommand::ActivityRead { id: id.to_owned() });
        }
    }

    pub fn mark_all_activity_read(&self) {
        self.store.lock().unwrap().activity.mark_all_read();
        let _ = self.cmd_tx.send(SyncCommand::ActivityReadAll);
    }

    /// Fetch the next older page of the feed.
    pub fn load_more_activity(&self) {
        {
            let mut st = self.store.lock().unwrap();
            if st.activity.loading_more || !st.activity.has_more {
                return;
            }
            st.activity.loading_more = true;
        }
        let _ = self.cmd_tx.send(SyncCommand::ActivityLoadMore);
    }

    pub fn toggle_reaction(&self, conversation_id: &str, message_id: &str, emoji: &str) {
        let add = {
            let mut st = self.store.lock().unwrap();
            let currently_mine = st
                .conversations
                .get(conversation_id)
                .and_then(|c| c.messages.iter().find(|m| m.id == message_id))
                .is_some_and(|m| m.reactions.iter().any(|r| r.emoji == emoji && r.mine));
            let add = !currently_mine;
            st.apply_reaction(conversation_id, message_id, emoji, add, true);
            add
        };
        let _ = self.cmd_tx.send(SyncCommand::ToggleReaction {
            conversation_id: conversation_id.to_owned(),
            message_id: message_id.to_owned(),
            emoji: emoji.to_owned(),
            add,
        });
    }

    pub fn set_pin(&self, conversation_id: &str, message_id: &str, pin: bool) {
        {
            let mut st = self.store.lock().unwrap();
            st.notice = None;
            st.apply_pin(conversation_id, message_id, pin);
        }
        let _ = self.cmd_tx.send(SyncCommand::SetPin {
            conversation_id: conversation_id.to_owned(),
            message_id: message_id.to_owned(),
            pin,
        });
    }

    pub fn register_conversation(&self, conv: Conversation) {
        let mut st = self.store.lock().unwrap();
        let id = conv.summary.id.clone();
        st.apply_conversation_detail(conv);
        if let Some(ls) = &self.local_store
            && let Some(c) = st.conversations.get(&id)
        {
            ls.persist_conversation_state(c);
        }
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
    local_store: Option<&LocalStore>,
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
                let new_cursor = store.lock().unwrap().apply_catchup_events_with_store(
                    conversation_id,
                    page,
                    local_store,
                );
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

/// Send one queued message. Returns `false` if a transport/network error occurred
/// (item stays `Pending` for replay on reconnect), or `true` if the server either
/// accepted it or permanently rejected it (e.g. 403/404 marks failed and continues).
async fn send_one(
    client: &Arc<dyn V1Client>,
    token: &str,
    store: &Arc<Mutex<ChatStore>>,
    local_store: Option<&LocalStore>,
    conversation_id: &str,
    req: SendMessage,
    repaint: &Repaint,
) -> bool {
    let client_id = req.client_id.clone();
    match client.send_message(token, conversation_id, req).await {
        Ok(msg) => {
            if let Some(ls) = local_store {
                ls.delete_outbox(&client_id);
            }
            let mut st = store.lock().unwrap();
            st.mark_send_succeeded(conversation_id, msg);
            if let Some(ls) = local_store
                && let Some(conv) = st.conversations.get(conversation_id)
            {
                ls.persist_conversation_state(conv);
            }
            drop(st);
            repaint();
            true
        }
        Err(e) if e.code == "transport_error" => {
            // Keep item Pending in both memory and SQLite outbox so it replays on reconnect.
            log::warn!("send_message transport error for {client_id}; keeping in outbox");
            repaint();
            false
        }
        Err(e) => {
            if let Some(ls) = local_store {
                ls.mark_outbox_failed(&client_id, &e.code);
            }
            store
                .lock()
                .unwrap()
                .mark_send_failed(conversation_id, &client_id, e.code);
            repaint();
            true
        }
    }
}

/// Load the first page of the feed and the unread count (after every (re)connect).
async fn load_activity(client: &Arc<dyn V1Client>, token: &str, store: &Arc<Mutex<ChatStore>>) {
    let query = ActivityQuery {
        filter: Some(ActivityFilter::All),
        before: None,
        limit: Some(activity::PAGE_SIZE),
    };
    let (items, count) = tokio::join!(
        client.activity(token, query),
        client.activity_unread_count(token)
    );
    let mut st = store.lock().unwrap();
    match (items, count) {
        (Ok(items), Ok(count)) => st.activity.replace(items, count.count),
        (Ok(items), Err(_)) => {
            let unread = items.iter().filter(|i| !i.read).count() as u64;
            st.activity.replace(items, unread);
        }
        _ => st.activity.failed = true,
    }
}

async fn handle_server_event(
    client: &Arc<dyn V1Client>,
    token: &str,
    store: &Arc<Mutex<ChatStore>>,
    local_store: Option<&LocalStore>,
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
            let outcome = store.lock().unwrap().apply_live_event_with_store(
                &conversation_id,
                seq,
                event.clone(),
                local_store,
            );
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
                        && let Ok(conv) = client.conversation(token, &conversation_id).await
                    {
                        let mut st = store.lock().unwrap();
                        st.apply_conversation_detail(conv);
                        if let Some(ls) = local_store
                            && let Some(c) = st.conversations.get(&conversation_id)
                        {
                            ls.upsert_conversation(c);
                        }
                    }
                    catch_up_conversation(
                        client,
                        token,
                        store,
                        local_store,
                        &conversation_id,
                        after,
                        repaint,
                    )
                    .await;
                    // Re-apply in case the live event was newer than the last catch-up page.
                    if store.lock().unwrap().apply_live_event_with_store(
                        &conversation_id,
                        seq,
                        event,
                        local_store,
                    ) == ApplyOutcome::Applied
                    {
                        repaint();
                    }
                }
            }
        }
        ServerEvent::ConversationUpserted { conversation } => {
            let id = conversation.id.clone();
            let (need_catchup, need_detail) = {
                let mut st = store.lock().unwrap();
                let res = st.upsert_summary(conversation);
                if let Some(ls) = local_store
                    && let Some(c) = st.conversations.get(&id)
                {
                    ls.upsert_conversation(c);
                }
                res
            };
            repaint();
            if need_detail && let Ok(conv) = client.conversation(token, &id).await {
                let mut st = store.lock().unwrap();
                st.apply_conversation_detail(conv);
                if let Some(ls) = local_store
                    && let Some(c) = st.conversations.get(&id)
                {
                    ls.upsert_conversation(c);
                }
                drop(st);
                repaint();
            }
            if need_catchup {
                let after = store
                    .lock()
                    .unwrap()
                    .conversations
                    .get(&id)
                    .map_or(0, |c| c.cursor);
                catch_up_conversation(client, token, store, local_store, &id, after, repaint).await;
            }
        }
        ServerEvent::ConversationRemoved { conversation_id } => {
            store.lock().unwrap().remove_conversation(&conversation_id);
            if let Some(ls) = local_store {
                ls.delete_conversation(&conversation_id);
            }
            repaint();
        }
        ServerEvent::ReadUpdated {
            conversation_id,
            read_seq,
        } => {
            let mut st = store.lock().unwrap();
            st.update_read_seq(&conversation_id, read_seq);
            if let Some(ls) = local_store
                && let Some(c) = st.conversations.get(&conversation_id)
            {
                ls.upsert_conversation(c);
            }
            drop(st);
            repaint();
        }
        ServerEvent::ActivityCreated { item } => {
            store.lock().unwrap().activity.apply_created(*item);
            repaint();
        }
        ServerEvent::ActivityRead { ids, all } => {
            store.lock().unwrap().activity.apply_read(&ids, all);
            repaint();
        }
        ServerEvent::TeamUpserted { .. } | ServerEvent::TeamRemoved { .. } => {
            store.lock().unwrap().teams_dirty = true;
            repaint();
        }
        // Lịch and the meeting screens consume these (`App::apply_meeting_events`).
        event @ (ServerEvent::MeetingUpdated { .. }
        | ServerEvent::LobbyChanged { .. }
        | ServerEvent::LobbyDecision { .. }
        | ServerEvent::ParticipantChanged { .. }
        | ServerEvent::MeetingReaction { .. }
        | ServerEvent::RecordingChanged { .. }
        | ServerEvent::CallRinging { .. }
        | ServerEvent::CallUpdated { .. }) => {
            store.lock().unwrap().meeting_events.push(event);
            repaint();
        }
        ServerEvent::PresenceChanged { user_id, presence } => {
            store
                .lock()
                .unwrap()
                .presence_events
                .push((user_id, presence));
            repaint();
        }
        ServerEvent::Error { code } => {
            log::warn!("v1 socket server error: {code}");
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_sync_loop(
    client: Arc<dyn V1Client>,
    token: String,
    store: Arc<Mutex<ChatStore>>,
    local_store: Option<LocalStore>,
    mut cmd_rx: mpsc::UnboundedReceiver<SyncCommand>,
    repaint: Repaint,
    backoff_cfg: BackoffConfig,
) {
    let mut delay = backoff_cfg.initial;
    let mut attempt: u64 = 0;

    loop {
        let ls = local_store.as_ref();
        match client.presence_socket(&token).await {
            Ok(mut socket) => {
                // Step 1: Wait for `hello`.
                let mut got_hello = false;
                let mut revoked = false;
                loop {
                    match socket.recv().await {
                        Ok(Some(ServerEvent::Hello { user })) => {
                            {
                                let mut st = store.lock().unwrap();
                                st.me = user;
                                st.connects += 1;
                            }
                            got_hello = true;
                            break;
                        }
                        Ok(Some(_)) => {}
                        Ok(None) => {
                            revoked = socket.close_code() == Some(CLOSE_SESSION_REVOKED);
                            break;
                        }
                        Err(e) => {
                            log::warn!("v1 socket hello recv failed: {}", e.code);
                            break;
                        }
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
                let list_fut = client.conversations(&token, Some(200));
                tokio::pin!(list_fut);
                let list_result = loop {
                    tokio::select! {
                        res = &mut list_fut => break res,
                        frame = socket.recv(), if !ws_closed => {
                            match frame {
                                Ok(Some(ev)) => buffer.push(ev),
                                Ok(None) => {
                                    revoked = socket.close_code() == Some(CLOSE_SESSION_REVOKED);
                                    ws_closed = true;
                                }
                                Err(e) => {
                                    log::warn!("v1 socket recv during list failed: {}", e.code);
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

                let (catchup_list, need_detail) = {
                    let mut st = store.lock().unwrap();
                    let res = st.apply_conversation_list(summaries);
                    if let Some(ls) = ls {
                        for conv in st.conversations.values() {
                            ls.upsert_conversation(conv);
                        }
                    }
                    res
                };
                repaint();

                // Step 3: Fetch member details and paginate `/events?after=<cursor>`,
                // continuing to buffer incoming WS frames concurrently.
                for id in need_detail {
                    let detail_fut = client.conversation(&token, &id);
                    tokio::pin!(detail_fut);
                    let detail_res = loop {
                        tokio::select! {
                            res = &mut detail_fut => break res,
                            frame = socket.recv(), if !ws_closed => {
                                match frame {
                                    Ok(Some(ev)) => buffer.push(ev),
                                    Ok(None) => {
                                        revoked = socket.close_code() == Some(CLOSE_SESSION_REVOKED);
                                        ws_closed = true;
                                    }
                                    Err(_) => ws_closed = true,
                                }
                            }
                        }
                    };
                    if revoked {
                        store.lock().unwrap().status = SyncStatus::SessionRevoked;
                        repaint();
                        return;
                    }
                    if let Ok(conv) = detail_res {
                        let cid = conv.summary.id.clone();
                        let mut st = store.lock().unwrap();
                        st.apply_conversation_detail(conv);
                        if let Some(ls) = ls
                            && let Some(c) = st.conversations.get(&cid)
                        {
                            ls.upsert_conversation(c);
                        }
                        drop(st);
                        repaint();
                    }
                }
                for (id, after) in catchup_list {
                    let catchup_fut =
                        catch_up_conversation(&client, &token, &store, ls, &id, after, &repaint);
                    tokio::pin!(catchup_fut);
                    loop {
                        tokio::select! {
                            () = &mut catchup_fut => break,
                            frame = socket.recv(), if !ws_closed => {
                                match frame {
                                    Ok(Some(ev)) => buffer.push(ev),
                                    Ok(None) => {
                                        revoked = socket.close_code() == Some(CLOSE_SESSION_REVOKED);
                                        ws_closed = true;
                                    }
                                    Err(_) => ws_closed = true,
                                }
                            }
                        }
                    }
                    if revoked {
                        store.lock().unwrap().status = SyncStatus::SessionRevoked;
                        repaint();
                        return;
                    }
                }

                // Step 4: Apply buffered events, dropping `seq <= cursor`.
                for ev in buffer {
                    handle_server_event(&client, &token, &store, ls, ev, &repaint).await;
                }

                // Mark online and reset backoff.
                delay = backoff_cfg.initial;
                attempt = 0;
                store.lock().unwrap().status = SyncStatus::Online;
                repaint();
                load_activity(&client, &token, &store).await;
                repaint();

                // Step 5: Flush pending outbox in strict FIFO order.
                let outbox: Vec<(String, SendMessage)> = if let Some(ls) = ls {
                    ls.list_pending_outbox()
                        .into_iter()
                        .map(|row| (row.conversation_id, row.request))
                        .collect()
                } else {
                    store.lock().unwrap().pending_outbox()
                };
                for (conv_id, req) in outbox {
                    if !send_one(&client, &token, &store, ls, &conv_id, req, &repaint).await {
                        break;
                    }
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
                        frame = socket.recv() => {
                            match frame {
                                Ok(Some(ev)) => {
                                    handle_server_event(&client, &token, &store, ls, ev, &repaint).await;
                                }
                                Ok(None) => {
                                    if socket.close_code() == Some(CLOSE_SESSION_REVOKED) {
                                        store.lock().unwrap().status = SyncStatus::SessionRevoked;
                                        repaint();
                                        return;
                                    }
                                    break;
                                }
                                Err(e) => {
                                    log::warn!("v1 socket recv error: {}", e.code);
                                    break;
                                }
                            }
                        }
                        cmd = cmd_rx.recv() => {
                            match cmd {
                                Some(SyncCommand::Send { conversation_id, request }) => {
                                    // Avoid re-sending if already flushed by Step 5.
                                    let still_pending = store
                                        .lock()
                                        .unwrap()
                                        .conversations
                                        .get(&conversation_id)
                                        .is_some_and(|c| {
                                            c.pending
                                                .iter()
                                                .any(|p| p.client_id == request.client_id && p.state == PendingState::Pending)
                                        });
                                    if still_pending {
                                        let _ = send_one(
                                            &client,
                                            &token,
                                            &store,
                                            ls,
                                            &conversation_id,
                                            request,
                                            &repaint,
                                        ).await;
                                    }
                                }
                                Some(SyncCommand::MarkRead { conversation_id, seq }) => {
                                    if let Err(e) = client.read(&token, &conversation_id, ReadCursor { seq }).await {
                                        log::warn!("mark_read failed: {}", e.code);
                                    }
                                }
                                Some(SyncCommand::ToggleReaction {
                                    conversation_id,
                                    message_id,
                                    emoji,
                                    add,
                                }) => {
                                    let res = if add {
                                        client.react(&token, &message_id, &emoji).await
                                    } else {
                                        client.unreact(&token, &message_id, &emoji).await
                                    };
                                    if let Err(e) = res {
                                        log::warn!("reaction toggle failed: {}", e.code);
                                        let mut st = store.lock().unwrap();
                                        st.apply_reaction(&conversation_id, &message_id, &emoji, !add, true);
                                        repaint();
                                    }
                                }
                                Some(SyncCommand::SetPin {
                                    conversation_id,
                                    message_id,
                                    pin,
                                }) => {
                                    let res = if pin {
                                        client.pin(&token, &message_id).await
                                    } else {
                                        client.unpin(&token, &message_id).await
                                    };
                                    if let Err(e) = res {
                                        log::warn!("pin update failed: {}", e.code);
                                        let mut st = store.lock().unwrap();
                                        st.apply_pin(&conversation_id, &message_id, !pin);
                                        if e.code == codes::LIMIT_REACHED {
                                            st.notice = Some(
                                                "Đã đạt giới hạn 20 tin nhắn ghim. Hãy bỏ ghim một tin nhắn trước.".into(),
                                            );
                                        } else {
                                            st.notice = Some("Không thể cập nhật ghim tin nhắn.".into());
                                        }
                                        repaint();
                                    }
                                }
                                Some(SyncCommand::EditMessage {
                                    conversation_id,
                                    message_id,
                                    body,
                                }) => {
                                    match client.edit_message(&token, &message_id, EditMessage { body: body.clone() }).await {
                                        Ok(updated) => {
                                            let edited_at = updated.edited_at.unwrap_or_else(|| Utc::now().to_rfc3339());
                                            let mut st = store.lock().unwrap();
                                            st.apply_edit_local(&conversation_id, &message_id, body, edited_at, ls);
                                            drop(st);
                                            repaint();
                                        }
                                        Err(e) => {
                                            log::warn!("edit_message failed: {}", e.code);
                                            let mut st = store.lock().unwrap();
                                            st.notice = Some(match e.code.as_str() {
                                                codes::FORBIDDEN => "Bạn chỉ có thể chỉnh sửa tin nhắn của mình.".into(),
                                                codes::VERSION_CONFLICT => "Không thể chỉnh sửa tin nhắn đã bị xóa.".into(),
                                                _ => "Không thể chỉnh sửa tin nhắn. Hãy thử lại.".into(),
                                            });
                                            drop(st);
                                            repaint();
                                        }
                                    }
                                }
                                Some(SyncCommand::DeleteMessage {
                                    conversation_id,
                                    message_id,
                                }) => {
                                    match client.delete_message(&token, &message_id).await {
                                        Ok(()) => {
                                            let mut st = store.lock().unwrap();
                                            st.apply_delete_local(&conversation_id, &message_id, ls);
                                            drop(st);
                                            repaint();
                                        }
                                        Err(e) => {
                                            log::warn!("delete_message failed: {}", e.code);
                                            let mut st = store.lock().unwrap();
                                            st.notice = Some(match e.code.as_str() {
                                                codes::FORBIDDEN => "Bạn chỉ có thể xóa tin nhắn của mình.".into(),
                                                _ => "Không thể xóa tin nhắn. Hãy thử lại.".into(),
                                            });
                                            drop(st);
                                            repaint();
                                        }
                                    }
                                }
                                Some(SyncCommand::ConversationCreated) => {
                                    repaint();
                                }
                                Some(SyncCommand::ActivityRead { id }) => {
                                    if let Err(e) = client.mark_activity_read(&token, &id).await {
                                        log::warn!("mark_activity_read failed: {}", e.code);
                                        load_activity(&client, &token, &store).await;
                                        repaint();
                                    }
                                }
                                Some(SyncCommand::ActivityReadAll) => {
                                    if let Err(e) = client.mark_all_activity_read(&token).await {
                                        log::warn!("mark_all_activity_read failed: {}", e.code);
                                        load_activity(&client, &token, &store).await;
                                        repaint();
                                    }
                                }
                                Some(SyncCommand::ActivityLoadMore) => {
                                    let before = store.lock().unwrap().activity.last_id().map(str::to_owned);
                                    let query = ActivityQuery {
                                        filter: Some(ActivityFilter::All),
                                        before,
                                        limit: Some(activity::PAGE_SIZE),
                                    };
                                    let page = client.activity(&token, query).await;
                                    let mut st = store.lock().unwrap();
                                    match page {
                                        Ok(page) => st.activity.append_page(page),
                                        Err(_) => st.activity.loading_more = false,
                                    }
                                    drop(st);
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

/// The order the chat list is drawn in while the pointer is over it: rows already shown keep
/// their place (so a message arriving does not move the row under the cursor), rows that
/// left the list drop out and new ones go to the end until the pointer leaves.
pub fn hold_order(shown: &[String], latest: Vec<String>) -> Vec<String> {
    let mut held: Vec<String> = shown
        .iter()
        .filter(|id| latest.contains(id))
        .cloned()
        .collect();
    held.extend(latest.into_iter().filter(|id| !shown.contains(id)));
    held
}

#[cfg(test)]
mod tests {
    use super::*;
    use vietmeet_client::v1::{CreateConversation, DevSignIn, FakeV1Client, UpdateConversation};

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
    async fn sync_buffers_and_drops_duplicates_during_catchup() {
        let fake = Arc::new(FakeV1Client::default());
        let an = fake
            .dev_sign_in(DevSignIn {
                display_name: "Anh Nguyễn".into(),
                email: "anh@example.test".into(),
            })
            .await
            .unwrap();
        let linh = fake
            .dev_sign_in(DevSignIn {
                display_name: "Linh Phạm".into(),
                email: "linh@example.test".into(),
            })
            .await
            .unwrap();
        let conv = fake
            .create_conversation(
                &an.token,
                CreateConversation {
                    kind: ConversationKind::Direct,
                    member_ids: vec![linh.user.id.clone()],
                    title: None,
                },
            )
            .await
            .unwrap();
        let conv_id = conv.summary.id.clone();

        // Commit seq 1 and seq 2 on the server.
        let m1 = fake
            .send_message(&linh.token, &conv_id, SendMessage::new("c-1", "Tin 1"))
            .await
            .unwrap();
        let m2 = fake
            .send_message(&linh.token, &conv_id, SendMessage::new("c-2", "Tin 2"))
            .await
            .unwrap();

        // Simulate catch-up applying all events up to m2, followed by draining buffered socket
        // events containing a duplicate of m2 and a new m3.
        let mut store = ChatStore::new(an.user.clone());
        store.apply_conversation_detail(conv);
        let events = fake
            .events(&an.token, &conv_id, 0, Some(200))
            .await
            .unwrap();
        assert_eq!(events.last().unwrap().seq, m2.seq);
        store.apply_catchup_events(&conv_id, events);
        assert_eq!(store.conversations[&conv_id].cursor, m2.seq);

        // Buffered duplicate of m2 is dropped.
        assert_eq!(
            store.apply_live_event(
                &conv_id,
                m2.seq,
                ConversationEvent::MessageCreated {
                    message: Box::new(m2.clone()),
                },
            ),
            ApplyOutcome::Duplicate
        );

        // New m3 is applied once.
        let m3 = fake
            .send_message(&linh.token, &conv_id, SendMessage::new("c-3", "Tin 3"))
            .await
            .unwrap();
        let m3_seq = m3.seq;
        assert_eq!(
            store.apply_live_event(
                &conv_id,
                m3_seq,
                ConversationEvent::MessageCreated {
                    message: Box::new(m3),
                },
            ),
            ApplyOutcome::Applied
        );

        let seqs: Vec<u64> = store.conversations[&conv_id]
            .messages
            .iter()
            .map(|m| m.seq)
            .collect();
        assert_eq!(seqs, vec![m1.seq, m2.seq, m3_seq]);
    }

    #[tokio::test]
    async fn live_gap_triggers_catchup_without_duplicates() {
        let fake: Arc<dyn V1Client> = Arc::new(FakeV1Client::default());
        let an = fake
            .dev_sign_in(DevSignIn {
                display_name: "Anh Nguyễn".into(),
                email: "anh@example.test".into(),
            })
            .await
            .unwrap();
        let linh = fake
            .dev_sign_in(DevSignIn {
                display_name: "Linh Phạm".into(),
                email: "linh@example.test".into(),
            })
            .await
            .unwrap();
        let conv = fake
            .create_conversation(
                &an.token,
                CreateConversation {
                    kind: ConversationKind::Direct,
                    member_ids: vec![linh.user.id.clone()],
                    title: None,
                },
            )
            .await
            .unwrap();
        let conv_id = conv.summary.id.clone();

        // Commit 5 messages on the server.
        let mut msgs = Vec::new();
        for i in 1..=5 {
            msgs.push(
                fake.send_message(
                    &linh.token,
                    &conv_id,
                    SendMessage::new(format!("g-{i}"), format!("Tin {i}")),
                )
                .await
                .unwrap(),
            );
        }

        // Seed local store up through the first message only.
        let store = Arc::new(Mutex::new(ChatStore::new(an.user.clone())));
        store.lock().unwrap().apply_conversation_detail(conv);
        let first_seq = msgs[0].seq;
        let last_seq = msgs[4].seq;
        let initial_events: Vec<Event> = fake
            .events(&an.token, &conv_id, 0, Some(200))
            .await
            .unwrap()
            .into_iter()
            .filter(|e| e.seq <= first_seq)
            .collect();
        store
            .lock()
            .unwrap()
            .apply_catchup_events(&conv_id, initial_events);
        assert_eq!(
            store.lock().unwrap().conversations[&conv_id].cursor,
            first_seq
        );

        // Deliver a live event at last_seq (gap: last_seq > first_seq + 1).
        let repaint: Repaint = Arc::new(|| {});
        handle_server_event(
            &fake,
            &an.token,
            &store,
            None,
            ServerEvent::ConversationEvent {
                conversation_id: conv_id.clone(),
                seq: last_seq,
                event: ConversationEvent::MessageCreated {
                    message: Box::new(msgs[4].clone()),
                },
            },
            &repaint,
        )
        .await;

        let snap = store.lock().unwrap().clone();
        let c = &snap.conversations[&conv_id];
        assert_eq!(c.cursor, last_seq);
        let expected_seqs: Vec<u64> = msgs.iter().map(|m| m.seq).collect();
        let seqs: Vec<u64> = c.messages.iter().map(|m| m.seq).collect();
        assert_eq!(seqs, expected_seqs);
        let bodies: Vec<&str> = c.messages.iter().map(|m| m.body.as_str()).collect();
        assert_eq!(bodies, vec!["Tin 1", "Tin 2", "Tin 3", "Tin 4", "Tin 5"]);
    }

    #[tokio::test]
    async fn two_users_exchange_live_messages_and_title_update() {
        let fake = Arc::new(FakeV1Client::default());
        let an = fake
            .dev_sign_in(DevSignIn {
                display_name: "Anh Nguyễn".into(),
                email: "anh@example.test".into(),
            })
            .await
            .unwrap();
        let linh = fake
            .dev_sign_in(DevSignIn {
                display_name: "Linh Phạm".into(),
                email: "linh@example.test".into(),
            })
            .await
            .unwrap();
        let duc = fake
            .dev_sign_in(DevSignIn {
                display_name: "Đức Trần".into(),
                email: "duc@example.test".into(),
            })
            .await
            .unwrap();

        let group = fake
            .create_conversation(
                &an.token,
                CreateConversation {
                    kind: ConversationKind::Group,
                    member_ids: vec![linh.user.id.clone(), duc.user.id.clone()],
                    title: Some("Dự án Sen".into()),
                },
            )
            .await
            .unwrap();
        let gid = group.summary.id.clone();

        let repaint: Repaint = Arc::new(|| {});
        let sync_an = SyncSession::start_with_backoff(
            &Handle::current(),
            fake.clone(),
            an.token.clone(),
            an.user.clone(),
            repaint.clone(),
            fast_backoff(),
        );
        let sync_linh = SyncSession::start_with_backoff(
            &Handle::current(),
            fake.clone(),
            linh.token.clone(),
            linh.user.clone(),
            repaint,
            fast_backoff(),
        );

        wait_until(|| {
            sync_an.snapshot().status == SyncStatus::Online
                && sync_linh.snapshot().status == SyncStatus::Online
        })
        .await;

        sync_an.send(&gid, "Chào buổi sáng");
        wait_until(|| {
            sync_linh
                .snapshot()
                .conversations
                .get(&gid)
                .is_some_and(|c| c.messages.iter().any(|m| m.body == "Chào buổi sáng"))
        })
        .await;

        fake.update_conversation(
            &an.token,
            &gid,
            UpdateConversation {
                title: "Dự án Sen M1".into(),
            },
        )
        .await
        .unwrap();

        wait_until(|| {
            sync_linh
                .snapshot()
                .conversations
                .get(&gid)
                .and_then(|c| c.summary.title.as_deref())
                == Some("Dự án Sen M1")
        })
        .await;
    }

    #[tokio::test]
    async fn failed_send_can_be_retried_idempotently() {
        let fake = Arc::new(FakeV1Client::default());
        let an = fake
            .dev_sign_in(DevSignIn {
                display_name: "Anh Nguyễn".into(),
                email: "anh@example.test".into(),
            })
            .await
            .unwrap();
        let linh = fake
            .dev_sign_in(DevSignIn {
                display_name: "Linh Phạm".into(),
                email: "linh@example.test".into(),
            })
            .await
            .unwrap();
        let conv = fake
            .create_conversation(
                &an.token,
                CreateConversation {
                    kind: ConversationKind::Direct,
                    member_ids: vec![linh.user.id.clone()],
                    title: None,
                },
            )
            .await
            .unwrap();
        let conv_id = conv.summary.id.clone();

        let mut store = ChatStore::new(an.user.clone());
        store.apply_conversation_detail(conv);
        store.enqueue_pending(&conv_id, "retry-1".into(), "Xin chào".into());
        store.mark_send_failed(&conv_id, "retry-1", codes::INTERNAL_ERROR.into());
        assert!(matches!(
            store.conversations[&conv_id].pending[0].state,
            PendingState::Failed { .. }
        ));

        let req = store.retry_failed(&conv_id, "retry-1").unwrap();
        assert_eq!(
            store.conversations[&conv_id].pending[0].state,
            PendingState::Pending
        );

        let sent = fake
            .send_message(&an.token, &conv_id, req.clone())
            .await
            .unwrap();
        // Sending again with the same client_id is idempotent.
        let sent_again = fake.send_message(&an.token, &conv_id, req).await.unwrap();
        assert_eq!(sent.id, sent_again.id);

        store.mark_send_succeeded(&conv_id, sent);
        assert!(store.conversations[&conv_id].pending.is_empty());
        assert_eq!(store.conversations[&conv_id].messages.len(), 1);
    }

    #[test]
    fn reactions_toggle_and_quote_deletion_updates_replies() {
        let me = User {
            id: "u1".into(),
            display_name: "An".into(),
            email: "an@example.test".into(),
            is_admin: false,
        };
        let mut store = ChatStore::new(me.clone());
        let summary = ConversationSummary {
            id: "c1".into(),
            kind: ConversationKind::Direct,
            title: None,
            member_count: 2,
            last_seq: 0,
            read_seq: 0,
            last_message: None,
            muted: false,
        };
        store.apply_conversation_list(vec![summary]);
        let msg1 = Message {
            id: "m1".into(),
            conversation_id: "c1".into(),
            seq: 1,
            client_id: "cid-1".into(),
            author: vietmeet_client::v1::UserRef {
                id: "u1".into(),
                display_name: "An".into(),
            },
            body: "Họp lúc 9 giờ?".into(),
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
            created_at: "2026-12-16T09:00:00Z".into(),
        };
        let msg2 = Message {
            id: "m2".into(),
            conversation_id: "c1".into(),
            seq: 2,
            client_id: "cid-2".into(),
            author: vietmeet_client::v1::UserRef {
                id: "u2".into(),
                display_name: "Linh".into(),
            },
            body: "Đồng ý".into(),
            reply_to: Some(MessageQuote {
                message_id: "m1".into(),
                author: msg1.author.clone(),
                excerpt: "Họp lúc 9 giờ?".into(),
                deleted: false,
            }),
            thread_root_id: None,
            mentions: vec![],
            reactions: vec![],
            pinned: false,
            attachments: vec![],
            announcement_headline: None,
            replies_locked: false,
            edited_at: None,
            deleted: false,
            created_at: "2026-12-16T09:01:00Z".into(),
        };
        store.apply_live_event(
            "c1",
            1,
            ConversationEvent::MessageCreated {
                message: Box::new(msg1),
            },
        );
        store.apply_live_event(
            "c1",
            2,
            ConversationEvent::MessageCreated {
                message: Box::new(msg2),
            },
        );

        // Two members react 👍 then current user removes it.
        store.apply_reaction("c1", "m1", "👍", true, true);
        store.apply_reaction("c1", "m1", "👍", true, false);
        assert_eq!(store.conversations["c1"].messages[0].reactions[0].count, 2);
        assert!(store.conversations["c1"].messages[0].reactions[0].mine);
        store.apply_reaction("c1", "m1", "👍", false, true);
        assert_eq!(store.conversations["c1"].messages[0].reactions[0].count, 1);
        assert!(!store.conversations["c1"].messages[0].reactions[0].mine);

        // The server echo of my own optimistic reaction must not count twice.
        store.apply_reaction("c1", "m1", "👍", true, true);
        let me_id = store.me.id.clone();
        apply_event_unchecked(
            store.conversations.get_mut("c1").unwrap(),
            &me_id,
            2,
            ConversationEvent::ReactionChanged {
                message_id: "m1".into(),
                emoji: "👍".into(),
                user_id: me_id.clone(),
                added: true,
            },
            None,
        );
        assert_eq!(store.conversations["c1"].messages[0].reactions[0].count, 2);
        store.apply_reaction("c1", "m1", "👍", false, true);

        // Pin then delete original message clears pin, reactions, and marks quote deleted.
        store.apply_pin("c1", "m1", true);
        assert_eq!(store.conversations["c1"].pinned_messages().len(), 1);
        store.apply_live_event(
            "c1",
            3,
            ConversationEvent::MessageDeleted {
                message_id: "m1".into(),
            },
        );
        assert!(store.conversations["c1"].messages[0].deleted);
        assert!(!store.conversations["c1"].messages[0].pinned);
        assert!(store.conversations["c1"].messages[0].reactions.is_empty());
        assert!(
            store.conversations["c1"].messages[1]
                .reply_to
                .as_ref()
                .unwrap()
                .deleted
        );
    }

    #[test]
    fn unread_counts_only_other_peoples_messages() {
        let user = |id: &str| User {
            id: id.into(),
            display_name: id.into(),
            email: format!("{id}@example.test"),
            is_admin: false,
        };
        let mut store = ChatStore::new(user("me"));
        store.apply_conversation_list(vec![ConversationSummary {
            id: "c1".into(),
            kind: ConversationKind::Group,
            title: Some("Nhóm".into()),
            member_count: 3,
            last_seq: 0,
            read_seq: 0,
            last_message: None,
            muted: false,
        }]);
        let message = |seq: u64, author: &str| ConversationEvent::MessageCreated {
            message: Box::new(Message {
                id: format!("m{seq}"),
                conversation_id: "c1".into(),
                seq,
                client_id: format!("cid-{seq}"),
                author: vietmeet_client::v1::UserRef {
                    id: author.into(),
                    display_name: author.into(),
                },
                body: "Chào".into(),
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
                created_at: "2026-12-16T09:00:00Z".into(),
            }),
        };
        let unread = |store: &ChatStore| store.conversations["c1"].unread_count("me");
        for (seq, id) in [(1, "me"), (2, "linh"), (3, "an")] {
            store.apply_live_event("c1", seq, ConversationEvent::MemberAdded { user: user(id) });
        }
        assert_eq!(unread(&store), 0, "membership events are not messages");

        store.apply_live_event("c1", 4, message(4, "linh"));
        store.apply_live_event("c1", 5, message(5, "an"));
        store.apply_live_event(
            "c1",
            6,
            ConversationEvent::MessageEdited {
                message_id: "m4".into(),
                body: "Chào cả nhà".into(),
                edited_at: "2026-12-16T09:01:00Z".into(),
            },
        );
        assert_eq!(unread(&store), 2, "an edit adds nothing");
        store.apply_live_event(
            "c1",
            7,
            ConversationEvent::MessageDeleted {
                message_id: "m5".into(),
            },
        );
        assert_eq!(unread(&store), 1, "a deleted message is not unread");
        assert_eq!(store.total_unread(), 1);

        store.update_read_seq("c1", 7);
        assert_eq!(unread(&store), 0);
        store.apply_live_event("c1", 8, message(8, "me"));
        assert_eq!(unread(&store), 0, "my own message is not unread");
    }

    /// Wrapper around `FakeV1Client` that can simulate offline mode and 403 rejection.
    struct ToggleableClient {
        inner: Arc<FakeV1Client>,
        offline: std::sync::atomic::AtomicBool,
        forbid_conversation: Mutex<Option<String>>,
    }

    impl ToggleableClient {
        fn new(inner: Arc<FakeV1Client>) -> Self {
            Self {
                inner,
                offline: std::sync::atomic::AtomicBool::new(false),
                forbid_conversation: Mutex::new(None),
            }
        }

        fn set_offline(&self, offline: bool) {
            self.offline
                .store(offline, std::sync::atomic::Ordering::SeqCst);
        }

        fn is_offline(&self) -> bool {
            self.offline.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    #[async_trait::async_trait]
    impl V1Client for ToggleableClient {
        async fn begin_file_upload(
            &self,
            token: &str,
            request: vietmeet_client::v1::BeginFileUpload,
        ) -> vietmeet_client::Result<vietmeet_client::v1::FileUpload> {
            self.inner.begin_file_upload(token, request).await
        }
        async fn put_file(
            &self,
            token: &str,
            upload: &vietmeet_client::v1::FileUpload,
            bytes: Vec<u8>,
        ) -> vietmeet_client::Result<()> {
            self.inner.put_file(token, upload, bytes).await
        }
        async fn complete_file_upload(
            &self,
            token: &str,
            file: &str,
            version: u32,
        ) -> vietmeet_client::Result<vietmeet_client::v1::FileSummary> {
            self.inner.complete_file_upload(token, file, version).await
        }
        async fn abort_file_upload(
            &self,
            token: &str,
            file: &str,
            version: u32,
        ) -> vietmeet_client::Result<()> {
            self.inner.abort_file_upload(token, file, version).await
        }
        async fn file_download(
            &self,
            token: &str,
            file: &str,
            version: Option<u32>,
        ) -> vietmeet_client::Result<vietmeet_client::v1::FileDownload> {
            self.inner.file_download(token, file, version).await
        }
        async fn get_file(
            &self,
            token: &str,
            download: &vietmeet_client::v1::FileDownload,
        ) -> vietmeet_client::Result<Vec<u8>> {
            self.inner.get_file(token, download).await
        }
        async fn files(
            &self,
            token: &str,
            conversation: &str,
        ) -> vietmeet_client::Result<Vec<vietmeet_client::v1::FileSummary>> {
            self.inner.files(token, conversation).await
        }
        async fn place_call(
            &self,
            token: &str,
            request: vietmeet_client::v1::PlaceCall,
        ) -> vietmeet_client::Result<vietmeet_client::v1::Call> {
            self.inner.place_call(token, request).await
        }
        async fn accept_call(
            &self,
            token: &str,
            id: &str,
        ) -> vietmeet_client::Result<vietmeet_client::v1::Joined> {
            self.inner.accept_call(token, id).await
        }
        async fn decline_call(&self, token: &str, id: &str) -> vietmeet_client::Result<()> {
            self.inner.decline_call(token, id).await
        }
        async fn end_call(&self, token: &str, id: &str) -> vietmeet_client::Result<()> {
            self.inner.end_call(token, id).await
        }
        async fn calls(
            &self,
            token: &str,
            query: vietmeet_client::v1::CallHistoryQuery,
        ) -> vietmeet_client::Result<Vec<vietmeet_client::v1::Call>> {
            self.inner.calls(token, query).await
        }
        async fn speed_dial(
            &self,
            token: &str,
        ) -> vietmeet_client::Result<Vec<vietmeet_client::v1::UserRef>> {
            self.inner.speed_dial(token).await
        }
        async fn add_speed_dial(&self, token: &str, user_id: &str) -> vietmeet_client::Result<()> {
            self.inner.add_speed_dial(token, user_id).await
        }
        async fn remove_speed_dial(
            &self,
            token: &str,
            user_id: &str,
        ) -> vietmeet_client::Result<()> {
            self.inner.remove_speed_dial(token, user_id).await
        }
        async fn dev_sign_in(
            &self,
            req: DevSignIn,
        ) -> vietmeet_client::Result<vietmeet_client::v1::Session> {
            self.inner.dev_sign_in(req).await
        }
        async fn logout(&self, token: &str) -> vietmeet_client::Result<()> {
            self.inner.logout(token).await
        }
        async fn me(&self, token: &str) -> vietmeet_client::Result<User> {
            self.inner.me(token).await
        }
        async fn users(
            &self,
            token: &str,
            q: &str,
            limit: Option<u32>,
        ) -> vietmeet_client::Result<Vec<User>> {
            self.inner.users(token, q, limit).await
        }
        async fn user(&self, token: &str, id: &str) -> vietmeet_client::Result<User> {
            self.inner.user(token, id).await
        }
        async fn conversations(
            &self,
            token: &str,
            limit: Option<u32>,
        ) -> vietmeet_client::Result<Vec<ConversationSummary>> {
            if self.is_offline() {
                return Err(vietmeet_client::ApiError {
                    code: "transport_error".into(),
                });
            }
            self.inner.conversations(token, limit).await
        }
        async fn create_conversation(
            &self,
            token: &str,
            req: CreateConversation,
        ) -> vietmeet_client::Result<Conversation> {
            self.inner.create_conversation(token, req).await
        }
        async fn conversation(
            &self,
            token: &str,
            id: &str,
        ) -> vietmeet_client::Result<Conversation> {
            if self.is_offline() {
                return Err(vietmeet_client::ApiError {
                    code: "transport_error".into(),
                });
            }
            self.inner.conversation(token, id).await
        }
        async fn update_conversation(
            &self,
            token: &str,
            id: &str,
            req: UpdateConversation,
        ) -> vietmeet_client::Result<Conversation> {
            self.inner.update_conversation(token, id, req).await
        }
        async fn add_members(
            &self,
            token: &str,
            id: &str,
            req: vietmeet_client::v1::AddMembers,
        ) -> vietmeet_client::Result<()> {
            self.inner.add_members(token, id, req).await
        }
        async fn remove_member(
            &self,
            token: &str,
            id: &str,
            user_id: &str,
        ) -> vietmeet_client::Result<()> {
            self.inner.remove_member(token, id, user_id).await
        }
        async fn events(
            &self,
            token: &str,
            id: &str,
            after: u64,
            limit: Option<u32>,
        ) -> vietmeet_client::Result<Vec<Event>> {
            if self.is_offline() {
                return Err(vietmeet_client::ApiError {
                    code: "transport_error".into(),
                });
            }
            self.inner.events(token, id, after, limit).await
        }
        async fn messages(
            &self,
            token: &str,
            id: &str,
            before: Option<u64>,
            limit: Option<u32>,
        ) -> vietmeet_client::Result<Vec<Message>> {
            self.inner.messages(token, id, before, limit).await
        }
        async fn send_message(
            &self,
            token: &str,
            id: &str,
            req: SendMessage,
        ) -> vietmeet_client::Result<Message> {
            if self.is_offline() {
                return Err(vietmeet_client::ApiError {
                    code: "transport_error".into(),
                });
            }
            if self.forbid_conversation.lock().unwrap().as_deref() == Some(id) {
                return Err(vietmeet_client::ApiError {
                    code: codes::FORBIDDEN.into(),
                });
            }
            self.inner.send_message(token, id, req).await
        }
        async fn read(
            &self,
            token: &str,
            id: &str,
            req: ReadCursor,
        ) -> vietmeet_client::Result<()> {
            self.inner.read(token, id, req).await
        }
        async fn socket(
            &self,
            token: &str,
        ) -> vietmeet_client::Result<vietmeet_client::v1::V1Socket> {
            if self.is_offline() {
                return Err(vietmeet_client::ApiError {
                    code: "transport_error".into(),
                });
            }
            self.inner.socket(token).await
        }
        async fn react(&self, token: &str, mid: &str, emoji: &str) -> vietmeet_client::Result<()> {
            self.inner.react(token, mid, emoji).await
        }
        async fn unreact(
            &self,
            token: &str,
            mid: &str,
            emoji: &str,
        ) -> vietmeet_client::Result<()> {
            self.inner.unreact(token, mid, emoji).await
        }
        async fn pin(&self, token: &str, mid: &str) -> vietmeet_client::Result<()> {
            self.inner.pin(token, mid).await
        }
        async fn unpin(&self, token: &str, mid: &str) -> vietmeet_client::Result<()> {
            self.inner.unpin(token, mid).await
        }
        async fn pins(&self, token: &str, id: &str) -> vietmeet_client::Result<Vec<Message>> {
            self.inner.pins(token, id).await
        }
        async fn edit_message(
            &self,
            token: &str,
            mid: &str,
            req: EditMessage,
        ) -> vietmeet_client::Result<Message> {
            self.inner.edit_message(token, mid, req).await
        }
        async fn delete_message(&self, token: &str, mid: &str) -> vietmeet_client::Result<()> {
            self.inner.delete_message(token, mid).await
        }
        async fn search(
            &self,
            token: &str,
            query: vietmeet_client::v1::SearchQuery,
        ) -> vietmeet_client::Result<vietmeet_client::v1::SearchResults> {
            self.inner.search(token, query).await
        }
        async fn activity(
            &self,
            token: &str,
            query: ActivityQuery,
        ) -> vietmeet_client::Result<Vec<vietmeet_client::v1::ActivityItem>> {
            self.inner.activity(token, query).await
        }
        async fn activity_unread_count(
            &self,
            token: &str,
        ) -> vietmeet_client::Result<vietmeet_client::v1::UnreadCount> {
            self.inner.activity_unread_count(token).await
        }
        async fn mark_activity_read(&self, token: &str, id: &str) -> vietmeet_client::Result<()> {
            self.inner.mark_activity_read(token, id).await
        }
        async fn mark_all_activity_read(&self, token: &str) -> vietmeet_client::Result<()> {
            self.inner.mark_all_activity_read(token).await
        }
        async fn teams(
            &self,
            token: &str,
        ) -> vietmeet_client::Result<Vec<vietmeet_client::v1::Team>> {
            self.inner.teams(token).await
        }
        async fn create_team(
            &self,
            token: &str,
            request: vietmeet_client::v1::CreateTeam,
        ) -> vietmeet_client::Result<vietmeet_client::v1::TeamDetail> {
            self.inner.create_team(token, request).await
        }
        async fn team(
            &self,
            token: &str,
            id: &str,
        ) -> vietmeet_client::Result<vietmeet_client::v1::TeamDetail> {
            self.inner.team(token, id).await
        }
        async fn update_team(
            &self,
            token: &str,
            id: &str,
            request: vietmeet_client::v1::UpdateTeam,
        ) -> vietmeet_client::Result<vietmeet_client::v1::TeamDetail> {
            self.inner.update_team(token, id, request).await
        }
        async fn add_team_member(
            &self,
            token: &str,
            id: &str,
            request: vietmeet_client::v1::AddTeamMember,
        ) -> vietmeet_client::Result<vietmeet_client::v1::TeamMember> {
            self.inner.add_team_member(token, id, request).await
        }
        async fn set_team_role(
            &self,
            token: &str,
            id: &str,
            user_id: &str,
            request: vietmeet_client::v1::UpdateTeamMember,
        ) -> vietmeet_client::Result<vietmeet_client::v1::TeamMember> {
            self.inner.set_team_role(token, id, user_id, request).await
        }
        async fn remove_team_member(
            &self,
            token: &str,
            id: &str,
            user_id: &str,
        ) -> vietmeet_client::Result<()> {
            self.inner.remove_team_member(token, id, user_id).await
        }
        async fn team_channels(
            &self,
            token: &str,
            id: &str,
        ) -> vietmeet_client::Result<Vec<vietmeet_client::v1::Channel>> {
            self.inner.team_channels(token, id).await
        }
        async fn create_channel(
            &self,
            token: &str,
            id: &str,
            request: vietmeet_client::v1::CreateChannel,
        ) -> vietmeet_client::Result<vietmeet_client::v1::Channel> {
            self.inner.create_channel(token, id, request).await
        }
        async fn update_channel(
            &self,
            token: &str,
            id: &str,
            request: vietmeet_client::v1::UpdateChannel,
        ) -> vietmeet_client::Result<vietmeet_client::v1::Channel> {
            self.inner.update_channel(token, id, request).await
        }
        async fn delete_channel(&self, token: &str, id: &str) -> vietmeet_client::Result<()> {
            self.inner.delete_channel(token, id).await
        }
        async fn add_channel_members(
            &self,
            token: &str,
            id: &str,
            request: vietmeet_client::v1::AddMembers,
        ) -> vietmeet_client::Result<()> {
            self.inner.add_channel_members(token, id, request).await
        }
        async fn remove_channel_member(
            &self,
            token: &str,
            id: &str,
            user_id: &str,
        ) -> vietmeet_client::Result<()> {
            self.inner.remove_channel_member(token, id, user_id).await
        }
        async fn posts(
            &self,
            token: &str,
            id: &str,
            before: Option<u64>,
            limit: Option<u32>,
        ) -> vietmeet_client::Result<Vec<vietmeet_client::v1::Post>> {
            self.inner.posts(token, id, before, limit).await
        }
        async fn post_replies(
            &self,
            token: &str,
            id: &str,
            message_id: &str,
            after: Option<u64>,
            limit: Option<u32>,
        ) -> vietmeet_client::Result<Vec<Message>> {
            self.inner
                .post_replies(token, id, message_id, after, limit)
                .await
        }
        async fn lock_replies(
            &self,
            token: &str,
            message_id: &str,
            locked: bool,
        ) -> vietmeet_client::Result<Message> {
            self.inner.lock_replies(token, message_id, locked).await
        }
        async fn note(
            &self,
            token: &str,
            channel_id: &str,
        ) -> vietmeet_client::Result<vietmeet_client::v1::Note> {
            self.inner.note(token, channel_id).await
        }
        async fn put_note(
            &self,
            token: &str,
            channel_id: &str,
            request: vietmeet_client::v1::PutNote,
        ) -> vietmeet_client::Result<vietmeet_client::v1::Note> {
            self.inner.put_note(token, channel_id, request).await
        }
        async fn links(
            &self,
            token: &str,
            channel_id: &str,
        ) -> vietmeet_client::Result<Vec<vietmeet_client::v1::ChannelLink>> {
            self.inner.links(token, channel_id).await
        }
        async fn add_link(
            &self,
            token: &str,
            channel_id: &str,
            request: vietmeet_client::v1::AddLink,
        ) -> vietmeet_client::Result<vietmeet_client::v1::ChannelLink> {
            self.inner.add_link(token, channel_id, request).await
        }
        async fn delete_link(
            &self,
            token: &str,
            channel_id: &str,
            link_id: &str,
        ) -> vietmeet_client::Result<()> {
            self.inner.delete_link(token, channel_id, link_id).await
        }
        async fn create_meeting(
            &self,
            token: &str,
            request: vietmeet_client::v1::CreateMeeting,
        ) -> vietmeet_client::Result<vietmeet_client::v1::MeetingDetail> {
            self.inner.create_meeting(token, request).await
        }
        async fn meetings(
            &self,
            token: &str,
            query: vietmeet_client::v1::MeetingQuery,
        ) -> vietmeet_client::Result<Vec<vietmeet_client::v1::MeetingDetail>> {
            self.inner.meetings(token, query).await
        }
        async fn meeting(
            &self,
            token: &str,
            code: &str,
        ) -> vietmeet_client::Result<vietmeet_client::v1::MeetingDetail> {
            self.inner.meeting(token, code).await
        }
        async fn update_meeting(
            &self,
            token: &str,
            code: &str,
            request: vietmeet_client::v1::UpdateMeeting,
        ) -> vietmeet_client::Result<vietmeet_client::v1::MeetingDetail> {
            self.inner.update_meeting(token, code, request).await
        }
        async fn cancel_meeting(&self, token: &str, code: &str) -> vietmeet_client::Result<()> {
            self.inner.cancel_meeting(token, code).await
        }
        async fn join_meeting(
            &self,
            token: &str,
            code: &str,
        ) -> vietmeet_client::Result<vietmeet_client::v1::JoinResult> {
            self.inner.join_meeting(token, code).await
        }
        async fn leave_meeting(&self, token: &str, code: &str) -> vietmeet_client::Result<()> {
            self.inner.leave_meeting(token, code).await
        }
        async fn meeting_participants(
            &self,
            token: &str,
            code: &str,
        ) -> vietmeet_client::Result<Vec<vietmeet_client::v1::Participant>> {
            self.inner.meeting_participants(token, code).await
        }
        async fn admit_participant(
            &self,
            token: &str,
            code: &str,
            id: &str,
        ) -> vietmeet_client::Result<vietmeet_client::v1::Participant> {
            self.inner.admit_participant(token, code, id).await
        }
        async fn deny_participant(
            &self,
            token: &str,
            code: &str,
            id: &str,
        ) -> vietmeet_client::Result<vietmeet_client::v1::Participant> {
            self.inner.deny_participant(token, code, id).await
        }
        async fn set_participant_role(
            &self,
            token: &str,
            code: &str,
            id: &str,
            role: vietmeet_client::v1::MeetingRole,
        ) -> vietmeet_client::Result<vietmeet_client::v1::Participant> {
            self.inner.set_participant_role(token, code, id, role).await
        }
        async fn remove_participant(
            &self,
            token: &str,
            code: &str,
            id: &str,
        ) -> vietmeet_client::Result<()> {
            self.inner.remove_participant(token, code, id).await
        }
        async fn set_hand(
            &self,
            token: &str,
            code: &str,
            raised: bool,
        ) -> vietmeet_client::Result<vietmeet_client::v1::Participant> {
            self.inner.set_hand(token, code, raised).await
        }
        async fn lower_hand(
            &self,
            token: &str,
            code: &str,
            id: &str,
        ) -> vietmeet_client::Result<vietmeet_client::v1::Participant> {
            self.inner.lower_hand(token, code, id).await
        }
        async fn send_meeting_reaction(
            &self,
            token: &str,
            code: &str,
            emoji: &str,
        ) -> vietmeet_client::Result<()> {
            self.inner.send_meeting_reaction(token, code, emoji).await
        }
        async fn set_recording(
            &self,
            token: &str,
            code: &str,
            active: bool,
        ) -> vietmeet_client::Result<()> {
            self.inner.set_recording(token, code, active).await
        }
        async fn attendance_csv(
            &self,
            token: &str,
            code: &str,
        ) -> vietmeet_client::Result<Vec<u8>> {
            self.inner.attendance_csv(token, code).await
        }
        async fn file_versions(
            &self,
            token: &str,
            file: &str,
        ) -> vietmeet_client::Result<Vec<vietmeet_client::v1::FileVersionInfo>> {
            self.inner.file_versions(token, file).await
        }
        async fn file_comments(
            &self,
            token: &str,
            file: &str,
        ) -> vietmeet_client::Result<Vec<vietmeet_client::v1::FileComment>> {
            self.inner.file_comments(token, file).await
        }
        async fn add_file_comment(
            &self,
            token: &str,
            file: &str,
            request: vietmeet_client::v1::AddFileComment,
        ) -> vietmeet_client::Result<vietmeet_client::v1::FileComment> {
            self.inner.add_file_comment(token, file, request).await
        }
        async fn set_presence(
            &self,
            token: &str,
            request: vietmeet_client::v1::SetPresence,
        ) -> vietmeet_client::Result<vietmeet_client::v1::Presence> {
            self.inner.set_presence(token, request).await
        }
        async fn set_idle(&self, token: &str, idle: bool) -> vietmeet_client::Result<()> {
            self.inner.set_idle(token, idle).await
        }
        async fn presence(
            &self,
            token: &str,
            user_ids: &[String],
        ) -> vietmeet_client::Result<std::collections::HashMap<String, vietmeet_client::v1::Presence>>
        {
            self.inner.presence(token, user_ids).await
        }
        async fn set_muted(
            &self,
            token: &str,
            conversation: &str,
            muted: bool,
        ) -> vietmeet_client::Result<ConversationSummary> {
            self.inner.set_muted(token, conversation, muted).await
        }
        async fn feco_exchange(
            &self,
            request: vietmeet_client::v1::FecoExchange,
        ) -> vietmeet_client::Result<vietmeet_client::v1::Session> {
            self.inner.feco_exchange(request).await
        }
        async fn auth_config(&self) -> vietmeet_client::Result<vietmeet_client::v1::AuthConfig> {
            self.inner.auth_config().await
        }
        async fn policies(
            &self,
            token: &str,
        ) -> vietmeet_client::Result<vietmeet_client::v1::Policies> {
            self.inner.policies(token).await
        }
        async fn set_policies(
            &self,
            token: &str,
            request: vietmeet_client::v1::Policies,
        ) -> vietmeet_client::Result<vietmeet_client::v1::Policies> {
            self.inner.set_policies(token, request).await
        }
        async fn presence_socket(
            &self,
            token: &str,
        ) -> vietmeet_client::Result<vietmeet_client::V1Socket> {
            if self.is_offline() {
                return Err(vietmeet_client::ApiError {
                    code: "transport_error".into(),
                });
            }
            self.inner.presence_socket(token).await
        }
    }

    #[tokio::test]
    async fn offline_outbox_replays_in_order_and_continues_after_403() {
        let dir = std::env::temp_dir().join(format!(
            "vietmeet-sync-offline-{}-{}",
            std::process::id(),
            Uuid::new_v4()
        ));
        let fake = Arc::new(FakeV1Client::default());
        let an = fake
            .dev_sign_in(DevSignIn {
                display_name: "An".into(),
                email: "an@example.test".into(),
            })
            .await
            .unwrap();
        let linh = fake
            .dev_sign_in(DevSignIn {
                display_name: "Linh".into(),
                email: "linh@example.test".into(),
            })
            .await
            .unwrap();
        let duc = fake
            .dev_sign_in(DevSignIn {
                display_name: "Đức".into(),
                email: "duc@example.test".into(),
            })
            .await
            .unwrap();
        let c1 = fake
            .create_conversation(
                &an.token,
                CreateConversation {
                    kind: ConversationKind::Direct,
                    member_ids: vec![linh.user.id.clone()],
                    title: None,
                },
            )
            .await
            .unwrap();
        let c2 = fake
            .create_conversation(
                &an.token,
                CreateConversation {
                    kind: ConversationKind::Group,
                    member_ids: vec![linh.user.id.clone(), duc.user.id.clone()],
                    title: Some("Nhóm kiểm thử".into()),
                },
            )
            .await
            .unwrap();

        let toggle = Arc::new(ToggleableClient::new(fake.clone()));
        let ls = LocalStore::open(&dir, &an.user.id).unwrap();
        let session = SyncSession::start_full(
            &Handle::current(),
            toggle.clone(),
            an.token.clone(),
            an.user.clone(),
            Arc::new(|| {}),
            fast_backoff(),
            Some(ls.clone()),
        );
        wait_until(|| {
            let s = session.snapshot();
            s.status == SyncStatus::Online && s.conversations.len() == 2
        })
        .await;

        // Go offline and recreate session (simulating app restart without network).
        drop(session);
        toggle.set_offline(true);
        let offline_session = SyncSession::start_full(
            &Handle::current(),
            toggle.clone(),
            an.token.clone(),
            an.user.clone(),
            Arc::new(|| {}),
            fast_backoff(),
            Some(ls.clone()),
        );
        // Cached conversations are immediately available offline!
        assert_eq!(offline_session.snapshot().conversations.len(), 2);

        // Queue two messages in c1 while offline.
        offline_session.send(&c1.summary.id, "Một");
        offline_session.send(&c1.summary.id, "Hai");
        assert_eq!(
            offline_session.snapshot().conversations[&c1.summary.id]
                .pending
                .len(),
            2
        );

        // Reconnect: both messages must arrive once each in exact FIFO order.
        toggle.set_offline(false);
        wait_until(|| {
            let snap = offline_session.snapshot();
            let conv = &snap.conversations[&c1.summary.id];
            conv.pending.is_empty() && conv.messages.len() == 2
        })
        .await;
        let bodies: Vec<String> = offline_session.snapshot().conversations[&c1.summary.id]
            .messages
            .iter()
            .map(|m| m.body.clone())
            .collect();
        assert_eq!(bodies, vec!["Một", "Hai"]);

        // Now test 403 on first queued item in c2 while second item in c1 still succeeds.
        drop(offline_session);
        toggle.set_offline(true);
        *toggle.forbid_conversation.lock().unwrap() = Some(c2.summary.id.clone());
        let session2 = SyncSession::start_full(
            &Handle::current(),
            toggle.clone(),
            an.token.clone(),
            an.user.clone(),
            Arc::new(|| {}),
            fast_backoff(),
            Some(ls.clone()),
        );
        session2.send(&c2.summary.id, "Sẽ bị 403");
        session2.send(&c1.summary.id, "Ba");
        toggle.set_offline(false);
        wait_until(|| {
            let snap = session2.snapshot();
            let c2_failed = snap.conversations[&c2.summary.id]
                .pending
                .iter()
                .any(|p| matches!(p.state, PendingState::Failed { .. }));
            let c1_delivered = snap.conversations[&c1.summary.id]
                .messages
                .iter()
                .any(|m| m.body == "Ba");
            c2_failed && c1_delivered
        })
        .await;

        drop(session2);
        let _ = std::fs::remove_dir_all(dir);
    }
    #[test]
    fn chat_list_leaves_out_channels_and_meeting_chats_without_messages() {
        let me = User {
            id: "me".into(),
            display_name: "me".into(),
            email: "me@example.test".into(),
            is_admin: false,
        };
        let summary = |id: &str, kind: ConversationKind, last_seq: u64| ConversationSummary {
            id: id.into(),
            kind,
            title: Some(id.into()),
            member_count: 2,
            last_seq,
            read_seq: 0,
            last_message: None,
            muted: false,
        };
        let mut store = ChatStore::new(me);
        store.apply_conversation_list(vec![
            summary("direct", ConversationKind::Direct, 0),
            summary("group", ConversationKind::Group, 0),
            summary("channel", ConversationKind::Channel, 4),
            // Joining a meeting takes a `seq` for the membership event, but nobody wrote.
            summary("meeting-quiet", ConversationKind::Meeting, 1),
        ]);
        let mut loud = summary("meeting-loud", ConversationKind::Meeting, 2);
        loud.last_message = Some(MessagePreview {
            message_id: "m1".into(),
            author: vietmeet_client::v1::UserRef {
                id: "other".into(),
                display_name: "other".into(),
            },
            excerpt: "Xin chào".into(),
            deleted: false,
            created_at: "2026-12-16T09:00:00Z".into(),
        });
        store.apply_conversation_list(vec![
            summary("direct", ConversationKind::Direct, 0),
            summary("group", ConversationKind::Group, 0),
            summary("channel", ConversationKind::Channel, 4),
            summary("meeting-quiet", ConversationKind::Meeting, 1),
            loud,
        ]);
        let mut ids = store.chat_list_ids();
        ids.sort();
        assert_eq!(ids, ["direct", "group", "meeting-loud"]);
    }

    #[test]
    fn hold_order_keeps_shown_rows_in_place() {
        let ids = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        // "c" moved to the top upstream; the row under the pointer stays where it was.
        assert_eq!(
            hold_order(&ids(&["a", "b", "c"]), ids(&["c", "a", "b"])),
            ids(&["a", "b", "c"])
        );
        // A new row goes last, a removed one drops out.
        assert_eq!(
            hold_order(&ids(&["a", "b", "c"]), ids(&["d", "c", "a"])),
            ids(&["a", "c", "d"])
        );
        assert!(hold_order(&[], ids(&["a"])) == ids(&["a"]));
    }
}

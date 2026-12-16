use std::{
    collections::{BTreeSet, HashMap},
    sync::{Arc, Mutex},
};

use async_trait::async_trait;
use tokio::sync::broadcast;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};
use vietmeet_core::v1::*;

use super::{Connection, FixturePush, V1Client, V1Socket};
use crate::{Result, http::error};

/// In-memory desktop fixture with a seeded directory and independent sign-in sessions.
#[derive(Clone)]
pub struct FakeV1Client(Arc<Mutex<Fixture>>);

struct Fixture {
    users: HashMap<String, User>,
    sessions: HashMap<String, String>,
    rooms: HashMap<String, Room>,
    channels: HashMap<String, broadcast::Sender<FixturePush>>,
    next_id: u64,
}

struct Room {
    id: String,
    kind: ConversationKind,
    title: Option<String>,
    owner: String,
    members: HashMap<String, u64>,
    events: Vec<Event>,
    messages: Vec<Message>,
    /// `(message id, user id, emoji)` in the order added.
    reactions: Vec<(String, String, String)>,
    /// Pinned message ids, oldest pin first.
    pins: Vec<String>,
    activity: u64,
}

impl Default for FakeV1Client {
    fn default() -> Self {
        let mut fixture = Fixture {
            users: HashMap::new(),
            sessions: HashMap::new(),
            rooms: HashMap::new(),
            channels: HashMap::new(),
            next_id: 0,
        };
        for (name, email) in [
            ("Anh Nguyễn", "anh@example.test"),
            ("Đức Trần", "duc@example.test"),
            ("Linh Phạm", "linh@example.test"),
        ] {
            fixture.add_user(name, email);
        }
        Self(Arc::new(Mutex::new(fixture)))
    }
}

impl Fixture {
    fn next_id(&mut self) -> String {
        self.next_id += 1;
        format!("00000000-0000-4000-8000-{:012x}", self.next_id)
    }

    fn add_user(&mut self, name: &str, email: &str) -> User {
        let id = self.next_id();
        let user = User {
            id: id.clone(),
            display_name: name.into(),
            email: email.into(),
            is_admin: false,
        };
        self.users.insert(id, user.clone());
        user
    }

    fn sign_in(&mut self, name: &str, email: &str) -> Session {
        let existing = self.users.values_mut().find(|user| user.email == email);
        let user = match existing {
            Some(user) => {
                user.display_name = name.into();
                user.clone()
            }
            None => self.add_user(name, email),
        };
        let token = self.next_id();
        self.sessions.insert(token.clone(), user.id.clone());
        Session { token, user }
    }

    fn signed_in(&self, token: &str) -> Result<&str> {
        self.sessions
            .get(token)
            .map(String::as_str)
            .ok_or_else(|| error(codes::INVALID_TOKEN))
    }

    fn user(&self, id: &str) -> Result<&User> {
        self.users
            .get(id)
            .ok_or_else(|| error(codes::USER_NOT_FOUND))
    }

    fn publish(&self, user: &str, push: FixturePush) {
        if let Some(channel) = self.channels.get(user) {
            let _ = channel.send(push);
        }
    }

    fn upsert(&self, room: &Room) {
        for user in room.members.keys() {
            self.publish(
                user,
                FixturePush::Event(ServerEvent::ConversationUpserted {
                    conversation: room.summary(user),
                }),
            );
        }
    }

    fn publish_events(&self, id: &str, after: usize, upsert: bool) {
        let room = &self.rooms[id];
        if upsert {
            self.upsert(room);
        }
        for event in &room.events[after..] {
            for user in room.members.keys() {
                self.publish(
                    user,
                    FixturePush::Event(ServerEvent::ConversationEvent {
                        conversation_id: id.into(),
                        seq: event.seq,
                        event: event.event.clone(),
                    }),
                );
            }
        }
    }

    fn room(&self, user: &str, id: &str) -> Result<&Room> {
        self.rooms
            .get(id)
            .filter(|room| room.members.contains_key(user))
            .ok_or_else(|| error(codes::CONVERSATION_NOT_FOUND))
    }

    /// The id of the room holding `message_id`, if `user` is a member of it.
    fn message_room(&self, user: &str, message_id: &str) -> Result<String> {
        self.rooms
            .values()
            .find(|room| {
                room.members.contains_key(user)
                    && room.messages.iter().any(|message| message.id == message_id)
            })
            .map(|room| room.id.clone())
            .ok_or_else(|| error(codes::MESSAGE_NOT_FOUND))
    }

    fn room_mut(&mut self, user: &str, id: &str) -> Result<&mut Room> {
        self.rooms
            .get_mut(id)
            .filter(|room| room.members.contains_key(user))
            .ok_or_else(|| error(codes::CONVERSATION_NOT_FOUND))
    }

    fn detail(&self, room: &Room, user: &str) -> Conversation {
        let mut members: Vec<_> = room
            .members
            .keys()
            .map(|id| self.users[id].clone())
            .collect();
        members.sort_by(|a, b| a.id.cmp(&b.id));
        Conversation {
            summary: room.summary(user),
            members,
        }
    }
}

impl Room {
    fn summary(&self, user: &str) -> ConversationSummary {
        ConversationSummary {
            id: self.id.clone(),
            kind: self.kind,
            title: self.title.clone(),
            member_count: self.members.len() as u32,
            last_seq: self.events.len() as u64,
            read_seq: self.members[user],
            last_message: self.messages.last().map(|message| MessagePreview {
                message_id: message.id.clone(),
                author: message.author.clone(),
                excerpt: message.body.chars().take(160).collect(),
                deleted: message.deleted,
                created_at: message.created_at.clone(),
            }),
            muted: false,
        }
    }

    /// The message as `viewer` sees it: reactions, pin and quote state are derived here.
    fn view(&self, message: &Message, viewer: &str) -> Message {
        let mut view = message.clone();
        if let Some(quote) = &mut view.reply_to
            && self
                .messages
                .iter()
                .any(|original| original.id == quote.message_id && original.deleted)
        {
            quote.deleted = true;
            quote.excerpt.clear();
        }
        for (id, user, emoji) in &self.reactions {
            if *id != message.id {
                continue;
            }
            let mine = user == viewer;
            match view.reactions.iter_mut().find(|r| r.emoji == *emoji) {
                Some(count) => {
                    count.count += 1;
                    count.mine |= mine;
                }
                None => view.reactions.push(ReactionCount {
                    emoji: emoji.clone(),
                    count: 1,
                    mine,
                }),
            }
        }
        view.pinned = self.pins.contains(&message.id);
        view
    }

    fn is_deleted(&self, message_id: &str) -> bool {
        self.messages
            .iter()
            .any(|message| message.id == message_id && message.deleted)
    }

    fn add(&mut self, activity: u64, event: ConversationEvent) {
        self.activity = activity;
        self.events.push(Event {
            seq: self.events.len() as u64 + 1,
            event,
        });
    }

    fn group(&self) -> Result<()> {
        if self.kind == ConversationKind::Group {
            Ok(())
        } else {
            Err(error(codes::FORBIDDEN))
        }
    }
}

impl FakeV1Client {
    fn set_reaction(&self, token: &str, message_id: &str, emoji: &str, added: bool) -> Result<()> {
        if !is_reaction_emoji(emoji) {
            return Err(error(codes::INVALID_REQUEST));
        }
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        let room_id = state.message_room(&user, message_id)?;
        let room = state.room_mut(&user, &room_id)?;
        if room.is_deleted(message_id) {
            return if added {
                Err(error(codes::MESSAGE_NOT_FOUND))
            } else {
                Ok(())
            };
        }
        let key = (message_id.to_owned(), user.clone(), emoji.to_owned());
        let present = room.reactions.contains(&key);
        if present == added {
            return Ok(());
        }
        if added {
            room.reactions.push(key);
        } else {
            room.reactions.retain(|reaction| *reaction != key);
        }
        let after = room.events.len();
        let activity = room.activity;
        room.add(
            activity,
            ConversationEvent::ReactionChanged {
                message_id: message_id.into(),
                emoji: emoji.into(),
                user_id: user,
                added,
            },
        );
        state.publish_events(&room_id, after, false);
        Ok(())
    }

    fn set_pin(&self, token: &str, message_id: &str, pinned: bool) -> Result<()> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        let room_id = state.message_room(&user, message_id)?;
        let room = state.room_mut(&user, &room_id)?;
        if room.is_deleted(message_id) {
            return if pinned {
                Err(error(codes::MESSAGE_NOT_FOUND))
            } else {
                Ok(())
            };
        }
        if room.pins.iter().any(|pin| pin == message_id) == pinned {
            return Ok(());
        }
        if pinned {
            if room.pins.len() >= MAX_PINS {
                return Err(error(codes::LIMIT_REACHED));
            }
            room.pins.push(message_id.into());
        } else {
            room.pins.retain(|pin| pin != message_id);
        }
        let after = room.events.len();
        let activity = room.activity;
        room.add(
            activity,
            ConversationEvent::PinChanged {
                message_id: message_id.into(),
                pinned,
                by: user,
            },
        );
        state.publish_events(&room_id, after, false);
        Ok(())
    }
}

fn folded(text: &str) -> String {
    text.to_lowercase()
        .replace('đ', "d")
        .nfd()
        .filter(|&c| !is_combining_mark(c))
        .collect()
}

fn limit(value: Option<u32>) -> usize {
    value.unwrap_or(50).min(200) as usize
}

#[async_trait]
impl V1Client for FakeV1Client {
    async fn dev_sign_in(&self, request: DevSignIn) -> Result<Session> {
        let (name, email) = request
            .normalized()
            .ok_or_else(|| error(codes::INVALID_REQUEST))?;
        Ok(self.0.lock().unwrap().sign_in(name, &email))
    }

    async fn logout(&self, token: &str) -> Result<()> {
        let mut state = self.0.lock().unwrap();
        let id = state
            .sessions
            .remove(token)
            .ok_or_else(|| error(codes::INVALID_TOKEN))?;
        state.publish(&id, FixturePush::Revoked(token.into()));
        Ok(())
    }

    async fn me(&self, token: &str) -> Result<User> {
        let state = self.0.lock().unwrap();
        Ok(state.user(state.signed_in(token)?)?.clone())
    }

    async fn users(&self, token: &str, q: &str, max: Option<u32>) -> Result<Vec<User>> {
        let state = self.0.lock().unwrap();
        state.signed_in(token)?;
        if q.contains('\0') {
            return Err(error(codes::INVALID_REQUEST));
        }
        let q = folded(q);
        let mut users: Vec<_> = state
            .users
            .values()
            .filter(|user| {
                folded(&user.display_name).contains(&q) || folded(&user.email).contains(&q)
            })
            .cloned()
            .collect();
        users.sort_by_key(|user| (user.display_name.to_lowercase(), user.id.clone()));
        users.truncate(limit(max));
        Ok(users)
    }

    async fn user(&self, token: &str, id: &str) -> Result<User> {
        let state = self.0.lock().unwrap();
        state.signed_in(token)?;
        Ok(state.user(id)?.clone())
    }

    async fn conversations(
        &self,
        token: &str,
        max: Option<u32>,
    ) -> Result<Vec<ConversationSummary>> {
        let state = self.0.lock().unwrap();
        let user = state.signed_in(token)?;
        let mut rooms: Vec<_> = state
            .rooms
            .values()
            .filter(|room| room.members.contains_key(user))
            .collect();
        rooms.sort_by_key(|room| std::cmp::Reverse(room.activity));
        Ok(rooms
            .into_iter()
            .take(max.map_or(usize::MAX, |max| limit(Some(max))))
            .map(|room| room.summary(user))
            .collect())
    }

    async fn create_conversation(
        &self,
        token: &str,
        request: CreateConversation,
    ) -> Result<Conversation> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        if request.kind == ConversationKind::Direct && request.member_ids.len() != 1 {
            return Err(error(codes::INVALID_REQUEST));
        }
        let mut ids: BTreeSet<_> = request.member_ids.into_iter().collect();
        ids.remove(&user);
        let title = match request.kind {
            ConversationKind::Direct if ids.len() == 1 => None,
            ConversationKind::Group if ids.len() > MAX_GROUP_OTHERS => {
                return Err(error(codes::LIMIT_REACHED));
            }
            ConversationKind::Group if ids.len() >= 2 => request
                .title
                .map(|title| title.trim().to_owned())
                .filter(|title| !title.is_empty()),
            _ => return Err(error(codes::INVALID_REQUEST)),
        };
        if title.as_ref().is_some_and(|title| title.contains('\0')) {
            return Err(error(codes::INVALID_REQUEST));
        }
        ids.insert(user.clone());
        let users: Vec<User> = ids
            .iter()
            .map(|id| state.user(id).cloned())
            .collect::<Result<_>>()?;
        if request.kind == ConversationKind::Direct
            && let Some(room) = state.rooms.values().find(|room| {
                room.kind == ConversationKind::Direct
                    && ids.iter().all(|id| room.members.contains_key(id))
            })
        {
            return Ok(state.detail(room, &user));
        }
        let id = state.next_id();
        let mut room = Room {
            id: id.clone(),
            kind: request.kind,
            title,
            owner: user.clone(),
            members: ids.into_iter().map(|id| (id, 0)).collect(),
            events: Vec::new(),
            messages: Vec::new(),
            reactions: Vec::new(),
            pins: Vec::new(),
            activity: state.next_id,
        };
        for user in users {
            room.add(state.next_id, ConversationEvent::MemberAdded { user });
        }
        let detail = state.detail(&room, &user);
        state.rooms.insert(id.clone(), room);
        state.publish_events(&id, 0, true);
        Ok(detail)
    }

    async fn conversation(&self, token: &str, id: &str) -> Result<Conversation> {
        let state = self.0.lock().unwrap();
        let user = state.signed_in(token)?;
        Ok(state.detail(state.room(user, id)?, user))
    }

    async fn update_conversation(
        &self,
        token: &str,
        id: &str,
        request: UpdateConversation,
    ) -> Result<Conversation> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        let title = request.title.trim();
        state.room(&user, id)?.group()?;
        if title.is_empty() || title.contains('\0') {
            return Err(error(codes::INVALID_REQUEST));
        }
        state.next_id += 1;
        let activity = state.next_id;
        let room = state.room_mut(&user, id)?;
        if room.title.as_deref() != Some(title) {
            let after = room.events.len();
            room.title = Some(title.into());
            room.add(
                activity,
                ConversationEvent::TitleUpdated {
                    title: title.into(),
                },
            );
            state.publish_events(id, after, true);
        }
        Ok(state.detail(state.room(&user, id)?, &user))
    }

    async fn add_members(&self, token: &str, id: &str, request: AddMembers) -> Result<()> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        let room = state.room(&user, id)?;
        room.group()?;
        let ids: BTreeSet<_> = request
            .user_ids
            .into_iter()
            .filter(|id| !room.members.contains_key(id))
            .collect();
        if ids.len() + room.members.len() > MAX_GROUP_OTHERS + 1 {
            return Err(error(codes::LIMIT_REACHED));
        }
        let users: Vec<User> = ids
            .iter()
            .map(|id| state.user(id).cloned())
            .collect::<Result<_>>()?;
        if users.is_empty() {
            return Ok(());
        }
        state.next_id += 1;
        let activity = state.next_id;
        let room = state.room_mut(&user, id)?;
        let after = room.events.len();
        for user in users {
            room.members.insert(user.id.clone(), 0);
            room.add(activity, ConversationEvent::MemberAdded { user });
        }
        state.publish_events(id, after, true);
        Ok(())
    }

    async fn remove_member(&self, token: &str, id: &str, user_id: &str) -> Result<()> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        let user_id = if user_id == "me" { &user } else { user_id };
        state.next_id += 1;
        let activity = state.next_id;
        let room = state.room_mut(&user, id)?;
        room.group()?;
        if user != user_id && user != room.owner {
            return Err(error(codes::FORBIDDEN));
        }
        if room.members.remove(user_id).is_none() {
            return Ok(());
        }
        if room.owner == user_id
            && let Some(next) = room.members.keys().min()
        {
            room.owner = next.clone();
        }
        let after = room.events.len();
        room.add(
            activity,
            ConversationEvent::MemberRemoved {
                user_id: user_id.into(),
            },
        );
        state.publish_events(id, after, true);
        state.publish(
            user_id,
            FixturePush::Event(ServerEvent::ConversationRemoved {
                conversation_id: id.into(),
            }),
        );
        Ok(())
    }

    async fn events(
        &self,
        token: &str,
        id: &str,
        after: u64,
        max: Option<u32>,
    ) -> Result<Vec<Event>> {
        let state = self.0.lock().unwrap();
        let room = state.room(state.signed_in(token)?, id)?;
        Ok(room
            .events
            .iter()
            .filter(|event| event.seq > after)
            .take(limit(max))
            .cloned()
            .collect())
    }

    async fn messages(
        &self,
        token: &str,
        id: &str,
        before: Option<u64>,
        max: Option<u32>,
    ) -> Result<Vec<Message>> {
        let state = self.0.lock().unwrap();
        let user = state.signed_in(token)?;
        let room = state.room(user, id)?;
        Ok(room
            .messages
            .iter()
            .rev()
            .filter(|message| before.is_none_or(|seq| message.seq < seq))
            .take(limit(max))
            .map(|message| room.view(message, user))
            .collect())
    }

    async fn send_message(&self, token: &str, id: &str, request: SendMessage) -> Result<Message> {
        let mut state = self.0.lock().unwrap();
        let user = state.user(state.signed_in(token)?)?.clone();
        let room = state.room(&user.id, id)?;
        if !request.is_valid() {
            return Err(error(codes::INVALID_REQUEST));
        }
        if let Some(message) = room
            .messages
            .iter()
            .find(|message| message.author.id == user.id && message.client_id == request.client_id)
        {
            return Ok(room.view(message, &user.id));
        }
        let reply_to = match &request.reply_to_id {
            None => None,
            Some(reply) => {
                let original = room
                    .messages
                    .iter()
                    .find(|message| message.id == *reply)
                    .ok_or_else(|| error(codes::INVALID_REQUEST))?;
                Some(MessageQuote {
                    message_id: original.id.clone(),
                    author: original.author.clone(),
                    excerpt: original.body.chars().take(160).collect(),
                    deleted: false,
                })
            }
        };
        // Ids that are not current members are dropped, as the server does.
        let mut mentions: Vec<String> = request
            .mentions
            .into_iter()
            .filter(|mention| room.members.contains_key(mention))
            .collect();
        mentions.sort();
        mentions.dedup();
        let message_id = state.next_id();
        let activity = state.next_id;
        let room = state.room_mut(&user.id, id)?;
        let after = room.events.len();
        let message = Message {
            id: message_id,
            conversation_id: id.into(),
            seq: after as u64 + 1,
            client_id: request.client_id,
            author: UserRef {
                id: user.id.clone(),
                display_name: user.display_name,
            },
            body: request.body,
            reply_to,
            thread_root_id: None,
            mentions,
            reactions: Vec::new(),
            pinned: false,
            attachments: Vec::new(),
            announcement_headline: None,
            replies_locked: false,
            edited_at: None,
            deleted: false,
            created_at: "2026-01-01T00:00:00Z".into(),
        };
        room.messages.push(message.clone());
        room.add(
            activity,
            ConversationEvent::MessageCreated {
                message: Box::new(message.clone()),
            },
        );
        let view = room.view(&message, &user.id);
        state.publish_events(id, after, false);
        Ok(view)
    }

    async fn read(&self, token: &str, id: &str, request: ReadCursor) -> Result<()> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        let room = state.room_mut(&user, id)?;
        let seq = request.seq.min(room.events.len() as u64);
        let read_seq = room.members.get_mut(&user).expect("checked membership");
        if seq > *read_seq {
            *read_seq = seq;
            state.publish(
                &user,
                FixturePush::Event(ServerEvent::ReadUpdated {
                    conversation_id: id.into(),
                    read_seq: seq,
                }),
            );
        }
        Ok(())
    }

    async fn react(&self, token: &str, message_id: &str, emoji: &str) -> Result<()> {
        self.set_reaction(token, message_id, emoji, true)
    }

    async fn unreact(&self, token: &str, message_id: &str, emoji: &str) -> Result<()> {
        self.set_reaction(token, message_id, emoji, false)
    }

    async fn pin(&self, token: &str, message_id: &str) -> Result<()> {
        self.set_pin(token, message_id, true)
    }

    async fn unpin(&self, token: &str, message_id: &str) -> Result<()> {
        self.set_pin(token, message_id, false)
    }

    async fn pins(&self, token: &str, id: &str) -> Result<Vec<Message>> {
        let state = self.0.lock().unwrap();
        let user = state.signed_in(token)?;
        let room = state.room(user, id)?;
        Ok(room
            .pins
            .iter()
            .rev()
            .filter_map(|pin| room.messages.iter().find(|message| message.id == *pin))
            .map(|message| room.view(message, user))
            .collect())
    }

    async fn edit_message(
        &self,
        token: &str,
        message_id: &str,
        request: EditMessage,
    ) -> Result<Message> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        let room_id = state.message_room(&user, message_id)?;
        let room = state.room_mut(&user, &room_id)?;
        let at = room
            .messages
            .iter()
            .position(|message| message.id == message_id)
            .expect("found by message_room");
        if room.messages[at].author.id != user {
            return Err(error(codes::FORBIDDEN));
        }
        if room.messages[at].deleted {
            return Err(error(codes::VERSION_CONFLICT));
        }
        if !request.is_valid() {
            return Err(error(codes::INVALID_REQUEST));
        }
        if room.messages[at].body != request.body {
            let edited_at = format!("2026-01-01T00:00:{:02}Z", room.events.len() % 60);
            room.messages[at].body = request.body.clone();
            room.messages[at].edited_at = Some(edited_at.clone());
            let after = room.events.len();
            let activity = room.activity;
            room.add(
                activity,
                ConversationEvent::MessageEdited {
                    message_id: message_id.into(),
                    body: request.body,
                    edited_at,
                },
            );
            state.publish_events(&room_id, after, false);
        }
        let room = state.room(&user, &room_id)?;
        Ok(room.view(&room.messages[at], &user))
    }

    async fn delete_message(&self, token: &str, message_id: &str) -> Result<()> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        let room_id = state.message_room(&user, message_id)?;
        let room = state.room_mut(&user, &room_id)?;
        let message = room
            .messages
            .iter_mut()
            .find(|message| message.id == message_id)
            .expect("found by message_room");
        if message.author.id != user {
            return Err(error(codes::FORBIDDEN));
        }
        if message.deleted {
            return Ok(());
        }
        message.deleted = true;
        message.body.clear();
        message.mentions.clear();
        message.reactions.clear();
        message.attachments.clear();
        room.reactions.retain(|(id, ..)| id != message_id);
        room.pins.retain(|id| id != message_id);
        let after = room.events.len();
        let activity = room.activity;
        room.add(
            activity,
            ConversationEvent::MessageDeleted {
                message_id: message_id.into(),
            },
        );
        state.publish_events(&room_id, after, false);
        Ok(())
    }

    /// Substring match on folded text, newest first (the server ranks by trigram similarity first).
    async fn search(&self, token: &str, query: SearchQuery) -> Result<SearchResults> {
        let state = self.0.lock().unwrap();
        let user = state.signed_in(token)?;
        let q = query.q.trim();
        if q.contains('\0') || q.chars().count() < MIN_SEARCH_CHARS || q.chars().count() > 200 {
            return Err(error(codes::INVALID_REQUEST));
        }
        let q = folded(q);
        let wants = |kind| query.kind.is_none() || query.kind == Some(kind);
        let skip = usize::try_from(query.before.unwrap_or(0)).unwrap_or(usize::MAX);
        let max = limit(Some(query.limit.unwrap_or(20)));
        if let Some(id) = &query.conversation_id {
            state.room(user, id)?;
        }
        let in_scope = |room: &&Room| {
            room.members.contains_key(user)
                && query
                    .conversation_id
                    .as_ref()
                    .is_none_or(|id| *id == room.id)
        };
        let mut results = SearchResults::default();
        if wants(SearchKind::Messages) {
            let mut found: Vec<_> = state
                .rooms
                .values()
                .filter(in_scope)
                .flat_map(|room| room.messages.iter().map(move |message| (room, message)))
                .filter(|(_, message)| !message.deleted && folded(&message.body).contains(&q))
                .collect();
            found.sort_by(|a, b| (&b.1.created_at, &b.1.id).cmp(&(&a.1.created_at, &a.1.id)));
            results.messages = found
                .into_iter()
                .skip(skip)
                .take(max)
                .map(|(room, message)| SearchHit {
                    message: room.view(message, user),
                    conversation: room.summary(user),
                })
                .collect();
        }
        if wants(SearchKind::People) {
            let mut people: Vec<_> = state
                .users
                .values()
                .filter(|person| {
                    folded(&person.display_name).contains(&q) || folded(&person.email).contains(&q)
                })
                .filter(|person| {
                    query.conversation_id.as_ref().is_none_or(|id| {
                        state
                            .rooms
                            .get(id)
                            .is_some_and(|room| room.members.contains_key(&person.id))
                    })
                })
                .cloned()
                .collect();
            people.sort_by_key(|person| (person.display_name.to_lowercase(), person.id.clone()));
            results.people = people.into_iter().skip(skip).take(max).collect();
        }
        Ok(results)
    }

    async fn socket(&self, token: &str) -> Result<V1Socket> {
        let mut state = self.0.lock().unwrap();
        let user = state.user(state.signed_in(token)?)?.clone();
        let events = state
            .channels
            .entry(user.id.clone())
            .or_insert_with(|| broadcast::channel(512).0)
            .subscribe();
        Ok(V1Socket {
            connection: Some(Connection::Fake {
                events,
                hello: Some(user),
                token: token.into(),
            }),
            close_code: None,
        })
    }
}

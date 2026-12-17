use std::{
    collections::{BTreeSet, HashMap},
    sync::{Arc, Mutex},
};

use async_trait::async_trait;
use tokio::sync::broadcast;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};
use vietmeet_core::v1::*;

mod auth;
mod calls;
mod files;
mod meetings;
mod posts;
mod presence;
mod teams;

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
    /// Activity feed rows as `(recipient user id, item)`, oldest first.
    activity: Vec<(String, ActivityItem)>,
    teams: HashMap<String, teams::TeamState>,
    meetings: HashMap<String, meetings::MeetingState>,
    calls: HashMap<String, calls::FixtureCall>,
    speed_dial: HashMap<String, Vec<String>>,
    files: HashMap<String, files::FixtureFile>,
    downloads: files::DownloadGrants,
    file_comments: Vec<FileComment>,
    /// Files that were ever attached to a message (they answer `410` once nothing is left).
    shared_once: std::collections::HashSet<String>,
    presence: HashMap<String, presence::Manual>,
    /// `(F-Eco organisation id, sub)` to user id (M16).
    feco_users: HashMap<(String, String), String>,
    used_codes: std::collections::HashSet<String>,
    /// The single organisation's policies (M17).
    policies: Policies,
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
    /// Channel note and pinned links (M7).
    note: Option<Note>,
    links: Vec<ChannelLink>,
    /// Members who muted this conversation (M15).
    muted: std::collections::HashSet<String>,
    activity: u64,
}

impl FakeV1Client {
    fn open_socket(&self, token: &str, presence: bool) -> Result<V1Socket> {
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
                presence,
            }),
            close_code: None,
        })
    }
}

impl Default for FakeV1Client {
    fn default() -> Self {
        let mut fixture = Fixture {
            users: HashMap::new(),
            sessions: HashMap::new(),
            rooms: HashMap::new(),
            channels: HashMap::new(),
            activity: Vec::new(),
            teams: HashMap::new(),
            meetings: HashMap::new(),
            calls: HashMap::new(),
            speed_dial: HashMap::new(),
            files: HashMap::new(),
            downloads: HashMap::new(),
            file_comments: Vec::new(),
            shared_once: Default::default(),
            presence: HashMap::new(),
            feco_users: HashMap::new(),
            used_codes: Default::default(),
            policies: Policies::default(),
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

    /// Add an Activity item for `user` unless they are the actor, and push it to their devices.
    fn notify(
        &mut self,
        user: &str,
        kind: ActivityKind,
        actor: &UserRef,
        source: &Message,
        emoji: Option<&str>,
    ) {
        if user == actor.id {
            return;
        }
        if kind == ActivityKind::Reaction
            && self.activity.iter().any(|(owner, item)| {
                owner == user
                    && item.kind == kind
                    && item.actor.id == actor.id
                    && item.message_id.as_deref() == Some(&source.id)
                    && item.emoji.as_deref() == emoji
            })
        {
            return;
        }
        let item = ActivityItem {
            id: self.next_id(),
            kind,
            actor: actor.clone(),
            conversation_id: Some(source.conversation_id.clone()),
            message_id: Some(source.id.clone()),
            file_id: None,
            call_id: None,
            meeting_code: None,
            emoji: emoji.map(str::to_owned),
            preview: source.body.chars().take(160).collect(),
            read: false,
            created_at: "2026-01-01T00:00:00Z".into(),
        };
        self.activity.push((user.to_owned(), item.clone()));
        self.publish(
            user,
            FixturePush::Event(ServerEvent::ActivityCreated {
                item: Box::new(item),
            }),
        );
    }

    fn set_preview(&mut self, message_id: &str, body: &str) {
        for (_, item) in &mut self.activity {
            if item.message_id.as_deref() == Some(message_id) {
                item.preview = body.chars().take(160).collect();
            }
        }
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
            muted: self.muted.contains(user),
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
        let target = room
            .messages
            .iter()
            .find(|message| message.id == message_id)
            .cloned()
            .expect("found by message_room");
        let actor = UserRef {
            id: user.clone(),
            display_name: String::new(),
        };
        room.add(
            activity,
            ConversationEvent::ReactionChanged {
                message_id: message_id.into(),
                emoji: emoji.into(),
                user_id: user,
                added,
            },
        );
        let owner_present = room.members.contains_key(&target.author.id);
        state.publish_events(&room_id, after, false);
        if added && owner_present {
            let actor = UserRef {
                display_name: state.users[&actor.id].display_name.clone(),
                ..actor
            };
            state.notify(
                &target.author.id,
                ActivityKind::Reaction,
                &actor,
                &target,
                Some(emoji),
            );
        }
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

    async fn feco_exchange(&self, request: FecoExchange) -> Result<Session> {
        self.feco_sign_in(request)
    }

    async fn auth_config(&self) -> Result<AuthConfig> {
        Ok(AuthConfig {
            dev_sign_in: true,
            feco: Some(FecoConfig::default()),
        })
    }

    async fn policies(&self, token: &str) -> Result<Policies> {
        let state = self.0.lock().unwrap();
        let user = state.user(state.signed_in(token)?)?;
        if !user.is_admin {
            return Err(error(codes::FORBIDDEN));
        }
        Ok(state.policies)
    }

    async fn set_policies(&self, token: &str, request: Policies) -> Result<Policies> {
        let mut state = self.0.lock().unwrap();
        let user = state.user(state.signed_in(token)?)?;
        if !user.is_admin {
            return Err(error(codes::FORBIDDEN));
        }
        if !request.is_valid() {
            return Err(error(codes::INVALID_REQUEST));
        }
        state.policies = request;
        Ok(request)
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
            note: None,
            links: Vec::new(),
            muted: Default::default(),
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
        let thread_root = room.thread_of(&request, state.is_team_owner(id, &user.id))?;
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
        let mentioned = mentions.clone();
        let reply_author = reply_to
            .as_ref()
            .map(|quote| quote.author.id.clone())
            .filter(|author| room.members.contains_key(author));
        let attachments = state.attach(&user.id, id, &request.attachments)?;
        state.shared_once.extend(
            attachments
                .iter()
                .map(|attachment| attachment.file_id.clone()),
        );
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
            thread_root_id: thread_root,
            mentions,
            reactions: Vec::new(),
            pinned: false,
            attachments,
            announcement_headline: request
                .announcement_headline
                .map(|headline| headline.trim().to_owned()),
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
        // A mention wins over a reply for the same person.
        for target in &mentioned {
            state.notify(
                target,
                ActivityKind::Mention,
                &message.author,
                &message,
                None,
            );
        }
        if let Some(author) = reply_author.filter(|author| !mentioned.contains(author)) {
            state.notify(
                &author,
                ActivityKind::Reply,
                &message.author,
                &message,
                None,
            );
        }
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
                    body: request.body.clone(),
                    edited_at,
                },
            );
            state.publish_events(&room_id, after, false);
            state.set_preview(message_id, &request.body);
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
        message.announcement_headline = None;
        // Catch-up must not hand the text out again.
        for event in &mut room.events {
            if let ConversationEvent::MessageCreated { message } = &mut event.event
                && message.id == message_id
            {
                message.body.clear();
                message.mentions.clear();
                message.reactions.clear();
                message.attachments.clear();
                message.announcement_headline = None;
                message.deleted = true;
            }
        }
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
        state.set_preview(message_id, "");
        Ok(())
    }

    async fn activity(&self, token: &str, query: ActivityQuery) -> Result<Vec<ActivityItem>> {
        let state = self.0.lock().unwrap();
        let user = state.signed_in(token)?;
        let mut items: Vec<&ActivityItem> = state
            .activity
            .iter()
            .filter(|(owner, _)| owner == user)
            .map(|(_, item)| item)
            .collect();
        items.reverse();
        if let Some(before) = &query.before {
            let at = items
                .iter()
                .position(|item| item.id == *before)
                .ok_or_else(|| error(codes::INVALID_REQUEST))?;
            items.drain(..=at);
        }
        let wanted = match query.filter.unwrap_or_default() {
            ActivityFilter::All => None,
            ActivityFilter::Unread => None,
            ActivityFilter::Mentions => Some(ActivityKind::Mention),
            ActivityFilter::Replies => Some(ActivityKind::Reply),
            ActivityFilter::Reactions => Some(ActivityKind::Reaction),
            ActivityFilter::MissedCalls => Some(ActivityKind::MissedCall),
        };
        let unread = query.filter == Some(ActivityFilter::Unread);
        Ok(items
            .into_iter()
            .filter(|item| wanted.is_none_or(|kind| item.kind == kind) && (!unread || !item.read))
            .take(limit(query.limit))
            .map(|item| {
                let mut item = item.clone();
                let member = item.conversation_id.as_ref().is_none_or(|id| {
                    state
                        .rooms
                        .get(id)
                        .is_some_and(|room| room.members.contains_key(user))
                });
                if !member {
                    item.preview.clear();
                }
                item
            })
            .collect())
    }

    async fn activity_unread_count(&self, token: &str) -> Result<UnreadCount> {
        let state = self.0.lock().unwrap();
        let user = state.signed_in(token)?;
        let count = state
            .activity
            .iter()
            .filter(|(owner, item)| owner == user && !item.read)
            .count();
        Ok(UnreadCount {
            count: count as u64,
        })
    }

    async fn mark_activity_read(&self, token: &str, id: &str) -> Result<()> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        let (_, item) = state
            .activity
            .iter_mut()
            .find(|(owner, item)| *owner == user && item.id == id)
            .ok_or_else(|| error(codes::NOT_FOUND))?;
        if !item.read {
            item.read = true;
            state.publish(
                &user,
                FixturePush::Event(ServerEvent::ActivityRead {
                    ids: vec![id.into()],
                    all: false,
                }),
            );
        }
        Ok(())
    }

    async fn mark_all_activity_read(&self, token: &str) -> Result<()> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        let mut changed = false;
        for (_, item) in state
            .activity
            .iter_mut()
            .filter(|(owner, _)| *owner == user)
        {
            changed |= !item.read;
            item.read = true;
        }
        if changed {
            state.publish(
                &user,
                FixturePush::Event(ServerEvent::ActivityRead {
                    ids: Vec::new(),
                    all: true,
                }),
            );
        }
        Ok(())
    }

    async fn begin_file_upload(&self, token: &str, request: BeginFileUpload) -> Result<FileUpload> {
        let mut state = self.0.lock().unwrap();
        let user = state.user(state.signed_in(token)?)?.clone();
        let room = state.room(&user.id, &request.conversation_id)?;
        if i64::try_from(request.size).map_or(true, |size| {
            size > 25_000_000.min(state.policies.max_file_bytes())
        }) {
            return Err(error(codes::PAYLOAD_TOO_LARGE));
        }
        let name = request.name.trim();
        if request.size == 0
            || name.is_empty()
            || request.sha256.len() != 64
            || !request.sha256.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return Err(error(codes::INVALID_REQUEST));
        }
        let existing = (room.kind == ConversationKind::Channel)
            .then(|| {
                state
                    .files
                    .iter()
                    .find(|(_, file)| {
                        file.conversation == request.conversation_id
                            && file.versions.first().is_some_and(|v| {
                                v.summary.name.to_lowercase() == name.to_lowercase()
                            })
                    })
                    .map(|(id, _)| id.clone())
            })
            .flatten();
        let id = existing.unwrap_or_else(|| state.next_id());
        let file = state
            .files
            .entry(id.clone())
            .or_insert_with(|| files::FixtureFile {
                conversation: request.conversation_id,
                versions: Vec::new(),
            });
        let version = file.versions.len() as u32 + 1;
        let name = file
            .versions
            .first()
            .map_or_else(|| name.to_owned(), |v| v.summary.name.clone());
        file.versions.push(files::FixtureVersion {
            summary: FileSummary {
                id: id.clone(),
                current_version: version,
                name,
                mime: request.mime,
                size: request.size,
                uploaded_by: UserRef {
                    id: user.id,
                    display_name: user.display_name,
                },
                updated_at: String::new(),
            },
            sha256: request.sha256.to_ascii_lowercase(),
            body: None,
            ready: false,
        });
        Ok(FileUpload {
            upload_url: format!("fixture://upload/{id}/{version}"),
            file_id: id,
            version,
            expires_at: "2099-01-01T00:00:00Z".into(),
        })
    }

    async fn put_file(&self, token: &str, upload: &FileUpload, bytes: Vec<u8>) -> Result<()> {
        use sha2::{Digest, Sha256};
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        state.file(&user, &upload.file_id)?;
        let version = state
            .files
            .get_mut(&upload.file_id)
            .unwrap()
            .versions
            .iter_mut()
            .find(|v| {
                v.summary.current_version == upload.version
                    && v.summary.uploaded_by.id == user
                    && !v.sha256.is_empty()
            })
            .ok_or_else(|| error(codes::FILE_NOT_FOUND))?;
        if version.body.is_some() {
            return Ok(());
        }
        if bytes.len() as u64 > version.summary.size {
            return Err(error(codes::PAYLOAD_TOO_LARGE));
        }
        if bytes.len() as u64 != version.summary.size
            || format!("{:x}", Sha256::digest(&bytes)) != version.sha256
        {
            return Err(error(codes::INVALID_REQUEST));
        }
        version.body = Some(bytes);
        Ok(())
    }

    async fn complete_file_upload(
        &self,
        token: &str,
        file: &str,
        version: u32,
    ) -> Result<FileSummary> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        state.file(&user, file)?;
        let sequence = state.next_id;
        let target = state
            .files
            .get_mut(file)
            .unwrap()
            .versions
            .iter_mut()
            .find(|v| {
                v.summary.current_version == version
                    && v.summary.uploaded_by.id == user
                    && !v.sha256.is_empty()
            })
            .ok_or_else(|| error(codes::FILE_NOT_FOUND))?;
        if target.body.is_none() {
            return Err(error(codes::UPLOAD_INCOMPLETE));
        }
        if target.ready {
            return Ok(target.summary.clone());
        }
        target.ready = true;
        target.summary.updated_at = format!("2026-01-01T00:00:00.{sequence:09}Z");
        let summary = target.summary.clone();
        state.next_id += 1;
        Ok(summary)
    }

    async fn abort_file_upload(&self, token: &str, file: &str, version: u32) -> Result<()> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        state.file(&user, file)?;
        let target = state
            .files
            .get_mut(file)
            .unwrap()
            .versions
            .iter_mut()
            .find(|v| {
                v.summary.current_version == version
                    && v.summary.uploaded_by.id == user
                    && !v.sha256.is_empty()
            })
            .ok_or_else(|| error(codes::FILE_NOT_FOUND))?;
        if target.ready {
            return Err(error(codes::INVALID_REQUEST));
        }
        target.body = None;
        target.sha256.clear();
        Ok(())
    }

    async fn file_download(
        &self,
        token: &str,
        file: &str,
        version: Option<u32>,
    ) -> Result<FileDownload> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        let target = state
            .file(&user, file)?
            .versions
            .iter()
            .rev()
            .find(|v| v.ready && version.is_none_or(|version| version == v.summary.current_version))
            .ok_or_else(|| error(codes::FILE_NOT_FOUND))?
            .summary
            .current_version;
        let url = format!("fixture://download/{}", state.next_id());
        state
            .downloads
            .insert(url.clone(), (user, file.to_owned(), target));
        Ok(FileDownload {
            url,
            expires_at: "2099-01-01T00:00:00Z".into(),
        })
    }

    async fn get_file(&self, token: &str, download: &FileDownload) -> Result<Vec<u8>> {
        let state = self.0.lock().unwrap();
        let user = state.signed_in(token)?;
        let (_, id, version) = state
            .downloads
            .get(&download.url)
            .filter(|(owner, _, _)| owner == user)
            .ok_or_else(|| error(codes::FILE_NOT_FOUND))?;
        state
            .file(user, id)?
            .versions
            .iter()
            .find(|v| v.ready && v.summary.current_version == *version)
            .and_then(|v| v.body.clone())
            .ok_or_else(|| error(codes::FILE_NOT_FOUND))
    }

    async fn files(&self, token: &str, conversation: &str) -> Result<Vec<FileSummary>> {
        let state = self.0.lock().unwrap();
        let user = state.signed_in(token)?;
        state.room(user, conversation)?;
        Ok(state.shared_files(user, Some(conversation)))
    }

    async fn set_presence(&self, token: &str, request: SetPresence) -> Result<Presence> {
        self.put_presence(token, request)
    }

    async fn set_idle(&self, token: &str, idle: bool) -> Result<()> {
        self.put_idle(token, idle)
    }

    async fn presence(
        &self,
        token: &str,
        user_ids: &[String],
    ) -> Result<HashMap<String, Presence>> {
        self.presence_of(token, user_ids)
    }

    async fn set_muted(
        &self,
        token: &str,
        conversation: &str,
        muted: bool,
    ) -> Result<ConversationSummary> {
        self.put_muted(token, conversation, muted)
    }

    async fn file_versions(&self, token: &str, file: &str) -> Result<Vec<FileVersionInfo>> {
        self.versions_of(token, file)
    }

    async fn file_comments(&self, token: &str, file: &str) -> Result<Vec<FileComment>> {
        self.comments_of(token, file)
    }

    async fn add_file_comment(
        &self,
        token: &str,
        file: &str,
        request: AddFileComment,
    ) -> Result<FileComment> {
        self.comment_on(token, file, request)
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
        if wants(SearchKind::Files) {
            results.files = state
                .shared_files(user, query.conversation_id.as_deref())
                .into_iter()
                .filter(|file| folded(&file.name).contains(&q))
                .skip(skip)
                .take(max)
                .collect();
        }
        Ok(results)
    }

    async fn teams(&self, token: &str) -> Result<Vec<Team>> {
        self.teams_of(token)
    }

    async fn create_team(&self, token: &str, request: CreateTeam) -> Result<TeamDetail> {
        self.new_team(token, request)
    }

    async fn team(&self, token: &str, id: &str) -> Result<TeamDetail> {
        self.team_of(token, id)
    }

    async fn update_team(&self, token: &str, id: &str, request: UpdateTeam) -> Result<TeamDetail> {
        self.change_team(token, id, request)
    }

    async fn add_team_member(
        &self,
        token: &str,
        id: &str,
        request: AddTeamMember,
    ) -> Result<TeamMember> {
        self.new_team_member(token, id, request)
    }

    async fn set_team_role(
        &self,
        token: &str,
        id: &str,
        user_id: &str,
        request: UpdateTeamMember,
    ) -> Result<TeamMember> {
        self.change_team_role(token, id, user_id, request)
    }

    async fn remove_team_member(&self, token: &str, id: &str, user_id: &str) -> Result<()> {
        self.drop_team_member(token, id, user_id)
    }

    async fn team_channels(&self, token: &str, id: &str) -> Result<Vec<Channel>> {
        self.channels_of(token, id)
    }

    async fn create_channel(
        &self,
        token: &str,
        id: &str,
        request: CreateChannel,
    ) -> Result<Channel> {
        self.new_channel_in(token, id, request)
    }

    async fn update_channel(
        &self,
        token: &str,
        id: &str,
        request: UpdateChannel,
    ) -> Result<Channel> {
        self.rename_channel(token, id, request)
    }

    async fn delete_channel(&self, token: &str, id: &str) -> Result<()> {
        self.remove_channel(token, id)
    }

    async fn add_channel_members(&self, token: &str, id: &str, request: AddMembers) -> Result<()> {
        self.join_channel_members(token, id, request)
    }

    async fn remove_channel_member(&self, token: &str, id: &str, user_id: &str) -> Result<()> {
        self.leave_channel_member(token, id, user_id)
    }

    async fn posts(
        &self,
        token: &str,
        id: &str,
        before: Option<u64>,
        max: Option<u32>,
    ) -> Result<Vec<Post>> {
        self.posts_of(token, id, before, max)
    }

    async fn post_replies(
        &self,
        token: &str,
        id: &str,
        message_id: &str,
        after: Option<u64>,
        max: Option<u32>,
    ) -> Result<Vec<Message>> {
        self.replies_of(token, id, message_id, after, max)
    }

    async fn lock_replies(&self, token: &str, message_id: &str, locked: bool) -> Result<Message> {
        self.set_lock(token, message_id, locked)
    }

    async fn note(&self, token: &str, channel_id: &str) -> Result<Note> {
        self.note_of(token, channel_id)
    }

    async fn put_note(&self, token: &str, channel_id: &str, request: PutNote) -> Result<Note> {
        self.save_note(token, channel_id, request)
    }

    async fn links(&self, token: &str, channel_id: &str) -> Result<Vec<ChannelLink>> {
        self.links_of(token, channel_id)
    }

    async fn add_link(
        &self,
        token: &str,
        channel_id: &str,
        request: AddLink,
    ) -> Result<ChannelLink> {
        self.pin_link(token, channel_id, request)
    }

    async fn delete_link(&self, token: &str, channel_id: &str, link_id: &str) -> Result<()> {
        self.unpin_link(token, channel_id, link_id)
    }

    async fn create_meeting(&self, token: &str, request: CreateMeeting) -> Result<MeetingDetail> {
        self.open_meeting(token, request)
    }

    async fn meetings(&self, token: &str, query: MeetingQuery) -> Result<Vec<MeetingDetail>> {
        self.meetings_of(token, query)
    }

    async fn meeting(&self, token: &str, code: &str) -> Result<MeetingDetail> {
        self.meeting_of(token, code)
    }

    async fn update_meeting(
        &self,
        token: &str,
        code: &str,
        request: UpdateMeeting,
    ) -> Result<MeetingDetail> {
        self.change_meeting(token, code, request)
    }

    async fn cancel_meeting(&self, token: &str, code: &str) -> Result<()> {
        self.cancel(token, code)
    }

    async fn join_meeting(&self, token: &str, code: &str) -> Result<JoinResult> {
        let joined = self.enter(token, code);
        self.refresh_presence(token);
        joined
    }

    async fn leave_meeting(&self, token: &str, code: &str) -> Result<()> {
        let left = self.exit(token, code);
        self.refresh_presence(token);
        left
    }

    async fn meeting_participants(&self, token: &str, code: &str) -> Result<Vec<Participant>> {
        self.roster(token, code)
    }

    async fn admit_participant(&self, token: &str, code: &str, id: &str) -> Result<Participant> {
        self.decide(token, code, id, true)
    }

    async fn deny_participant(&self, token: &str, code: &str, id: &str) -> Result<Participant> {
        self.decide(token, code, id, false)
    }

    async fn set_participant_role(
        &self,
        token: &str,
        code: &str,
        id: &str,
        role: MeetingRole,
    ) -> Result<Participant> {
        self.assign_role(token, code, id, role)
    }

    async fn remove_participant(&self, token: &str, code: &str, id: &str) -> Result<()> {
        self.kick(token, code, id)
    }

    async fn set_hand(&self, token: &str, code: &str, raised: bool) -> Result<Participant> {
        self.change_hand(token, code, None, raised)
    }

    async fn lower_hand(&self, token: &str, code: &str, id: &str) -> Result<Participant> {
        self.change_hand(token, code, Some(id), false)
    }

    async fn send_meeting_reaction(&self, token: &str, code: &str, emoji: &str) -> Result<()> {
        self.meeting_react(token, code, emoji)
    }

    async fn attendance_csv(&self, token: &str, code: &str) -> Result<Vec<u8>> {
        self.export_attendance(token, code)
    }

    async fn set_recording(&self, token: &str, code: &str, active: bool) -> Result<()> {
        self.recording(token, code, active)
    }

    async fn place_call(&self, token: &str, request: PlaceCall) -> Result<Call> {
        self.call_place(token, request)
    }

    async fn accept_call(&self, token: &str, id: &str) -> Result<Joined> {
        self.call_accept(token, id)
    }

    async fn decline_call(&self, token: &str, id: &str) -> Result<()> {
        self.call_finish(token, id, true)
    }

    async fn end_call(&self, token: &str, id: &str) -> Result<()> {
        self.call_finish(token, id, false)
    }

    async fn calls(&self, token: &str, query: CallHistoryQuery) -> Result<Vec<Call>> {
        self.call_history(token, query)
    }

    async fn speed_dial(&self, token: &str) -> Result<Vec<UserRef>> {
        self.speed_list(token)
    }

    async fn add_speed_dial(&self, token: &str, user_id: &str) -> Result<()> {
        self.speed_set(token, user_id, true)
    }

    async fn remove_speed_dial(&self, token: &str, user_id: &str) -> Result<()> {
        self.speed_set(token, user_id, false)
    }

    async fn socket(&self, token: &str) -> Result<V1Socket> {
        self.open_socket(token, false)
    }

    async fn presence_socket(&self, token: &str) -> Result<V1Socket> {
        self.open_socket(token, true)
    }
}

//! M7 fixture: posts and replies, reply lock, channel note and pinned links.
use vietmeet_core::v1::*;

use super::{FakeV1Client, Fixture, Room};
use crate::{Result, http::error};

impl Room {
    /// The thread a new message joins, with the same rules as the API.
    pub(super) fn thread_of(
        &self,
        request: &SendMessage,
        team_owner: bool,
    ) -> Result<Option<String>> {
        let channel = self.kind == ConversationKind::Channel;
        let wrong = || error(codes::INVALID_REQUEST);
        if !channel {
            return if request.thread_root_id.is_some() || request.announcement_headline.is_some() {
                Err(wrong())
            } else {
                Ok(None)
            };
        }
        let mut roots = Vec::new();
        for id in request.thread_root_id.iter().chain(&request.reply_to_id) {
            let message = self
                .messages
                .iter()
                .find(|message| message.id == *id)
                .ok_or_else(wrong)?;
            roots.push(message.thread_root_id.clone().unwrap_or_else(|| id.clone()));
        }
        let Some(root) = roots.first().cloned() else {
            return Ok(None);
        };
        if roots.iter().any(|other| *other != root) || request.announcement_headline.is_some() {
            return Err(wrong());
        }
        let post = self
            .messages
            .iter()
            .find(|m| m.id == root)
            .ok_or_else(wrong)?;
        if post.deleted {
            return Err(wrong());
        }
        if post.replies_locked && !team_owner {
            return Err(error(codes::REPLIES_LOCKED));
        }
        Ok(Some(root))
    }

    fn channel_only(&self) -> Result<()> {
        if self.kind == ConversationKind::Channel {
            Ok(())
        } else {
            Err(error(codes::FORBIDDEN))
        }
    }
}

impl Fixture {
    /// A channel the caller is in; anything else is `channel_not_found`.
    fn channel_room(&self, user: &str, id: &str) -> Result<&Room> {
        self.rooms
            .get(id)
            .filter(|room| {
                room.kind == ConversationKind::Channel && room.members.contains_key(user)
            })
            .ok_or_else(|| error(codes::CHANNEL_NOT_FOUND))
    }

    fn channel_room_mut(&mut self, user: &str, id: &str) -> Result<&mut Room> {
        self.channel_room(user, id)?;
        Ok(self.rooms.get_mut(id).unwrap())
    }
}

impl FakeV1Client {
    pub(super) fn posts_of(
        &self,
        token: &str,
        id: &str,
        before: Option<u64>,
        max: Option<u32>,
    ) -> Result<Vec<Post>> {
        let state = self.0.lock().unwrap();
        let user = state.signed_in(token)?;
        let room = state.room(user, id)?;
        room.channel_only()?;
        let mut posts: Vec<Post> = room
            .messages
            .iter()
            .filter(|message| message.thread_root_id.is_none())
            .filter_map(|root| {
                let replies: Vec<&Message> = room
                    .messages
                    .iter()
                    .filter(|m| m.thread_root_id.as_deref() == Some(&root.id) && !m.deleted)
                    .collect();
                if root.deleted && replies.is_empty() {
                    return None;
                }
                let last = replies
                    .last()
                    .map_or(root.seq, |reply| reply.seq.max(root.seq));
                let last_at = room
                    .messages
                    .iter()
                    .find(|m| m.seq == last)
                    .map_or_else(|| root.created_at.clone(), |m| m.created_at.clone());
                let skip = replies.len().saturating_sub(2);
                Some(Post {
                    root: room.view(root, user),
                    reply_count: replies.len() as u32,
                    last_replies: replies[skip..].iter().map(|m| room.view(m, user)).collect(),
                    last_activity_seq: last,
                    last_activity_at: last_at,
                })
            })
            .filter(|post| before.is_none_or(|seq| post.last_activity_seq < seq))
            .collect();
        posts.sort_by_key(|post| std::cmp::Reverse(post.last_activity_seq));
        posts.truncate(super::limit(max));
        Ok(posts)
    }

    pub(super) fn replies_of(
        &self,
        token: &str,
        id: &str,
        message_id: &str,
        after: Option<u64>,
        max: Option<u32>,
    ) -> Result<Vec<Message>> {
        let state = self.0.lock().unwrap();
        let user = state.signed_in(token)?;
        let room = state.room(user, id)?;
        room.channel_only()?;
        room.messages
            .iter()
            .find(|m| m.id == message_id && m.thread_root_id.is_none())
            .ok_or_else(|| error(codes::MESSAGE_NOT_FOUND))?;
        Ok(room
            .messages
            .iter()
            .filter(|m| m.thread_root_id.as_deref() == Some(message_id))
            .filter(|m| after.is_none_or(|seq| m.seq > seq))
            .take(super::limit(max))
            .map(|m| room.view(m, user))
            .collect())
    }

    pub(super) fn set_lock(&self, token: &str, message_id: &str, locked: bool) -> Result<Message> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        let room_id = state.message_room(&user, message_id)?;
        let team_owner = state.is_team_owner(&room_id, &user);
        let room = state.room_mut(&user, &room_id)?;
        let at = room
            .messages
            .iter()
            .position(|message| message.id == message_id)
            .expect("found by message_room");
        if room.kind != ConversationKind::Channel || room.messages[at].thread_root_id.is_some() {
            return Err(error(codes::INVALID_REQUEST));
        }
        if room.messages[at].author.id != user && !team_owner {
            return Err(error(codes::FORBIDDEN));
        }
        if room.messages[at].deleted {
            return Err(error(codes::VERSION_CONFLICT));
        }
        if room.messages[at].replies_locked != locked {
            room.messages[at].replies_locked = locked;
            let after = room.events.len();
            let activity = room.activity;
            room.add(
                activity,
                ConversationEvent::PostUpdated {
                    message_id: message_id.into(),
                    replies_locked: locked,
                },
            );
            state.publish_events(&room_id, after, false);
        }
        let room = state.room(&user, &room_id)?;
        Ok(room.view(&room.messages[at], &user))
    }

    pub(super) fn note_of(&self, token: &str, id: &str) -> Result<Note> {
        let state = self.0.lock().unwrap();
        let user = state.signed_in(token)?;
        Ok(state.channel_room(user, id)?.note.clone().unwrap_or(Note {
            body: String::new(),
            version: 0,
            updated_by: None,
            updated_at: None,
        }))
    }

    pub(super) fn save_note(&self, token: &str, id: &str, request: PutNote) -> Result<Note> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        let author = state.user(&user)?.clone();
        let room = state.channel_room_mut(&user, id)?;
        if !request.is_valid() {
            return Err(error(codes::INVALID_REQUEST));
        }
        let current = room.note.clone();
        let version = current.as_ref().map_or(0, |note| note.version);
        if request.base_version != version {
            return Err(error(codes::VERSION_CONFLICT));
        }
        if let Some(note) = current.filter(|note| note.body == request.body) {
            return Ok(note);
        }
        let note = Note {
            body: request.body,
            version: version + 1,
            updated_by: Some(UserRef {
                id: author.id.clone(),
                display_name: author.display_name,
            }),
            updated_at: Some("2026-01-01T00:00:00Z".into()),
        };
        room.note = Some(note.clone());
        let after = room.events.len();
        let activity = room.activity;
        room.add(
            activity,
            ConversationEvent::NoteUpdated {
                version: note.version,
                updated_by: author.id,
            },
        );
        state.publish_events(id, after, false);
        Ok(note)
    }

    pub(super) fn links_of(&self, token: &str, id: &str) -> Result<Vec<ChannelLink>> {
        let state = self.0.lock().unwrap();
        let user = state.signed_in(token)?;
        Ok(state.channel_room(user, id)?.links.clone())
    }

    pub(super) fn pin_link(&self, token: &str, id: &str, request: AddLink) -> Result<ChannelLink> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        state.channel_room(&user, id)?;
        let (title, url) = request
            .cleaned()
            .ok_or_else(|| error(codes::INVALID_REQUEST))?;
        let by = state.user(&user)?.clone();
        let link = ChannelLink {
            id: state.next_id(),
            title: title.into(),
            url: url.into(),
            created_by: UserRef {
                id: by.id,
                display_name: by.display_name,
            },
            created_at: "2026-01-01T00:00:00Z".into(),
        };
        let room = state.channel_room_mut(&user, id)?;
        room.links.push(link.clone());
        let after = room.events.len();
        let activity = room.activity;
        room.add(activity, ConversationEvent::LinksChanged);
        state.publish_events(id, after, false);
        Ok(link)
    }

    pub(super) fn unpin_link(&self, token: &str, id: &str, link_id: &str) -> Result<()> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        let room = state.channel_room_mut(&user, id)?;
        let before = room.links.len();
        room.links.retain(|link| link.id != link_id);
        if room.links.len() == before {
            return Err(error(codes::NOT_FOUND));
        }
        let after = room.events.len();
        let activity = room.activity;
        room.add(activity, ConversationEvent::LinksChanged);
        state.publish_events(id, after, false);
        Ok(())
    }
}

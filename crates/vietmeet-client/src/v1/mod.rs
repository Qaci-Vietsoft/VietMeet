mod fake;
mod http;

use async_trait::async_trait;
use tokio::sync::broadcast;
pub use vietmeet_core::v1::*;

use crate::{Result, http::error};

pub use fake::FakeV1Client;
pub use http::HttpV1Client;

/// Called with the byte count so far during a transfer.
pub type Progress = std::sync::Arc<dyn Fn(u64) + Send + Sync>;

/// Signed-in chat API shared by the HTTP client and the desktop fixture.
#[async_trait]
pub trait V1Client: Send + Sync {
    async fn dev_sign_in(&self, request: DevSignIn) -> Result<Session>;
    /// `POST /auth/feco/exchange` (M16): sign in with a launch code or an authorization code.
    async fn feco_exchange(&self, request: FecoExchange) -> Result<Session>;
    /// `GET /auth/config` (M16): the sign-in methods of this server.
    async fn auth_config(&self) -> Result<AuthConfig>;
    /// `GET /admin/policies` (M17): organisation administrators only.
    async fn policies(&self, token: &str) -> Result<Policies>;
    /// `PUT /admin/policies` (M17): replaces all four policies.
    async fn set_policies(&self, token: &str, request: Policies) -> Result<Policies>;
    async fn logout(&self, token: &str) -> Result<()>;
    async fn me(&self, token: &str) -> Result<User>;
    async fn users(&self, token: &str, q: &str, limit: Option<u32>) -> Result<Vec<User>>;
    async fn user(&self, token: &str, id: &str) -> Result<User>;
    async fn conversations(
        &self,
        token: &str,
        limit: Option<u32>,
    ) -> Result<Vec<ConversationSummary>>;
    async fn create_conversation(
        &self,
        token: &str,
        request: CreateConversation,
    ) -> Result<Conversation>;
    async fn conversation(&self, token: &str, id: &str) -> Result<Conversation>;
    async fn update_conversation(
        &self,
        token: &str,
        id: &str,
        request: UpdateConversation,
    ) -> Result<Conversation>;
    async fn add_members(&self, token: &str, id: &str, request: AddMembers) -> Result<()>;
    async fn remove_member(&self, token: &str, id: &str, user_id: &str) -> Result<()>;
    async fn events(
        &self,
        token: &str,
        id: &str,
        after: u64,
        limit: Option<u32>,
    ) -> Result<Vec<Event>>;
    async fn messages(
        &self,
        token: &str,
        id: &str,
        before: Option<u64>,
        limit: Option<u32>,
    ) -> Result<Vec<Message>>;
    async fn send_message(&self, token: &str, id: &str, request: SendMessage) -> Result<Message>;
    async fn read(&self, token: &str, id: &str, request: ReadCursor) -> Result<()>;
    /// `PUT /messages/{id}/reactions/{emoji}`: idempotent; `emoji` is one of [`REACTION_EMOJI`].
    async fn react(&self, token: &str, message_id: &str, emoji: &str) -> Result<()>;
    /// `DELETE /messages/{id}/reactions/{emoji}`: idempotent.
    async fn unreact(&self, token: &str, message_id: &str, emoji: &str) -> Result<()>;
    /// `PUT /messages/{id}/pin`: idempotent; `limit_reached` at [`MAX_PINS`].
    async fn pin(&self, token: &str, message_id: &str) -> Result<()>;
    /// `DELETE /messages/{id}/pin`: idempotent.
    async fn unpin(&self, token: &str, message_id: &str) -> Result<()>;
    /// `GET /conversations/{id}/pins`, most recently pinned first.
    async fn pins(&self, token: &str, id: &str) -> Result<Vec<Message>>;
    /// `PATCH /messages/{id}`: author only (`forbidden`), a deleted message is `version_conflict`.
    async fn edit_message(
        &self,
        token: &str,
        message_id: &str,
        request: EditMessage,
    ) -> Result<Message>;
    /// `DELETE /messages/{id}`: author only, idempotent.
    async fn delete_message(&self, token: &str, message_id: &str) -> Result<()>;
    /// `GET /search`: only chats the caller is a member of. `q` is at least
    /// [`MIN_SEARCH_CHARS`] characters after trimming (`invalid_request` otherwise).
    async fn begin_file_upload(&self, token: &str, request: BeginFileUpload) -> Result<FileUpload>;
    async fn put_file(&self, token: &str, upload: &FileUpload, bytes: Vec<u8>) -> Result<()>;
    async fn complete_file_upload(
        &self,
        token: &str,
        file: &str,
        version: u32,
    ) -> Result<FileSummary>;
    async fn abort_file_upload(&self, token: &str, file: &str, version: u32) -> Result<()>;
    async fn file_download(
        &self,
        token: &str,
        file: &str,
        version: Option<u32>,
    ) -> Result<FileDownload>;
    async fn get_file(&self, token: &str, download: &FileDownload) -> Result<Vec<u8>>;
    async fn files(&self, token: &str, conversation: &str) -> Result<Vec<FileSummary>>;
    /// [`V1Client::put_file`] that reports the bytes sent so far. The default reports once at the
    /// end; the HTTP client reports as the body goes out.
    async fn put_file_progress(
        &self,
        token: &str,
        upload: &FileUpload,
        bytes: Vec<u8>,
        progress: Progress,
    ) -> Result<()> {
        let total = bytes.len() as u64;
        self.put_file(token, upload, bytes).await?;
        progress(total);
        Ok(())
    }
    /// [`V1Client::get_file`] that reports the bytes received so far.
    async fn get_file_progress(
        &self,
        token: &str,
        download: &FileDownload,
        progress: Progress,
    ) -> Result<Vec<u8>> {
        let bytes = self.get_file(token, download).await?;
        progress(bytes.len() as u64);
        Ok(bytes)
    }
    /// `GET /files/{id}/versions` (M14): shared versions, newest first.
    async fn file_versions(&self, token: &str, file: &str) -> Result<Vec<FileVersionInfo>>;
    /// `GET /files/{id}/comments` (M14): oldest first.
    async fn file_comments(&self, token: &str, file: &str) -> Result<Vec<FileComment>>;
    /// `POST /files/{id}/comments` (M14).
    async fn add_file_comment(
        &self,
        token: &str,
        file: &str,
        request: AddFileComment,
    ) -> Result<FileComment>;

    /// `PUT /me/presence` (M15): replaces the manual status and message; returns the effective presence.
    async fn set_presence(&self, token: &str, request: SetPresence) -> Result<Presence>;
    /// `PUT /me/idle` (M15): the desktop reports 10 minutes without input.
    async fn set_idle(&self, token: &str, idle: bool) -> Result<()>;
    /// `GET /presence?user_ids=` (M15): people of the caller's organisation, keyed by user id.
    async fn presence(
        &self,
        token: &str,
        user_ids: &[String],
    ) -> Result<std::collections::HashMap<String, Presence>>;
    /// `PUT /conversations/{id}/mute` (M15): the caller's own summary.
    async fn set_muted(
        &self,
        token: &str,
        conversation: &str,
        muted: bool,
    ) -> Result<ConversationSummary>;

    async fn search(&self, token: &str, query: SearchQuery) -> Result<SearchResults>;
    /// `GET /activity`: newest first; `before` is the id of the last item of the previous page.
    async fn activity(&self, token: &str, query: ActivityQuery) -> Result<Vec<ActivityItem>>;
    /// `GET /activity/unread-count`.
    async fn activity_unread_count(&self, token: &str) -> Result<UnreadCount>;
    /// `POST /activity/{id}/read`: idempotent; `not_found` for an item of someone else.
    async fn mark_activity_read(&self, token: &str, id: &str) -> Result<()>;
    /// `POST /activity/read-all`.
    async fn mark_all_activity_read(&self, token: &str) -> Result<()>;
    /// `GET /teams`: the teams the caller is in.
    async fn teams(&self, token: &str) -> Result<Vec<Team>>;
    /// `POST /teams`: the caller becomes owner; the team starts with a `Chung` channel.
    async fn create_team(&self, token: &str, request: CreateTeam) -> Result<TeamDetail>;
    async fn team(&self, token: &str, id: &str) -> Result<TeamDetail>;
    /// `PATCH /teams/{id}`: owners only (`forbidden`).
    async fn update_team(&self, token: &str, id: &str, request: UpdateTeam) -> Result<TeamDetail>;
    /// `POST /teams/{id}/members`: owners only; `already_exists` for a current member.
    async fn add_team_member(
        &self,
        token: &str,
        id: &str,
        request: AddTeamMember,
    ) -> Result<TeamMember>;
    /// `PATCH /teams/{id}/members/{user_id}`: owners only; `last_owner` when demoting the last owner.
    async fn set_team_role(
        &self,
        token: &str,
        id: &str,
        user_id: &str,
        request: UpdateTeamMember,
    ) -> Result<TeamMember>;
    /// `DELETE /teams/{id}/members/{user_id}`: owners remove anyone, a member only themself
    /// (`me` is the caller); `last_owner` for the last owner.
    async fn remove_team_member(&self, token: &str, id: &str, user_id: &str) -> Result<()>;
    /// `GET /teams/{id}/channels`: the channels the caller can see.
    async fn team_channels(&self, token: &str, id: &str) -> Result<Vec<Channel>>;
    /// `POST /teams/{id}/channels`: any team member; `already_exists` for a taken name.
    async fn create_channel(
        &self,
        token: &str,
        id: &str,
        request: CreateChannel,
    ) -> Result<Channel>;
    /// `PATCH /channels/{id}`: rename (channel owner, or team owner for a standard channel).
    async fn update_channel(
        &self,
        token: &str,
        id: &str,
        request: UpdateChannel,
    ) -> Result<Channel>;
    /// `DELETE /channels/{id}`: same rule as rename; the general channel cannot be deleted.
    async fn delete_channel(&self, token: &str, id: &str) -> Result<()>;
    /// `POST /channels/{id}/members`: private channels, by their owner, team members only.
    async fn add_channel_members(&self, token: &str, id: &str, request: AddMembers) -> Result<()>;
    /// `DELETE /channels/{id}/members/{user_id}`: private channels; `me` leaves.
    async fn remove_channel_member(&self, token: &str, id: &str, user_id: &str) -> Result<()>;
    /// `GET /conversations/{id}/posts`: channel posts, most recently active first. `before` is
    /// the `last_activity_seq` of the last post of the previous page.
    async fn posts(
        &self,
        token: &str,
        id: &str,
        before: Option<u64>,
        limit: Option<u32>,
    ) -> Result<Vec<Post>>;
    /// `GET /conversations/{id}/posts/{message_id}/replies`: oldest first; `after` is a `seq`.
    async fn post_replies(
        &self,
        token: &str,
        id: &str,
        message_id: &str,
        after: Option<u64>,
        limit: Option<u32>,
    ) -> Result<Vec<Message>>;
    /// `PATCH /messages/{id} { replies_locked }`: the post's author or a team owner.
    async fn lock_replies(&self, token: &str, message_id: &str, locked: bool) -> Result<Message>;
    /// `GET /channels/{id}/note`.
    async fn note(&self, token: &str, channel_id: &str) -> Result<Note>;
    /// `PUT /channels/{id}/note`: `version_conflict` unless `base_version` is the current
    /// version; reload with [`V1Client::note`] then.
    async fn put_note(&self, token: &str, channel_id: &str, request: PutNote) -> Result<Note>;
    /// `GET /channels/{id}/links`, oldest first.
    async fn links(&self, token: &str, channel_id: &str) -> Result<Vec<ChannelLink>>;
    /// `POST /channels/{id}/links`: `invalid_request` unless the URL is `https://`.
    async fn add_link(
        &self,
        token: &str,
        channel_id: &str,
        request: AddLink,
    ) -> Result<ChannelLink>;
    /// `DELETE /channels/{id}/links/{link_id}`: `not_found` for an unknown link.
    async fn delete_link(&self, token: &str, channel_id: &str, link_id: &str) -> Result<()>;
    /// `POST /meetings`: Meet now or schedule. The caller is the organizer. Meeting chat is the
    /// conversation `conversation_id` (kind `meeting`).
    async fn create_meeting(&self, token: &str, request: CreateMeeting) -> Result<MeetingDetail>;
    /// `GET /meetings`: the meetings the caller organizes or is invited to (the Lịch tab),
    /// cancelled ones included, oldest start first.
    async fn meetings(&self, token: &str, query: MeetingQuery) -> Result<Vec<MeetingDetail>>;
    /// `GET /meetings/{code}`: any signed-in member of the organisation who has the code;
    /// `room_not_found` otherwise. `invitees` is empty for people who are not in the circle.
    async fn meeting(&self, token: &str, code: &str) -> Result<MeetingDetail>;
    /// `PATCH /meetings/{code}`: organizer only (`forbidden`); `meeting_cancelled` when cancelled.
    async fn update_meeting(
        &self,
        token: &str,
        code: &str,
        request: UpdateMeeting,
    ) -> Result<MeetingDetail>;
    /// `DELETE /meetings/{code}`: organizer only; cancels (idempotent) and disconnects everyone.
    async fn cancel_meeting(&self, token: &str, code: &str) -> Result<()>;
    /// `POST /meetings/{code}/join`: media credentials, or a place in the lobby. The caller's
    /// answer to a lobby ticket arrives as `lobby_decision`; joining again after an admit also
    /// returns credentials.
    async fn join_meeting(&self, token: &str, code: &str) -> Result<JoinResult>;
    /// `POST /meetings/{code}/leave`: leave, or stop waiting in the lobby. Idempotent.
    async fn leave_meeting(&self, token: &str, code: &str) -> Result<()>;
    /// `GET /meetings/{code}/participants`: people in the meeting (and the lobby, for the
    /// organizer and co-hosts), organizer first. `forbidden` unless the caller is admitted.
    async fn meeting_participants(&self, token: &str, code: &str) -> Result<Vec<Participant>>;
    /// `POST /meetings/{code}/participants/{id}/admit`: organizer or co-host.
    async fn admit_participant(&self, token: &str, code: &str, id: &str) -> Result<Participant>;
    /// `POST /meetings/{code}/participants/{id}/deny`: organizer or co-host.
    async fn deny_participant(&self, token: &str, code: &str, id: &str) -> Result<Participant>;
    /// `PATCH /meetings/{code}/participants/{id}`: organizer or co-host; only the organizer makes
    /// or unmakes co-hosts; `organizer` cannot be assigned.
    async fn set_participant_role(
        &self,
        token: &str,
        code: &str,
        id: &str,
        role: MeetingRole,
    ) -> Result<Participant>;
    /// `DELETE /meetings/{code}/participants/{id}`: organizer or co-host removes someone; they
    /// pass the lobby to come back.
    async fn remove_participant(&self, token: &str, code: &str, id: &str) -> Result<()>;
    /// Set the caller's raised hand state.
    async fn set_hand(&self, token: &str, code: &str, raised: bool) -> Result<Participant>;
    /// Clear another participant's hand as a meeting manager.
    async fn lower_hand(&self, token: &str, code: &str, id: &str) -> Result<Participant>;
    /// Send an ephemeral meeting reaction.
    async fn send_meeting_reaction(&self, token: &str, code: &str, emoji: &str) -> Result<()>;
    /// Download the attendance CSV, including its UTF-8 BOM.
    async fn attendance_csv(&self, token: &str, code: &str) -> Result<Vec<u8>>;

    async fn set_recording(&self, token: &str, code: &str, active: bool) -> Result<()>;

    async fn place_call(&self, token: &str, request: PlaceCall) -> Result<Call>;
    async fn accept_call(&self, token: &str, id: &str) -> Result<Joined>;
    async fn decline_call(&self, token: &str, id: &str) -> Result<()>;
    async fn end_call(&self, token: &str, id: &str) -> Result<()>;
    async fn calls(&self, token: &str, query: CallHistoryQuery) -> Result<Vec<Call>>;
    async fn speed_dial(&self, token: &str) -> Result<Vec<UserRef>>;
    async fn add_speed_dial(&self, token: &str, user_id: &str) -> Result<()>;
    async fn remove_speed_dial(&self, token: &str, user_id: &str) -> Result<()>;

    async fn socket(&self, token: &str) -> Result<V1Socket>;
    /// Like [`V1Client::socket`] but also receives `presence_changed` (M15). Other sockets never do.
    async fn presence_socket(&self, token: &str) -> Result<V1Socket>;
}

#[derive(Clone)]
enum FixturePush {
    Event(ServerEvent),
    Revoked(String),
}

enum Connection {
    Http(Box<http::Socket>),
    Fake {
        events: broadcast::Receiver<FixturePush>,
        hello: Option<User>,
        token: String,
        /// Whether this socket asked for `presence_changed` (M15).
        presence: bool,
    },
}

/// A single connection. Reopen it and catch up through REST after a disconnect.
pub struct V1Socket {
    connection: Option<Connection>,
    close_code: Option<u16>,
}

impl V1Socket {
    /// Receive the next server event. `None` means the connection closed.
    pub async fn recv(&mut self) -> Result<Option<ServerEvent>> {
        let result = match self.connection.as_mut() {
            Some(Connection::Http(socket)) => http::receive(socket, &mut self.close_code).await,
            Some(Connection::Fake {
                events,
                hello,
                token,
                presence,
            }) => {
                if let Some(user) = hello.take() {
                    return Ok(Some(ServerEvent::Hello { user }));
                }
                loop {
                    match events.recv().await {
                        Ok(FixturePush::Event(ServerEvent::PresenceChanged { .. }))
                            if !*presence => {}
                        Ok(FixturePush::Event(event)) => return Ok(Some(event)),
                        Ok(FixturePush::Revoked(revoked)) if revoked == *token => {
                            self.close_code = Some(CLOSE_SESSION_REVOKED);
                            break Ok(None);
                        }
                        Ok(FixturePush::Revoked(_)) => {}
                        Err(broadcast::error::RecvError::Closed) => break Ok(None),
                        Err(broadcast::error::RecvError::Lagged(_)) => {
                            break Err(error("resync_required"));
                        }
                    }
                }
            }
            None => return Ok(None),
        };
        if !matches!(result, Ok(Some(_))) {
            self.connection = None;
        }
        result
    }

    pub fn close_code(&self) -> Option<u16> {
        self.close_code
    }
}

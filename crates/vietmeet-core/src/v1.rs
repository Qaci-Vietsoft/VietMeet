//! MVP wire types (`/api/v1`, signed-in users). The contract, including the
//! milestones after M1, is §3 of `openspec/changes/add-vietmeet-mvp/design.md`.
//!
//! Ids are UUID strings. Times are RFC 3339 UTC strings. Optional fields are
//! sent as `null`; request lists that may be empty can be omitted.
use serde::{Deserialize, Serialize};

/// Largest message body in bytes (same as the PoC).
pub const MAX_BODY_BYTES: usize = 16 * 1024;
/// Largest client message id in bytes (same as the PoC).
pub const MAX_CLIENT_ID_BYTES: usize = 128;
/// Most other members a group chat may be created with.
pub const MAX_GROUP_OTHERS: usize = 250;
/// Most messages a conversation may have pinned at once.
pub const MAX_PINS: usize = 20;
/// The reactions a client may add (one grapheme each). Anything else is `400 invalid_request`.
pub const REACTION_EMOJI: [&str; 8] = ["👍", "❤️", "😂", "😮", "😢", "😡", "🎉", "🙏"];

/// Emoji offered by the in-meeting reaction picker.
pub const MEETING_REACTION_EMOJI: [&str; 5] = ["👍", "❤️", "😂", "😮", "😢"];
pub const MEETING_REACTIONS_PER_SECOND: usize = 5;

/// Whether `emoji` is one of [`REACTION_EMOJI`].
pub fn is_reaction_emoji(emoji: &str) -> bool {
    REACTION_EMOJI.contains(&emoji)
}

/// Longest team or channel name, in characters.
pub const MAX_NAME_CHARS: usize = 100;
/// Longest team description, in characters.
pub const MAX_DESCRIPTION_CHARS: usize = 500;
/// Longest announcement headline, in characters.
pub const MAX_HEADLINE_CHARS: usize = 200;
/// Largest channel note in bytes.
pub const MAX_NOTE_BYTES: usize = 64 * 1024;
/// Longest pinned link URL in bytes.
pub const MAX_URL_BYTES: usize = 2048;
/// Longest status message in characters (M15).
pub const MAX_STATUS_MESSAGE_CHARS: usize = 280;
/// Most user ids `GET /presence` answers for.
pub const MAX_PRESENCE_IDS: usize = 200;
/// Name of the channel every team starts with.
pub const GENERAL_CHANNEL: &str = "Chung";

/// Request header that carries the shared invite code to `POST /auth/dev` when the server sets
/// `VIETMEET_DEV_INVITE_CODE`.
pub const INVITE_CODE_HEADER: &str = "x-vietmeet-invite-code";

/// WebSocket close code sent when the session is revoked or signed out.
pub const CLOSE_SESSION_REVOKED: u16 = 4401;

/// Values of [`crate::ApiError::code`] used by the MVP API.
pub mod codes {
    pub const INVALID_REQUEST: &str = "invalid_request";
    pub const INVALID_TOKEN: &str = "invalid_token";
    pub const FORBIDDEN: &str = "forbidden";
    pub const NOT_FOUND: &str = "not_found";
    pub const USER_NOT_FOUND: &str = "user_not_found";
    pub const CONVERSATION_NOT_FOUND: &str = "conversation_not_found";
    pub const MESSAGE_NOT_FOUND: &str = "message_not_found";
    pub const TEAM_NOT_FOUND: &str = "team_not_found";
    pub const CHANNEL_NOT_FOUND: &str = "channel_not_found";
    pub const LAST_OWNER: &str = "last_owner";
    pub const REPLIES_LOCKED: &str = "replies_locked";
    pub const ALREADY_EXISTS: &str = "already_exists";
    pub const VERSION_CONFLICT: &str = "version_conflict";
    pub const FILE_NOT_FOUND: &str = "file_not_found";
    pub const FILE_DELETED: &str = "file_deleted";
    pub const INVALID_GRANT: &str = "invalid_grant";
    pub const UPLOAD_INCOMPLETE: &str = "upload_incomplete";
    pub const PAYLOAD_TOO_LARGE: &str = "payload_too_large";
    pub const LIMIT_REACHED: &str = "limit_reached";
    pub const QUOTA_EXCEEDED: &str = "quota_exceeded";
    pub const RATE_LIMITED: &str = "rate_limited";
    pub const ROOM_NOT_FOUND: &str = "room_not_found";
    pub const CALL_NOT_FOUND: &str = "call_not_found";
    pub const CALL_NOT_ANSWERED: &str = "call_not_answered";
    pub const CALL_ENDED: &str = "call_ended";
    pub const UNAVAILABLE: &str = "unavailable";
    pub const RECORDING_DISABLED: &str = "recording_disabled";
    pub const RECORDING_ACTIVE: &str = "recording_active";
    pub const PARTICIPANT_NOT_FOUND: &str = "participant_not_found";
    pub const MEETING_CANCELLED: &str = "meeting_cancelled";
    pub const NOT_IN_LOBBY: &str = "not_in_lobby";
    pub const INTERNAL_ERROR: &str = "internal_error";
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct User {
    pub id: String,
    pub display_name: String,
    pub email: String,
    pub is_admin: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserRef {
    pub id: String,
    pub display_name: String,
}

/// `POST /auth/dev` body. Only accepted when the server runs with `VIETMEET_DEV_AUTH=1`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DevSignIn {
    pub display_name: String,
    pub email: String,
}

impl DevSignIn {
    /// The display name and normalized email shared by the API and its fixture.
    pub fn normalized(&self) -> Option<(&str, String)> {
        let name = self.display_name.trim();
        let email = self.email.trim().to_lowercase();
        let valid_email = email.split_once('@').is_some_and(|(local, domain)| {
            !local.is_empty()
                && !domain.contains('@')
                && domain.split('.').all(|label| {
                    !label.is_empty()
                        && !label.starts_with('-')
                        && !label.ends_with('-')
                        && label.chars().all(|c| c.is_alphanumeric() || c == '-')
                })
        });
        (valid_email
            && !name.is_empty()
            && !name.contains('\0')
            && email.len() <= 254
            && !email.chars().any(|c| c.is_whitespace() || c.is_control()))
        .then_some((name, email))
    }
}

/// Body of `POST /auth/feco/exchange` (M16): either the launch code F-Launcher passes to the app
/// or the authorization code of the browser PKCE flow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum FecoExchange {
    LaunchCode {
        launch_code: String,
    },
    AuthorizationCode {
        code: String,
        code_verifier: String,
        redirect_uri: String,
    },
}

impl FecoExchange {
    /// Whether every field is present and of sane size (`400 invalid_request` otherwise).
    pub fn is_valid(&self) -> bool {
        let ok = |text: &str| !text.trim().is_empty() && text.len() <= 4096 && !text.contains('\0');
        match self {
            Self::LaunchCode { launch_code } => ok(launch_code),
            Self::AuthorizationCode {
                code,
                code_verifier,
                redirect_uri,
            } => ok(code) && ok(code_verifier) && ok(redirect_uri),
        }
    }

    /// The code the issuer validates.
    pub fn code(&self) -> &str {
        match self {
            Self::LaunchCode { launch_code } => launch_code,
            Self::AuthorizationCode { code, .. } => code,
        }
    }
}

/// Who F-Eco says the user is. `sub` is pairwise: stable per user and per VietMeet, unrelated to
/// the user's id in other apps. Development servers also accept it inside a stub code
/// ([`FecoIdentity::stub_code`]), which is how the tests sign in without F-Eco.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FecoIdentity {
    pub org_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub org_name: Option<String>,
    pub sub: String,
    pub name: String,
    pub email: String,
    #[serde(default)]
    pub admin: bool,
    /// Makes stub codes of the same person differ: a code works once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nonce: Option<String>,
}

/// Prefix of launch and authorization codes the stub issuer accepts.
pub const FECO_STUB_PREFIX: &str = "stub:";

impl FecoIdentity {
    pub fn stub_code(&self) -> String {
        format!(
            "{FECO_STUB_PREFIX}{}",
            serde_json::to_string(self).expect("plain data")
        )
    }

    pub fn from_stub_code(code: &str) -> Option<Self> {
        serde_json::from_str(code.strip_prefix(FECO_STUB_PREFIX)?).ok()
    }

    /// The fields the API stores, when they are acceptable (`invalid_grant` otherwise).
    pub fn checked(&self) -> Option<CheckedIdentity<'_>> {
        let short =
            |text: &str| !text.trim().is_empty() && text.len() <= 200 && !text.contains('\0');
        let org_name = self
            .org_name
            .as_deref()
            .map_or(self.org_id.as_str(), str::trim);
        let sign_in = DevSignIn {
            display_name: self.name.clone(),
            email: self.email.clone(),
        };
        let (_, email) = sign_in.normalized()?;
        let name = self.name.trim();
        (short(&self.org_id) && short(org_name) && short(&self.sub)).then_some(CheckedIdentity {
            org_id: &self.org_id,
            org_name,
            sub: &self.sub,
            name,
            email,
        })
    }
}

/// The validated parts of a [`FecoIdentity`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckedIdentity<'a> {
    pub org_id: &'a str,
    pub org_name: &'a str,
    pub sub: &'a str,
    pub name: &'a str,
    pub email: String,
}

/// `GET /auth/config` (M16, no token): which sign-in methods this server offers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuthConfig {
    pub dev_sign_in: bool,
    /// Present when `POST /auth/feco/exchange` works.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub feco: Option<FecoConfig>,
}

/// What a client needs for the browser flow. The launch-code flow needs nothing.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FecoConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub authorize_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
}

/// A signed-in session. `token` is sent as `Authorization: Bearer <token>`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub token: String,
    pub user: User,
}

impl std::fmt::Debug for Session {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Session")
            .field("token", &"<redacted>")
            .field("user", &self.user)
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConversationKind {
    Direct,
    Group,
    Channel,
    Meeting,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessagePreview {
    pub message_id: String,
    pub author: UserRef,
    pub excerpt: String,
    pub deleted: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationSummary {
    pub id: String,
    pub kind: ConversationKind,
    /// `null` for `direct`: the client shows the other member's name.
    pub title: Option<String>,
    pub member_count: u32,
    pub last_seq: u64,
    pub read_seq: u64,
    pub last_message: Option<MessagePreview>,
    pub muted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conversation {
    #[serde(flatten)]
    pub summary: ConversationSummary,
    pub members: Vec<User>,
}

/// `POST /conversations` body. `kind` is `direct` (exactly one member id) or `group`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateConversation {
    pub kind: ConversationKind,
    pub member_ids: Vec<String>,
    #[serde(default)]
    pub title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateConversation {
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddMembers {
    pub user_ids: Vec<String>,
}

/// `PUT /conversations/{id}/read` body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadCursor {
    pub seq: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttachmentRef {
    pub file_id: String,
    pub version: u32,
}

/// `POST /conversations/{id}/messages` body. M1 uses `client_id` and `body`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SendMessage {
    /// Generated by the client when the user presses send; reused on retry.
    pub client_id: String,
    /// Markdown source.
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_root_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mentions: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<AttachmentRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub announcement_headline: Option<String>,
}

impl SendMessage {
    pub fn new(client_id: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            client_id: client_id.into(),
            body: body.into(),
            reply_to_id: None,
            thread_root_id: None,
            mentions: Vec::new(),
            attachments: Vec::new(),
            announcement_headline: None,
        }
    }

    /// The checks both sides apply before sending or storing (`400 invalid_request`).
    pub fn is_valid(&self) -> bool {
        let id = &self.client_id;
        let body = &self.body;
        !id.trim().is_empty()
            && id.len() <= MAX_CLIENT_ID_BYTES
            && !id.contains('\0')
            && (!body.trim().is_empty() || !self.attachments.is_empty())
            && self.attachments.len() <= MAX_FILE_ATTACHMENTS
            && body.len() <= MAX_BODY_BYTES
            && !body.contains('\0')
            && self
                .announcement_headline
                .as_deref()
                .is_none_or(|headline| clean_headline(headline).is_some())
    }
}

/// An announcement headline after trimming, if it is valid (`400 invalid_request` otherwise).
pub fn clean_headline(headline: &str) -> Option<&str> {
    let headline = headline.trim();
    (!headline.is_empty()
        && headline.chars().count() <= MAX_HEADLINE_CHARS
        && !headline.contains('\0'))
    .then_some(headline)
}

/// `PATCH /messages/{id}` body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditMessage {
    /// New Markdown source.
    pub body: String,
}

impl EditMessage {
    /// The same body checks as [`SendMessage::is_valid`] (`400 invalid_request`).
    pub fn is_valid(&self) -> bool {
        !self.body.trim().is_empty()
            && self.body.len() <= MAX_BODY_BYTES
            && !self.body.contains('\0')
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageQuote {
    pub message_id: String,
    pub author: UserRef,
    pub excerpt: String,
    pub deleted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReactionCount {
    pub emoji: String,
    pub count: u32,
    /// Whether the requesting user is one of the reactors.
    pub mine: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    pub file_id: String,
    pub version: u32,
    pub name: String,
    pub size: u64,
    pub mime: String,
}

/// Current state of a message. When `deleted` is true, `body` is empty and the
/// lists are empty.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub id: String,
    pub conversation_id: String,
    /// `seq` of the `message_created` event.
    pub seq: u64,
    pub client_id: String,
    pub author: UserRef,
    pub body: String,
    pub reply_to: Option<MessageQuote>,
    pub thread_root_id: Option<String>,
    pub mentions: Vec<String>,
    pub reactions: Vec<ReactionCount>,
    pub pinned: bool,
    pub attachments: Vec<Attachment>,
    pub announcement_headline: Option<String>,
    pub replies_locked: bool,
    pub edited_at: Option<String>,
    pub deleted: bool,
    pub created_at: String,
}

/// One change inside a conversation. M2+ add variants (see design.md §3.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ConversationEvent {
    MessageCreated {
        message: Box<Message>,
    },
    MessageEdited {
        message_id: String,
        body: String,
        edited_at: String,
    },
    MessageDeleted {
        message_id: String,
    },
    MemberAdded {
        user: User,
    },
    MemberRemoved {
        user_id: String,
    },
    TitleUpdated {
        title: String,
    },
    /// M2: `added` is false when the user removed their reaction.
    ReactionChanged {
        message_id: String,
        emoji: String,
        user_id: String,
        added: bool,
    },
    /// M2
    PinChanged {
        message_id: String,
        pinned: bool,
        by: String,
    },
    /// M7: a post's reply lock changed.
    PostUpdated {
        message_id: String,
        replies_locked: bool,
    },
    /// M7: the channel note was saved as `version`.
    NoteUpdated {
        version: u64,
        updated_by: String,
    },
    /// M7: a link was pinned or removed; reload `GET /channels/{id}/links`.
    LinksChanged,
    /// M14: someone commented on a file shared in this conversation.
    FileComment {
        file_id: String,
        comment: Box<FileComment>,
    },
}

/// Item of `GET /conversations/{id}/events`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    pub seq: u64,
    pub event: ConversationEvent,
}

/// Frames pushed on `GET /api/v1/ws`. M2+ add variants (see design.md §3.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ServerEvent {
    Hello {
        user: User,
    },
    ConversationEvent {
        conversation_id: String,
        seq: u64,
        event: ConversationEvent,
    },
    ConversationUpserted {
        conversation: ConversationSummary,
    },
    ConversationRemoved {
        conversation_id: String,
    },
    ReadUpdated {
        conversation_id: String,
        read_seq: u64,
    },
    /// A new Activity item for the signed-in user (M5).
    ActivityCreated {
        item: Box<ActivityItem>,
    },
    /// Items marked read, from any device of the user (M5): `ids`, or `all` for read-all.
    ActivityRead {
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        ids: Vec<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        all: bool,
    },
    /// The team changed for this user: created, renamed, membership, role or channels (M6).
    /// `role` is the recipient's own.
    TeamUpserted {
        team: Box<Team>,
    },
    /// The user is no longer in the team (M6).
    TeamRemoved {
        team_id: String,
    },
    /// A meeting the user organizes or is invited to was created or changed (M8).
    MeetingUpdated {
        meeting: Box<MeetingDetail>,
    },
    /// The lobby of a meeting changed; to its organizer and co-hosts (M9). `waiting` is the full list.
    LobbyChanged {
        code: String,
        waiting: Vec<Participant>,
    },
    /// The organizer decided on the user's lobby request (M9). `joined` is set when admitted.
    LobbyDecision {
        code: String,
        admitted: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        joined: Option<Joined>,
    },
    /// A participant's role, state or raised hand changed (M9/M10).
    ParticipantChanged {
        code: String,
        participant: Participant,
    },
    CallRinging {
        call: Call,
    },
    CallUpdated {
        call: Call,
    },
    /// The current recorder, or null when recording stops.
    RecordingChanged {
        code: String,
        by: Option<UserRef>,
    },
    /// An ephemeral reaction for the meeting's admitted participants.
    MeetingReaction {
        code: String,
        participant_id: String,
        emoji: String,
    },
    /// A user's effective presence changed (M15); sent to every signed-in user of the same organisation.
    PresenceChanged {
        user_id: String,
        presence: Presence,
    },
    Error {
        code: String,
    },
}

/// Effective status of a user as others see it (M15).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PresenceStatus {
    Available,
    Busy,
    Dnd,
    Away,
    Offline,
}

/// Value of `GET /presence` per user and of `presence_changed`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Presence {
    pub status: PresenceStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// RFC 3339; absent when the message does not expire.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_expires_at: Option<String>,
}

/// Body of `PUT /me/presence`. It replaces the whole manual setting.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetPresence {
    /// `null` returns to automatic status. `offline` is not a manual status.
    pub status: Option<PresenceStatus>,
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub message_expires_at: Option<String>,
}

impl SetPresence {
    /// The message after trimming (`None` when empty), if the request is valid
    /// (`400 invalid_request` otherwise). An expiry needs a message.
    pub fn cleaned(&self) -> Option<Option<&str>> {
        if self.status == Some(PresenceStatus::Offline) {
            return None;
        }
        let message = self
            .message
            .as_deref()
            .map(str::trim)
            .filter(|m| !m.is_empty());
        if let Some(message) = message
            && (message.chars().count() > MAX_STATUS_MESSAGE_CHARS || message.contains('\0'))
        {
            return None;
        }
        (message.is_some() || self.message_expires_at.is_none()).then_some(message)
    }
}

/// Item of `GET /dev/notifications` (development servers only): one F-Eco forward.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForwardedNotification {
    /// `mention`, `missed_call` or `meeting_invite`.
    pub kind: String,
    pub attempts: u32,
    pub sent: bool,
}

/// Largest per-file limit an administrator can set, in MB (1 MB = 1,000,000 bytes). It is the M13 hard cap.
pub const MAX_FILE_MB: u32 = 25;
/// Largest organisation storage quota an administrator can set, in GB. It is the M13 global cap.
pub const MAX_QUOTA_GB: f64 = 5.0;

/// `GET/PUT /admin/policies` (M17): what an organisation administrator controls.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Policies {
    /// Lobby of meetings created without an explicit one.
    pub lobby_default: LobbyMode,
    pub recording_allowed: bool,
    /// Per-file limit, 1 to [`MAX_FILE_MB`].
    pub max_file_mb: u32,
    /// Total storage of the organisation, 0 to [`MAX_QUOTA_GB`].
    pub quota_gb: f64,
}

impl Default for Policies {
    fn default() -> Self {
        Self {
            lobby_default: LobbyMode::default(),
            recording_allowed: true,
            max_file_mb: MAX_FILE_MB,
            quota_gb: MAX_QUOTA_GB,
        }
    }
}

impl Policies {
    /// `400 invalid_request` otherwise.
    pub fn is_valid(&self) -> bool {
        (1..=MAX_FILE_MB).contains(&self.max_file_mb)
            && self.quota_gb.is_finite()
            && (0.0..=MAX_QUOTA_GB).contains(&self.quota_gb)
    }

    pub fn max_file_bytes(&self) -> i64 {
        i64::from(self.max_file_mb) * 1_000_000
    }

    pub fn quota_bytes(&self) -> i64 {
        (self.quota_gb * 1e9) as i64
    }
}

/// Display name of a user F-Eco deleted (M17), shown wherever their messages appear.
pub const DELETED_USER_NAME: &str = "Người dùng đã bị xóa";

/// Answer of `POST /webhooks/feco` (M17).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WebhookAck {
    /// The event id was handled before, so nothing changed.
    pub duplicate: bool,
}

/// Body of `PUT /me/idle`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetIdle {
    pub idle: bool,
}

/// Body of `PUT /conversations/{id}/mute`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetMuted {
    pub muted: bool,
}

/// `kind` of `GET /search`. Without it every group is searched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchKind {
    Messages,
    People,
    Files,
}

impl SearchKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Messages => "messages",
            Self::People => "people",
            Self::Files => "files",
        }
    }
}

/// Shortest query, in characters after trimming.
pub const MIN_SEARCH_CHARS: usize = 2;

/// `GET /search` query. `before` is the number of hits of the group to skip: hits are
/// ranked, so there is no stable key to page by.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchQuery {
    pub q: String,
    pub kind: Option<SearchKind>,
    pub conversation_id: Option<String>,
    pub limit: Option<u32>,
    pub before: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchHit {
    pub message: Message,
    pub conversation: ConversationSummary,
}

/// A file as listed in search and in a conversation's files (M13 fills it).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileSummary {
    pub id: String,
    pub name: String,
    pub current_version: u32,
    pub size: u64,
    pub mime: String,
    pub uploaded_by: UserRef,
    pub updated_at: String,
}

/// Item of `GET /files/{id}/versions` (M14), newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileVersionInfo {
    pub version: u32,
    pub size: u64,
    pub mime: String,
    pub uploaded_by: UserRef,
    /// When the upload completed.
    pub created_at: String,
}

/// Item of `GET /files/{id}/comments` (M14), oldest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileComment {
    pub id: String,
    pub file_id: String,
    pub author: UserRef,
    pub body: String,
    pub created_at: String,
}

/// Body of `POST /files/{id}/comments` (M14).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddFileComment {
    pub body: String,
}

impl AddFileComment {
    /// The text after trimming, if it is valid (`400 invalid_request` otherwise).
    pub fn cleaned(&self) -> Option<&str> {
        let body = self.body.trim();
        (!body.is_empty() && body.len() <= MAX_BODY_BYTES && !body.contains('\0')).then_some(body)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchResults {
    pub messages: Vec<SearchHit>,
    pub people: Vec<User>,
    pub files: Vec<FileSummary>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivityKind {
    Mention,
    Reply,
    Reaction,
    MissedCall,
    FileComment,
    MeetingInvite,
    MeetingChanged,
}

/// `filter` of `GET /activity`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActivityFilter {
    #[default]
    All,
    Unread,
    Mentions,
    Replies,
    Reactions,
    MissedCalls,
}

impl ActivityFilter {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Unread => "unread",
            Self::Mentions => "mentions",
            Self::Replies => "replies",
            Self::Reactions => "reactions",
            Self::MissedCalls => "missed_calls",
        }
    }
}

/// `GET /activity` query. `before` is the id of the last item of the previous page.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityQuery {
    pub filter: Option<ActivityFilter>,
    pub before: Option<String>,
    pub limit: Option<u32>,
}

/// One entry of the Activity feed, newest first. `preview` is the start of the message
/// (empty once it is deleted or the user left the chat); `emoji` is set for reactions.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActivityItem {
    pub id: String,
    pub kind: ActivityKind,
    pub actor: UserRef,
    pub conversation_id: Option<String>,
    pub message_id: Option<String>,
    pub file_id: Option<String>,
    pub call_id: Option<String>,
    pub meeting_code: Option<String>,
    pub emoji: Option<String>,
    pub preview: String,
    pub read: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnreadCount {
    pub count: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TeamRole {
    Owner,
    Member,
}

/// A team as the signed-in user sees it (M6). `role` is the viewer's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Team {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub role: TeamRole,
    pub member_count: u32,
    pub created_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamMember {
    pub user: User,
    pub role: TeamRole,
}

/// `GET /teams/{id}`: the team and its members, owners first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamDetail {
    #[serde(flatten)]
    pub team: Team,
    pub members: Vec<TeamMember>,
}

/// A team or channel name after trimming, if it is valid (`400 invalid_request` otherwise).
pub fn clean_name(name: &str) -> Option<&str> {
    let name = name.trim();
    (!name.is_empty() && name.chars().count() <= MAX_NAME_CHARS && !name.contains('\0'))
        .then_some(name)
}

/// `POST /teams` body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateTeam {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// `PATCH /teams/{id}` body; at least one field. An empty `description` clears it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateTeam {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// `POST /teams/{id}/members` body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddTeamMember {
    pub user_id: String,
    pub role: TeamRole,
}

/// `PATCH /teams/{id}/members/{user_id}` body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateTeamMember {
    pub role: TeamRole,
}

/// A channel the viewer can see. `id` is the id of its conversation (kind `channel`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Channel {
    pub id: String,
    pub team_id: String,
    pub name: String,
    pub private: bool,
    pub is_general: bool,
}

/// `POST /teams/{id}/channels` body. `member_ids` only matters for a private channel
/// (the creator is always in it; every id must be a team member).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateChannel {
    pub name: String,
    #[serde(default)]
    pub private: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub member_ids: Vec<String>,
}

/// `PATCH /channels/{id}` body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateChannel {
    pub name: String,
}

/// `PATCH /messages/{id}` body to lock or unlock replies to a post (M7). It cannot be
/// combined with [`EditMessage`]'s `body`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockReplies {
    pub replies_locked: bool,
}

/// A channel post with the start of its thread (M7).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Post {
    pub root: Message,
    /// Replies that are not deleted.
    pub reply_count: u32,
    /// The latest replies that are not deleted, oldest first (up to 2).
    pub last_replies: Vec<Message>,
    /// `seq` of the newest message of the thread (the post or its latest reply);
    /// `before` of `GET /conversations/{id}/posts` is this number.
    pub last_activity_seq: u64,
    pub last_activity_at: String,
}

/// The channel's Markdown note. A channel that was never edited has version 0 and an empty body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    pub body: String,
    pub version: u64,
    pub updated_by: Option<UserRef>,
    pub updated_at: Option<String>,
}

/// `PUT /channels/{id}/note` body. `base_version` is the version the edit started from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PutNote {
    pub body: String,
    pub base_version: u64,
}

impl PutNote {
    /// `400 invalid_request` otherwise. An empty note is allowed.
    pub fn is_valid(&self) -> bool {
        self.body.len() <= MAX_NOTE_BYTES && !self.body.contains('\0')
    }
}

/// A link pinned as a tab of a channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelLink {
    pub id: String,
    pub title: String,
    pub url: String,
    pub created_by: UserRef,
    pub created_at: String,
}

/// `POST /channels/{id}/links` body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AddLink {
    pub title: String,
    pub url: String,
}

impl AddLink {
    /// The title and URL after trimming, if both are valid (`400 invalid_request` otherwise).
    pub fn cleaned(&self) -> Option<(&str, &str)> {
        let title = clean_name(&self.title)?;
        let url = self.url.trim();
        is_https_url(url).then_some((title, url))
    }
}

/// Whether `url` is an absolute `https://` URL with a host, no spaces or control characters.
pub fn is_https_url(url: &str) -> bool {
    let Some(scheme) = url.get(..8) else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("https://") || url.len() > MAX_URL_BYTES {
        return false;
    }
    let rest = &url[8..];
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority.rsplit('@').next().unwrap_or_default();
    !host.is_empty()
        && !host.starts_with(':')
        && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// Most invitees a meeting may have.
pub const MAX_INVITEES: usize = 250;
/// Longest meeting title, in characters.
pub const MAX_MEETING_TITLE_CHARS: usize = 200;
/// Time zone of a meeting that names none.
pub const DEFAULT_TIME_ZONE: &str = "Asia/Ho_Chi_Minh";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MeetingKind {
    Instant,
    Scheduled,
}

/// Who waits in the lobby. The organizer never waits.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LobbyMode {
    /// Everyone else waits.
    Everyone,
    /// Invitees enter directly, others wait.
    #[default]
    InviteesBypass,
    /// Everyone in the organisation enters directly.
    OrgBypass,
}

/// `POST /meetings` body. A scheduled meeting needs `starts_at` and `ends_at` (end after start).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateMeeting {
    pub kind: MeetingKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starts_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ends_at: Option<String>,
    /// IANA name; defaults to [`DEFAULT_TIME_ZONE`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub invitee_ids: Vec<String>,
    /// Defaults to [`LobbyMode::InviteesBypass`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lobby: Option<LobbyMode>,
}

/// `PATCH /meetings/{code}` body (organizer). At least one field; `invitee_ids` replaces the list.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateMeeting {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub starts_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ends_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_zone: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invitee_ids: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lobby: Option<LobbyMode>,
}

/// `GET /meetings` query: meetings that overlap `[from, to)` (RFC 3339); both optional.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeetingQuery {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeetingDetail {
    pub code: String,
    pub kind: MeetingKind,
    pub title: String,
    pub organizer: UserRef,
    /// Invited people, without the organizer.
    pub invitees: Vec<UserRef>,
    pub starts_at: Option<String>,
    pub ends_at: Option<String>,
    pub time_zone: String,
    pub lobby: LobbyMode,
    /// The meeting chat: a conversation of kind `meeting` (invitees and admitted participants).
    pub conversation_id: String,
    pub join_url: String,
    pub deep_link: String,
    pub cancelled: bool,
    /// Set while someone records (M11).
    pub recording_by: Option<UserRef>,
}

/// `POST /meetings/{code}/join` body. Empty for now; the display name is the user's.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinMeeting {}

/// Media credentials for one device. The LiveKit token expires after two minutes.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Joined {
    pub participant_id: String,
    pub livekit_url: String,
    pub livekit_token: String,
}

impl std::fmt::Debug for Joined {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Joined")
            .field("participant_id", &self.participant_id)
            .field("livekit_url", &self.livekit_url)
            .field("livekit_token", &"<redacted>")
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LobbyTicket {
    pub participant_id: String,
}

/// `POST /meetings/{code}/join` result: `{ "admitted": Joined }` or `{ "lobby": { participant_id } }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JoinResult {
    Admitted(Joined),
    Lobby(LobbyTicket),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MeetingRole {
    Organizer,
    Cohost,
    Presenter,
    Attendee,
}

impl MeetingRole {
    /// Organizer, co-host and presenter may share a screen.
    pub fn can_share(self) -> bool {
        !matches!(self, Self::Attendee)
    }

    pub fn can_record(self) -> bool {
        matches!(self, Self::Organizer | Self::Presenter)
    }

    /// Organizer and co-hosts admit, remove and change roles.
    pub fn can_manage(self) -> bool {
        matches!(self, Self::Organizer | Self::Cohost)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParticipantState {
    Lobby,
    Admitted,
    Denied,
    Removed,
    Left,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Participant {
    pub id: String,
    pub user: UserRef,
    pub role: MeetingRole,
    pub state: ParticipantState,
    /// Raised hand (M10).
    pub hand_raised_at: Option<String>,
}

/// `PATCH /meetings/{code}/participants/{id}` body. `organizer` cannot be assigned.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetParticipantRole {
    pub role: MeetingRole,
}

/// `PUT /meetings/{code}/hand` body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetHand {
    pub raised: bool,
}

/// `POST /meetings/{code}/reactions` body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SendMeetingReaction {
    pub emoji: String,
}

/// One participant's aggregate attendance for the CSV export.
pub struct AttendanceRow {
    pub display_name: String,
    pub email: String,
    pub joined_at: String,
    pub left_at: Option<String>,
    pub seconds: u64,
}

/// UTF-8 CSV with a BOM for spreadsheet applications.
pub fn attendance_csv(rows: &[AttendanceRow]) -> Vec<u8> {
    let mut csv = String::from("\u{feff}Tên,Email,Vào lúc,Rời lúc,Tổng thời gian (phút)\r\n");
    for row in rows {
        let minutes = format!("{:.2}", row.seconds as f64 / 60.0);
        let fields = [
            row.display_name.as_str(),
            row.email.as_str(),
            &row.joined_at,
            row.left_at.as_deref().unwrap_or_default(),
            minutes.trim_end_matches('0').trim_end_matches('.'),
        ];
        for (index, value) in fields.into_iter().enumerate() {
            if index > 0 {
                csv.push(',');
            }
            csv.push('"');
            // Spreadsheet quoting alone does not prevent formula interpretation.
            if index < 2
                && (value.trim_start().starts_with(['=', '+', '-', '@'])
                    || value.starts_with(['\t', '\r', '\n']))
            {
                csv.push('\'');
            }
            csv.push_str(&value.replace('"', "\"\""));
            csv.push('"');
        }
        csv.push_str("\r\n");
    }
    csv.into_bytes()
}

/// `PUT /meetings/{code}/recording` body.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetRecording {
    pub active: bool,
}

mod calls;
mod files;
pub use calls::*;
pub use files::*;

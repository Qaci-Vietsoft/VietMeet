//! In-meeting rules (M9 lobby and roles; M10 hand, reactions, layouts) and the mapping of the meeting routes of
//! [`V1Client`] onto the UI types.
use vietmeet_client::ApiError;
use vietmeet_client::v1::{self as api, Joined, UserRef, V1Client, codes};

pub type Result<T> = std::result::Result<T, ApiError>;

/// Reactions allowed per participant per second (design.md §3.8: `429` beyond).
pub const REACTIONS_PER_SECOND: usize = 5;
/// How long a floating reaction stays on screen.
pub const REACTION_LIFETIME: std::time::Duration = std::time::Duration::from_millis(3200);
/// The quick reaction row of the meeting: the emoji the server accepts.
pub use vietmeet_client::v1::MEETING_REACTION_EMOJI as MEETING_EMOJI;
/// Error code of a participant who was removed from the meeting.
pub const REMOVED: &str = "participant_removed";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Organizer,
    CoHost,
    Presenter,
    Attendee,
}

impl Role {
    pub fn label(self) -> &'static str {
        match self {
            Role::Organizer => "Người tổ chức",
            Role::CoHost => "Đồng tổ chức",
            Role::Presenter => "Người trình bày",
            Role::Attendee => "Người tham dự",
        }
    }

    /// Screen sharing is for the organizer, co-hosts and presenters (LiveKit grant
    /// `canPublishSources` leaves `screen_share` out for attendees).
    pub fn can_share(self) -> bool {
        self != Role::Attendee
    }

    /// Who may start a local recording (the server enforces the same rule).
    pub fn can_record(self) -> bool {
        api::MeetingRole::from(self).can_record()
    }

    /// Admit and deny, lower hands, remove people, export attendance.
    pub fn can_manage(self) -> bool {
        matches!(self, Role::Organizer | Role::CoHost)
    }

    /// Roles `self` may give to a participant who now has `target`.
    pub fn assignable(self, target: Role) -> &'static [Role] {
        match (self, target) {
            (_, Role::Organizer) => &[],
            (Role::Organizer, _) => &[Role::CoHost, Role::Presenter, Role::Attendee],
            (Role::CoHost, Role::Presenter | Role::Attendee) => &[Role::Presenter, Role::Attendee],
            _ => &[],
        }
    }

    /// Whether `self` may remove a participant who has `target`.
    pub fn can_remove(self, target: Role) -> bool {
        match self {
            Role::Organizer => target != Role::Organizer,
            Role::CoHost => matches!(target, Role::Presenter | Role::Attendee),
            _ => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParticipantState {
    Waiting,
    Admitted,
    Denied,
    Removed,
    Left,
}

/// `Participant` of design.md §3.8.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoomParticipant {
    pub id: String,
    pub user: UserRef,
    pub role: Role,
    pub state: ParticipantState,
    pub hand_raised_at: Option<String>,
}

/// The participants of the open meeting.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoomSnapshot {
    pub participants: Vec<RoomParticipant>,
}

/// `JoinResult` of design.md §3.8.
pub enum JoinOutcome {
    Admitted(Joined),
    Lobby { participant_id: String },
}

/// Answer for someone in the lobby (`lobby_decision`).
pub enum LobbyStatus {
    Waiting,
    Admitted(Joined),
    Denied,
}

impl From<api::MeetingRole> for Role {
    fn from(role: api::MeetingRole) -> Self {
        match role {
            api::MeetingRole::Organizer => Role::Organizer,
            api::MeetingRole::Cohost => Role::CoHost,
            api::MeetingRole::Presenter => Role::Presenter,
            api::MeetingRole::Attendee => Role::Attendee,
        }
    }
}

impl From<Role> for api::MeetingRole {
    fn from(role: Role) -> Self {
        match role {
            Role::Organizer => api::MeetingRole::Organizer,
            Role::CoHost => api::MeetingRole::Cohost,
            Role::Presenter => api::MeetingRole::Presenter,
            Role::Attendee => api::MeetingRole::Attendee,
        }
    }
}

impl From<api::Participant> for RoomParticipant {
    fn from(p: api::Participant) -> Self {
        Self {
            id: p.id,
            user: p.user,
            role: p.role.into(),
            state: match p.state {
                api::ParticipantState::Lobby => ParticipantState::Waiting,
                api::ParticipantState::Admitted => ParticipantState::Admitted,
                api::ParticipantState::Denied => ParticipantState::Denied,
                api::ParticipantState::Removed => ParticipantState::Removed,
                api::ParticipantState::Left => ParticipantState::Left,
            },
            hand_raised_at: p.hand_raised_at,
        }
    }
}

/// `POST /meetings/{code}/join`.
pub async fn join(v1: &dyn V1Client, token: &str, code: &str) -> Result<JoinOutcome> {
    Ok(match v1.join_meeting(token, code).await? {
        api::JoinResult::Admitted(joined) => JoinOutcome::Admitted(joined),
        api::JoinResult::Lobby(ticket) => JoinOutcome::Lobby {
            participant_id: ticket.participant_id,
        },
    })
}

/// `GET /meetings/{code}/participants`.
pub async fn snapshot(v1: &dyn V1Client, token: &str, code: &str) -> Result<RoomSnapshot> {
    let list = v1.meeting_participants(token, code).await?;
    Ok(RoomSnapshot {
        participants: list.into_iter().map(Into::into).collect(),
    })
}

fn err(code: &str) -> ApiError {
    ApiError { code: code.into() }
}

/// The error the UI shows to someone who was removed.
pub fn removed_error() -> ApiError {
    err(REMOVED)
}

/// Text for an error of a room call.
pub fn error_text(error: &ApiError) -> &'static str {
    match error.code.as_str() {
        REMOVED => "Bạn đã bị mời ra khỏi cuộc họp.",
        codes::RATE_LIMITED => "Bạn gửi cảm xúc quá nhanh. Hãy thử lại sau giây lát.",
        "meeting_cancelled" => "Cuộc họp đã bị hủy.",
        codes::FORBIDDEN => "Bạn không có quyền thực hiện thao tác này.",
        codes::NOT_FOUND | "room_not_found" | "meeting_not_found" => {
            "Cuộc họp không tồn tại hoặc đã bị hủy."
        }
        "transport_error" | "invalid_url" => {
            "Không kết nối được máy chủ VietMeet. Hãy kiểm tra mạng rồi thử lại."
        }
        _ => "Không thực hiện được. Hãy thử lại.",
    }
}

// ---------------------------------------------------------------------------------------------
// Rules the views and tests share.
// ---------------------------------------------------------------------------------------------

/// Participants in the lobby, oldest request first (the list keeps join order).
pub fn waiting(list: &[RoomParticipant]) -> Vec<&RoomParticipant> {
    list.iter()
        .filter(|p| p.state == ParticipantState::Waiting)
        .collect()
}

/// People in the meeting, organizer first and then by role and name.
pub fn present(list: &[RoomParticipant]) -> Vec<&RoomParticipant> {
    let mut people: Vec<&RoomParticipant> = list
        .iter()
        .filter(|p| p.state == ParticipantState::Admitted)
        .collect();
    people.sort_by(|a, b| {
        (a.role as u8, a.user.display_name.to_lowercase())
            .cmp(&(b.role as u8, b.user.display_name.to_lowercase()))
    });
    people
}

/// The participant behind a LiveKit identity (`<participant id>:<device>`). The participant
/// list and the hand queue use the bare participant id.
pub fn participant_of(identity: &str) -> &str {
    identity.split_once(':').map_or(identity, |(id, _)| id)
}

/// The raised-hand queue: earliest hand first.
pub fn hand_queue(list: &[RoomParticipant]) -> Vec<&RoomParticipant> {
    let mut queue: Vec<&RoomParticipant> = list
        .iter()
        .filter(|p| p.state == ParticipantState::Admitted && p.hand_raised_at.is_some())
        .collect();
    queue.sort_by(|a, b| a.hand_raised_at.cmp(&b.hand_raised_at));
    queue
}

/// Why the share button is disabled for `role`, or `None` when sharing is allowed.
pub fn share_block(role: Option<Role>) -> Option<&'static str> {
    match role {
        Some(Role::Attendee) => {
            Some("Chỉ người trình bày hoặc người tổ chức mới chia sẻ được màn hình")
        }
        _ => None,
    }
}

/// The participant row of the signed-in user (a user is in a meeting once).
pub fn me<'a>(list: &'a [RoomParticipant], user_id: &str) -> Option<&'a RoomParticipant> {
    list.iter().find(|p| {
        p.user.id == user_id
            && matches!(
                p.state,
                ParticipantState::Admitted | ParticipantState::Removed
            )
    })
}

/// One reaction floating up the screen.
#[derive(Debug, Clone)]
pub struct Floating {
    pub emoji: String,
    pub name: String,
    pub at: std::time::Instant,
    /// Horizontal slot (0..1) so reactions do not stack in one column.
    pub lane: f32,
}

/// Keeps at most [`REACTIONS_PER_SECOND`] sends in a second.
pub fn may_send_reaction(recent: &mut Vec<std::time::Instant>, now: std::time::Instant) -> bool {
    recent.retain(|at| now.duration_since(*at) < std::time::Duration::from_secs(1));
    if recent.len() >= REACTIONS_PER_SECOND {
        return false;
    }
    recent.push(now);
    true
}

/// Layouts of the stage (client only).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Layout {
    #[default]
    Gallery,
    Speaker,
    Pin,
}

impl Layout {
    pub const ALL: [Layout; 3] = [Layout::Gallery, Layout::Speaker, Layout::Pin];

    pub fn label(self) -> &'static str {
        match self {
            Layout::Gallery => "Lưới",
            Layout::Speaker => "Người nói",
            Layout::Pin => "Ghim",
        }
    }
}

/// The tile that gets the large area. `keys` are the tiles in stage order (self first),
/// `speaker` the last person who spoke, `pinned` the pinned tile.
pub fn main_tile<'a>(
    layout: Layout,
    keys: &'a [String],
    speaker: Option<&str>,
    pinned: Option<&str>,
) -> Option<&'a str> {
    let find = |wanted: Option<&str>| {
        wanted.and_then(|w| keys.iter().find(|k| k.as_str() == w).map(String::as_str))
    };
    match layout {
        Layout::Gallery => None,
        Layout::Pin => find(pinned),
        // Alone, or nobody spoke yet: the first remote tile, else yourself.
        Layout::Speaker => find(speaker)
            .or_else(|| keys.get(1).map(String::as_str))
            .or_else(|| keys.first().map(String::as_str)),
    }
}

/// What the stage popups can show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Menu {
    Reactions,
    Layout,
}

/// How often the room is reloaded; the socket's `lobby_changed` and `participant_changed` update
/// it in between.
pub const POLL_EVERY: std::time::Duration = std::time::Duration::from_secs(5);

/// UI state of the room and the lobby.
#[derive(Default)]
pub struct RoomState {
    pub participants: Vec<RoomParticipant>,
    pub polling: bool,
    pub last_poll: Option<std::time::Instant>,
    /// My lobby request, while the organizer has not decided.
    pub waiting: Option<String>,
    pub lobby_checking: bool,
    /// Socket connections seen when I started to wait: a newer one may have lost the decision.
    pub waiting_connects: u64,
    pub denied: bool,
    pub layout: Layout,
    pub pinned: Option<String>,
    /// Last remote person who spoke (tile key).
    pub speaker: Option<String>,
    pub floating: Vec<Floating>,
    pub recent_sends: Vec<std::time::Instant>,
    pub show_people: bool,
    pub menu: Option<Menu>,
    pub error: Option<&'static str>,
    pub export_note: Option<String>,
    pub exporting: bool,
}

impl RoomState {
    /// Drop reactions that have finished floating.
    pub fn expire(&mut self, now: std::time::Instant) {
        self.floating
            .retain(|f| now.duration_since(f.at) < REACTION_LIFETIME);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(id: &str, role: Role, hand: Option<&str>) -> RoomParticipant {
        RoomParticipant {
            id: id.into(),
            user: UserRef {
                id: id.into(),
                display_name: id.to_uppercase(),
            },
            role,
            state: ParticipantState::Admitted,
            hand_raised_at: hand.map(str::to_owned),
        }
    }

    #[test]
    fn only_attendees_cannot_share_and_the_reason_is_shown() {
        assert!(Role::Organizer.can_share());
        assert!(Role::CoHost.can_share());
        assert!(Role::Presenter.can_share());
        assert!(!Role::Attendee.can_share());
        assert!(share_block(Some(Role::Attendee)).is_some());
        assert!(share_block(Some(Role::Presenter)).is_none());
        // No roles known (PoC server): nothing is blocked.
        assert!(share_block(None).is_none());
    }

    #[test]
    fn role_changes_follow_who_may_do_what() {
        assert_eq!(
            Role::Organizer.assignable(Role::Attendee),
            [Role::CoHost, Role::Presenter, Role::Attendee]
        );
        assert!(Role::Organizer.assignable(Role::Organizer).is_empty());
        assert_eq!(
            Role::CoHost.assignable(Role::Attendee),
            [Role::Presenter, Role::Attendee]
        );
        assert!(Role::CoHost.assignable(Role::CoHost).is_empty());
        assert!(Role::Presenter.assignable(Role::Attendee).is_empty());
        assert!(Role::Organizer.can_remove(Role::CoHost));
        assert!(!Role::Organizer.can_remove(Role::Organizer));
        assert!(!Role::CoHost.can_remove(Role::CoHost));
        assert!(!Role::Attendee.can_remove(Role::Attendee));
    }

    #[test]
    fn hand_queue_is_first_come_first_served() {
        let list = vec![
            person("a", Role::Attendee, Some("2026-01-01T10:00:09#2")),
            person("b", Role::Attendee, None),
            person("c", Role::Presenter, Some("2026-01-01T10:00:02#1")),
        ];
        let ids: Vec<&str> = hand_queue(&list).iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["c", "a"]);
    }

    #[test]
    fn present_lists_the_organizer_first() {
        let mut waiting_one = person("w", Role::Attendee, None);
        waiting_one.state = ParticipantState::Waiting;
        let list = vec![
            person("z", Role::Attendee, None),
            waiting_one,
            person("m", Role::CoHost, None),
            person("o", Role::Organizer, None),
        ];
        let ids: Vec<&str> = present(&list).iter().map(|p| p.id.as_str()).collect();
        assert_eq!(ids, ["o", "m", "z"]);
        assert_eq!(waiting(&list).len(), 1);
    }

    #[test]
    fn reactions_are_limited_to_five_per_second() {
        let start = std::time::Instant::now();
        let mut recent = Vec::new();
        assert!((0..5).all(|_| may_send_reaction(&mut recent, start)));
        assert!(!may_send_reaction(&mut recent, start));
        let later = start + std::time::Duration::from_millis(1100);
        assert!(may_send_reaction(&mut recent, later));
    }

    #[test]
    fn layouts_pick_the_main_tile() {
        let keys: Vec<String> = ["self", "a", "b"].map(str::to_owned).to_vec();
        assert_eq!(main_tile(Layout::Gallery, &keys, Some("a"), None), None);
        assert_eq!(
            main_tile(Layout::Speaker, &keys, Some("b"), None),
            Some("b")
        );
        // Nobody spoke yet: the first remote person.
        assert_eq!(main_tile(Layout::Speaker, &keys, None, None), Some("a"));
        // The speaker left.
        assert_eq!(
            main_tile(Layout::Speaker, &keys, Some("gone"), None),
            Some("a")
        );
        // Alone.
        assert_eq!(
            main_tile(Layout::Speaker, &keys[..1], None, None),
            Some("self")
        );
        assert_eq!(main_tile(Layout::Pin, &keys, None, Some("b")), Some("b"));
        // The pinned person left: back to the gallery.
        assert_eq!(main_tile(Layout::Pin, &keys, None, Some("gone")), None);
    }
}

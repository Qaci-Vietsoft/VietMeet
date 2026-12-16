//! In-meeting rules and the room adapter (M9 lobby and roles, M10 hand, reactions, attendance).
//!
//! The types follow design.md §3.8 (`Participant`, `JoinResult`, hand, reactions, attendance
//! CSV). `vietmeet-core` has no M9/M10 types, the socket has no `lobby_changed`,
//! `lobby_decision`, `participant_changed` or `meeting_reaction` variants yet, and the server
//! routes do not exist, so the UI talks to [`RoomApi`]: [`FakeRoom`] keeps a room in memory and
//! [`PocRoom`] covers today's PoC server (join only; everything else is `unsupported`, which the
//! UI treats as "no roles": every attendee may share, no lobby, no panel). When the Backend
//! M9/M10 API lands, move the types to `vietmeet-core`, implement [`RoomApi`] over `V1Client`
//! (`poll` = `GET participants` + the socket events) and delete both adapters.
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{DateTime, Duration, FixedOffset, Utc};
use vietmeet_client::v1::{UserRef, V1Client, codes};
use vietmeet_client::{ApiError, JoinRequest, Joined, MeetingClient};

use crate::meetings::{MeetingsApi, UNSUPPORTED};

pub type Result<T> = std::result::Result<T, ApiError>;

/// Reactions allowed per participant per second (design.md §3.8: `429` beyond).
pub const REACTIONS_PER_SECOND: usize = 5;
/// How long a floating reaction stays on screen.
pub const REACTION_LIFETIME: std::time::Duration = std::time::Duration::from_millis(3200);
/// The quick reaction row of the meeting (a subset of `REACTION_EMOJI`).
pub const MEETING_EMOJI: [&str; 5] = ["👍", "❤️", "😂", "😮", "🎉"];
/// Error code of the reaction rate limit.
pub const RATE_LIMITED: &str = "rate_limited";
/// Error code of a refused lobby request.
pub const LOBBY_DENIED: &str = "lobby_denied";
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

/// A `meeting_reaction` event: who reacted with what. `seq` orders them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reaction {
    pub seq: u64,
    pub participant_id: String,
    pub name: String,
    pub emoji: String,
}

/// What a poll brings: the participant list and the reactions after the cursor.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RoomSnapshot {
    pub participants: Vec<RoomParticipant>,
    pub reactions: Vec<Reaction>,
    pub cursor: u64,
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

#[async_trait]
pub trait RoomApi: Send + Sync {
    /// `POST /meetings/{code}/join`.
    async fn join(&self, token: &str, code: &str, display_name: &str) -> Result<JoinOutcome>;
    /// The guest's view of the lobby, until the organizer decides.
    async fn lobby_status(
        &self,
        token: &str,
        code: &str,
        participant_id: &str,
    ) -> Result<LobbyStatus>;
    /// `GET /meetings/{code}/participants` plus the reactions after `after`.
    async fn poll(&self, token: &str, code: &str, after: u64) -> Result<RoomSnapshot>;
    /// `POST …/participants/{pid}/admit`.
    async fn admit(&self, token: &str, code: &str, participant_id: &str) -> Result<()>;
    /// `POST …/participants/{pid}/deny`.
    async fn deny(&self, token: &str, code: &str, participant_id: &str) -> Result<()>;
    /// `PATCH …/participants/{pid} { role }`.
    async fn set_role(
        &self,
        token: &str,
        code: &str,
        participant_id: &str,
        role: Role,
    ) -> Result<()>;
    /// `DELETE …/participants/{pid}`.
    async fn remove(&self, token: &str, code: &str, participant_id: &str) -> Result<()>;
    /// `PUT /meetings/{code}/hand { raised }`.
    async fn set_hand(&self, token: &str, code: &str, raised: bool) -> Result<()>;
    /// `DELETE …/participants/{pid}/hand` (organizer, co-host).
    async fn lower_hand(&self, token: &str, code: &str, participant_id: &str) -> Result<()>;
    /// `POST /meetings/{code}/reactions { emoji }`.
    async fn react(&self, token: &str, code: &str, emoji: &str) -> Result<()>;
    /// `GET /meetings/{code}/attendance.csv`: the file as the server sends it (UTF-8 with BOM).
    async fn attendance_csv(&self, token: &str, code: &str) -> Result<String>;
    /// The user left the meeting. The real server learns it from the LiveKit webhook, so this is
    /// not a route; the fake uses it for the attendance rows.
    async fn left(&self, _token: &str, _code: &str) {}
}

fn err(code: &str) -> ApiError {
    ApiError { code: code.into() }
}

/// Text for an error of a room call.
pub fn error_text(error: &ApiError) -> &'static str {
    match error.code.as_str() {
        UNSUPPORTED => "Máy chủ chưa hỗ trợ tính năng này.",
        LOBBY_DENIED => "Người tổ chức đã từ chối yêu cầu tham gia của bạn.",
        REMOVED => "Bạn đã bị mời ra khỏi cuộc họp.",
        RATE_LIMITED => "Bạn gửi cảm xúc quá nhanh. Hãy thử lại sau giây lát.",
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

/// Attendance rows for the CSV: one per person, rejoining merges into one row (first join, last
/// leave, minutes summed over the visits).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Visit {
    pub name: String,
    pub email: String,
    pub joined: DateTime<Utc>,
    pub left: Option<DateTime<Utc>>,
}

pub const CSV_HEADER: &str = "Tên,Email,Vào lúc,Rời lúc,Tổng thời gian (phút)";

fn csv_field(text: &str) -> String {
    if text.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_owned()
    }
}

/// UTF-8 CSV with a BOM, times in `Asia/Ho_Chi_Minh`, merging visits of the same email.
pub fn attendance_csv(visits: &[Visit], now: DateTime<Utc>) -> String {
    let zone = FixedOffset::east_opt(7 * 3600).expect("offset");
    /// One person: name, first join, last leave (none while still in) and time spent.
    struct Row {
        name: String,
        joined: DateTime<Utc>,
        left: Option<DateTime<Utc>>,
        total: Duration,
    }
    let mut rows: BTreeMap<String, Row> = BTreeMap::new();
    let mut order = Vec::new();
    for v in visits {
        let end = v.left.unwrap_or(now);
        let entry = rows.entry(v.email.clone()).or_insert_with(|| {
            order.push(v.email.clone());
            Row {
                name: v.name.clone(),
                joined: v.joined,
                left: v.left,
                total: Duration::zero(),
            }
        });
        entry.joined = entry.joined.min(v.joined);
        // A visit still open keeps the row open.
        entry.left = match (entry.left, v.left) {
            (Some(a), Some(b)) => Some(a.max(b)),
            _ => None,
        };
        entry.total += end - v.joined;
    }
    let mut out = String::from('\u{feff}');
    out.push_str(CSV_HEADER);
    out.push_str("\r\n");
    for email in order {
        let Row {
            name,
            joined,
            left,
            total,
        } = &rows[&email];
        let time = |t: &DateTime<Utc>| {
            t.with_timezone(&zone)
                .format("%d/%m/%Y %H:%M:%S")
                .to_string()
        };
        out.push_str(&format!(
            "{},{},{},{},{}\r\n",
            csv_field(name),
            csv_field(&email),
            time(joined),
            left.as_ref().map(time).unwrap_or_default(),
            total.num_minutes()
        ));
    }
    out
}

/// What the stage popups can show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Menu {
    Reactions,
    Layout,
}

/// How often the room is polled; the real server pushes `lobby_changed`,
/// `participant_changed` and `meeting_reaction` over the socket instead.
pub const POLL_EVERY: std::time::Duration = std::time::Duration::from_secs(2);

/// UI state of the room and the lobby.
pub struct RoomState {
    pub participants: Vec<RoomParticipant>,
    /// False once the server answered `unsupported`: no roles, no lobby, no hand or reactions.
    pub supported: bool,
    pub polling: bool,
    pub last_poll: Option<std::time::Instant>,
    pub cursor: u64,
    /// My lobby request, while the organizer has not decided.
    pub waiting: Option<String>,
    pub lobby_checking: bool,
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

impl Default for RoomState {
    fn default() -> Self {
        Self {
            participants: Vec::new(),
            supported: true,
            polling: false,
            last_poll: None,
            cursor: 0,
            waiting: None,
            lobby_checking: false,
            denied: false,
            layout: Layout::default(),
            pinned: None,
            speaker: None,
            floating: Vec::new(),
            recent_sends: Vec::new(),
            show_people: false,
            menu: None,
            error: None,
            export_note: None,
            exporting: false,
        }
    }
}

impl RoomState {
    /// Drop reactions that have finished floating.
    pub fn expire(&mut self, now: std::time::Instant) {
        self.floating
            .retain(|f| now.duration_since(f.at) < REACTION_LIFETIME);
    }
}

// ---------------------------------------------------------------------------------------------
// Adapters.
// ---------------------------------------------------------------------------------------------

/// [`RoomApi`] over the PoC routes: join works (no lobby), everything else is `unsupported`.
pub struct PocRoom {
    client: Arc<dyn MeetingClient>,
}

impl PocRoom {
    pub fn new(client: Arc<dyn MeetingClient>) -> Self {
        Self { client }
    }
}

#[async_trait]
impl RoomApi for PocRoom {
    async fn join(&self, _: &str, code: &str, display_name: &str) -> Result<JoinOutcome> {
        let request = JoinRequest {
            display_name: display_name.to_owned(),
        };
        Ok(JoinOutcome::Admitted(
            self.client.join(code, request).await?,
        ))
    }
    async fn lobby_status(&self, _: &str, _: &str, _: &str) -> Result<LobbyStatus> {
        Err(err(UNSUPPORTED))
    }
    async fn poll(&self, _: &str, _: &str, _: u64) -> Result<RoomSnapshot> {
        Err(err(UNSUPPORTED))
    }
    async fn admit(&self, _: &str, _: &str, _: &str) -> Result<()> {
        Err(err(UNSUPPORTED))
    }
    async fn deny(&self, _: &str, _: &str, _: &str) -> Result<()> {
        Err(err(UNSUPPORTED))
    }
    async fn set_role(&self, _: &str, _: &str, _: &str, _: Role) -> Result<()> {
        Err(err(UNSUPPORTED))
    }
    async fn remove(&self, _: &str, _: &str, _: &str) -> Result<()> {
        Err(err(UNSUPPORTED))
    }
    async fn set_hand(&self, _: &str, _: &str, _: bool) -> Result<()> {
        Err(err(UNSUPPORTED))
    }
    async fn lower_hand(&self, _: &str, _: &str, _: &str) -> Result<()> {
        Err(err(UNSUPPORTED))
    }
    async fn react(&self, _: &str, _: &str, _: &str) -> Result<()> {
        Err(err(UNSUPPORTED))
    }
    async fn attendance_csv(&self, _: &str, _: &str) -> Result<String> {
        Err(err(UNSUPPORTED))
    }
}

#[derive(Default)]
struct FakeRoomState {
    /// Per meeting code, in join order.
    rooms: BTreeMap<String, FakeMeeting>,
    next: u64,
    seq: u64,
}

#[derive(Default)]
struct FakeMeeting {
    people: Vec<RoomParticipant>,
    reactions: Vec<Reaction>,
    visits: Vec<(String, Visit)>,
    /// Sends per participant in the last second (rate limit).
    sent: BTreeMap<String, Vec<std::time::Instant>>,
}

/// In-memory [`RoomApi`] following §3.8. Identity comes from `v1`; the organizer and the lobby
/// flag come from `meetings` (a meeting the fake does not know has no lobby, and its first
/// joiner is the organizer).
pub struct FakeRoom {
    v1: Arc<dyn V1Client>,
    meetings: Arc<dyn MeetingsApi>,
    client: Arc<dyn MeetingClient>,
    state: Mutex<FakeRoomState>,
}

impl FakeRoom {
    pub fn new(
        v1: Arc<dyn V1Client>,
        meetings: Arc<dyn MeetingsApi>,
        client: Arc<dyn MeetingClient>,
    ) -> Self {
        Self {
            v1,
            meetings,
            client,
            state: Mutex::default(),
        }
    }

    async fn joined(&self, participant_id: &str, display_name: &str) -> Result<Joined> {
        // The media fixture has one room; every fake meeting uses it.
        let mut joined = self
            .client
            .join(
                "demo-room",
                JoinRequest {
                    display_name: display_name.to_owned(),
                },
            )
            .await?;
        joined.participant_id = participant_id.to_owned();
        Ok(joined)
    }

    fn me_in<'a>(room: &'a mut FakeMeeting, user_id: &str) -> Option<&'a mut RoomParticipant> {
        room.people
            .iter_mut()
            .find(|p| p.user.id == user_id && matches!(p.state, ParticipantState::Admitted))
    }
}

fn stamp(seq: u64) -> String {
    // Sortable, and good enough as an ordering key for the hand queue.
    format!("{}#{seq:08}", Utc::now().to_rfc3339())
}

#[async_trait]
impl RoomApi for FakeRoom {
    async fn join(&self, token: &str, code: &str, display_name: &str) -> Result<JoinOutcome> {
        let me = self.v1.me(token).await?;
        let known = self.meetings.get(token, code).await.ok();
        if known.as_ref().is_some_and(|m| m.cancelled) {
            return Err(err("meeting_cancelled"));
        }
        let name = if display_name.trim().is_empty() {
            me.display_name.clone()
        } else {
            display_name.trim().to_owned()
        };
        let participant_id = {
            let mut state = self.state.lock().unwrap();
            state.next += 1;
            let next = state.next;
            let room = state.rooms.entry(code.to_owned()).or_default();
            let organizer = match &known {
                Some(m) => m.organizer.id == me.id,
                None => room.people.is_empty(),
            };
            let lobby = known.as_ref().is_some_and(|m| m.lobby) && !organizer;
            if let Some(row) = room.people.iter_mut().find(|p| p.user.id == me.id) {
                if row.state == ParticipantState::Denied {
                    return Err(err(LOBBY_DENIED));
                }
                if row.state == ParticipantState::Removed {
                    return Err(err(REMOVED));
                }
                if row.state == ParticipantState::Left {
                    row.state = if lobby {
                        ParticipantState::Waiting
                    } else {
                        ParticipantState::Admitted
                    };
                }
                row.id.clone()
            } else {
                let id = format!("p{next:04}");
                room.people.push(RoomParticipant {
                    id: id.clone(),
                    user: UserRef {
                        id: me.id.clone(),
                        display_name: name.clone(),
                    },
                    role: if organizer {
                        Role::Organizer
                    } else {
                        Role::Attendee
                    },
                    state: if lobby {
                        ParticipantState::Waiting
                    } else {
                        ParticipantState::Admitted
                    },
                    hand_raised_at: None,
                });
                id
            }
        };
        let waiting = {
            let state = self.state.lock().unwrap();
            state.rooms[code]
                .people
                .iter()
                .any(|p| p.id == participant_id && p.state == ParticipantState::Waiting)
        };
        if waiting {
            return Ok(JoinOutcome::Lobby { participant_id });
        }
        let joined = self.joined(&participant_id, &name).await?;
        let mut state = self.state.lock().unwrap();
        let room = state.rooms.get_mut(code).expect("room exists");
        room.visits.push((
            participant_id.clone(),
            Visit {
                name,
                email: format!("{}@fake.vietmeet", me.id),
                joined: Utc::now(),
                left: None,
            },
        ));
        Ok(JoinOutcome::Admitted(joined))
    }

    async fn lobby_status(
        &self,
        token: &str,
        code: &str,
        participant_id: &str,
    ) -> Result<LobbyStatus> {
        let me = self.v1.me(token).await?;
        let (state_now, name) = {
            let state = self.state.lock().unwrap();
            let row = state
                .rooms
                .get(code)
                .and_then(|r| r.people.iter().find(|p| p.id == participant_id))
                .filter(|p| p.user.id == me.id)
                .ok_or_else(|| err(codes::NOT_FOUND))?;
            (row.state, row.user.display_name.clone())
        };
        match state_now {
            ParticipantState::Waiting => Ok(LobbyStatus::Waiting),
            ParticipantState::Denied => Ok(LobbyStatus::Denied),
            ParticipantState::Admitted => {
                let joined = self.joined(participant_id, &name).await?;
                let mut state = self.state.lock().unwrap();
                let room = state.rooms.get_mut(code).expect("room exists");
                if !room
                    .visits
                    .iter()
                    .any(|(id, v)| id == participant_id && v.left.is_none())
                {
                    room.visits.push((
                        participant_id.to_owned(),
                        Visit {
                            name,
                            email: format!("{}@fake.vietmeet", me.id),
                            joined: Utc::now(),
                            left: None,
                        },
                    ));
                }
                Ok(LobbyStatus::Admitted(joined))
            }
            ParticipantState::Removed => Err(err(REMOVED)),
            ParticipantState::Left => Err(err(codes::NOT_FOUND)),
        }
    }

    async fn poll(&self, token: &str, code: &str, after: u64) -> Result<RoomSnapshot> {
        self.v1.me(token).await?;
        let state = self.state.lock().unwrap();
        let room = state.rooms.get(code).ok_or_else(|| err(codes::NOT_FOUND))?;
        Ok(RoomSnapshot {
            participants: room
                .people
                .iter()
                .filter(|p| p.state != ParticipantState::Left)
                .cloned()
                .collect(),
            reactions: room
                .reactions
                .iter()
                .filter(|r| r.seq > after)
                .cloned()
                .collect(),
            cursor: state.seq,
        })
    }

    async fn admit(&self, token: &str, code: &str, participant_id: &str) -> Result<()> {
        self.decide(token, code, participant_id, ParticipantState::Admitted)
            .await
    }

    async fn deny(&self, token: &str, code: &str, participant_id: &str) -> Result<()> {
        self.decide(token, code, participant_id, ParticipantState::Denied)
            .await
    }

    async fn set_role(
        &self,
        token: &str,
        code: &str,
        participant_id: &str,
        role: Role,
    ) -> Result<()> {
        let me = self.v1.me(token).await?;
        let mut state = self.state.lock().unwrap();
        let room = state
            .rooms
            .get_mut(code)
            .ok_or_else(|| err(codes::NOT_FOUND))?;
        let mine = Self::me_in(room, &me.id)
            .ok_or_else(|| err(codes::FORBIDDEN))?
            .role;
        let target = room
            .people
            .iter_mut()
            .find(|p| p.id == participant_id && p.state == ParticipantState::Admitted)
            .ok_or_else(|| err(codes::NOT_FOUND))?;
        if !mine.assignable(target.role).contains(&role) {
            return Err(err(codes::FORBIDDEN));
        }
        target.role = role;
        state.seq += 1;
        Ok(())
    }

    async fn remove(&self, token: &str, code: &str, participant_id: &str) -> Result<()> {
        let me = self.v1.me(token).await?;
        let mut state = self.state.lock().unwrap();
        let room = state
            .rooms
            .get_mut(code)
            .ok_or_else(|| err(codes::NOT_FOUND))?;
        let mine = Self::me_in(room, &me.id)
            .ok_or_else(|| err(codes::FORBIDDEN))?
            .role;
        let target = room
            .people
            .iter_mut()
            .find(|p| p.id == participant_id && p.state == ParticipantState::Admitted)
            .ok_or_else(|| err(codes::NOT_FOUND))?;
        if !mine.can_remove(target.role) {
            return Err(err(codes::FORBIDDEN));
        }
        target.state = ParticipantState::Removed;
        target.hand_raised_at = None;
        let id = target.id.clone();
        for (pid, visit) in &mut room.visits {
            if *pid == id && visit.left.is_none() {
                visit.left = Some(Utc::now());
            }
        }
        state.seq += 1;
        Ok(())
    }

    async fn set_hand(&self, token: &str, code: &str, raised: bool) -> Result<()> {
        let me = self.v1.me(token).await?;
        let mut state = self.state.lock().unwrap();
        state.seq += 1;
        let seq = state.seq;
        let room = state
            .rooms
            .get_mut(code)
            .ok_or_else(|| err(codes::NOT_FOUND))?;
        let row = Self::me_in(room, &me.id).ok_or_else(|| err(codes::FORBIDDEN))?;
        row.hand_raised_at = if raised {
            row.hand_raised_at.take().or_else(|| Some(stamp(seq)))
        } else {
            None
        };
        Ok(())
    }

    async fn lower_hand(&self, token: &str, code: &str, participant_id: &str) -> Result<()> {
        let me = self.v1.me(token).await?;
        let mut state = self.state.lock().unwrap();
        state.seq += 1;
        let room = state
            .rooms
            .get_mut(code)
            .ok_or_else(|| err(codes::NOT_FOUND))?;
        if !Self::me_in(room, &me.id)
            .ok_or_else(|| err(codes::FORBIDDEN))?
            .role
            .can_manage()
        {
            return Err(err(codes::FORBIDDEN));
        }
        let row = room
            .people
            .iter_mut()
            .find(|p| p.id == participant_id)
            .ok_or_else(|| err(codes::NOT_FOUND))?;
        row.hand_raised_at = None;
        Ok(())
    }

    async fn react(&self, token: &str, code: &str, emoji: &str) -> Result<()> {
        let me = self.v1.me(token).await?;
        let mut state = self.state.lock().unwrap();
        state.seq += 1;
        let seq = state.seq;
        let room = state
            .rooms
            .get_mut(code)
            .ok_or_else(|| err(codes::NOT_FOUND))?;
        let (id, name) = {
            let row = Self::me_in(room, &me.id).ok_or_else(|| err(codes::FORBIDDEN))?;
            (row.id.clone(), row.user.display_name.clone())
        };
        if !vietmeet_client::v1::is_reaction_emoji(emoji) {
            return Err(err(codes::INVALID_REQUEST));
        }
        let recent = room.sent.entry(id.clone()).or_default();
        if !may_send_reaction(recent, std::time::Instant::now()) {
            return Err(err(RATE_LIMITED));
        }
        room.reactions.push(Reaction {
            seq,
            participant_id: id,
            name,
            emoji: emoji.to_owned(),
        });
        Ok(())
    }

    async fn attendance_csv(&self, token: &str, code: &str) -> Result<String> {
        let me = self.v1.me(token).await?;
        let mut state = self.state.lock().unwrap();
        let room = state
            .rooms
            .get_mut(code)
            .ok_or_else(|| err(codes::NOT_FOUND))?;
        if !Self::me_in(room, &me.id)
            .ok_or_else(|| err(codes::FORBIDDEN))?
            .role
            .can_manage()
        {
            return Err(err(codes::FORBIDDEN));
        }
        let visits: Vec<Visit> = room.visits.iter().map(|(_, v)| v.clone()).collect();
        Ok(attendance_csv(&visits, Utc::now()))
    }

    async fn left(&self, token: &str, code: &str) {
        let Ok(me) = self.v1.me(token).await else {
            return;
        };
        let mut state = self.state.lock().unwrap();
        state.seq += 1;
        let Some(room) = state.rooms.get_mut(code) else {
            return;
        };
        let Some(row) = room.people.iter_mut().find(|p| {
            p.user.id == me.id
                && matches!(
                    p.state,
                    ParticipantState::Admitted | ParticipantState::Waiting
                )
        }) else {
            return;
        };
        row.state = ParticipantState::Left;
        row.hand_raised_at = None;
        let id = row.id.clone();
        for (pid, visit) in &mut room.visits {
            if *pid == id && visit.left.is_none() {
                visit.left = Some(Utc::now());
            }
        }
    }
}

impl FakeRoom {
    async fn decide(
        &self,
        token: &str,
        code: &str,
        participant_id: &str,
        to: ParticipantState,
    ) -> Result<()> {
        let me = self.v1.me(token).await?;
        let mut state = self.state.lock().unwrap();
        state.seq += 1;
        let room = state
            .rooms
            .get_mut(code)
            .ok_or_else(|| err(codes::NOT_FOUND))?;
        if !Self::me_in(room, &me.id)
            .ok_or_else(|| err(codes::FORBIDDEN))?
            .role
            .can_manage()
        {
            return Err(err(codes::FORBIDDEN));
        }
        let row = room
            .people
            .iter_mut()
            .find(|p| p.id == participant_id && p.state == ParticipantState::Waiting)
            .ok_or_else(|| err(codes::NOT_FOUND))?;
        row.state = to;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vietmeet_client::FakeClient;
    use vietmeet_client::v1::{DevSignIn, FakeV1Client};

    use crate::meetings::{FakeMeetings, MeetingKind, NewMeeting};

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

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s).unwrap().with_timezone(&Utc)
    }

    #[test]
    fn attendance_csv_has_bom_header_and_merges_rejoins() {
        let visits = vec![
            Visit {
                name: "An, Nguyễn".into(),
                email: "an@x.vn".into(),
                joined: at("2026-01-01T03:00:00Z"),
                left: Some(at("2026-01-01T03:10:00Z")),
            },
            Visit {
                name: "Bình".into(),
                email: "binh@x.vn".into(),
                joined: at("2026-01-01T03:02:00Z"),
                left: None,
            },
            Visit {
                name: "An, Nguyễn".into(),
                email: "an@x.vn".into(),
                joined: at("2026-01-01T03:20:00Z"),
                left: Some(at("2026-01-01T03:35:00Z")),
            },
        ];
        let csv = attendance_csv(&visits, at("2026-01-01T03:30:00Z"));
        assert!(csv.starts_with('\u{feff}'));
        let lines: Vec<&str> = csv.trim_start_matches('\u{feff}').lines().collect();
        assert_eq!(lines[0], "Tên,Email,Vào lúc,Rời lúc,Tổng thời gian (phút)");
        assert_eq!(lines.len(), 3, "one row per person");
        // Zone is UTC+7; 10 + 15 minutes; quoted name.
        assert_eq!(
            lines[1],
            "\"An, Nguyễn\",an@x.vn,01/01/2026 10:00:00,01/01/2026 10:35:00,25"
        );
        // Still in the meeting: no leave time, counted up to now.
        assert_eq!(lines[2], "Bình,binh@x.vn,01/01/2026 10:02:00,,28");
    }

    struct Rig {
        room: FakeRoom,
        organizer: (String, String),
        guest: (String, String),
        code: String,
    }

    async fn rig(lobby_kind: MeetingKind) -> Rig {
        let v1: Arc<dyn V1Client> = Arc::new(FakeV1Client::default());
        let sign = |name: &str| {
            let v1 = v1.clone();
            let name = name.to_owned();
            async move {
                let s = v1
                    .dev_sign_in(DevSignIn {
                        email: format!("{}@x.vn", name.to_lowercase()),
                        display_name: name,
                    })
                    .await
                    .unwrap();
                (s.token, s.user.id)
            }
        };
        let organizer = sign("Ha").await;
        let guest = sign("Khach").await;
        let client: Arc<dyn MeetingClient> = Arc::new(FakeClient);
        let meetings: Arc<dyn MeetingsApi> =
            Arc::new(FakeMeetings::new(v1.clone(), "https://x.vn", None));
        let created = meetings
            .create(
                &organizer.0,
                NewMeeting {
                    kind: lobby_kind,
                    title: Some("Họp".into()),
                    starts_at: Some("2026-12-20T09:00:00+07:00".into()),
                    ends_at: Some("2026-12-20T10:00:00+07:00".into()),
                    time_zone: "Asia/Ho_Chi_Minh".into(),
                    invitee_ids: vec![guest.1.clone()],
                },
            )
            .await
            .unwrap();
        Rig {
            room: FakeRoom::new(v1, meetings, client),
            organizer,
            guest,
            code: created.code,
        }
    }

    fn admitted(outcome: Result<JoinOutcome>) -> Joined {
        match outcome.expect("join works") {
            JoinOutcome::Admitted(j) => j,
            JoinOutcome::Lobby { .. } => panic!("expected to be admitted"),
        }
    }

    #[tokio::test]
    async fn a_guest_waits_in_the_lobby_until_admitted_and_denied_never_gets_media() {
        let r = rig(MeetingKind::Scheduled).await;
        let (tok_o, tok_g) = (&r.organizer.0, &r.guest.0);
        admitted(r.room.join(tok_o, &r.code, "Hà").await);
        let JoinOutcome::Lobby { participant_id } =
            r.room.join(tok_g, &r.code, "Khách").await.ok().unwrap()
        else {
            panic!("the guest must wait");
        };
        assert!(matches!(
            r.room.lobby_status(tok_g, &r.code, &participant_id).await,
            Ok(LobbyStatus::Waiting)
        ));
        // The organizer sees the request; the guest cannot decide.
        let snapshot = r.room.poll(tok_o, &r.code, 0).await.unwrap();
        assert_eq!(waiting(&snapshot.participants).len(), 1);
        assert_eq!(
            r.room
                .admit(tok_g, &r.code, &participant_id)
                .await
                .unwrap_err()
                .code,
            codes::FORBIDDEN
        );
        r.room.deny(tok_o, &r.code, &participant_id).await.unwrap();
        assert!(matches!(
            r.room.lobby_status(tok_g, &r.code, &participant_id).await,
            Ok(LobbyStatus::Denied)
        ));
        // Asking again stays refused: no media token.
        assert_eq!(
            r.room
                .join(tok_g, &r.code, "Khách")
                .await
                .err()
                .unwrap()
                .code,
            LOBBY_DENIED
        );
    }

    #[tokio::test]
    async fn admit_gives_the_guest_media_and_roles_follow_the_rules() {
        let r = rig(MeetingKind::Scheduled).await;
        let (tok_o, tok_g) = (&r.organizer.0, &r.guest.0);
        admitted(r.room.join(tok_o, &r.code, "Hà").await);
        let JoinOutcome::Lobby {
            participant_id: pid,
        } = r.room.join(tok_g, &r.code, "Khách").await.ok().unwrap()
        else {
            panic!("lobby");
        };
        r.room.admit(tok_o, &r.code, &pid).await.unwrap();
        let LobbyStatus::Admitted(joined) = r
            .room
            .lobby_status(tok_g, &r.code, &pid)
            .await
            .ok()
            .unwrap()
        else {
            panic!("admitted");
        };
        assert_eq!(joined.participant_id, pid);
        // Attendees cannot change roles; the organizer can.
        assert!(
            r.room
                .set_role(tok_g, &r.code, &pid, Role::Presenter)
                .await
                .is_err()
        );
        r.room
            .set_role(tok_o, &r.code, &pid, Role::Presenter)
            .await
            .unwrap();
        let list = r.room.poll(tok_g, &r.code, 0).await.unwrap().participants;
        assert_eq!(me(&list, &r.guest.1).unwrap().role, Role::Presenter);
        assert!(me(&list, &r.guest.1).unwrap().role.can_share());
        r.room
            .set_role(tok_o, &r.code, &pid, Role::Attendee)
            .await
            .unwrap();
        let list = r.room.poll(tok_g, &r.code, 0).await.unwrap().participants;
        assert!(!me(&list, &r.guest.1).unwrap().role.can_share());
        // Remove: gone from the meeting and cannot come back.
        r.room.remove(tok_o, &r.code, &pid).await.unwrap();
        assert_eq!(
            r.room
                .join(tok_g, &r.code, "Khách")
                .await
                .err()
                .unwrap()
                .code,
            REMOVED
        );
    }

    #[tokio::test]
    async fn hands_reactions_and_attendance() {
        let r = rig(MeetingKind::Instant).await;
        let (tok_o, tok_g) = (&r.organizer.0, &r.guest.0);
        let code = "room1";
        admitted(r.room.join(tok_o, code, "Hà").await);
        let joined = admitted(r.room.join(tok_g, code, "Khách").await);
        r.room.set_hand(tok_g, code, true).await.unwrap();
        let list = r.room.poll(tok_o, code, 0).await.unwrap().participants;
        assert_eq!(hand_queue(&list).len(), 1);
        // Organizer lowers it; an attendee cannot lower somebody else's.
        assert!(
            r.room
                .lower_hand(tok_g, code, &joined.participant_id)
                .await
                .is_err()
        );
        r.room
            .lower_hand(tok_o, code, &joined.participant_id)
            .await
            .unwrap();
        let list = r.room.poll(tok_o, code, 0).await.unwrap().participants;
        assert!(hand_queue(&list).is_empty());

        // Reactions: 5 a second, the sixth is refused; the cursor skips what was seen.
        for _ in 0..5 {
            r.room.react(tok_g, code, "👍").await.unwrap();
        }
        assert_eq!(
            r.room.react(tok_g, code, "👍").await.unwrap_err().code,
            RATE_LIMITED
        );
        assert_eq!(
            r.room.react(tok_g, code, "x").await.unwrap_err().code,
            codes::INVALID_REQUEST
        );
        let first = r.room.poll(tok_o, code, 0).await.unwrap();
        assert_eq!(first.reactions.len(), 5);
        assert!(
            r.room
                .poll(tok_o, code, first.cursor)
                .await
                .unwrap()
                .reactions
                .is_empty()
        );

        // Attendance: organizers only; leaving and rejoining keeps one row per person.
        assert!(r.room.attendance_csv(tok_g, code).await.is_err());
        r.room.left(tok_g, code).await;
        admitted(r.room.join(tok_g, code, "Khách").await);
        let csv = r.room.attendance_csv(tok_o, code).await.unwrap();
        assert_eq!(csv.lines().count(), 3, "{csv}");
    }
}

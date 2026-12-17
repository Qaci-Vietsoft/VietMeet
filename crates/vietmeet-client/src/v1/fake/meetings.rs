//! M8/M9 fixture: meetings, the meeting chat, lobby and roles with the same rules as the API.
//! Media tokens are placeholders; time zones are only checked for their shape.
use std::{
    collections::{BTreeSet, VecDeque},
    time::{Duration, Instant},
};

use vietmeet_core::v1::*;

use super::{FakeV1Client, Fixture, FixturePush, Room};
use crate::{Result, http::error};

const JOIN_BASE: &str = "https://meet.example.test";

pub(super) struct MeetingState {
    code: String,
    kind: MeetingKind,
    title: String,
    organizer: String,
    invitees: Vec<String>,
    /// Seconds since the Unix epoch.
    starts_at: Option<i64>,
    ends_at: Option<i64>,
    time_zone: String,
    lobby: LobbyMode,
    room: String,
    cancelled: bool,
    recording_by: Option<String>,
    seats: Vec<Seat>,
}

struct Seat {
    id: String,
    user: String,
    role: MeetingRole,
    state: ParticipantState,
    hand_raised_at: Option<i64>,
    visits: Vec<(i64, Option<i64>)>,
    reactions: VecDeque<Instant>,
}

impl Seat {
    fn transition(&mut self, next: ParticipantState, at: i64) {
        if self.state == next {
            return;
        }
        if self.state == ParticipantState::Admitted {
            self.hand_raised_at = None;
            if let Some((_, left)) = self.visits.last_mut() {
                *left = Some(at);
            }
        }
        if next == ParticipantState::Admitted {
            self.visits.push((at, None));
        }
        self.state = next;
    }
}

// Stable clock for the fixture's hand order and attendance intervals.
fn fixture_time(tick: u64) -> i64 {
    1_800_000_000 + tick as i64
}

fn invalid() -> crate::ApiError {
    error(codes::INVALID_REQUEST)
}

fn forbidden() -> crate::ApiError {
    error(codes::FORBIDDEN)
}

/// RFC 3339 to epoch seconds (fractions are kept out of the fixture).
fn parse_time(text: &str) -> Result<i64> {
    let bytes = text.as_bytes();
    let number = |range: std::ops::Range<usize>| -> Result<i64> {
        text.get(range)
            .filter(|part| part.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|part| part.parse().ok())
            .ok_or_else(invalid)
    };
    if bytes.len() < 20
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || !matches!(bytes[10], b'T' | b't')
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return Err(invalid());
    }
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let (hour, minute, second) = (number(11..13)?, number(14..16)?, number(17..19)?);
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return Err(invalid());
    }
    let mut at = 19;
    if bytes[at] == b'.' {
        at += 1;
        while bytes.get(at).is_some_and(u8::is_ascii_digit) {
            at += 1;
        }
    }
    let offset = match text.get(at..).ok_or_else(invalid)? {
        "Z" | "z" => 0,
        zone if zone.len() == 6 && zone.as_bytes()[3] == b':' => {
            let sign = match zone.as_bytes()[0] {
                b'+' => 1,
                b'-' => -1,
                _ => return Err(invalid()),
            };
            let (h, m): (i64, i64) = (
                zone[1..3].parse().map_err(|_| invalid())?,
                zone[4..6].parse().map_err(|_| invalid())?,
            );
            sign * (h * 3600 + m * 60)
        }
        _ => return Err(invalid()),
    };
    // Days from civil (Howard Hinnant).
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Ok(days * 86_400 + hour * 3600 + minute * 60 + second - offset)
}

pub(super) fn format_time(seconds: i64) -> String {
    let days = seconds.div_euclid(86_400);
    let rest = seconds.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.000000Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

fn clean_title(title: &str) -> Result<String> {
    let title = title.trim();
    if title.is_empty() || title.contains('\0') || title.chars().count() > MAX_MEETING_TITLE_CHARS {
        return Err(invalid());
    }
    Ok(title.into())
}

fn check_zone(zone: &str) -> Result<()> {
    let shaped = zone
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"/_+-".contains(&b))
        && (zone.contains('/') || zone == "UTC");
    if shaped { Ok(()) } else { Err(invalid()) }
}

impl MeetingState {
    /// Whether `user` is in the meeting right now (presence shows them as busy).
    pub(super) fn is_admitted(&self, user: &str) -> bool {
        !self.cancelled
            && self
                .seat(user)
                .is_some_and(|seat| seat.state == ParticipantState::Admitted)
    }

    fn seat(&self, user: &str) -> Option<&Seat> {
        self.seats.iter().find(|seat| seat.user == user)
    }

    fn circle(&self) -> Vec<String> {
        let mut users = vec![self.organizer.clone()];
        users.extend(self.invitees.iter().cloned());
        users
    }

    /// The caller's authority: the organizer always, others while admitted.
    fn role_of(&self, user: &str) -> Option<MeetingRole> {
        if self.organizer == user {
            return Some(MeetingRole::Organizer);
        }
        self.seat(user)
            .filter(|seat| seat.state == ParticipantState::Admitted)
            .map(|seat| seat.role)
    }

    fn manager(&self, user: &str) -> Result<MeetingRole> {
        self.role_of(user)
            .filter(|role| role.can_manage())
            .ok_or_else(forbidden)
    }

    fn managers(&self) -> Vec<String> {
        let mut users = vec![self.organizer.clone()];
        users.extend(
            self.seats
                .iter()
                .filter(|seat| {
                    seat.state == ParticipantState::Admitted && seat.role == MeetingRole::Cohost
                })
                .map(|seat| seat.user.clone()),
        );
        users
    }

    fn present(&self) -> Vec<String> {
        let mut users = vec![self.organizer.clone()];
        users.extend(
            self.seats
                .iter()
                .filter(|seat| seat.state == ParticipantState::Admitted)
                .map(|seat| seat.user.clone()),
        );
        users
    }
}

impl Fixture {
    fn meeting_for(&self, org_member: &str, code: &str) -> Result<&MeetingState> {
        self.users
            .get(org_member)
            .ok_or_else(|| error(codes::INVALID_TOKEN))?;
        self.meetings
            .get(code)
            .ok_or_else(|| error(codes::ROOM_NOT_FOUND))
    }

    fn user_ref(&self, id: &str) -> UserRef {
        UserRef {
            id: id.into(),
            display_name: self.users[id].display_name.clone(),
        }
    }

    fn meeting_view(&self, meeting: &MeetingState, viewer: &str) -> MeetingDetail {
        let inside = meeting.organizer == viewer || meeting.invitees.iter().any(|id| id == viewer);
        let mut invitees: Vec<UserRef> = if inside {
            meeting
                .invitees
                .iter()
                .map(|id| self.user_ref(id))
                .collect()
        } else {
            Vec::new()
        };
        invitees.sort_by_key(|user| (user.display_name.to_lowercase(), user.id.clone()));
        MeetingDetail {
            code: meeting.code.clone(),
            kind: meeting.kind,
            title: meeting.title.clone(),
            organizer: self.user_ref(&meeting.organizer),
            invitees,
            starts_at: meeting.starts_at.map(format_time),
            ends_at: meeting.ends_at.map(format_time),
            time_zone: meeting.time_zone.clone(),
            lobby: meeting.lobby,
            conversation_id: meeting.room.clone(),
            join_url: format!("{JOIN_BASE}/m/{}", meeting.code),
            deep_link: format!("vietmeet://join/{}", meeting.code),
            cancelled: meeting.cancelled,
            recording_by: meeting.recording_by.as_deref().map(|id| self.user_ref(id)),
        }
    }

    fn participant_view(&self, seat: &Seat) -> Participant {
        Participant {
            id: seat.id.clone(),
            user: self.user_ref(&seat.user),
            role: seat.role,
            state: seat.state,
            hand_raised_at: seat.hand_raised_at.map(format_time),
        }
    }

    fn waiting_of(&self, meeting: &MeetingState) -> Vec<Participant> {
        meeting
            .seats
            .iter()
            .filter(|seat| seat.state == ParticipantState::Lobby)
            .map(|seat| self.participant_view(seat))
            .collect()
    }

    fn push(&self, users: &[String], event: ServerEvent) {
        for user in users {
            self.publish(user, FixturePush::Event(event.clone()));
        }
    }

    fn push_meeting(&self, meeting: &MeetingState, users: &[String]) {
        let event = ServerEvent::MeetingUpdated {
            meeting: Box::new(self.meeting_view(meeting, &meeting.organizer)),
        };
        self.push(users, event);
    }

    fn push_lobby(&self, meeting: &MeetingState) {
        self.push(
            &meeting.managers(),
            ServerEvent::LobbyChanged {
                code: meeting.code.clone(),
                waiting: self.waiting_of(meeting),
            },
        );
    }

    fn push_participant(&self, meeting: &MeetingState, id: &str) {
        let seat = meeting.seats.iter().find(|seat| seat.id == id).unwrap();
        self.push(
            &meeting.present(),
            ServerEvent::ParticipantChanged {
                code: meeting.code.clone(),
                participant: self.participant_view(seat),
            },
        );
    }

    fn meeting_activity(
        &mut self,
        users: &[String],
        kind: ActivityKind,
        actor: &str,
        meeting: &str,
        title: &str,
    ) {
        for user in users.iter().filter(|user| *user != actor) {
            let item = ActivityItem {
                id: self.next_id(),
                kind,
                actor: self.user_ref(actor),
                conversation_id: None,
                message_id: None,
                file_id: None,
                call_id: None,
                meeting_code: Some(meeting.into()),
                emoji: None,
                preview: title.chars().take(160).collect(),
                read: false,
                created_at: "2026-01-01T00:00:00Z".into(),
            };
            self.activity.push((user.clone(), item.clone()));
            self.publish(
                user,
                FixturePush::Event(ServerEvent::ActivityCreated {
                    item: Box::new(item),
                }),
            );
        }
    }

    /// Put `user` in the meeting chat; `true` when they were not in it.
    fn join_meeting_room(&mut self, room: &str, user: &str, owner: bool) -> bool {
        let before = self.rooms[room].members.contains_key(user);
        self.join_room(room, user, owner);
        !before
    }

    fn new_invitees(&self, organizer: &str, ids: &[String]) -> Result<Vec<String>> {
        if ids.len() > MAX_INVITEES {
            return Err(invalid());
        }
        let wanted: BTreeSet<&String> = ids.iter().filter(|id| *id != organizer).collect();
        if wanted.iter().any(|id| !self.users.contains_key(*id)) {
            return Err(invalid());
        }
        Ok(wanted.into_iter().cloned().collect())
    }
}

impl FakeV1Client {
    pub(super) fn open_meeting(
        &self,
        token: &str,
        request: CreateMeeting,
    ) -> Result<MeetingDetail> {
        let title = match (&request.title, request.kind) {
            (Some(title), _) => clean_title(title)?,
            (None, MeetingKind::Instant) => "Họp ngay".into(),
            (None, MeetingKind::Scheduled) => "Cuộc họp".into(),
        };
        let (starts_at, ends_at) = match request.kind {
            MeetingKind::Instant => {
                if request.starts_at.is_some() || request.ends_at.is_some() {
                    return Err(invalid());
                }
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |elapsed| elapsed.as_secs() as i64);
                (Some(now), None)
            }
            MeetingKind::Scheduled => {
                let starts = parse_time(request.starts_at.as_deref().ok_or_else(invalid)?)?;
                let ends = parse_time(request.ends_at.as_deref().ok_or_else(invalid)?)?;
                if ends <= starts {
                    return Err(invalid());
                }
                (Some(starts), Some(ends))
            }
        };
        let zone = request
            .time_zone
            .clone()
            .unwrap_or_else(|| DEFAULT_TIME_ZONE.into());
        check_zone(&zone)?;
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        let invitees = state.new_invitees(&user, &request.invitee_ids)?;

        let room = state.next_id();
        let activity = state.next_id;
        state.rooms.insert(
            room.clone(),
            Room {
                id: room.clone(),
                kind: ConversationKind::Meeting,
                title: Some(title.clone()),
                owner: user.clone(),
                members: Default::default(),
                events: Vec::new(),
                messages: Vec::new(),
                reactions: Vec::new(),
                pins: Vec::new(),
                note: None,
                links: Vec::new(),
                muted: Default::default(),
                activity,
            },
        );
        // The chat starts with its circle in it and no member events.
        for member in std::iter::once(&user).chain(&invitees) {
            state
                .rooms
                .get_mut(&room)
                .unwrap()
                .members
                .insert(member.clone(), 0);
        }
        let code = state.next_id().replace('-', "")[24..].to_owned();
        let meeting = MeetingState {
            code: code.clone(),
            kind: request.kind,
            title: title.clone(),
            organizer: user.clone(),
            invitees: invitees.clone(),
            starts_at,
            ends_at,
            time_zone: zone,
            lobby: request.lobby.unwrap_or(state.policies.lobby_default),
            room: room.clone(),
            cancelled: false,
            recording_by: None,
            seats: Vec::new(),
        };
        state.meetings.insert(code.clone(), meeting);
        state.upsert(&state.rooms[&room]);
        state.meeting_activity(&invitees, ActivityKind::MeetingInvite, &user, &code, &title);
        let meeting = &state.meetings[&code];
        state.push_meeting(meeting, &invitees);
        Ok(state.meeting_view(meeting, &user))
    }

    pub(super) fn meetings_of(
        &self,
        token: &str,
        query: MeetingQuery,
    ) -> Result<Vec<MeetingDetail>> {
        let from = query.from.as_deref().map(parse_time).transpose()?;
        let to = query.to.as_deref().map(parse_time).transpose()?;
        let state = self.0.lock().unwrap();
        let user = state.signed_in(token)?;
        let mut found: Vec<&MeetingState> = state
            .meetings
            .values()
            .filter(|meeting| meeting.circle().iter().any(|id| id == user))
            .filter(|meeting| {
                let start = meeting.starts_at.unwrap_or(i64::MAX);
                let end = meeting.ends_at.or(meeting.starts_at).unwrap_or(i64::MAX);
                from.is_none_or(|from| end >= from) && to.is_none_or(|to| start < to)
            })
            .collect();
        found.sort_by_key(|meeting| (meeting.starts_at, meeting.code.clone()));
        Ok(found
            .into_iter()
            .map(|meeting| state.meeting_view(meeting, user))
            .collect())
    }

    pub(super) fn meeting_of(&self, token: &str, code: &str) -> Result<MeetingDetail> {
        let state = self.0.lock().unwrap();
        let user = state.signed_in(token)?;
        let meeting = state.meeting_for(user, code)?;
        Ok(state.meeting_view(meeting, user))
    }

    pub(super) fn change_meeting(
        &self,
        token: &str,
        code: &str,
        request: UpdateMeeting,
    ) -> Result<MeetingDetail> {
        if request == UpdateMeeting::default() {
            return Err(invalid());
        }
        let title = request.title.as_deref().map(clean_title).transpose()?;
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        let meeting = state.meeting_for(&user, code)?;
        if meeting.organizer != user {
            return Err(forbidden());
        }
        if meeting.cancelled {
            return Err(error(codes::MEETING_CANCELLED));
        }
        if meeting.kind == MeetingKind::Instant
            && (request.starts_at.is_some() || request.ends_at.is_some())
        {
            return Err(invalid());
        }
        let starts = request.starts_at.as_deref().map(parse_time).transpose()?;
        let ends = request.ends_at.as_deref().map(parse_time).transpose()?;
        if (starts.is_some() || ends.is_some())
            && starts.or(meeting.starts_at) >= ends.or(meeting.ends_at)
        {
            return Err(invalid());
        }
        if let Some(zone) = &request.time_zone {
            check_zone(zone)?;
        }
        let invitees = match &request.invitee_ids {
            Some(ids) => Some(state.new_invitees(&user, ids)?),
            None => None,
        };
        let before: Vec<String> = meeting.circle();
        let old_title = meeting.title.clone();
        let room = meeting.room.clone();

        let timing = title.as_ref().is_some_and(|title| *title != old_title)
            || starts.is_some()
            || ends.is_some()
            || request.time_zone.is_some();
        let activity = state.tick();
        let mut added = Vec::new();
        let mut dropped = Vec::new();
        {
            let meeting = state.meetings.get_mut(code).unwrap();
            if let Some(title) = &title {
                meeting.title = title.clone();
            }
            meeting.starts_at = starts.or(meeting.starts_at);
            meeting.ends_at = ends.or(meeting.ends_at);
            if let Some(zone) = &request.time_zone {
                meeting.time_zone = zone.clone();
            }
            if let Some(lobby) = request.lobby {
                meeting.lobby = lobby;
            }
            if let Some(invitees) = &invitees {
                added = invitees
                    .iter()
                    .filter(|id| !meeting.invitees.contains(id))
                    .cloned()
                    .collect();
                dropped = meeting
                    .invitees
                    .iter()
                    .filter(|id| !invitees.contains(id))
                    .cloned()
                    .collect();
                meeting.invitees = invitees.clone();
            }
        }
        let after_title = state.meetings[code].title.clone();
        let events_from = state.rooms[&room].events.len();
        if title.as_ref().is_some_and(|title| *title != old_title) {
            let chat = state.rooms.get_mut(&room).unwrap();
            chat.title = title.clone();
            chat.add(
                activity,
                ConversationEvent::TitleUpdated {
                    title: after_title.clone(),
                },
            );
        }
        for id in &added {
            state.join_meeting_room(&room, id, false);
        }
        for id in &dropped {
            let joined = state.meetings[code].seat(id).is_some_and(|seat| {
                matches!(
                    seat.state,
                    ParticipantState::Admitted | ParticipantState::Left
                )
            });
            if !joined && state.rooms[&room].members.contains_key(id) {
                let chat = state.rooms.get_mut(&room).unwrap();
                chat.members.remove(id);
                chat.add(
                    activity,
                    ConversationEvent::MemberRemoved {
                        user_id: id.clone(),
                    },
                );
                state.publish(
                    id,
                    FixturePush::Event(ServerEvent::ConversationRemoved {
                        conversation_id: room.clone(),
                    }),
                );
            }
        }
        state.publish_events(&room, events_from, true);
        state.meeting_activity(
            &added,
            ActivityKind::MeetingInvite,
            &user,
            code,
            &after_title,
        );
        if timing {
            let stay: Vec<String> = state.meetings[code]
                .invitees
                .iter()
                .filter(|id| before.contains(id))
                .cloned()
                .collect();
            state.meeting_activity(
                &stay,
                ActivityKind::MeetingChanged,
                &user,
                code,
                &after_title,
            );
        }
        let mut audience = before;
        audience.extend(state.meetings[code].circle());
        audience.sort();
        audience.dedup();
        let meeting = &state.meetings[code];
        state.push_meeting(meeting, &audience);
        Ok(state.meeting_view(meeting, &user))
    }

    pub(super) fn cancel(&self, token: &str, code: &str) -> Result<()> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        let meeting = state.meeting_for(&user, code)?;
        if meeting.organizer != user {
            return Err(forbidden());
        }
        if meeting.cancelled {
            return Ok(());
        }
        let waiting: Vec<String> = meeting
            .seats
            .iter()
            .filter(|seat| seat.state == ParticipantState::Lobby)
            .map(|seat| seat.user.clone())
            .collect();
        let at = fixture_time(state.tick());
        let meeting = state.meetings.get_mut(code).unwrap();
        meeting.cancelled = true;
        let recorder = meeting.recording_by.take();
        let audience = meeting.present();
        for seat in &mut meeting.seats {
            let next = match seat.state {
                ParticipantState::Lobby => ParticipantState::Denied,
                ParticipantState::Admitted => ParticipantState::Left,
                other => other,
            };
            seat.transition(next, at);
        }
        if recorder.is_some() {
            state.push(
                &audience,
                ServerEvent::RecordingChanged {
                    code: code.into(),
                    by: None,
                },
            );
        }
        for user in &waiting {
            state.push(
                std::slice::from_ref(user),
                ServerEvent::LobbyDecision {
                    code: code.into(),
                    admitted: false,
                    joined: None,
                },
            );
        }
        let meeting = &state.meetings[code];
        let (title, invited, circle) = (
            meeting.title.clone(),
            meeting.invitees.clone(),
            meeting.circle(),
        );
        state.meeting_activity(&invited, ActivityKind::MeetingChanged, &user, code, &title);
        let meeting = &state.meetings[code];
        state.push_meeting(meeting, &circle);
        Ok(())
    }

    fn placeholder(code: &str, seat: &Seat, device: &str) -> Joined {
        Joined {
            participant_id: seat.id.clone(),
            livekit_url: "ws://localhost:17880".into(),
            livekit_token: format!("fixture-{code}-{}-{:?}-{device}", seat.id, seat.role),
        }
    }

    pub(super) fn enter(&self, token: &str, code: &str) -> Result<JoinResult> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        let meeting = state.meeting_for(&user, code)?;
        if meeting.cancelled {
            return Err(error(codes::MEETING_CANCELLED));
        }
        let invited = meeting.invitees.contains(&user);
        let existing = meeting
            .seat(&user)
            .map(|seat| (seat.id.clone(), seat.role, seat.state));
        let (role, admit) = if meeting.organizer == user {
            (MeetingRole::Organizer, true)
        } else {
            let role = existing
                .as_ref()
                .map_or(MeetingRole::Attendee, |(_, role, _)| *role);
            let admit = match existing.as_ref().map(|(_, _, state)| *state) {
                Some(ParticipantState::Removed | ParticipantState::Lobby) => false,
                Some(ParticipantState::Admitted | ParticipantState::Left) => true,
                _ => match meeting.lobby {
                    LobbyMode::OrgBypass => true,
                    LobbyMode::InviteesBypass => invited,
                    LobbyMode::Everyone => false,
                },
            };
            (role, admit)
        };
        let new_state = if admit {
            ParticipantState::Admitted
        } else {
            ParticipantState::Lobby
        };
        let room = meeting.room.clone();
        let id = match existing.as_ref() {
            Some((id, _, _)) => id.clone(),
            None => state.next_id(),
        };
        let was = existing.as_ref().map(|(_, _, state)| *state);
        let tick = state.tick();
        let at = fixture_time(tick);
        let meeting = state.meetings.get_mut(code).unwrap();
        match meeting.seats.iter_mut().find(|seat| seat.id == id) {
            Some(seat) => {
                seat.transition(new_state, at);
                seat.role = role;
            }
            None => meeting.seats.push(Seat {
                id: id.clone(),
                user: user.clone(),
                role,
                state: new_state,
                hand_raised_at: None,
                visits: if admit { vec![(at, None)] } else { Vec::new() },
                reactions: VecDeque::new(),
            }),
        }
        let device = format!("d{tick}");
        if !admit {
            let meeting = &state.meetings[code];
            state.push_lobby(meeting);
            return Ok(JoinResult::Lobby(LobbyTicket { participant_id: id }));
        }
        if state.join_meeting_room(&room, &user, false) {
            let from = state.rooms[&room].events.len() - 1;
            state.publish_events(&room, from, true);
        }
        let meeting = &state.meetings[code];
        if was != Some(ParticipantState::Admitted) {
            state.push_participant(meeting, &id);
        }
        if role.can_manage() && !state.waiting_of(meeting).is_empty() {
            state.push(
                std::slice::from_ref(&user),
                ServerEvent::LobbyChanged {
                    code: code.into(),
                    waiting: state.waiting_of(meeting),
                },
            );
        }
        let seat = meeting.seats.iter().find(|seat| seat.id == id).unwrap();
        Ok(JoinResult::Admitted(Self::placeholder(code, seat, &device)))
    }

    pub(super) fn exit(&self, token: &str, code: &str) -> Result<()> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        state.meeting_for(&user, code)?;
        let at = fixture_time(state.tick());
        let meeting = state.meetings.get_mut(code).unwrap();
        let Some(index) = meeting.seats.iter().position(|seat| seat.user == user) else {
            return Ok(());
        };
        match meeting.seats[index].state {
            ParticipantState::Lobby => {
                meeting.seats.remove(index);
                let meeting = &state.meetings[code];
                state.push_lobby(meeting);
            }
            ParticipantState::Admitted => {
                state.stop_recording(code, &user);
                let meeting = state.meetings.get_mut(code).unwrap();
                meeting.seats[index].transition(ParticipantState::Left, at);
                let id = meeting.seats[index].id.clone();
                let meeting = &state.meetings[code];
                state.push_participant(meeting, &id);
            }
            _ => {}
        }
        Ok(())
    }

    pub(super) fn roster(&self, token: &str, code: &str) -> Result<Vec<Participant>> {
        let state = self.0.lock().unwrap();
        let user = state.signed_in(token)?;
        let meeting = state.meeting_for(user, code)?;
        let role = meeting.role_of(user).ok_or_else(forbidden)?;
        let mut seats: Vec<&Seat> = meeting
            .seats
            .iter()
            .filter(|seat| match seat.state {
                ParticipantState::Admitted => true,
                ParticipantState::Lobby => role.can_manage(),
                _ => false,
            })
            .collect();
        seats.sort_by_key(|seat| {
            (
                seat.hand_raised_at.unwrap_or(i64::MAX),
                seat.role != MeetingRole::Organizer,
            )
        });
        Ok(seats
            .into_iter()
            .map(|seat| state.participant_view(seat))
            .collect())
    }

    pub(super) fn decide(
        &self,
        token: &str,
        code: &str,
        id: &str,
        admit: bool,
    ) -> Result<Participant> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        let meeting = state.meeting_for(&user, code)?;
        meeting.manager(&user)?;
        if meeting.cancelled {
            return Err(error(codes::MEETING_CANCELLED));
        }
        let seat = meeting
            .seats
            .iter()
            .find(|seat| seat.id == id)
            .ok_or_else(|| error(codes::PARTICIPANT_NOT_FOUND))?;
        let target = if admit {
            ParticipantState::Admitted
        } else {
            ParticipantState::Denied
        };
        if seat.state == target {
            return Ok(state.participant_view(seat));
        }
        if seat.state != ParticipantState::Lobby {
            return Err(error(codes::NOT_IN_LOBBY));
        }
        let (waiting_user, room) = (seat.user.clone(), meeting.room.clone());
        let state_tick = state.tick();
        let meeting = state.meetings.get_mut(code).unwrap();
        let seat = meeting.seats.iter_mut().find(|seat| seat.id == id).unwrap();
        seat.transition(target, fixture_time(state_tick));
        let device = format!("d{}", state_tick);
        let joined = admit.then(|| Self::placeholder(code, seat, &device));
        state.push(
            std::slice::from_ref(&waiting_user),
            ServerEvent::LobbyDecision {
                code: code.into(),
                admitted: admit,
                joined,
            },
        );
        if admit && state.join_meeting_room(&room, &waiting_user, false) {
            let from = state.rooms[&room].events.len() - 1;
            state.publish_events(&room, from, true);
        }
        let meeting = &state.meetings[code];
        state.push_lobby(meeting);
        if admit {
            state.push_participant(meeting, id);
        }
        let seat = meeting.seats.iter().find(|seat| seat.id == id).unwrap();
        Ok(state.participant_view(seat))
    }

    pub(super) fn assign_role(
        &self,
        token: &str,
        code: &str,
        id: &str,
        role: MeetingRole,
    ) -> Result<Participant> {
        if role == MeetingRole::Organizer {
            return Err(invalid());
        }
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        let meeting = state.meeting_for(&user, code)?;
        let caller = meeting.manager(&user)?;
        let seat = meeting
            .seats
            .iter()
            .find(|seat| seat.id == id)
            .ok_or_else(|| error(codes::PARTICIPANT_NOT_FOUND))?;
        let current = seat.role;
        if current == MeetingRole::Organizer
            || ((current == MeetingRole::Cohost || role == MeetingRole::Cohost)
                && caller != MeetingRole::Organizer)
        {
            return Err(forbidden());
        }
        let was_lobby = seat.state == ParticipantState::Lobby;
        if current != role {
            if !role.can_record() {
                let recorder = seat.user.clone();
                state.stop_recording(code, &recorder);
            }
            let meeting = state.meetings.get_mut(code).unwrap();
            meeting
                .seats
                .iter_mut()
                .find(|seat| seat.id == id)
                .unwrap()
                .role = role;
            let meeting = &state.meetings[code];
            if was_lobby {
                state.push_lobby(meeting);
            } else {
                state.push_participant(meeting, id);
            }
        }
        let meeting = &state.meetings[code];
        let seat = meeting.seats.iter().find(|seat| seat.id == id).unwrap();
        Ok(state.participant_view(seat))
    }

    pub(super) fn kick(&self, token: &str, code: &str, id: &str) -> Result<()> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        let meeting = state.meeting_for(&user, code)?;
        let caller = meeting.manager(&user)?;
        let seat = meeting
            .seats
            .iter()
            .find(|seat| seat.id == id)
            .ok_or_else(|| error(codes::PARTICIPANT_NOT_FOUND))?;
        if seat.user == user {
            return Err(invalid());
        }
        if seat.role == MeetingRole::Organizer
            || (seat.role == MeetingRole::Cohost && caller != MeetingRole::Organizer)
        {
            return Err(forbidden());
        }
        let (target, previous) = (seat.user.clone(), seat.state);
        let next = match previous {
            ParticipantState::Admitted => ParticipantState::Removed,
            ParticipantState::Lobby => ParticipantState::Denied,
            _ => return Ok(()),
        };
        state.stop_recording(code, &target);
        let at = fixture_time(state.tick());
        let meeting = state.meetings.get_mut(code).unwrap();
        meeting
            .seats
            .iter_mut()
            .find(|seat| seat.id == id)
            .unwrap()
            .transition(next, at);
        let meeting = &state.meetings[code];
        if previous == ParticipantState::Admitted {
            state.push_participant(meeting, id);
            let seat = meeting.seats.iter().find(|seat| seat.id == id).unwrap();
            state.push(
                std::slice::from_ref(&target),
                ServerEvent::ParticipantChanged {
                    code: code.into(),
                    participant: state.participant_view(seat),
                },
            );
        } else {
            state.push(
                std::slice::from_ref(&target),
                ServerEvent::LobbyDecision {
                    code: code.into(),
                    admitted: false,
                    joined: None,
                },
            );
            state.push_lobby(meeting);
        }
        Ok(())
    }
}

impl FakeV1Client {
    pub(super) fn change_hand(
        &self,
        token: &str,
        code: &str,
        target: Option<&str>,
        raised: bool,
    ) -> Result<Participant> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        let meeting = state.meeting_for(&user, code)?;
        if meeting.cancelled {
            return Err(error(codes::MEETING_CANCELLED));
        }
        let id = match target {
            Some(id) => {
                meeting.manager(&user)?;
                id.to_owned()
            }
            None => meeting
                .seat(&user)
                .filter(|seat| seat.state == ParticipantState::Admitted)
                .ok_or_else(forbidden)?
                .id
                .clone(),
        };
        let at = fixture_time(state.tick());
        let seat = state
            .meetings
            .get_mut(code)
            .unwrap()
            .seats
            .iter_mut()
            .find(|seat| seat.id == id && seat.state == ParticipantState::Admitted)
            .ok_or_else(|| error(codes::PARTICIPANT_NOT_FOUND))?;
        let changed = seat.hand_raised_at.is_some() != raised;
        if changed {
            seat.hand_raised_at = raised.then_some(at);
        }
        let meeting = &state.meetings[code];
        if changed {
            state.push_participant(meeting, &id);
        }
        Ok(state.participant_view(meeting.seats.iter().find(|seat| seat.id == id).unwrap()))
    }

    pub(super) fn meeting_react(&self, token: &str, code: &str, emoji: &str) -> Result<()> {
        if !MEETING_REACTION_EMOJI.contains(&emoji) {
            return Err(invalid());
        }
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        if state.meeting_for(&user, code)?.cancelled {
            return Err(error(codes::MEETING_CANCELLED));
        }
        let meeting = state.meetings.get_mut(code).unwrap();
        let seat = meeting
            .seats
            .iter_mut()
            .find(|seat| seat.user == user && seat.state == ParticipantState::Admitted)
            .ok_or_else(forbidden)?;
        let now = Instant::now();
        seat.reactions
            .retain(|time| now.duration_since(*time) < Duration::from_secs(1));
        if seat.reactions.len() >= MEETING_REACTIONS_PER_SECOND {
            return Err(error(codes::RATE_LIMITED));
        }
        seat.reactions.push_back(now);
        let participant_id = seat.id.clone();
        let audience = meeting.present();
        state.push(
            &audience,
            ServerEvent::MeetingReaction {
                code: code.into(),
                participant_id,
                emoji: emoji.into(),
            },
        );
        Ok(())
    }

    pub(super) fn export_attendance(&self, token: &str, code: &str) -> Result<Vec<u8>> {
        let state = self.0.lock().unwrap();
        let user = state.signed_in(token)?;
        let meeting = state.meeting_for(user, code)?;
        if meeting.organizer != user
            && !meeting.seat(user).is_some_and(|seat| {
                seat.role == MeetingRole::Cohost
                    && matches!(
                        seat.state,
                        ParticipantState::Admitted | ParticipantState::Left
                    )
            })
        {
            return Err(forbidden());
        }
        let at = fixture_time(state.next_id);
        let mut rows: Vec<_> = meeting
            .seats
            .iter()
            .filter_map(|seat| {
                let (first, _) = seat.visits.first()?;
                let (_, last) = seat.visits.last()?;
                let user = &state.users[&seat.user];
                Some(AttendanceRow {
                    display_name: user.display_name.clone(),
                    email: user.email.clone(),
                    joined_at: format_time(*first),
                    left_at: last.map(format_time),
                    seconds: seat
                        .visits
                        .iter()
                        .map(|(join, leave)| (leave.unwrap_or(at) - join) as u64)
                        .sum(),
                })
            })
            .collect();
        rows.sort_by(|a, b| a.joined_at.cmp(&b.joined_at));
        Ok(attendance_csv(&rows))
    }
}

impl Fixture {
    fn stop_recording(&mut self, code: &str, user: &str) {
        let meeting = self.meetings.get_mut(code).unwrap();
        if meeting.recording_by.as_deref() == Some(user) {
            meeting.recording_by = None;
            let audience = meeting.present();
            self.push(
                &audience,
                ServerEvent::RecordingChanged {
                    code: code.into(),
                    by: None,
                },
            );
        }
    }
}

impl FakeV1Client {
    pub(super) fn recording(&self, token: &str, code: &str, active: bool) -> Result<()> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        let meeting = state.meeting_for(&user, code)?;
        if meeting.cancelled {
            return Err(error(codes::MEETING_CANCELLED));
        }
        if active {
            if !meeting.seat(&user).is_some_and(|seat| {
                seat.state == ParticipantState::Admitted && seat.role.can_record()
            }) {
                return Err(forbidden());
            }
            if !state.policies.recording_allowed {
                return Err(error(codes::RECORDING_DISABLED));
            }
            match meeting.recording_by.as_deref() {
                Some(by) if by == user => return Ok(()),
                Some(_) => return Err(error(codes::RECORDING_ACTIVE)),
                None => {}
            }
            let audience = meeting.present();
            let by = state.user_ref(&user);
            state.meetings.get_mut(code).unwrap().recording_by = Some(user);
            state.push(
                &audience,
                ServerEvent::RecordingChanged {
                    code: code.into(),
                    by: Some(by),
                },
            );
        } else {
            if meeting.recording_by.as_deref().is_some_and(|id| id != user) {
                return Err(forbidden());
            }
            state.stop_recording(code, &user);
        }
        Ok(())
    }
}

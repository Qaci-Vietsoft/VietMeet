//! Signed-in meetings and the Lịch calendar (M8): the types of design.md §3.8, the
//! [`MeetingsApi`] trait, the calendar rules (week, midnight, Join window), the time fields of
//! the schedule dialog and deep-link parsing.
//!
//! `vietmeet-core` has no M8 types and the server has no M8 routes yet, so [`FakeMeetings`] keeps
//! meetings in memory (identity from the V1 client) and [`PocMeetings`] drives the existing
//! PoC create route for "Họp ngay" only. When the Backend M8 API lands, move the types to
//! `vietmeet-core`, add an HTTP `MeetingsApi` in `vietmeet-client` and delete both.
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{DateTime, Datelike, Duration, FixedOffset, NaiveDate, NaiveDateTime, NaiveTime};
use vietmeet_client::v1::{UserRef, V1Client, codes};
use vietmeet_client::{ApiError, MeetingClient};

pub type Result<T> = std::result::Result<T, ApiError>;

/// Default time zone (design.md §3: clients display times in `Asia/Ho_Chi_Minh`).
pub const DEFAULT_ZONE: &str = "Asia/Ho_Chi_Minh";
/// The Join button appears this long before the start.
pub const JOIN_LEAD: Duration = Duration::minutes(10);
/// Error code of a server without the M8 routes.
pub const UNSUPPORTED: &str = "unsupported";
/// Zones the schedule dialog offers: whole-hour offsets without daylight saving.
pub const ZONES: [(&str, &str, i32); 5] = [
    (DEFAULT_ZONE, "Việt Nam (UTC+7)", 7),
    ("Asia/Bangkok", "Bangkok (UTC+7)", 7),
    ("Asia/Singapore", "Singapore (UTC+8)", 8),
    ("Asia/Seoul", "Seoul (UTC+9)", 9),
    ("UTC", "UTC", 0),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeetingKind {
    Instant,
    Scheduled,
}

/// `MeetingDetail` of design.md §3.8.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MeetingDetail {
    pub code: String,
    pub kind: MeetingKind,
    pub title: String,
    pub organizer: UserRef,
    pub starts_at: Option<String>,
    pub ends_at: Option<String>,
    pub time_zone: String,
    /// The meeting's conversation (chat history), when the server has made it.
    pub conversation_id: Option<String>,
    pub join_url: String,
    pub deep_link: String,
    pub cancelled: bool,
    pub invitees: Vec<UserRef>,
    /// Guests wait in the lobby until the organizer or a co-host admits them (M9).
    pub lobby: bool,
}

/// `POST /meetings` body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewMeeting {
    pub kind: MeetingKind,
    pub title: Option<String>,
    pub starts_at: Option<String>,
    pub ends_at: Option<String>,
    pub time_zone: String,
    pub invitee_ids: Vec<String>,
}

/// The M8 endpoints of design.md §3.8 that the UI uses.
#[async_trait]
pub trait MeetingsApi: Send + Sync {
    /// `POST /meetings`.
    async fn create(&self, token: &str, request: NewMeeting) -> Result<MeetingDetail>;
    /// `GET /meetings?from=&to=`: my meetings (organised or invited) that overlap the range.
    async fn list(&self, token: &str, from: &str, to: &str) -> Result<Vec<MeetingDetail>>;
    /// `PATCH /meetings/{code}` (organizer): move or retitle.
    async fn update(&self, token: &str, code: &str, request: NewMeeting) -> Result<MeetingDetail>;
    /// `DELETE /meetings/{code}` (organizer): cancel.
    async fn cancel(&self, token: &str, code: &str) -> Result<()>;
    /// `GET /meetings/{code}`.
    async fn get(&self, token: &str, code: &str) -> Result<MeetingDetail>;
}

fn err(code: &str) -> ApiError {
    ApiError { code: code.into() }
}

/// Text for an error of a meetings call.
pub fn error_text(error: &ApiError) -> &'static str {
    match error.code.as_str() {
        UNSUPPORTED => "Máy chủ chưa hỗ trợ lịch họp.",
        codes::INVALID_REQUEST => "Thông tin cuộc họp không hợp lệ.",
        codes::FORBIDDEN => "Chỉ người tổ chức mới thay đổi được cuộc họp.",
        codes::NOT_FOUND | "room_not_found" | "meeting_not_found" => {
            "Cuộc họp không tồn tại hoặc đã bị hủy."
        }
        "transport_error" | "invalid_url" => {
            "Không kết nối được máy chủ VietMeet. Hãy kiểm tra mạng rồi thử lại."
        }
        _ => "Không thực hiện được. Hãy thử lại.",
    }
}

pub fn offset_of(zone: &str) -> FixedOffset {
    let hours = ZONES
        .iter()
        .find(|(name, _, _)| *name == zone)
        .map_or(7, |z| z.2);
    FixedOffset::east_opt(hours * 3600).expect("whole-hour offset")
}

/// The display zone of the calendar.
pub fn display_offset() -> FixedOffset {
    offset_of(DEFAULT_ZONE)
}

fn parse_rfc3339(s: &str) -> Option<DateTime<FixedOffset>> {
    DateTime::parse_from_rfc3339(s).ok()
}

impl MeetingDetail {
    pub fn start(&self) -> Option<DateTime<FixedOffset>> {
        self.starts_at.as_deref().and_then(parse_rfc3339)
    }

    pub fn end(&self) -> Option<DateTime<FixedOffset>> {
        self.ends_at.as_deref().and_then(parse_rfc3339)
    }

    pub fn is_organizer(&self, user_id: &str) -> bool {
        self.organizer.id == user_id
    }

    /// Join button rule: from 10 minutes before the start until the meeting ends; an instant
    /// meeting is open until it is cancelled. Cancelled meetings never show it.
    pub fn can_join(&self, now: DateTime<FixedOffset>) -> bool {
        if self.cancelled {
            return false;
        }
        match (self.start(), self.end()) {
            (Some(start), Some(end)) => now >= start - JOIN_LEAD && now < end,
            _ => self.kind == MeetingKind::Instant,
        }
    }

    /// Whether the meeting covers any part of `day` in the display zone. A meeting that ends
    /// at exactly 00:00 does not show on the next day.
    pub fn on_day(&self, day: NaiveDate) -> bool {
        let (Some(start), Some(end)) = (self.start(), self.end()) else {
            return false;
        };
        let zone = display_offset();
        let first = start.with_timezone(&zone).date_naive();
        let last_instant = end.with_timezone(&zone) - Duration::nanoseconds(1);
        let last = last_instant.date_naive().max(first);
        first <= day && day <= last
    }

    /// `HH:MM–HH:MM` of the part of the meeting on `day`.
    pub fn time_range_on(&self, day: NaiveDate) -> String {
        let (Some(start), Some(end)) = (self.start(), self.end()) else {
            return "Họp ngay".into();
        };
        let zone = display_offset();
        let (start, end) = (start.with_timezone(&zone), end.with_timezone(&zone));
        let from = if start.date_naive() < day {
            "00:00".to_owned()
        } else {
            start.format("%H:%M").to_string()
        };
        let to = if end.date_naive() > day {
            "24:00".to_owned()
        } else {
            end.format("%H:%M").to_string()
        };
        format!("{from}–{to}")
    }
}

/// Monday of the week of `day`.
pub fn week_start(day: NaiveDate) -> NaiveDate {
    day - Duration::days(i64::from(day.weekday().num_days_from_monday()))
}

pub fn week_days(start: NaiveDate) -> [NaiveDate; 7] {
    std::array::from_fn(|i| start + Duration::days(i as i64))
}

/// RFC 3339 range `[from, to)` of the days in the display zone, for `GET /meetings`.
pub fn range_of(from: NaiveDate, days: i64) -> (String, String) {
    let zone = display_offset();
    let at = |d: NaiveDate| {
        d.and_time(NaiveTime::MIN)
            .and_local_timezone(zone)
            .single()
            .map(|t| t.to_rfc3339())
            .unwrap_or_default()
    };
    (at(from), at(from + Duration::days(days)))
}

pub fn weekday_name(day: NaiveDate) -> &'static str {
    match day.weekday().num_days_from_monday() {
        0 => "Thứ hai",
        1 => "Thứ ba",
        2 => "Thứ tư",
        3 => "Thứ năm",
        4 => "Thứ sáu",
        5 => "Thứ bảy",
        _ => "Chủ nhật",
    }
}

/// `dd/mm/yyyy` (a missing year means the current one is NOT assumed: all three parts are needed).
pub fn parse_date(text: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(text.trim(), "%d/%m/%Y").ok()
}

/// `HH:MM`.
pub fn parse_time(text: &str) -> Option<NaiveTime> {
    NaiveTime::parse_from_str(text.trim(), "%H:%M").ok()
}

/// What is wrong with the time fields of the schedule dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeError {
    Date,
    Start,
    End,
    /// The end is not after the start.
    Order,
}

impl TimeError {
    pub fn text(self) -> &'static str {
        match self {
            Self::Date => "Ngày không hợp lệ. Nhập theo dạng 31/12/2026.",
            Self::Start => "Giờ bắt đầu không hợp lệ. Nhập theo dạng 09:00.",
            Self::End => "Giờ kết thúc không hợp lệ. Nhập theo dạng 09:30.",
            Self::Order => "Giờ kết thúc phải sau giờ bắt đầu.",
        }
    }
}

/// RFC 3339 start and end of a meeting typed as local date and times in `zone`.
pub fn schedule_times(
    date: &str,
    start: &str,
    end: &str,
    zone: &str,
) -> std::result::Result<(String, String), TimeError> {
    let date = parse_date(date).ok_or(TimeError::Date)?;
    let start = parse_time(start).ok_or(TimeError::Start)?;
    let end = parse_time(end).ok_or(TimeError::End)?;
    if end <= start {
        return Err(TimeError::Order);
    }
    let offset = offset_of(zone);
    let at = |t: NaiveTime| -> String {
        NaiveDateTime::new(date, t)
            .and_local_timezone(offset)
            .single()
            .map(|t| t.to_rfc3339())
            .unwrap_or_default()
    };
    Ok((at(start), at(end)))
}

/// The meeting code in `input`: a bare code, `vietmeet://join/{code}` or `https://host/m/{code}`.
pub fn parse_join_target(input: &str) -> Option<String> {
    let input = input.trim();
    let tail = if let Some(rest) = strip_prefix_ci(input, "vietmeet://join/") {
        rest
    } else if let Some(rest) = strip_prefix_ci(input, "https://") {
        let (_, path) = rest.split_once('/')?;
        path.strip_prefix("m/")?
    } else {
        input
    };
    let code = tail
        .split(['?', '#', '/'])
        .next()
        .unwrap_or("")
        .to_lowercase();
    let valid = (3..=64).contains(&code.len())
        && code.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    valid.then_some(code)
}

fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &s[prefix.len()..])
}

/// A `vietmeet://join/{code}` argument of the command line, if any.
pub fn deep_link_arg(args: impl IntoIterator<Item = String>) -> Option<String> {
    args.into_iter()
        .filter(|a| a.to_lowercase().starts_with("vietmeet://"))
        .find_map(|a| parse_join_target(&a))
}

fn links(public_url: &str, code: &str) -> (String, String) {
    (
        format!("{}/m/{code}", public_url.trim_end_matches('/')),
        format!("vietmeet://join/{code}"),
    )
}

#[derive(Default)]
struct FakeState {
    meetings: BTreeMap<String, MeetingDetail>,
    next: u64,
}

/// In-memory [`MeetingsApi`] following §3.8; identity comes from `v1`.
pub struct FakeMeetings {
    v1: Arc<dyn V1Client>,
    public_url: String,
    /// Code of every instant meeting (the media fixture knows one room), or random codes.
    instant_code: Option<String>,
    state: Mutex<FakeState>,
}

impl FakeMeetings {
    pub fn new(v1: Arc<dyn V1Client>, public_url: &str, instant_code: Option<&str>) -> Self {
        Self {
            v1,
            public_url: public_url.to_owned(),
            instant_code: instant_code.map(str::to_owned),
            state: Mutex::default(),
        }
    }

    fn validate(request: &NewMeeting) -> Result<()> {
        if request.kind == MeetingKind::Instant {
            return Ok(());
        }
        let (Some(start), Some(end)) = (
            request.starts_at.as_deref().and_then(parse_rfc3339),
            request.ends_at.as_deref().and_then(parse_rfc3339),
        ) else {
            return Err(err(codes::INVALID_REQUEST));
        };
        let title = request.title.as_deref().unwrap_or("").trim();
        if end <= start || title.is_empty() || title.chars().count() > 200 {
            return Err(err(codes::INVALID_REQUEST));
        }
        Ok(())
    }
}

#[async_trait]
impl MeetingsApi for FakeMeetings {
    async fn create(&self, token: &str, request: NewMeeting) -> Result<MeetingDetail> {
        let me = self.v1.me(token).await?;
        Self::validate(&request)?;
        let mut invitees = Vec::new();
        for id in &request.invitee_ids {
            let u = self.v1.user(token, id).await?;
            invitees.push(UserRef {
                id: u.id,
                display_name: u.display_name,
            });
        }
        let mut state = self.state.lock().unwrap();
        state.next += 1;
        let code = match (&request.kind, &self.instant_code) {
            (MeetingKind::Instant, Some(code)) => code.clone(),
            _ => format!("mtg{:05}", state.next),
        };
        let (join_url, deep_link) = links(&self.public_url, &code);
        let detail = MeetingDetail {
            code: code.clone(),
            kind: request.kind,
            title: request
                .title
                .as_deref()
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .unwrap_or("Cuộc họp nhanh")
                .to_owned(),
            organizer: UserRef {
                id: me.id,
                display_name: me.display_name,
            },
            starts_at: request.starts_at,
            ends_at: request.ends_at,
            time_zone: request.time_zone,
            conversation_id: None,
            join_url,
            deep_link,
            cancelled: false,
            invitees,
            // Scheduled meetings follow the default policy (lobby on); "Họp ngay" opens at once.
            lobby: request.kind == MeetingKind::Scheduled,
        };
        state.meetings.insert(code, detail.clone());
        Ok(detail)
    }

    async fn list(&self, token: &str, from: &str, to: &str) -> Result<Vec<MeetingDetail>> {
        let me = self.v1.me(token).await?;
        let (Some(from), Some(to)) = (parse_rfc3339(from), parse_rfc3339(to)) else {
            return Err(err(codes::INVALID_REQUEST));
        };
        let state = self.state.lock().unwrap();
        let mut list: Vec<MeetingDetail> = state
            .meetings
            .values()
            .filter(|m| m.organizer.id == me.id || m.invitees.iter().any(|i| i.id == me.id))
            .filter(|m| match (m.start(), m.end()) {
                (Some(start), Some(end)) => start < to && end > from,
                _ => false,
            })
            .cloned()
            .collect();
        list.sort_by_key(|m| m.start());
        Ok(list)
    }

    async fn update(&self, token: &str, code: &str, request: NewMeeting) -> Result<MeetingDetail> {
        let me = self.v1.me(token).await?;
        Self::validate(&request)?;
        let mut invitees = Vec::new();
        for id in &request.invitee_ids {
            let u = self.v1.user(token, id).await?;
            invitees.push(UserRef {
                id: u.id,
                display_name: u.display_name,
            });
        }
        let mut state = self.state.lock().unwrap();
        let m = state
            .meetings
            .get_mut(code)
            .ok_or_else(|| err(codes::NOT_FOUND))?;
        if m.organizer.id != me.id {
            return Err(err(codes::FORBIDDEN));
        }
        if m.cancelled {
            return Err(err(codes::NOT_FOUND));
        }
        m.title = request.title.unwrap_or_default().trim().to_owned();
        m.starts_at = request.starts_at;
        m.ends_at = request.ends_at;
        m.time_zone = request.time_zone;
        m.invitees = invitees;
        Ok(m.clone())
    }

    async fn cancel(&self, token: &str, code: &str) -> Result<()> {
        let me = self.v1.me(token).await?;
        let mut state = self.state.lock().unwrap();
        let m = state
            .meetings
            .get_mut(code)
            .ok_or_else(|| err(codes::NOT_FOUND))?;
        if m.organizer.id != me.id {
            return Err(err(codes::FORBIDDEN));
        }
        m.cancelled = true;
        Ok(())
    }

    async fn get(&self, token: &str, code: &str) -> Result<MeetingDetail> {
        self.v1.me(token).await?;
        let state = self.state.lock().unwrap();
        state
            .meetings
            .get(code)
            .cloned()
            .ok_or_else(|| err(codes::NOT_FOUND))
    }
}

/// [`MeetingsApi`] over the PoC routes: "Họp ngay" works against today's server, scheduling does
/// not exist there (`unsupported`).
pub struct PocMeetings {
    v1: Arc<dyn V1Client>,
    client: Arc<dyn MeetingClient>,
    public_url: String,
}

impl PocMeetings {
    pub fn new(v1: Arc<dyn V1Client>, client: Arc<dyn MeetingClient>, public_url: &str) -> Self {
        Self {
            v1,
            client,
            public_url: public_url.to_owned(),
        }
    }
}

#[async_trait]
impl MeetingsApi for PocMeetings {
    async fn create(&self, token: &str, request: NewMeeting) -> Result<MeetingDetail> {
        if request.kind != MeetingKind::Instant {
            return Err(err(UNSUPPORTED));
        }
        let me = self.v1.me(token).await?;
        let meeting = self.client.create().await?;
        let (join_url, deep_link) = links(&self.public_url, &meeting.code);
        Ok(MeetingDetail {
            code: meeting.code,
            kind: MeetingKind::Instant,
            title: "Cuộc họp nhanh".into(),
            organizer: UserRef {
                id: me.id,
                display_name: me.display_name,
            },
            starts_at: None,
            ends_at: None,
            time_zone: DEFAULT_ZONE.into(),
            conversation_id: None,
            join_url,
            deep_link,
            cancelled: false,
            invitees: Vec::new(),
            lobby: false,
        })
    }

    async fn list(&self, _: &str, _: &str, _: &str) -> Result<Vec<MeetingDetail>> {
        Err(err(UNSUPPORTED))
    }

    async fn update(&self, _: &str, _: &str, _: NewMeeting) -> Result<MeetingDetail> {
        Err(err(UNSUPPORTED))
    }

    async fn cancel(&self, _: &str, _: &str) -> Result<()> {
        Err(err(UNSUPPORTED))
    }

    async fn get(&self, _: &str, _: &str) -> Result<MeetingDetail> {
        Err(err(UNSUPPORTED))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vietmeet_client::v1::{DevSignIn, FakeV1Client};

    fn at(s: &str) -> DateTime<FixedOffset> {
        DateTime::parse_from_rfc3339(s).unwrap()
    }

    fn meeting(start: &str, end: &str) -> MeetingDetail {
        MeetingDetail {
            code: "abc12345".into(),
            kind: MeetingKind::Scheduled,
            title: "Giao ban".into(),
            organizer: UserRef {
                id: "u1".into(),
                display_name: "Hà".into(),
            },
            starts_at: Some(start.into()),
            ends_at: Some(end.into()),
            time_zone: DEFAULT_ZONE.into(),
            conversation_id: None,
            join_url: String::new(),
            deep_link: String::new(),
            cancelled: false,
            invitees: Vec::new(),
            lobby: false,
        }
    }

    #[test]
    fn join_button_shows_from_ten_minutes_before_until_the_end() {
        let m = meeting("2026-12-18T09:00:00+07:00", "2026-12-18T09:30:00+07:00");
        assert!(!m.can_join(at("2026-12-18T08:49:00+07:00")));
        assert!(m.can_join(at("2026-12-18T08:51:00+07:00")));
        assert!(m.can_join(at("2026-12-18T09:29:59+07:00")));
        assert!(!m.can_join(at("2026-12-18T09:30:00+07:00")));
        let mut cancelled = m;
        cancelled.cancelled = true;
        assert!(!cancelled.can_join(at("2026-12-18T09:10:00+07:00")));
    }

    #[test]
    fn a_meeting_across_midnight_shows_on_both_days() {
        let m = meeting("2026-12-18T23:30:00+07:00", "2026-12-19T00:30:00+07:00");
        let d = |s| NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap();
        assert!(!m.on_day(d("2026-12-17")));
        assert!(m.on_day(d("2026-12-18")));
        assert!(m.on_day(d("2026-12-19")));
        assert!(!m.on_day(d("2026-12-20")));
        assert_eq!(m.time_range_on(d("2026-12-18")), "23:30–24:00");
        assert_eq!(m.time_range_on(d("2026-12-19")), "00:00–00:30");
        // Ending exactly at midnight stays on its own day.
        let m = meeting("2026-12-18T23:00:00+07:00", "2026-12-19T00:00:00+07:00");
        assert!(m.on_day(d("2026-12-18")) && !m.on_day(d("2026-12-19")));
        // A meeting from another zone shows in the display zone.
        let m = meeting("2026-12-18T18:30:00Z", "2026-12-18T19:00:00Z");
        assert!(m.on_day(d("2026-12-19")) && !m.on_day(d("2026-12-18")));
    }

    #[test]
    fn weeks_start_on_monday() {
        let d = |s| NaiveDate::parse_from_str(s, "%Y-%m-%d").unwrap();
        assert_eq!(week_start(d("2026-12-17")), d("2026-12-14"));
        assert_eq!(week_start(d("2026-12-20")), d("2026-12-14"));
        assert_eq!(week_start(d("2026-12-14")), d("2026-12-14"));
        assert_eq!(week_days(d("2026-12-14"))[6], d("2026-12-20"));
    }

    #[test]
    fn schedule_times_are_checked_and_zoned() {
        let (s, e) = schedule_times("18/12/2026", "09:00", "09:30", DEFAULT_ZONE).unwrap();
        assert_eq!(s, "2026-12-18T09:00:00+07:00");
        assert_eq!(e, "2026-12-18T09:30:00+07:00");
        let (s, _) = schedule_times("18/12/2026", "09:00", "09:30", "UTC").unwrap();
        assert_eq!(s, "2026-12-18T09:00:00+00:00");
        let err = |d, s, e| schedule_times(d, s, e, DEFAULT_ZONE).unwrap_err();
        assert_eq!(err("31/02/2026", "09:00", "10:00"), TimeError::Date);
        assert_eq!(err("18/12/2026", "9h", "10:00"), TimeError::Start);
        assert_eq!(err("18/12/2026", "09:00", "25:00"), TimeError::End);
        assert_eq!(err("18/12/2026", "09:00", "09:00"), TimeError::Order);
        assert_eq!(err("18/12/2026", "10:00", "09:00"), TimeError::Order);
    }

    #[test]
    fn join_targets_accept_codes_links_and_deep_links() {
        for (input, code) in [
            ("abc12345", "abc12345"),
            (" ABC12345 ", "abc12345"),
            ("vietmeet://join/abc12345", "abc12345"),
            ("VIETMEET://join/abc12345?x=1", "abc12345"),
            ("https://meet.example.vn/m/abc12345", "abc12345"),
            ("https://meet.example.vn/m/abc12345/", "abc12345"),
            ("demo-room", "demo-room"),
        ] {
            assert_eq!(parse_join_target(input).as_deref(), Some(code), "{input}");
        }
        for bad in [
            "",
            "ab",
            "vietmeet://join/",
            "vietmeet://other/abc12345",
            "https://meet.example.vn/x/abc12345",
            "http://meet.example.vn/m/abc12345",
            "abc 123",
            "a/b/c",
        ] {
            assert!(parse_join_target(bad).is_none(), "{bad}");
        }
        assert_eq!(
            deep_link_arg(["desktop".into(), "vietmeet://join/abc12345".into()]).as_deref(),
            Some("abc12345")
        );
        assert!(deep_link_arg(["desktop".into(), "--flag".into()]).is_none());
    }

    async fn two_users() -> (FakeMeetings, (String, String), (String, String)) {
        let v1: Arc<dyn V1Client> = Arc::new(FakeV1Client::default());
        let mut out = Vec::new();
        for (name, email) in [("Hà", "ha@example.vn"), ("Linh", "linh@example.vn")] {
            let s = v1
                .dev_sign_in(DevSignIn {
                    display_name: name.into(),
                    email: email.into(),
                })
                .await
                .unwrap();
            out.push((s.token, s.user.id));
        }
        let linh = out.pop().unwrap();
        let ha = out.pop().unwrap();
        (
            FakeMeetings::new(v1, "https://meet.example.vn", None),
            ha,
            linh,
        )
    }

    fn scheduled(invitee: &str) -> NewMeeting {
        NewMeeting {
            kind: MeetingKind::Scheduled,
            title: Some("Giao ban".into()),
            starts_at: Some("2026-12-18T09:00:00+07:00".into()),
            ends_at: Some("2026-12-18T09:30:00+07:00".into()),
            time_zone: DEFAULT_ZONE.into(),
            invitee_ids: vec![invitee.into()],
        }
    }

    #[tokio::test]
    async fn scheduled_meeting_reaches_the_invitee_and_cancel_is_organizer_only() {
        let (api, ha, linh) = two_users().await;
        let m = api.create(&ha.0, scheduled(&linh.1)).await.unwrap();
        assert_eq!(m.join_url, format!("https://meet.example.vn/m/{}", m.code));
        assert_eq!(m.deep_link, format!("vietmeet://join/{}", m.code));
        let (from, to) = range_of(NaiveDate::from_ymd_opt(2026, 12, 14).unwrap(), 7);
        for token in [&ha.0, &linh.0] {
            let list = api.list(token, &from, &to).await.unwrap();
            assert_eq!(list.len(), 1);
            assert_eq!(list[0].title, "Giao ban");
        }
        // Outside the range it is not listed.
        let (from, to) = range_of(NaiveDate::from_ymd_opt(2026, 12, 21).unwrap(), 7);
        assert!(api.list(&ha.0, &from, &to).await.unwrap().is_empty());
        let (from, to) = range_of(NaiveDate::from_ymd_opt(2026, 12, 14).unwrap(), 7);
        assert_eq!(
            api.cancel(&linh.0, &m.code).await.unwrap_err().code,
            codes::FORBIDDEN
        );
        api.cancel(&ha.0, &m.code).await.unwrap();
        let list = api.list(&linh.0, &from, &to).await.unwrap();
        assert!(list[0].cancelled);
    }

    #[tokio::test]
    async fn end_before_start_is_refused_and_the_organizer_can_move_a_meeting() {
        let (api, ha, linh) = two_users().await;
        let mut bad = scheduled(&linh.1);
        bad.ends_at = bad.starts_at.clone();
        assert_eq!(
            api.create(&ha.0, bad).await.unwrap_err().code,
            codes::INVALID_REQUEST
        );
        let m = api.create(&ha.0, scheduled(&linh.1)).await.unwrap();
        let mut moved = scheduled(&linh.1);
        moved.starts_at = Some("2026-12-19T10:00:00+07:00".into());
        moved.ends_at = Some("2026-12-19T10:30:00+07:00".into());
        let updated = api.update(&ha.0, &m.code, moved.clone()).await.unwrap();
        assert_eq!(updated.starts_at, moved.starts_at);
        assert_eq!(
            api.update(&linh.0, &m.code, moved).await.unwrap_err().code,
            codes::FORBIDDEN
        );
    }
}

//! Presence, status message, mute and OS notifications (M15, spec `presence-notifications`).
//!
//! The socket brings `presence_changed`; the desktop also asks `GET /presence` for the people it
//! shows (on connect, after a reconnect and every minute) so a missed event heals. The window
//! reports 10 minutes without input through `PUT /me/idle`; the server derives Away and Busy.
use std::collections::HashMap;
use std::time::{Duration, Instant};

use chrono::{Duration as Span, Local, Utc};
use eframe::egui::{self, Color32, Pos2, RichText, Stroke, Ui};
use vietmeet_client::v1::{
    ConversationKind, MAX_PRESENCE_IDS, MAX_STATUS_MESSAGE_CHARS, Presence, PresenceStatus,
    SetPresence,
};

use crate::app::{App, Msg};
use crate::fonts::{font_bold, font_regular};
use crate::notify::{Notice, Target, allowed};
use crate::sync::MessageNotice;
use crate::theme::{Tokens, ds};
use crate::views::files::error_text;
use crate::widgets::{Tone, banner, primary_button};

/// Without input for this long the window reports itself idle (spec: 10 minutes).
pub const IDLE_AFTER: Duration = Duration::from_secs(600);
/// People shown are asked for again this often, in case an event was missed.
const POLL_EVERY: Duration = Duration::from_secs(60);
/// The calendar is read again this often while the window runs.
const MEETING_RELOAD: Duration = Duration::from_secs(300);
/// A start older than this is not announced (the window was closed or just signed in).
const MEETING_NOTICE_WINDOW_MINUTES: i64 = 5;

pub enum PresenceMsg {
    Polled(Result<HashMap<String, Presence>, vietmeet_client::ApiError>),
    Saved(Result<Presence, vietmeet_client::ApiError>),
    /// An idle report went out; nothing to apply.
    Reported,
    Muted(Result<vietmeet_client::v1::ConversationSummary, vietmeet_client::ApiError>),
}

/// How long a status message lasts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Expiry {
    Never,
    HalfHour,
    OneHour,
    FourHours,
    Today,
}

impl Expiry {
    pub const ALL: [Expiry; 5] = [
        Expiry::Never,
        Expiry::HalfHour,
        Expiry::OneHour,
        Expiry::FourHours,
        Expiry::Today,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Expiry::Never => "Không hết hạn",
            Expiry::HalfHour => "30 phút",
            Expiry::OneHour => "1 giờ",
            Expiry::FourHours => "4 giờ",
            Expiry::Today => "Hết hôm nay",
        }
    }

    /// RFC 3339 time the message ends, `None` for no expiry.
    pub fn ends_at(self) -> Option<String> {
        let now = Utc::now();
        let end = match self {
            Expiry::Never => return None,
            Expiry::HalfHour => now + Span::minutes(30),
            Expiry::OneHour => now + Span::hours(1),
            Expiry::FourHours => now + Span::hours(4),
            Expiry::Today => {
                let local = Local::now();
                let midnight = local
                    .date_naive()
                    .succ_opt()?
                    .and_hms_opt(0, 0, 0)?
                    .and_local_timezone(Local)
                    .earliest()?;
                midnight.with_timezone(&Utc)
            }
        };
        Some(end.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
    }
}

/// The status editor in the account menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusForm {
    /// `None` is automatic.
    pub status: Option<PresenceStatus>,
    pub message: String,
    pub expiry: Expiry,
}

impl Default for StatusForm {
    fn default() -> Self {
        Self {
            status: None,
            message: String::new(),
            expiry: Expiry::Never,
        }
    }
}

impl StatusForm {
    pub fn too_long(&self) -> bool {
        self.message.trim().chars().count() > MAX_STATUS_MESSAGE_CHARS
    }

    pub fn request(&self) -> SetPresence {
        let message = self.message.trim();
        SetPresence {
            status: self.status,
            message: (!message.is_empty()).then(|| message.to_owned()),
            message_expires_at: if message.is_empty() {
                None
            } else {
                self.expiry.ends_at()
            },
        }
    }
}

pub struct PresenceState {
    /// Presence of the people the window shows.
    pub known: HashMap<String, Presence>,
    /// My own effective presence.
    pub mine: Option<Presence>,
    pub form: StatusForm,
    pub saving: bool,
    pub error: Option<String>,
    polled_at: Option<Instant>,
    polling: bool,
    /// People already asked for since the last connect.
    asked: std::collections::HashSet<String>,
    connects: u64,
    /// Reported to the server as idle.
    pub idle: bool,
    /// The window has focus (so no notices); true until the first frame says otherwise.
    pub focused: bool,
    last_input: Option<Instant>,
    /// Notices already handed to the notifier whose click should open a call.
    pub notified_calls: Vec<String>,
    /// Meetings whose start was already announced.
    pub notified_meetings: std::collections::HashSet<String>,
}

impl Default for PresenceState {
    fn default() -> Self {
        Self {
            known: HashMap::new(),
            mine: None,
            form: StatusForm::default(),
            saving: false,
            error: None,
            polled_at: None,
            polling: false,
            asked: Default::default(),
            connects: 0,
            idle: false,
            focused: true,
            last_input: None,
            notified_calls: Vec::new(),
            notified_meetings: Default::default(),
        }
    }
}

pub fn status_label(status: PresenceStatus) -> &'static str {
    match status {
        PresenceStatus::Available => "Rảnh",
        PresenceStatus::Busy => "Bận",
        PresenceStatus::Dnd => "Không làm phiền",
        PresenceStatus::Away => "Vắng mặt",
        PresenceStatus::Offline => "Ngoại tuyến",
    }
}

fn status_color(t: &Tokens, status: PresenceStatus) -> Color32 {
    match status {
        PresenceStatus::Available => Color32::from_rgb(0x22, 0xa5, 0x5e),
        PresenceStatus::Busy | PresenceStatus::Dnd => t.danger,
        PresenceStatus::Away => Color32::from_rgb(0xd9, 0x9a, 0x06),
        PresenceStatus::Offline => t.muted_fg,
    }
}

/// A small status dot with a ring in the card colour so it stands out on an avatar.
pub fn presence_dot(ui: &Ui, center: Pos2, status: PresenceStatus) {
    let t = Tokens::of(ui);
    let painter = ui.painter();
    painter.circle_filled(center, 7.0, t.card);
    painter.circle_filled(center, 5.0, status_color(&t, status));
    match status {
        // A bar through the dot tells Do not disturb apart from Busy without relying on colour.
        PresenceStatus::Dnd => {
            painter.line_segment(
                [center - egui::vec2(3.0, 0.0), center + egui::vec2(3.0, 0.0)],
                Stroke::new(1.5, t.card),
            );
        }
        PresenceStatus::Offline => {
            painter.circle_filled(center, 2.5, t.card);
        }
        _ => {}
    }
}

/// Status text with the message, for headers and the account menu.
pub fn presence_text(presence: &Presence) -> String {
    match presence.message.as_deref() {
        Some(m) if !m.is_empty() => format!("{} · {m}", status_label(presence.status)),
        _ => status_label(presence.status).to_owned(),
    }
}

impl App {
    pub(crate) fn me_user_id(&self) -> String {
        self.auth
            .as_ref()
            .map(|a| a.user.id.clone())
            .unwrap_or_default()
    }

    /// Presence of someone, `None` until the server has said.
    pub fn presence_of(&self, user_id: &str) -> Option<&Presence> {
        if user_id == self.me_user_id() {
            return self.presence.mine.as_ref();
        }
        self.presence.known.get(user_id)
    }

    /// My status as others see it; Available until known.
    pub fn my_status(&self) -> PresenceStatus {
        self.presence
            .mine
            .as_ref()
            .map_or(PresenceStatus::Available, |p| p.status)
    }

    /// The other person of a one-to-one chat.
    pub fn peer_of(&self, conversation: &str) -> Option<String> {
        let sync = self.sync.as_ref()?;
        let store = sync.snapshot();
        let conv = store.conversations.get(conversation)?;
        if conv.summary.kind != ConversationKind::Direct {
            return None;
        }
        let me = self.me_user_id();
        conv.members
            .iter()
            .find(|u| u.id != me)
            .map(|u| u.id.clone())
    }

    /// One frame of presence work: socket events, notices, idle report, refresh.
    pub(crate) fn presence_tick(&mut self, ctx: &egui::Context) {
        let focused = ctx.input(|i| i.viewport().focused).unwrap_or(true);
        let active = ctx.input(|i| {
            i.events.iter().any(|e| {
                matches!(
                    e,
                    egui::Event::Key { .. }
                        | egui::Event::Text(_)
                        | egui::Event::PointerMoved(_)
                        | egui::Event::PointerButton { .. }
                        | egui::Event::MouseWheel { .. }
                        | egui::Event::Touch { .. }
                )
            })
        });
        self.presence.focused = focused;
        self.keep_calendar_fresh();
        self.presence_step(Instant::now(), focused, active);
        ctx.request_repaint_after(POLL_EVERY / 2);
        self.take_notify_clicks(ctx);
    }

    /// The same, with the window state given (tests drive this).
    pub(crate) fn presence_step(&mut self, now: Instant, focused: bool, active: bool) {
        if self.auth.is_none() || self.sync.is_none() {
            return;
        }
        self.apply_presence_events();
        self.show_notices(focused);
        self.notify_meeting_starts(focused);
        self.track_idle(now, focused || active, active);
        self.poll_presence(now);
    }

    fn apply_presence_events(&mut self) {
        let Some(sync) = &self.sync else { return };
        let me = self.me_user_id();
        for (user, presence) in sync.take_presence_events() {
            if user == me {
                self.presence.mine = Some(presence);
            } else {
                self.presence.known.insert(user, presence);
            }
        }
    }

    fn track_idle(&mut self, now: Instant, _awake: bool, active: bool) {
        let limit = IDLE_AFTER;
        let last = *self.presence.last_input.get_or_insert(now);
        if active {
            self.presence.last_input = Some(now);
            if self.presence.idle {
                self.presence.idle = false;
                self.report_idle(false);
            }
        } else if !self.presence.idle && now.duration_since(last) >= limit {
            self.presence.idle = true;
            self.report_idle(true);
        }
    }

    fn report_idle(&self, idle: bool) {
        let (v1, token) = (self.v1_client(), self.token());
        self.spawn(async move {
            // A failed report is retried by the next change; nothing to show.
            let _ = v1.set_idle(&token, idle).await;
            Msg::Presence(PresenceMsg::Reported)
        });
    }

    /// Everybody the window shows: members of my chats and me, at most 200.
    fn shown_user_ids(&self) -> Vec<String> {
        let me = self.me_user_id();
        let mut ids = vec![me];
        if let Some(sync) = &self.sync {
            for conv in sync.snapshot().conversations.values() {
                for user in &conv.members {
                    if !ids.contains(&user.id) {
                        ids.push(user.id.clone());
                    }
                }
            }
        }
        let people = self
            .teams
            .teams
            .iter()
            .flat_map(|t| t.members.iter().map(|m| m.user.id.clone()))
            .chain(self.room.participants.iter().map(|p| p.user.id.clone()));
        for id in people {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        ids.truncate(MAX_PRESENCE_IDS);
        ids
    }

    /// Load the week once and again every few minutes, so a meeting start is noticed even
    /// when Lịch is not open.
    fn keep_calendar_fresh(&mut self) {
        if self.auth.is_none() || self.calendar.loading || self.calendar.busy {
            return;
        }
        let stale = self
            .calendar
            .last_load
            .is_none_or(|at| at.elapsed() >= MEETING_RELOAD);
        if !self.calendar.loaded || stale {
            self.reload_calendar();
        }
    }

    /// A meeting that started in the last few minutes is announced once.
    pub(crate) fn notify_meeting_starts(&mut self, focused: bool) {
        let now = crate::views::calendar::now().with_timezone(&Utc);
        let status = self.my_status();
        let due: Vec<(String, String)> = self
            .calendar
            .meetings
            .iter()
            .filter(|m| !m.cancelled && !self.presence.notified_meetings.contains(&m.code))
            .filter_map(|m| {
                let start = chrono::DateTime::parse_from_rfc3339(m.starts_at.as_deref()?).ok()?;
                let late = now.signed_duration_since(start.with_timezone(&Utc));
                (late >= Span::zero() && late < Span::minutes(MEETING_NOTICE_WINDOW_MINUTES))
                    .then(|| (m.code.clone(), m.title.clone()))
            })
            .collect();
        for (code, title) in due {
            self.presence.notified_meetings.insert(code);
            if allowed(focused, status, false, false) {
                self.notifier.show(Notice {
                    title: format!("Cuộc họp \"{title}\" bắt đầu"),
                    body: "Mở Lịch để tham gia.".into(),
                    target: Target::Calendar,
                });
            }
        }
    }

    fn poll_presence(&mut self, now: Instant) {
        let connects = self.sync.as_ref().map_or(0, |s| s.snapshot().connects);
        if self.presence.polling || connects == 0 {
            return;
        }
        let reconnected = connects != self.presence.connects;
        if reconnected {
            self.presence.asked.clear();
        }
        let ids = self.shown_user_ids();
        // Someone new on screen (a chat just created) is asked for at once.
        let newcomers = ids.iter().any(|id| !self.presence.asked.contains(id));
        let due = self
            .presence
            .polled_at
            .is_none_or(|at| now.duration_since(at) >= POLL_EVERY);
        if !(reconnected || newcomers || due) {
            return;
        }
        self.presence.connects = connects;
        self.presence.polling = true;
        self.presence.polled_at = Some(now);
        self.presence.asked.extend(ids.iter().cloned());
        let (v1, token) = (self.v1_client(), self.token());
        self.spawn(
            async move { Msg::Presence(PresenceMsg::Polled(v1.presence(&token, &ids).await)) },
        );
    }

    pub(crate) fn apply_presence_msg(&mut self, msg: PresenceMsg) {
        let me = self.me_user_id();
        match msg {
            PresenceMsg::Polled(result) => {
                self.presence.polling = false;
                if let Ok(map) = result {
                    for (user, presence) in map {
                        if user == me {
                            self.presence.mine = Some(presence);
                        } else {
                            self.presence.known.insert(user, presence);
                        }
                    }
                }
            }
            PresenceMsg::Reported => {}
            PresenceMsg::Saved(result) => {
                self.presence.saving = false;
                match result {
                    Ok(presence) => {
                        self.presence.mine = Some(presence);
                        self.presence.error = None;
                    }
                    Err(e) => self.presence.error = Some(error_text(&e.code)),
                }
            }
            PresenceMsg::Muted(result) => match result {
                Ok(summary) => {
                    if let Some(sync) = &self.sync {
                        sync.apply_summary(summary);
                    }
                }
                Err(_) => {
                    if let Some(sync) = &self.sync {
                        sync.set_notice("Không đổi được cài đặt thông báo.");
                    }
                }
            },
        }
    }

    /// Save the status form (the account menu's button).
    pub fn save_status(&mut self) {
        if self.presence.saving || self.presence.form.too_long() {
            return;
        }
        self.presence.saving = true;
        self.presence.error = None;
        let request = self.presence.form.request();
        let (v1, token) = (self.v1_client(), self.token());
        self.spawn(async move {
            Msg::Presence(PresenceMsg::Saved(v1.set_presence(&token, request).await))
        });
    }

    /// Mute or unmute a chat or channel for me.
    pub fn set_conversation_muted(&mut self, conversation: &str, muted: bool) {
        let conversation = conversation.to_owned();
        let (v1, token) = (self.v1_client(), self.token());
        self.spawn(async move {
            Msg::Presence(PresenceMsg::Muted(
                v1.set_muted(&token, &conversation, muted).await,
            ))
        });
    }

    pub fn is_muted(&self, conversation: &str) -> bool {
        self.sync.as_ref().is_some_and(|s| {
            s.snapshot()
                .conversations
                .get(conversation)
                .is_some_and(|c| c.summary.muted)
        })
    }

    fn show_notices(&mut self, focused: bool) {
        let Some(sync) = &self.sync else { return };
        let notices = sync.take_notices();
        let status = self.my_status();
        for MessageNotice {
            conversation_id,
            conversation_title,
            author,
            body,
            mention,
        } in notices
        {
            let muted = self.is_muted(&conversation_id);
            if !allowed(focused, status, muted, mention) {
                continue;
            }
            let title = if mention {
                format!("{author} đã nhắc đến bạn · {conversation_title}")
            } else if author == conversation_title {
                author
            } else {
                format!("{author} · {conversation_title}")
            };
            self.notifier.show(Notice {
                title,
                body,
                target: Target::Conversation(conversation_id),
            });
        }
    }

    /// An incoming call rings the window; show it when the window is in the background.
    pub(crate) fn notify_call(&mut self, caller: &str, call_id: &str, focused: bool) {
        if self.presence.notified_calls.iter().any(|c| c == call_id) {
            return;
        }
        self.presence.notified_calls.push(call_id.to_owned());
        if allowed(focused, self.my_status(), false, false) {
            self.notifier.show(Notice {
                title: format!("{caller} đang gọi cho bạn"),
                body: "Mở VietMeet để trả lời.".into(),
                target: Target::Calls,
            });
        }
    }

    /// A click on a notification brings the window forward and opens what it was about.
    fn take_notify_clicks(&mut self, ctx: &egui::Context) {
        let mut opened = false;
        while let Some(target) = self.notify_clicks.as_ref().and_then(|r| r.try_recv().ok()) {
            self.open_notice_target(target);
            opened = true;
        }
        if opened {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
    }

    pub(crate) fn open_notice_target(&mut self, target: Target) {
        match target {
            Target::Conversation(id) => {
                self.tab = crate::app::AppTab::Chat;
                self.select_conversation(id);
            }
            Target::Calendar => self.tab = crate::app::AppTab::Calendar,
            Target::Calls => {
                self.tab = crate::app::AppTab::Calls;
                self.open_calls_tab();
            }
        }
    }

    /// The "Trạng thái" block of the account menu.
    pub(crate) fn status_section(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        ui.label(
            RichText::new("Trạng thái")
                .font(font_bold(ds::TEXT_SMALL))
                .color(t.heading),
        );
        if let Some(mine) = &self.presence.mine {
            ui.label(
                RichText::new(format!("Hiện tại: {}", presence_text(mine)))
                    .font(font_regular(ds::TEXT_SMALL))
                    .color(t.muted_fg),
            );
        }
        let form = &mut self.presence.form;
        let choices: [(Option<PresenceStatus>, &str); 5] = [
            (None, "Tự động"),
            (Some(PresenceStatus::Available), "Rảnh"),
            (Some(PresenceStatus::Busy), "Bận"),
            (Some(PresenceStatus::Dnd), "Không làm phiền"),
            (Some(PresenceStatus::Away), "Vắng mặt"),
        ];
        for (value, label) in choices {
            ui.radio_value(&mut form.status, value, label);
        }
        ui.add_space(4.0);
        ui.add(
            egui::TextEdit::singleline(&mut form.message)
                .hint_text("Tin nhắn trạng thái")
                .desired_width(220.0),
        );
        let count = form.message.trim().chars().count();
        let over = form.too_long();
        ui.label(
            RichText::new(format!("{count}/{MAX_STATUS_MESSAGE_CHARS}"))
                .font(font_regular(ds::TEXT_BADGE))
                .color(if over { t.danger } else { t.muted_fg }),
        );
        if over {
            banner(
                ui,
                Tone::Warn,
                &format!("Tin nhắn trạng thái tối đa {MAX_STATUS_MESSAGE_CHARS} ký tự."),
            );
        }
        ui.add_enabled_ui(!form.message.trim().is_empty(), |ui| {
            egui::ComboBox::new("status_expiry", "Hết hạn")
                .selected_text(form.expiry.label())
                .width(140.0)
                .show_ui(ui, |ui| {
                    for e in Expiry::ALL {
                        ui.selectable_value(&mut form.expiry, e, e.label());
                    }
                });
        });
        if let Some(e) = &self.presence.error {
            banner(ui, Tone::Warn, e);
        }
        ui.add_space(4.0);
        let save = ui.add_enabled_ui(!over && !self.presence.saving, |ui| {
            primary_button(ui, "Lưu trạng thái", 220.0)
        });
        if save.inner.clicked() {
            self.save_status();
        }
    }
}

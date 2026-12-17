//! Lịch tab (M8): Họp ngay, schedule dialog, join by code or link, and the week view of my
//! meetings with the Join button rule.
use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{DateTime, FixedOffset, NaiveDate, Utc};
use eframe::egui::{self, Align, Align2, Frame, Layout, Margin, RichText, Stroke, Ui, vec2};
use vietmeet_client::ApiError;
use vietmeet_client::v1::User;

use crate::app::{App, AppTab, Msg};
use crate::fonts::{font_bold, font_medium, font_regular};
use crate::icons::Icon;
use crate::meetings::{
    self, DEFAULT_ZONE, MeetingDetail, MeetingKind, MeetingsApi, NewMeeting, TimeError, ZONES,
    display_offset, parse_join_target, week_days, week_start, weekday_name,
};
use crate::theme::{Tokens, ds};
use crate::widgets::{
    Tone, banner, icon_button, initials, primary_button, secondary_button, text_field,
};

/// Reload the week this often, so the Join button and cancellations stay current.
const REFRESH_EVERY: Duration = Duration::from_secs(30);

/// What a calendar change was, so its error lands next to the control that caused it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CalendarOp {
    Reload,
    MeetNow,
    Schedule,
    Edit(String),
    Cancel,
}

#[derive(Debug, Default, Clone)]
pub struct ScheduleDialog {
    pub open: bool,
    /// Code of the meeting being edited.
    pub editing: Option<String>,
    pub title: String,
    pub date: String,
    pub start: String,
    pub end: String,
    pub zone: usize,
    pub invitees: Vec<User>,
    pub time_error: Option<TimeError>,
    pub error: Option<&'static str>,
    pub title_error: bool,
}

pub struct CalendarState {
    /// Monday of the shown week.
    pub week: NaiveDate,
    pub meetings: Vec<MeetingDetail>,
    pub loaded: bool,
    pub loading: bool,
    pub busy: bool,
    pub last_load: Option<Instant>,
    pub error: Option<&'static str>,
    pub join_input: String,
    pub join_error: Option<&'static str>,
    pub confirm_cancel: Option<String>,
    pub dialog: ScheduleDialog,
    /// "Đã sao chép liên kết" shown after copying (meeting code).
    pub copied: Option<String>,
}

#[cfg(test)]
thread_local! {
    /// A fixed "now" for the tests of this thread (the calendar reads the clock only here).
    static TEST_NOW: std::cell::Cell<Option<DateTime<Utc>>> = const { std::cell::Cell::new(None) };
}

/// Make the calendar of this thread see `at` as the current time.
#[cfg(test)]
pub fn set_test_now(at: Option<DateTime<Utc>>) {
    TEST_NOW.with(|c| c.set(at));
}

fn clock() -> DateTime<Utc> {
    #[cfg(test)]
    if let Some(fixed) = TEST_NOW.with(std::cell::Cell::get) {
        return fixed;
    }
    Utc::now()
}

fn today() -> NaiveDate {
    clock().with_timezone(&display_offset()).date_naive()
}

pub fn now() -> DateTime<FixedOffset> {
    clock().with_timezone(&display_offset())
}

impl Default for CalendarState {
    fn default() -> Self {
        Self {
            week: week_start(today()),
            meetings: Vec::new(),
            loaded: false,
            loading: false,
            busy: false,
            last_load: None,
            error: None,
            join_input: String::new(),
            join_error: None,
            confirm_cancel: None,
            dialog: ScheduleDialog::default(),
            copied: None,
        }
    }
}

enum Action {
    MeetNow,
    Schedule,
    JoinCode,
    Week(i64),
    ThisWeek,
    Join(MeetingDetail),
    Copy(MeetingDetail),
    Edit(MeetingDetail),
    AskCancel(String),
    KeepMeeting,
    Cancel(String),
}

impl App {
    pub fn reload_calendar(&mut self) {
        self.calendar_mutate(CalendarOp::Reload, |_, _| async { Ok(None) });
    }

    /// Run a calendar change, then reload the shown week. `run` may return a meeting to join.
    pub fn calendar_mutate<Fut>(
        &mut self,
        op: CalendarOp,
        run: impl FnOnce(Arc<dyn MeetingsApi>, String) -> Fut + Send + 'static,
    ) where
        Fut: Future<Output = Result<Option<MeetingDetail>, ApiError>> + Send + 'static,
    {
        let Some(auth) = &self.auth else { return };
        self.calendar.loading = true;
        if op != CalendarOp::Reload {
            self.calendar.busy = true;
        }
        let api = self.meetings_api.clone();
        let token = auth.token.clone();
        let (from, to) = meetings::range_of(self.calendar.week, 7);
        self.spawn(async move {
            let result = run(api.clone(), token.clone()).await;
            let list = api.list(&token, &from, &to).await;
            Msg::CalendarDone(op, result, list)
        });
    }

    pub(crate) fn apply_calendar_done(
        &mut self,
        op: CalendarOp,
        result: Result<Option<MeetingDetail>, ApiError>,
        list: Result<Vec<MeetingDetail>, ApiError>,
    ) {
        self.calendar.busy = false;
        self.calendar.loading = false;
        self.calendar.last_load = Some(Instant::now());
        match list {
            Ok(list) => {
                self.calendar.meetings = list;
                self.calendar.error = None;
            }
            Err(e) => self.calendar.error = Some(meetings::error_text(&e)),
        }
        self.calendar.loaded = true;
        match (op, result) {
            (CalendarOp::MeetNow, Ok(Some(meeting))) => {
                self.calendar.error = None;
                self.join_meeting(meeting);
            }
            (CalendarOp::MeetNow, Err(e)) => self.calendar.error = Some(offline_text(&e)),
            (CalendarOp::Schedule | CalendarOp::Edit(_), Ok(_)) => {
                self.calendar.dialog = ScheduleDialog::default();
            }
            (CalendarOp::Schedule | CalendarOp::Edit(_), Err(e)) => {
                self.calendar.dialog.error = Some(meetings::error_text(&e));
            }
            (CalendarOp::Cancel, Err(e)) => self.calendar.error = Some(meetings::error_text(&e)),
            _ => {}
        }
    }

    /// Go to pre-join of `meeting` (display name comes from the account).
    pub(crate) fn join_meeting(&mut self, meeting: MeetingDetail) {
        let code = meeting.code.clone();
        self.meeting = Some(meeting);
        self.enter_prejoin(code);
    }

    /// Join by a code, a `https://…/m/{code}` link or a `vietmeet://join/{code}` link.
    pub fn join_by_input(&mut self, input: &str) {
        self.calendar.join_error = None;
        let Some(code) = parse_join_target(input) else {
            self.calendar.join_error = Some("Mã hoặc liên kết cuộc họp không hợp lệ.");
            return;
        };
        let Some(auth) = &self.auth else { return };
        self.busy = true;
        let (api, token) = (self.meetings_api.clone(), auth.token.clone());
        self.spawn(async move { Msg::Found(api.get(&token, &code).await) });
    }

    /// A deep link that arrived before sign-in is opened once there is a session.
    pub(crate) fn open_pending_join(&mut self) {
        if let Some(inbox) = &self.link_inbox {
            while let Ok(link) = inbox.try_recv() {
                self.pending_join = Some(link);
            }
        }
        if self.auth.is_none() || self.screen != crate::app::Screen::Start {
            return;
        }
        if let Some(code) = self.pending_join.take() {
            self.tab = AppTab::Calendar;
            self.join_by_input(&code);
        }
    }

    pub(crate) fn calendar_pane(&mut self, ui: &mut Ui) {
        let stale = !self.calendar.loaded
            || self
                .calendar
                .last_load
                .is_some_and(|at| at.elapsed() >= REFRESH_EVERY);
        if stale && !self.calendar.loading {
            self.reload_calendar();
        }
        ui.ctx().request_repaint_after(REFRESH_EVERY);
        let me = self
            .auth
            .as_ref()
            .map(|a| a.user.id.clone())
            .unwrap_or_default();
        let now = now();
        let mut actions: Vec<Action> = Vec::new();
        egui::ScrollArea::vertical()
            .id_salt("calendar_scroll")
            .auto_shrink(false)
            .show(ui, |ui| {
                Frame::new()
                    .inner_margin(Margin::symmetric(20, 16))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        self.calendar_header(ui, &mut actions);
                        ui.add_space(ds::GAP_COMPACT);
                        if let Some(error) = self.calendar.error {
                            banner(ui, Tone::Error, error);
                            ui.add_space(6.0);
                        }
                        if let Some(code) = &self.calendar.copied {
                            banner(
                                ui,
                                Tone::Info,
                                &format!("Đã sao chép liên kết cuộc họp {code}."),
                            );
                            ui.add_space(6.0);
                        }
                        let days = week_days(self.calendar.week);
                        for day in days {
                            self.day_section(ui, day, &me, now, &mut actions);
                        }
                    });
            });
        for action in actions {
            if let Action::Copy(m) = &action {
                ui.ctx().copy_text(m.join_url.clone());
                self.calendar.copied = Some(m.code.clone());
                continue;
            }
            self.run_calendar_action(action);
        }
    }

    fn calendar_header(&mut self, ui: &mut Ui, actions: &mut Vec<Action>) {
        let t = Tokens::of(ui);
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("Lịch")
                    .font(font_bold(ds::TEXT_H2))
                    .color(t.heading),
            );
            ui.add_space(12.0);
            ui.add_enabled_ui(!self.calendar.busy && !self.busy, |ui| {
                if primary_button(ui, "Họp ngay", 130.0).clicked() {
                    actions.push(Action::MeetNow);
                }
                if secondary_button(ui, "Lên lịch họp", 150.0).clicked() {
                    actions.push(Action::Schedule);
                }
            });
        });
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            let response = ui.add(
                egui::TextEdit::singleline(&mut self.calendar.join_input)
                    .hint_text(
                        RichText::new("Mã cuộc họp hoặc liên kết vietmeet://…").color(t.muted_fg),
                    )
                    .margin(Margin::symmetric(12, 10))
                    .desired_width(320.0)
                    .min_size(vec2(320.0, ds::TAP_TARGET)),
            );
            let enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            ui.add_enabled_ui(!self.busy, |ui| {
                if secondary_button(ui, "Vào bằng mã", 150.0).clicked() || enter {
                    actions.push(Action::JoinCode);
                }
            });
        });
        if let Some(error) = self.calendar.join_error {
            ui.add_space(4.0);
            banner(ui, Tone::Error, error);
        }
        if self.busy {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Đang kiểm tra cuộc họp…");
            });
        }
        ui.add_space(ds::GAP_COMPACT);
        ui.horizontal(|ui| {
            if icon_button(ui, Icon::Sidebar, "Tuần trước").clicked() {
                actions.push(Action::Week(-1));
            }
            if secondary_button(ui, "Hôm nay", 100.0).clicked() {
                actions.push(Action::ThisWeek);
            }
            if icon_button(ui, Icon::Refresh, "Tuần sau").clicked() {
                actions.push(Action::Week(1));
            }
            let end = self.calendar.week + chrono::Duration::days(6);
            ui.label(
                RichText::new(format!(
                    "{} – {}",
                    self.calendar.week.format("%d/%m"),
                    end.format("%d/%m/%Y")
                ))
                .font(font_bold(ds::TEXT_LABEL))
                .color(t.heading),
            );
        });
    }

    fn day_section(
        &mut self,
        ui: &mut Ui,
        day: NaiveDate,
        me: &str,
        now: DateTime<FixedOffset>,
        actions: &mut Vec<Action>,
    ) {
        let t = Tokens::of(ui);
        let is_today = day == now.date_naive();
        ui.add_space(8.0);
        let label = format!("{}, {}", weekday_name(day), day.format("%d/%m"));
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(label)
                    .font(font_bold(ds::TEXT_LABEL))
                    .color(if is_today {
                        t.primary_strong
                    } else {
                        t.heading
                    }),
            );
            if is_today {
                ui.label(
                    RichText::new("Hôm nay")
                        .font(font_regular(ds::TEXT_BADGE))
                        .color(t.primary_strong),
                );
            }
        });
        let list: Vec<MeetingDetail> = self
            .calendar
            .meetings
            .iter()
            .filter(|m| m.on_day(day))
            .cloned()
            .collect();
        if list.is_empty() {
            ui.label(
                RichText::new("Không có cuộc họp")
                    .font(font_regular(ds::TEXT_SMALL))
                    .color(t.muted_fg),
            );
            return;
        }
        for m in list {
            ui.push_id((&m.code, day), |ui| {
                self.meeting_card(ui, &m, day, me, now, actions)
            });
            ui.add_space(6.0);
        }
    }

    fn meeting_card(
        &mut self,
        ui: &mut Ui,
        m: &MeetingDetail,
        day: NaiveDate,
        me: &str,
        now: DateTime<FixedOffset>,
        actions: &mut Vec<Action>,
    ) {
        let t = Tokens::of(ui);
        Frame::new()
            .fill(t.card)
            .stroke(Stroke::new(1.0, t.border))
            .corner_radius(ds::RADIUS)
            .inner_margin(Margin::same(12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(m.time_range_on(day))
                            .font(font_bold(ds::TEXT_SMALL))
                            .color(t.primary_strong),
                    );
                    ui.label(
                        RichText::new(&m.title)
                            .font(font_bold(ds::TEXT_LABEL))
                            .color(if m.cancelled { t.muted_fg } else { t.heading }),
                    );
                    if m.cancelled {
                        ui.label(
                            RichText::new("Đã hủy")
                                .font(font_medium(ds::TEXT_BADGE))
                                .color(t.bad_fg),
                        );
                    }
                });
                let who = if m.is_organizer(me) {
                    "Bạn tổ chức".to_owned()
                } else {
                    format!("Người tổ chức: {}", m.organizer.display_name)
                };
                ui.label(
                    RichText::new(format!("{who} · {} người được mời", m.invitees.len()))
                        .font(font_regular(ds::TEXT_BADGE))
                        .color(t.muted_fg),
                );
                if m.cancelled {
                    return;
                }
                if self.calendar.confirm_cancel.as_deref() == Some(m.code.as_str()) {
                    ui.add_space(4.0);
                    ui.label(RichText::new("Hủy cuộc họp này?").color(t.bad_fg));
                    ui.horizontal(|ui| {
                        if secondary_button(ui, "Hủy cuộc họp", 150.0).clicked() {
                            actions.push(Action::Cancel(m.code.clone()));
                        }
                        if secondary_button(ui, "Giữ lại", 100.0).clicked() {
                            actions.push(Action::KeepMeeting);
                        }
                    });
                    return;
                }
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if m.can_join(now) && primary_button(ui, "Tham gia", 110.0).clicked() {
                        actions.push(Action::Join(m.clone()));
                    }
                    if secondary_button(ui, "Sao chép liên kết", 170.0).clicked() {
                        actions.push(Action::Copy(m.clone()));
                    }
                    if m.is_organizer(me) {
                        if secondary_button(ui, "Sửa", 80.0).clicked() {
                            actions.push(Action::Edit(m.clone()));
                        }
                        if secondary_button(ui, "Hủy họp", 100.0).clicked() {
                            actions.push(Action::AskCancel(m.code.clone()));
                        }
                    }
                });
            });
    }

    fn run_calendar_action(&mut self, action: Action) {
        match action {
            Action::MeetNow => {
                self.calendar.error = None;
                self.calendar_mutate(CalendarOp::MeetNow, |api, token| async move {
                    let request = NewMeeting {
                        kind: MeetingKind::Instant,
                        title: None,
                        starts_at: None,
                        ends_at: None,
                        time_zone: DEFAULT_ZONE.into(),
                        invitee_ids: Vec::new(),
                    };
                    api.create(&token, request).await.map(Some)
                });
            }
            Action::Schedule => self.open_schedule_dialog(None),
            Action::JoinCode => {
                let input = self.calendar.join_input.clone();
                self.join_by_input(&input);
            }
            Action::Week(n) => {
                self.calendar.week += chrono::Duration::days(7 * n);
                self.reload_calendar();
            }
            Action::ThisWeek => {
                self.calendar.week = week_start(today());
                self.reload_calendar();
            }
            Action::Join(m) => self.join_meeting(m),
            Action::Copy(_) => {}
            Action::Edit(m) => self.open_schedule_dialog(Some(m)),
            Action::AskCancel(code) => self.calendar.confirm_cancel = Some(code),
            Action::KeepMeeting => self.calendar.confirm_cancel = None,
            Action::Cancel(code) => {
                self.calendar.confirm_cancel = None;
                self.calendar_mutate(CalendarOp::Cancel, move |api, token| async move {
                    api.cancel(&token, &code).await.map(|_| None)
                });
            }
        }
    }

    fn open_schedule_dialog(&mut self, editing: Option<MeetingDetail>) {
        let mut dialog = ScheduleDialog {
            open: true,
            ..ScheduleDialog::default()
        };
        match editing {
            Some(m) => {
                let zone = meetings::offset_of(&m.time_zone);
                dialog.editing = Some(m.code.clone());
                dialog.title = m.title.clone();
                if let (Some(start), Some(end)) = (m.start(), m.end()) {
                    let (start, end) = (start.with_timezone(&zone), end.with_timezone(&zone));
                    dialog.date = start.format("%d/%m/%Y").to_string();
                    dialog.start = start.format("%H:%M").to_string();
                    dialog.end = end.format("%H:%M").to_string();
                }
                dialog.zone = ZONES.iter().position(|z| z.0 == m.time_zone).unwrap_or(0);
                dialog.invitees = m
                    .invitees
                    .iter()
                    .map(|i| User {
                        id: i.id.clone(),
                        display_name: i.display_name.clone(),
                        email: String::new(),
                        is_admin: false,
                    })
                    .collect();
            }
            None => {
                let tomorrow = today() + chrono::Duration::days(1);
                dialog.date = tomorrow.format("%d/%m/%Y").to_string();
                dialog.start = "09:00".into();
                dialog.end = "09:30".into();
            }
        }
        self.calendar.dialog = dialog;
        self.team_people = crate::views::teams::PeoplePicker::default();
    }

    pub(crate) fn schedule_dialog_window(&mut self, ui: &mut Ui) {
        if !self.calendar.dialog.open {
            return;
        }
        let t = Tokens::of(ui);
        let me = self
            .auth
            .as_ref()
            .map(|a| a.user.id.clone())
            .unwrap_or_default();
        if self.team_people.last_queried.as_deref() != Some(self.team_people.query.as_str()) {
            let q = self.team_people.query.clone();
            self.team_people.last_queried = Some(q.clone());
            self.search_team_people(q);
        }
        let editing = self.calendar.dialog.editing.clone();
        let mut close = false;
        let mut submit = false;
        let mut add: Option<User> = None;
        let mut remove: Option<String> = None;
        egui::Window::new("Lên lịch họp")
            .title_bar(false)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .frame(
                Frame::new()
                    .fill(t.card)
                    .stroke(Stroke::new(1.0, t.border))
                    .corner_radius(ds::RADIUS_LG)
                    .inner_margin(Margin::same(ds::PAD_COMPACT as i8)),
            )
            .show(ui.ctx(), |ui| {
                ui.set_width(440.0);
                ui.label(
                    RichText::new(if editing.is_some() {
                        "Sửa cuộc họp"
                    } else {
                        "Lên lịch họp"
                    })
                    .font(font_bold(ds::TEXT_H3))
                    .color(t.heading),
                );
                ui.add_space(8.0);
                let d = &mut self.calendar.dialog;
                if let Some(error) = d.error {
                    banner(ui, Tone::Error, error);
                    ui.add_space(6.0);
                }
                text_field(ui, "Tiêu đề", &mut d.title, "Giao ban", 440.0);
                if d.title_error {
                    ui.label(RichText::new("Hãy nhập tiêu đề cuộc họp.").color(t.bad_fg));
                }
                ui.add_space(6.0);
                text_field(ui, "Ngày (dd/mm/yyyy)", &mut d.date, "18/12/2026", 440.0);
                if d.time_error == Some(TimeError::Date) {
                    ui.label(RichText::new(TimeError::Date.text()).color(t.bad_fg));
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        text_field(ui, "Bắt đầu (HH:MM)", &mut d.start, "09:00", 210.0);
                    });
                    ui.vertical(|ui| {
                        text_field(ui, "Kết thúc (HH:MM)", &mut d.end, "09:30", 210.0);
                    });
                });
                if let Some(e @ (TimeError::Start | TimeError::End | TimeError::Order)) =
                    d.time_error
                {
                    ui.label(RichText::new(e.text()).color(t.bad_fg));
                }
                ui.add_space(6.0);
                ui.label(
                    RichText::new("Múi giờ")
                        .font(font_medium(ds::TEXT_SMALL))
                        .color(t.heading),
                );
                egui::ComboBox::from_id_salt("schedule_zone")
                    .selected_text(ZONES[d.zone.min(ZONES.len() - 1)].1)
                    .width(300.0)
                    .show_ui(ui, |ui| {
                        for (i, (_, label, _)) in ZONES.iter().enumerate() {
                            ui.selectable_value(&mut d.zone, i, *label);
                        }
                    });
                ui.add_space(8.0);
                ui.label(
                    RichText::new("Người được mời")
                        .font(font_medium(ds::TEXT_SMALL))
                        .color(t.heading),
                );
                ui.horizontal_wrapped(|ui| {
                    for u in &d.invitees {
                        let label = format!("{} ✕", u.display_name);
                        if ui
                            .small_button(label)
                            .on_hover_text("Bỏ khỏi danh sách")
                            .clicked()
                        {
                            remove = Some(u.id.clone());
                        }
                    }
                });
                ui.add(
                    egui::TextEdit::singleline(&mut self.team_people.query)
                        .hint_text(RichText::new("Tìm theo tên hoặc email…").color(t.muted_fg))
                        .margin(Margin::symmetric(12, 10))
                        .desired_width(440.0)
                        .min_size(vec2(440.0, ds::TAP_TARGET)),
                );
                let candidates: Vec<&User> = self
                    .team_people
                    .results
                    .iter()
                    .filter(|u| u.id != me && !d.invitees.iter().any(|i| i.id == u.id))
                    .take(5)
                    .collect();
                for u in candidates {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(initials(&u.display_name))
                                .font(font_bold(ds::TEXT_BADGE))
                                .color(t.primary_strong),
                        );
                        ui.label(RichText::new(&u.display_name).color(t.heading));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .small_button("Mời")
                                .on_hover_text(format!("Mời {}", u.display_name))
                                .clicked()
                            {
                                add = Some(u.clone());
                            }
                        });
                    });
                }
                ui.add_space(12.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_enabled_ui(!self.calendar.busy, |ui| {
                        if primary_button(ui, "Lưu", 100.0).clicked() {
                            submit = true;
                        }
                    });
                    if secondary_button(ui, "Hủy", 100.0).clicked() {
                        close = true;
                    }
                });
            });
        if let Some(u) = add {
            self.calendar.dialog.invitees.push(u);
        }
        if let Some(id) = remove {
            self.calendar.dialog.invitees.retain(|u| u.id != id);
        }
        if close {
            self.calendar.dialog = ScheduleDialog::default();
        }
        if submit {
            self.submit_schedule(editing);
        }
    }

    fn submit_schedule(&mut self, editing: Option<String>) {
        let d = &mut self.calendar.dialog;
        d.error = None;
        d.time_error = None;
        d.title_error = d.title.trim().is_empty();
        let zone = ZONES[d.zone.min(ZONES.len() - 1)].0;
        let times = meetings::schedule_times(&d.date, &d.start, &d.end, zone);
        if let Err(e) = &times {
            d.time_error = Some(*e);
        }
        let Ok((starts_at, ends_at)) = times else {
            return;
        };
        if d.title_error {
            return;
        }
        let request = NewMeeting {
            kind: MeetingKind::Scheduled,
            title: Some(d.title.trim().to_owned()),
            starts_at: Some(starts_at),
            ends_at: Some(ends_at),
            time_zone: zone.to_owned(),
            invitee_ids: d.invitees.iter().map(|u| u.id.clone()).collect(),
        };
        match editing {
            Some(code) => {
                let c = code.clone();
                self.calendar_mutate(CalendarOp::Edit(code), move |api, token| async move {
                    api.update(&token, &c, request).await.map(|_| None)
                });
            }
            None => self.calendar_mutate(CalendarOp::Schedule, |api, token| async move {
                api.create(&token, request).await.map(|_| None)
            }),
        }
    }
}

/// Text for "Họp ngay" failing: offline gets its own message, the rest the generic ones.
fn offline_text(error: &ApiError) -> &'static str {
    match error.code.as_str() {
        "transport_error" | "invalid_url" => {
            "Không tạo được cuộc họp. Hãy kiểm tra kết nối mạng rồi thử lại."
        }
        _ => meetings::error_text(error),
    }
}

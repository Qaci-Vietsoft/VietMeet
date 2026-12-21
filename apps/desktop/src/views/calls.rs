//! Calls (M12): the ringing windows, the "Cuộc gọi" tab with history and speed dial, and the
//! call buttons of a chat. A connected call reuses the meeting screen.
use std::time::{Duration, Instant};

use chrono::DateTime;
use eframe::egui::{self, Align, Align2, Layout, RichText, Ui, vec2};
use vietmeet_client::ApiError;
use vietmeet_client::v1::{
    Call, CallEndReason, CallHistoryQuery, CallOutcome, CallState, ConversationKind, Joined,
    PlaceCall, SPEED_DIAL_LIMIT, User, UserRef, codes,
};

use crate::app::{App, AppTab, Msg, Screen, v1_error_text};
use crate::fonts::{font_bold, font_medium, font_regular};
use crate::icons::Icon;
use crate::media::audio_io;
use crate::meetings::display_offset;
use crate::theme::{Tokens, ds};
use crate::widgets::{Tone, banner, icon_button, primary_button, secondary_button, text_field};

/// How often a pending or running call is checked against the server, in case the socket missed
/// an update.
const POLL_EVERY: Duration = Duration::from_secs(3);
const RING_EVERY: Duration = Duration::from_millis(2500);
const PAGE: u32 = 50;

pub enum CallMsg {
    Placed(Result<Call, ApiError>),
    /// Media credentials for the call I answered (or placed and somebody answered).
    Credentials(Box<Call>, bool, Result<Joined, ApiError>),
    /// The newest calls, to catch up with what the socket may have missed.
    Recent(Result<Vec<Call>, ApiError>),
    /// A page of the history; `true` for an older page.
    History(bool, Result<Vec<Call>, ApiError>),
    /// The speed dial list after loading or changing it, and why the change failed.
    SpeedDial(Option<ApiError>, Result<Vec<UserRef>, ApiError>),
    People(String, Result<Vec<User>, ApiError>),
    /// Decline or hang up reached the server.
    Done(Result<(), ApiError>),
}

/// The call whose media this window is in (or is connecting to).
pub struct CurrentCall {
    pub call: Call,
    /// I answer or place it with the camera on.
    pub video: bool,
    /// Credentials waiting for the devices to be listed.
    pub joined: Option<Joined>,
}

#[derive(Default)]
pub struct CallsState {
    /// Calls ringing me.
    pub incoming: Vec<Call>,
    /// The call I placed that nobody answered yet.
    pub outgoing: Option<Call>,
    pub placing: bool,
    pub current: Option<CurrentCall>,
    /// The call whose credentials I am asking for.
    pub answering: Option<String>,
    pub history: Vec<Call>,
    pub history_loaded: bool,
    pub history_loading: bool,
    pub has_more: bool,
    pub speed_dial: Vec<UserRef>,
    pub query: String,
    searched: String,
    pub results: Vec<User>,
    /// What happened to the last call, or why an action failed.
    pub note: Option<String>,
    /// The note was already shown in the Calls tab, so it must not pop up again elsewhere.
    pub note_seen: bool,
    polled_at: Option<Instant>,
    polling: bool,
    connects: u64,
    rang_at: Option<Instant>,
}

impl CallsState {
    /// Something is ringing or running that the server must be asked about.
    fn pending(&self) -> bool {
        !self.incoming.is_empty() || self.outgoing.is_some() || self.current.is_some()
    }

    fn busy(&self) -> bool {
        self.placing
            || self.outgoing.is_some()
            || self.current.is_some()
            || self.answering.is_some()
    }
}

fn error_text(error: &ApiError) -> &'static str {
    match error.code.as_str() {
        codes::UNAVAILABLE => "Người được gọi hiện không liên lạc được.",
        codes::CALL_ENDED | codes::CALL_NOT_FOUND => "Cuộc gọi đã kết thúc.",
        codes::LIMIT_REACHED => "Danh sách quay số nhanh đã đủ 50 người.",
        _ => v1_error_text(error),
    }
}

/// The people of a call other than me: who I talk to.
pub(crate) fn others(call: &Call, me: &str) -> String {
    if call.caller.id != me {
        return match call.parties.len() {
            0 | 1 => call.caller.display_name.clone(),
            more => format!("{} (+{})", call.caller.display_name, more - 1),
        };
    }
    call.parties
        .iter()
        .map(|p| p.user.display_name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// The one other person of a 1:1 call, for "add to quay số nhanh" in the history.
pub(crate) fn other_person(call: &Call, me: &str) -> Option<UserRef> {
    if call.caller.id != me {
        return (call.parties.len() <= 1).then(|| call.caller.clone());
    }
    match call.parties.as_slice() {
        [only] if only.user.id != me => Some(only.user.clone()),
        _ => None,
    }
}

/// My answer to a call somebody else placed.
fn my_outcome(call: &Call, me: &str) -> Option<CallOutcome> {
    call.parties
        .iter()
        .find(|p| p.user.id == me)
        .and_then(|p| p.outcome)
}

fn rings_me(call: &Call, me: &str) -> bool {
    call.state != CallState::Ended
        && call
            .parties
            .iter()
            .any(|p| p.user.id == me && p.outcome.is_none())
}

/// Status column of a history row; `true` when it is a call I missed.
pub(crate) fn history_status(call: &Call, me: &str) -> (String, bool) {
    let outgoing = call.caller.id == me;
    if !outgoing && my_outcome(call, me) == Some(CallOutcome::Missed) {
        return ("Gọi nhỡ".into(), true);
    }
    if !outgoing && my_outcome(call, me) == Some(CallOutcome::Declined) {
        return ("Đã từ chối".into(), false);
    }
    if let Some(duration) = duration(call) {
        return (duration, false);
    }
    let text = match call.end_reason {
        None => "Đang diễn ra",
        Some(CallEndReason::Declined) => "Bị từ chối",
        Some(CallEndReason::Missed) => "Không trả lời",
        Some(CallEndReason::Unavailable) => "Không liên lạc được",
        Some(CallEndReason::Cancelled) => "Đã hủy",
        Some(CallEndReason::Completed) => "Đã kết thúc",
    };
    (text.into(), false)
}

/// "1:05" for a call that was answered and has ended.
fn duration(call: &Call) -> Option<String> {
    let parse = |s: &Option<String>| DateTime::parse_from_rfc3339(s.as_deref()?).ok();
    let seconds = (parse(&call.ended_at)? - parse(&call.answered_at)?)
        .num_seconds()
        .max(0);
    Some(format!("{}:{:02}", seconds / 60, seconds % 60))
}

fn local_time(rfc3339: &str) -> String {
    DateTime::parse_from_rfc3339(rfc3339).map_or_else(
        |_| String::new(),
        |t| {
            t.with_timezone(&display_offset())
                .format("%d/%m %H:%M")
                .to_string()
        },
    )
}

impl App {
    fn me_id(&self) -> String {
        self.auth
            .as_ref()
            .map(|a| a.user.id.clone())
            .unwrap_or_default()
    }

    /// Start a call to a chat or to people; `video` turns my camera on.
    pub fn place_call(&mut self, request: PlaceCall) {
        if self.auth.is_none() {
            return;
        }
        if self.calls.busy() {
            self.calls.note = Some("Bạn đang trong một cuộc gọi khác.".into());
            return;
        }
        self.calls.placing = true;
        self.calls.note = None;
        let (v1, token) = (self.v1_client(), self.token());
        self.spawn(
            async move { Msg::Calls(CallMsg::Placed(v1.place_call(&token, request).await)) },
        );
    }

    pub fn call_users(&mut self, user_ids: Vec<String>, video: bool) {
        self.place_call(PlaceCall {
            user_ids: Some(user_ids),
            conversation_id: None,
            video,
        });
    }

    pub fn call_conversation(&mut self, conversation_id: String, video: bool) {
        self.place_call(PlaceCall {
            user_ids: None,
            conversation_id: Some(conversation_id),
            video,
        });
    }

    fn call_back(&mut self, call: &Call, video: bool) {
        let me = self.me_id();
        let ids = if call.caller.id == me {
            call.parties.iter().map(|p| p.user.id.clone()).collect()
        } else {
            vec![call.caller.id.clone()]
        };
        self.call_users(ids, video);
    }

    pub fn answer_call(&mut self, id: &str, video: bool) {
        let Some(index) = self.calls.incoming.iter().position(|c| c.id == id) else {
            return;
        };
        let call = self.calls.incoming.remove(index);
        // Answering moves me out of the meeting or call I am in.
        if self.screen != Screen::Start {
            self.leave();
        }
        self.fetch_credentials(call, video);
    }

    fn fetch_credentials(&mut self, call: Call, video: bool) {
        self.calls.answering = Some(call.id.clone());
        let (v1, token) = (self.v1_client(), self.token());
        self.spawn(async move {
            let joined = v1.accept_call(&token, &call.id).await;
            Msg::Calls(CallMsg::Credentials(Box::new(call), video, joined))
        });
    }

    pub fn decline_call(&mut self, id: &str) {
        self.calls.incoming.retain(|c| c.id != id);
        let (v1, token, id) = (self.v1_client(), self.token(), id.to_owned());
        self.spawn(async move { Msg::Calls(CallMsg::Done(v1.decline_call(&token, &id).await)) });
    }

    /// Hang up `id` on the server (cancel while ringing, leave or end once answered).
    pub(crate) fn hang_up(&mut self, id: String) {
        let (v1, token) = (self.v1_client(), self.token());
        self.spawn(async move { Msg::Calls(CallMsg::Done(v1.end_call(&token, &id).await)) });
    }

    /// "Cuộc gọi với …", for the header of a running call.
    pub(crate) fn call_title(&self) -> String {
        let me = self.me_id();
        self.calls.current.as_ref().map_or_else(String::new, |c| {
            format!("Cuộc gọi với {}", others(&c.call, &me))
        })
    }

    pub fn cancel_outgoing(&mut self) {
        if let Some(call) = self.calls.outgoing.take() {
            self.hang_up(call.id);
        }
    }

    /// Show the connecting screen and join the call's media once the devices are listed.
    fn enter_call(&mut self, call: Call, video: bool, joined: Joined) {
        if self.screen != Screen::Start {
            self.leave();
        }
        self.code = call.meeting_code.clone();
        self.calls.current = Some(CurrentCall {
            call,
            video,
            joined: Some(joined),
        });
        self.screen = Screen::PreJoin;
        self.join_error = None;
        self.joining = true;
        self.load_devices();
        if !self.loading_devices {
            self.connect_call();
        }
    }

    /// Connect the media of the current call with the credentials it holds.
    pub(crate) fn connect_call(&mut self) {
        if let Some(joined) = self.calls.current.as_mut().and_then(|c| c.joined.take()) {
            self.connect(joined);
        }
    }

    /// Ask for fresh credentials after the media connection failed.
    pub(crate) fn retry_call(&mut self) {
        let Some(current) = self.calls.current.take() else {
            return;
        };
        self.session = None;
        self.screen = Screen::Start;
        self.fetch_credentials(current.call, current.video);
    }

    /// One call as the socket or the history reports it now.
    pub(crate) fn apply_call(&mut self, call: Call) {
        let me = self.me_id();
        if let Some(row) = self.calls.history.iter_mut().find(|c| c.id == call.id) {
            *row = call.clone();
        } else if self.calls.history_loaded {
            self.calls.history.insert(0, call.clone());
        }

        if self
            .calls
            .current
            .as_ref()
            .is_some_and(|c| c.call.id == call.id)
        {
            let left = call
                .parties
                .iter()
                .any(|p| p.user.id == me && p.left_at.is_some());
            if call.state == CallState::Ended || left {
                self.leave();
                self.tab = AppTab::Calls;
                self.calls.note = Some("Cuộc gọi đã kết thúc.".into());
            } else if let Some(current) = &mut self.calls.current {
                current.call = call;
            }
            return;
        }
        if self
            .calls
            .outgoing
            .as_ref()
            .is_some_and(|c| c.id == call.id)
        {
            match call.state {
                CallState::Ringing => self.calls.outgoing = Some(call),
                CallState::Active => {
                    self.calls.outgoing = None;
                    let video = call.video;
                    if self.screen != Screen::Start {
                        self.leave();
                    }
                    self.fetch_credentials(call, video);
                }
                CallState::Ended => {
                    self.calls.outgoing = None;
                    self.calls.note = Some(
                        match call.end_reason {
                            Some(CallEndReason::Declined) => "Không nhận cuộc gọi",
                            Some(CallEndReason::Missed) => "Không có người trả lời",
                            Some(CallEndReason::Unavailable) => {
                                "Người được gọi hiện không liên lạc được."
                            }
                            _ => "Cuộc gọi đã kết thúc.",
                        }
                        .into(),
                    );
                }
            }
            return;
        }
        let ringing = rings_me(&call, &me) && self.calls.answering.as_deref() != Some(&call.id);
        match self.calls.incoming.iter().position(|c| c.id == call.id) {
            Some(index) if ringing => self.calls.incoming[index] = call,
            // Answered or declined on another device, or over.
            Some(index) => {
                self.calls.incoming.remove(index);
            }
            None if ringing => self.calls.incoming.push(call),
            None => {}
        }
    }

    pub(crate) fn apply_call_msg(&mut self, msg: CallMsg) {
        if self.auth.is_none() {
            return;
        }
        match msg {
            CallMsg::Placed(result) => {
                self.calls.placing = false;
                match result {
                    Ok(call) => self.calls.outgoing = Some(call),
                    Err(e) => self.calls.note = Some(error_text(&e).into()),
                }
            }
            CallMsg::Credentials(call, video, result) => {
                if self.calls.answering.as_deref() != Some(&call.id) {
                    return;
                }
                self.calls.answering = None;
                match result {
                    Ok(joined) => self.enter_call(*call, video, joined),
                    Err(e) => self.calls.note = Some(error_text(&e).into()),
                }
            }
            CallMsg::Recent(result) => {
                self.calls.polling = false;
                // Oldest first, so the newest state wins.
                for call in result.unwrap_or_default().into_iter().rev() {
                    let known = self.calls.history.iter().any(|c| c.id == call.id);
                    let relevant = known
                        || call.state != CallState::Ended
                        || self
                            .calls
                            .outgoing
                            .as_ref()
                            .is_some_and(|c| c.id == call.id)
                        || self
                            .calls
                            .current
                            .as_ref()
                            .is_some_and(|c| c.call.id == call.id)
                        || self.calls.incoming.iter().any(|c| c.id == call.id);
                    if relevant {
                        self.apply_call(call);
                    }
                }
            }
            CallMsg::History(older, result) => {
                self.calls.history_loading = false;
                match result {
                    Ok(page) => {
                        self.calls.has_more = page.len() == PAGE as usize;
                        self.calls.history_loaded = true;
                        if older {
                            self.calls.history.extend(page);
                        } else {
                            self.calls.history = page;
                        }
                    }
                    Err(e) => self.calls.note = Some(error_text(&e).into()),
                }
            }
            CallMsg::SpeedDial(error, list) => {
                if let Some(e) = error {
                    self.calls.note = Some(error_text(&e).into());
                }
                match list {
                    Ok(list) => self.calls.speed_dial = list,
                    Err(e) => self.calls.note = Some(error_text(&e).into()),
                }
            }
            CallMsg::People(query, result) => {
                if self.calls.searched == query {
                    match result {
                        Ok(users) => self.calls.results = users,
                        Err(e) => self.calls.note = Some(error_text(&e).into()),
                    }
                }
            }
            // "Already over" needs no message.
            CallMsg::Done(result) => {
                if let Err(e) = result
                    && e.code != codes::CALL_ENDED
                {
                    log::warn!("call action failed: {}", e.code);
                }
                if self.tab == AppTab::Calls {
                    self.load_history(false);
                }
            }
        }
    }

    fn load_history(&mut self, older: bool) {
        if self.auth.is_none() || self.calls.history_loading {
            return;
        }
        let before = older
            .then(|| self.calls.history.last().map(|c| c.id.clone()))
            .flatten();
        self.calls.history_loading = true;
        let (v1, token) = (self.v1_client(), self.token());
        self.spawn(async move {
            let query = CallHistoryQuery {
                before,
                limit: Some(PAGE),
            };
            Msg::Calls(CallMsg::History(older, v1.calls(&token, query).await))
        });
    }

    /// Load what the Calls tab shows; called when the tab is opened.
    pub fn open_calls_tab(&mut self) {
        self.tab = AppTab::Calls;
        self.load_history(false);
        let (v1, token) = (self.v1_client(), self.token());
        self.spawn(
            async move { Msg::Calls(CallMsg::SpeedDial(None, v1.speed_dial(&token).await)) },
        );
    }

    pub fn set_speed_dial(&mut self, user_id: String, on: bool) {
        self.calls.note = None;
        let (v1, token) = (self.v1_client(), self.token());
        self.spawn(async move {
            let changed = if on {
                v1.add_speed_dial(&token, &user_id).await
            } else {
                v1.remove_speed_dial(&token, &user_id).await
            };
            Msg::Calls(CallMsg::SpeedDial(
                changed.err(),
                v1.speed_dial(&token).await,
            ))
        });
    }

    fn search_call_people(&mut self) {
        let query = self.calls.query.trim().to_owned();
        if query == self.calls.searched {
            return;
        }
        self.calls.searched = query.clone();
        self.calls.results.clear();
        if query.is_empty() {
            return;
        }
        let (v1, token) = (self.v1_client(), self.token());
        self.spawn(async move {
            let users = v1.users(&token, &query, Some(20)).await;
            Msg::Calls(CallMsg::People(query, users))
        });
    }

    /// Ring, and keep pending calls in step with the server.
    pub(crate) fn calls_tick(&mut self, ctx: &egui::Context) {
        if self.auth.is_none() {
            return;
        }
        // A reconnect may have lost a ringing or an ending.
        let connects = self.sync.as_ref().map_or(0, |s| s.snapshot().connects);
        let reconnected = connects != self.calls.connects;
        self.calls.connects = connects;
        let due = self.calls.pending()
            && self
                .calls
                .polled_at
                .is_none_or(|at| at.elapsed() >= POLL_EVERY);
        if (reconnected || due) && !self.calls.polling {
            self.calls.polling = true;
            self.calls.polled_at = Some(Instant::now());
            let (v1, token) = (self.v1_client(), self.token());
            self.spawn(async move {
                let query = CallHistoryQuery {
                    before: None,
                    limit: Some(20),
                };
                Msg::Calls(CallMsg::Recent(v1.calls(&token, query).await))
            });
        }
        if self.calls.pending() {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
        let ringing = !self.calls.incoming.is_empty() || self.calls.outgoing.is_some();
        if ringing
            && !self.config.synthetic
            && !self.config.fake
            && self
                .calls
                .rang_at
                .is_none_or(|at| at.elapsed() >= RING_EVERY)
        {
            self.calls.rang_at = Some(Instant::now());
            audio_io::play(self.speaker_name(), audio_io::chime());
        }
    }

    /// Incoming calls, the call I am placing, and what happened to the last one.
    pub(crate) fn call_windows(&mut self, ui: &mut Ui) {
        if self.auth.is_none() {
            return;
        }
        let me = self.me_id();
        let t = Tokens::of(ui);
        let title = |text: &str| RichText::new(text).font(font_bold(ds::TEXT_H3));
        let mut answer = None;
        let mut decline = None;
        for (index, call) in self.calls.incoming.iter().enumerate() {
            egui::Window::new("Cuộc gọi đến")
                .id(egui::Id::unique(("incoming_call", &call.id)))
                .collapsible(false)
                .resizable(false)
                .anchor(
                    Align2::RIGHT_BOTTOM,
                    vec2(-ds::GAP, -ds::GAP - index as f32 * 180.0),
                )
                .show(ui.ctx(), |ui| {
                    ui.set_width(260.0);
                    ui.label(title(&call.caller.display_name).color(t.heading));
                    ui.label(if call.video {
                        "đang gọi video cho bạn"
                    } else {
                        "đang gọi cho bạn"
                    });
                    ui.add_space(ds::GAP_COMPACT);
                    if primary_button(ui, "Trả lời", 260.0).clicked() {
                        answer = Some((call.id.clone(), false));
                    }
                    if call.video && secondary_button(ui, "Trả lời bằng video", 260.0).clicked()
                    {
                        answer = Some((call.id.clone(), true));
                    }
                    if secondary_button(ui, "Từ chối", 260.0).clicked() {
                        decline = Some(call.id.clone());
                    }
                });
        }
        let mut cancel = false;
        if let Some(call) = &self.calls.outgoing {
            egui::Window::new("Đang gọi")
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
                .show(ui.ctx(), |ui| {
                    ui.set_width(260.0);
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(title(&others(call, &me)).color(t.heading));
                    });
                    ui.label("Đang đổ chuông…");
                    ui.add_space(ds::GAP_COMPACT);
                    cancel = secondary_button(ui, "Huỷ cuộc gọi", 260.0).clicked();
                });
        }
        let mut dismiss = false;
        if self.calls.note.is_none() {
            self.calls.note_seen = false;
        } else if self.calls.note_seen && self.tab != AppTab::Calls {
            // The Calls tab already showed it; leaving the tab dismisses it.
            self.calls.note = None;
            self.calls.note_seen = false;
        }
        if let Some(note) = &self.calls.note
            && self.tab != AppTab::Calls
        {
            egui::Window::new("Cuộc gọi")
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_TOP, vec2(0.0, ds::TOPBAR_HEIGHT + ds::GAP))
                .show(ui.ctx(), |ui| {
                    ui.set_width(300.0);
                    ui.label(note);
                    dismiss = ui.button("Đóng").clicked();
                });
        }
        if let Some((id, video)) = answer {
            self.answer_call(&id, video);
        }
        if let Some(id) = decline {
            self.decline_call(&id);
        }
        if cancel {
            self.cancel_outgoing();
        }
        if dismiss {
            self.calls.note = None;
        }
    }

    /// "Gọi thoại" and "Gọi video" in the header of a 1:1 or group chat.
    pub(crate) fn chat_call_buttons(&mut self, ui: &mut Ui, id: &str, kind: ConversationKind) {
        if !matches!(kind, ConversationKind::Direct | ConversationKind::Group) {
            return;
        }
        if icon_button(ui, Icon::Camera, "Gọi video").clicked() {
            self.call_conversation(id.to_owned(), true);
        }
        if icon_button(ui, Icon::Phone, "Gọi thoại").clicked() {
            self.call_conversation(id.to_owned(), false);
        }
    }

    pub(crate) fn calls_pane(&mut self, ui: &mut Ui) {
        let me = self.me_id();
        egui::Frame::new().inner_margin(ds::GAP).show(ui, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .show(ui, |ui| {
                    ui.set_max_width(720.0);
                    if let Some(note) = &self.calls.note {
                        banner(ui, Tone::Warn, note);
                        self.calls.note_seen = true;
                    }
                    self.speed_dial_section(ui);
                    ui.add_space(ds::GAP);
                    self.history_section(ui, &me);
                });
        });
    }

    fn speed_dial_section(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        heading(ui, "Quay số nhanh");
        let mut call = None;
        let mut change = None;
        for user in &self.calls.speed_dial {
            ui.horizontal(|ui| {
                let name = egui::Button::new(RichText::new(&user.display_name).color(t.heading))
                    .frame(false);
                if ui.add(name).on_hover_text("Gọi thoại").clicked() {
                    call = Some((vec![user.id.clone()], false));
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon_button(ui, Icon::Close, "Bỏ khỏi quay số nhanh").clicked() {
                        change = Some((user.id.clone(), false));
                    }
                    if icon_button(ui, Icon::Camera, "Gọi video").clicked() {
                        call = Some((vec![user.id.clone()], true));
                    }
                    if icon_button(ui, Icon::Phone, "Gọi thoại").clicked() {
                        call = Some((vec![user.id.clone()], false));
                    }
                });
            });
        }
        if self.calls.speed_dial.is_empty() {
            muted(
                ui,
                "Chưa có ai. Dùng nút + ở lịch sử cuộc gọi hoặc tìm một người bên dưới để thêm vào đây.",
            );
        }
        ui.add_space(ds::GAP_COMPACT);
        let width = ui.available_width().min(360.0);
        text_field(
            ui,
            "Tìm người hoặc nhóm để gọi",
            &mut self.calls.query,
            "Tên hoặc email",
            width,
        );
        self.search_call_people();

        let query = self.calls.searched.to_lowercase();
        let groups: Vec<(String, String)> = match &self.sync {
            Some(sync) if !query.is_empty() => {
                let store = sync.snapshot();
                store
                    .order
                    .iter()
                    .filter_map(|id| store.conversations.get(id))
                    .filter(|c| c.summary.kind == ConversationKind::Group)
                    .map(|c| (c.summary.id.clone(), c.display_title(&store.me.id)))
                    .filter(|(_, title)| title.to_lowercase().contains(&query))
                    .take(5)
                    .collect()
            }
            _ => Vec::new(),
        };
        let mut call_group = None;
        for (id, title) in groups {
            ui.horizontal(|ui| {
                ui.label(format!("Nhóm: {title}"));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if icon_button(ui, Icon::Camera, "Gọi video cho nhóm").clicked() {
                        call_group = Some((id.clone(), true));
                    }
                    if icon_button(ui, Icon::Phone, "Gọi nhóm").clicked() {
                        call_group = Some((id.clone(), false));
                    }
                });
            });
        }
        let me = self.me_id();
        for user in self.calls.results.iter().filter(|u| u.id != me) {
            let listed = self.calls.speed_dial.iter().any(|u| u.id == user.id);
            ui.horizontal(|ui| {
                ui.label(&user.display_name);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !listed && icon_button(ui, Icon::Plus, "Thêm vào quay số nhanh").clicked()
                    {
                        change = Some((user.id.clone(), true));
                    }
                    if icon_button(ui, Icon::Camera, "Gọi video").clicked() {
                        call = Some((vec![user.id.clone()], true));
                    }
                    if icon_button(ui, Icon::Phone, "Gọi thoại").clicked() {
                        call = Some((vec![user.id.clone()], false));
                    }
                });
            });
        }
        if let Some((ids, video)) = call {
            self.call_users(ids, video);
        }
        if let Some((id, video)) = call_group {
            self.call_conversation(id, video);
        }
        if let Some((id, on)) = change {
            if on && self.calls.speed_dial.len() >= SPEED_DIAL_LIMIT {
                self.calls.note = Some("Danh sách quay số nhanh đã đủ 50 người.".into());
            } else {
                self.set_speed_dial(id, on);
            }
        }
    }

    fn history_section(&mut self, ui: &mut Ui, me: &str) {
        let t = Tokens::of(ui);
        heading(ui, "Lịch sử cuộc gọi");
        if self.calls.history.is_empty() {
            muted(
                ui,
                if self.calls.history_loading {
                    "Đang tải…"
                } else {
                    "Chưa có cuộc gọi nào."
                },
            );
        }
        let mut back = None;
        let mut add_dial = None;
        for call in &self.calls.history {
            let (status, missed) = history_status(call, me);
            let direction = if call.caller.id == me {
                "Gọi đi"
            } else {
                "Gọi đến"
            };
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(others(call, me))
                            .font(font_medium(ds::TEXT_SMALL))
                            .color(if missed { t.bad_fg } else { t.heading }),
                    );
                    ui.horizontal(|ui| {
                        let line = format!("{direction} · {}", local_time(&call.started_at));
                        muted(ui, &line);
                        ui.label(
                            RichText::new(&status)
                                .font(font_regular(ds::TEXT_BADGE))
                                .color(if missed { t.bad_fg } else { t.muted_fg }),
                        );
                    });
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button("Gọi lại").clicked() {
                        back = Some(call.clone());
                    }
                    if let Some(person) = other_person(call, me)
                        && !self.calls.speed_dial.iter().any(|u| u.id == person.id)
                        && icon_button(ui, Icon::Plus, "Thêm vào quay số nhanh").clicked()
                    {
                        add_dial = Some(person.id);
                    }
                });
            });
            ui.separator();
        }
        if self.calls.has_more && secondary_button(ui, "Tải thêm", 160.0).clicked() {
            self.load_history(true);
        }
        if let Some(call) = back {
            self.call_back(&call, call.video);
        }
        if let Some(id) = add_dial {
            if self.calls.speed_dial.len() >= SPEED_DIAL_LIMIT {
                self.calls.note = Some("Danh sách quay số nhanh đã đủ 50 người.".into());
            } else {
                self.set_speed_dial(id, true);
            }
        }
    }
}

fn heading(ui: &mut Ui, text: &str) {
    let t = Tokens::of(ui);
    ui.label(
        RichText::new(text)
            .font(font_bold(ds::TEXT_H2))
            .color(t.heading),
    );
    ui.add_space(ds::GAP_COMPACT);
}

fn muted(ui: &mut Ui, text: &str) {
    let t = Tokens::of(ui);
    ui.label(
        RichText::new(text)
            .font(font_regular(ds::TEXT_BADGE))
            .color(t.muted_fg),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use vietmeet_client::v1::CallParty;

    fn user(id: &str) -> UserRef {
        UserRef {
            id: id.into(),
            display_name: id.to_uppercase(),
        }
    }

    fn call(outcome: Option<CallOutcome>, end: Option<CallEndReason>) -> Call {
        Call {
            id: "c1".into(),
            meeting_code: "abc-defg-hij".into(),
            caller: user("ha"),
            parties: vec![CallParty {
                user: user("linh"),
                outcome,
                left_at: None,
            }],
            video: false,
            state: if end.is_some() {
                CallState::Ended
            } else {
                CallState::Ringing
            },
            end_reason: end,
            started_at: "2026-12-17T02:00:00Z".into(),
            answered_at: (outcome == Some(CallOutcome::Answered))
                .then(|| "2026-12-17T02:00:05Z".into()),
            ended_at: end.map(|_| "2026-12-17T02:01:10Z".into()),
        }
    }

    #[test]
    fn history_rows_say_direction_partner_and_result() {
        let missed = call(Some(CallOutcome::Missed), Some(CallEndReason::Missed));
        assert_eq!(history_status(&missed, "linh"), ("Gọi nhỡ".into(), true));
        assert_eq!(
            history_status(&missed, "ha"),
            ("Không trả lời".into(), false)
        );
        assert_eq!(others(&missed, "linh"), "HA");
        assert_eq!(others(&missed, "ha"), "LINH");

        let done = call(Some(CallOutcome::Answered), Some(CallEndReason::Completed));
        assert_eq!(history_status(&done, "ha"), ("1:05".into(), false));
        assert_eq!(local_time(&done.started_at), "17/12 09:00");
    }

    #[test]
    fn rings_only_while_my_answer_is_missing() {
        assert!(rings_me(&call(None, None), "linh"));
        assert!(!rings_me(&call(None, None), "ha"));
        assert!(!rings_me(&call(Some(CallOutcome::Answered), None), "linh"));
        let ended = call(None, Some(CallEndReason::Cancelled));
        assert!(!rings_me(&ended, "linh"));
    }
}

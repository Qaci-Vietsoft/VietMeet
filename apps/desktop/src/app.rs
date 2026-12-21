//! Screen state and the transitions between start, pre-join and meeting.
use std::future::Future;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use eframe::egui;
use livekit::{PlatformAudio, PlayoutDeviceId, RecordingDeviceId};
use nokhwa::utils::CameraIndex;
use tokio::runtime::Runtime;
use vietmeet_client::ApiError;
use vietmeet_client::v1::{
    Conversation, ConversationKind, CreateConversation, DevSignIn, FakeV1Client, HttpV1Client,
    Message, MessageQuote, SearchQuery, SearchResults, Session as V1Session, User, V1Client, codes,
};
use vietmeet_client::v1::{Joined, ServerEvent};

use crate::chat::ImeGuard;
use crate::config::{Config, Settings};
use crate::local_store::LocalStore;
use crate::media::{
    screen::{self, ShareTarget, Source},
    session::{Audio, Command, Repaint, Session, Setup, Status},
    video::{CameraChoice, VideoCapture, list_cameras},
};
use crate::meetings::{self, MeetingDetail, MeetingsApi, V1Meetings};
use crate::posts::{self, PostsApi, PostsError, PostsState, V1Posts};
use crate::room::{self, Floating, JoinOutcome, LobbyStatus, Role, RoomSnapshot, RoomState};
use crate::search::{self, SearchState};
use crate::sync::{SyncSession, SyncStatus};
use crate::teams::{self, Channel, Team, TeamsApi, TeamsState, V1Teams};
use crate::views::calendar::{CalendarOp, CalendarState};
use crate::views::calls::{CallMsg, CallsState};
use crate::views::devices::{self, DeviceCheck};
use crate::views::new_chat::NewChatDialog;
use crate::views::posts::ChannelOp;
use crate::views::record::{RecordMsg, RecordingState};
use crate::views::teams::{PeoplePicker, TeamDialog};
use crate::widgets::Textures;
use crate::{fonts, theme};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Start,
    PreJoin,
    Meeting,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AppTab {
    Activity,
    #[default]
    Chat,
    Teams,
    Calendar,
    Calls,
    Files,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConversationTab {
    #[default]
    Messages,
    Files,
}

#[derive(Debug, Clone)]
pub struct AuthState {
    pub token: String,
    pub user: User,
}

/// Shortest time between two painted frames (about 30 per second), whatever asks
/// for them: video streams, pointer movement or chat.
const FRAME_TIME: Duration = Duration::from_millis(33);

/// Results of work done off the UI thread.
pub(crate) enum Msg {
    /// The meeting of a join code or link.
    Found(Result<MeetingDetail, ApiError>),
    Joined(Result<JoinOutcome, ApiError>),
    /// My lobby request: still waiting, admitted (with media credentials) or denied.
    LobbyStatus(Result<LobbyStatus, ApiError>),
    /// Participants of the open meeting.
    RoomPolled(Result<RoomSnapshot, ApiError>),
    /// A room action finished: its error, then the reloaded room.
    RoomActed(Option<ApiError>, Result<RoomSnapshot, ApiError>),
    /// The attendance CSV, as the server sent it.
    Attendance(Result<Vec<u8>, ApiError>),
    Devices(Devices),
    Sources(Vec<Source>),
    SignedIn(Result<V1Session, ApiError>),
    DirectoryUsers(String, Result<Vec<User>, ApiError>),
    ConversationCreated(Result<Conversation, ApiError>),
    SearchDone(String, Result<SearchResults, ApiError>),
    /// A Teams change finished: its error, the team/channel to select, and the reloaded list.
    TeamsDone(
        Option<ApiError>,
        Option<(String, Option<String>)>,
        Result<Vec<(Team, Vec<Channel>)>, ApiError>,
    ),
    TeamPeople(String, Result<Vec<User>, ApiError>),
    /// A calendar change finished: what it was, its result, and the reloaded week.
    CalendarDone(
        CalendarOp,
        Result<Option<MeetingDetail>, ApiError>,
        Result<Vec<MeetingDetail>, ApiError>,
    ),
    /// A channel change finished: channel, what it was, its error, and the reloaded channel.
    ChannelDone(
        String,
        ChannelOp,
        Option<PostsError>,
        Result<posts::ChannelSnapshot, ApiError>,
    ),
    /// The recording notice of the open meeting, or a start/stop of mine.
    Record(RecordMsg),
    /// Calls, history and speed dial.
    Calls(CallMsg),
    /// Files: uploads, downloads and the file lists.
    Files(crate::views::files::FilesMsg),
    /// Presence, status and mute results.
    Presence(crate::views::presence::PresenceMsg),
    /// F-Eco sign-in, resuming the stored session, the sign-in methods of the server.
    Account(crate::views::account::AccountMsg),
    /// Organisation policies (administrators).
    Admin(crate::views::admin::AdminMsg),
    /// The device lists again, while they are on screen.
    DeviceList(Devices),
}

#[derive(Default)]
pub struct Devices {
    pub cameras: Vec<(String, CameraIndex)>,
    pub microphones: Vec<(String, RecordingDeviceId)>,
    pub speakers: Vec<(String, PlayoutDeviceId)>,
    /// Keeps the audio module alive; also plays the other participants.
    pub audio: Option<PlatformAudio>,
}

pub fn v1_error_text(error: &ApiError) -> &'static str {
    match error.code.as_str() {
        codes::INVALID_REQUEST => "Thông tin không hợp lệ. Vui lòng kiểm tra lại.",
        codes::USER_NOT_FOUND => "Không tìm thấy người dùng trong tổ chức.",
        codes::CONVERSATION_NOT_FOUND => "Không tìm thấy cuộc trò chuyện.",
        codes::LIMIT_REACHED => "Đã vượt quá số thành viên tối đa cho một nhóm.",
        codes::INVALID_TOKEN => "Phiên đăng nhập đã hết hạn. Vui lòng đăng nhập lại.",
        codes::NOT_FOUND => "Máy chủ không bật chế độ đăng nhập phát triển.",
        "transport_error" | "invalid_url" => {
            "Không kết nối được máy chủ VietMeet. Hãy kiểm tra mạng rồi thử lại."
        }
        _ => "Máy chủ VietMeet đang gặp lỗi. Hãy thử lại.",
    }
}

pub struct App {
    runtime: Runtime,
    v1: Arc<dyn V1Client>,
    pub config: Config,
    pub settings: Settings,
    saved: Settings,
    pub(crate) repaint: Repaint,
    inbox: mpsc::Receiver<(u64, Msg)>,
    outbox: mpsc::Sender<(u64, Msg)>,
    /// Bumped on navigation so late results from an abandoned screen are ignored.
    generation: u64,

    pub screen: Screen,
    pub busy: bool,

    pub code: String,
    pub devices: Devices,
    pub loading_devices: bool,
    pub preview: Option<VideoCapture>,
    pub camera: usize,
    pub microphone: usize,
    pub speaker: usize,
    pub joining: bool,
    pub join_error: Option<&'static str>,

    pub session: Option<Session>,
    pub participant_id: String,
    pub show_chat: bool,
    pub draft: String,
    pub ime: ImeGuard,
    /// Share picker: `None` closed, `Some(None)` still listing.
    pub picker: Option<Option<Vec<Source>>>,
    pub textures: Textures,
    last_paint: Instant,
    /// Painted frames since the instant, logged at debug level to check CPU use.
    painted: (u32, Instant),

    // M1 shell & chat state.
    pub auth: Option<AuthState>,
    pub signing_in: bool,
    pub signin_invite_code: String,
    pub signin_error: Option<&'static str>,
    pub sync: Option<SyncSession>,
    pub tab: AppTab,
    pub conv_tab: ConversationTab,
    pub list_pane_open: bool,
    pub selected_conversation: Option<String>,
    pub chat_draft: String,
    pub chat_ime: ImeGuard,
    pub search_query: String,
    pub search: SearchState,
    pub search_rect: Option<egui::Rect>,
    pub activity_filter: vietmeet_client::v1::ActivityFilter,
    pub show_account_menu: bool,
    /// The tab drawn last frame, to notice leaving Hoạt động.
    pub shown_tab: AppTab,
    /// The conversation ids as the chat list drew them last frame.
    pub chat_list_shown: Vec<String>,
    /// Where the avatar button is, so a click on it is not an outside click of its menu.
    pub account_button_rect: Option<eframe::egui::Rect>,
    pub new_chat: NewChatDialog,

    // M6 teams and channels (see teams.rs: adapter until the server routes exist).
    pub teams_api: Arc<dyn TeamsApi>,
    pub teams: TeamsState,
    // M7 posts, notes and links (see posts.rs: adapter until the server routes exist).
    pub posts_api: Arc<dyn PostsApi>,
    pub posts: PostsState,
    // M8 meetings and the Lịch tab.
    pub meetings_api: Arc<dyn MeetingsApi>,
    // M9 lobby and roles, M10 layouts (see room.rs).
    pub room: RoomState,
    /// M11: the notice everyone sees and my own recording.
    pub recording: RecordingState,
    /// M12: ringing, the current call, history and speed dial.
    pub calls: CallsState,
    pub files: crate::views::files::FilesState,
    /// Presence, status editor and the idle report (M15).
    pub presence: crate::views::presence::PresenceState,
    pub notifier: Arc<dyn crate::notify::Notifier>,
    /// Where the session secret is kept (the OS credential store).
    pub session_store: Arc<dyn crate::account::SessionStore>,
    pub account: crate::views::account::AccountState,
    pub admin: crate::views::admin::AdminState,
    pub notify_clicks: Option<std::sync::mpsc::Receiver<crate::notify::Target>>,
    /// M12: speaker choice, microphone check and the in-meeting device window.
    pub device_check: DeviceCheck,
    pub calendar: CalendarState,
    /// The signed-in meeting being joined or attended (for its link and conversation).
    pub meeting: Option<MeetingDetail>,
    /// `vietmeet://join/{code}` from the command line, opened once signed in.
    pub pending_join: Option<String>,
    /// Links forwarded by a second instance (see `single_instance`).
    pub link_inbox: Option<std::sync::mpsc::Receiver<String>>,
    pub team_dialog: TeamDialog,
    pub team_people: PeoplePicker,

    // M2 rich chat UI state.
    pub replying_to: Option<MessageQuote>,
    pub show_pins: bool,
    pub reaction_picker_for: Option<String>,
    pub mention_selection: usize,
    pub scroll_to_message: Option<String>,
    pub highlighted_message: Option<(String, Instant)>,

    // M3 offline store, drafts, edit, and version history state.
    pub local_store: Option<LocalStore>,
    pub draft_dirty_since: Option<(String, Instant)>,
    pub editing_message: Option<(String, String)>,
    pub version_history_for: Option<String>,
}

impl App {
    pub fn new(
        ctx: &egui::Context,
        config: Config,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let v1: Arc<dyn V1Client> = if config.fake {
            Arc::new(FakeV1Client::default())
        } else {
            Arc::new(
                HttpV1Client::new(&config.api_url)
                    .map_err(|_| "VIETMEET_API_URL is not a server root URL")?,
            )
        };
        let mut app = Self::with_v1_client(ctx, config, v1)?;
        // The OS starts `desktop vietmeet://join/{code}` for a deep link.
        app.pending_join = crate::meetings::deep_link_arg(std::env::args().skip(1));
        let launch = crate::account::launch_code(
            std::env::args().skip(1),
            std::env::var("FECO_LAUNCH_CODE").ok(),
        );
        app.start_account(launch);
        Ok(app)
    }

    pub fn with_v1_client(
        ctx: &egui::Context,
        config: Config,
        v1: Arc<dyn V1Client>,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let config_fake = config.fake;
        let data_dir = config.data_dir.clone();
        // Tests record notices; the real window talks to the desktop's notification service.
        let notifier: (
            Arc<dyn crate::notify::Notifier>,
            Option<std::sync::mpsc::Receiver<crate::notify::Target>>,
        ) = if cfg!(test) {
            (Arc::new(crate::notify::RecordingNotifier::default()), None)
        } else {
            let (os, clicks) = crate::notify::OsNotifier::new();
            (Arc::new(os), Some(clicks))
        };
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .enable_all()
            .build()?;
        let meetings_api: Arc<dyn MeetingsApi> = Arc::new(V1Meetings::new(v1.clone()));
        let mut settings = Settings::load(&config.data_dir);
        let saved = settings.clone();
        if let Some(name) = &config.name {
            settings.name = name.clone();
        }
        if let Some(email) = &config.email {
            settings.email = email.clone();
        }
        if config.mic_off {
            settings.mic_off = true;
        }
        fonts::install(ctx);
        let dark = config
            .dark
            .or(settings.dark)
            .unwrap_or_else(|| ctx.system_theme() == Some(egui::Theme::Dark));
        theme::apply(ctx, dark);

        let repaint_ctx = ctx.clone();
        let (outbox, inbox) = mpsc::channel();
        Ok(Self {
            runtime,
            v1: v1.clone(),
            config,
            settings,
            saved,
            // Coalesce: several video streams must not each force their own frame.
            repaint: Arc::new(move || repaint_ctx.request_repaint_after(Duration::from_millis(33))),
            inbox,
            outbox,
            generation: 0,
            screen: Screen::Start,
            busy: false,
            code: String::new(),
            devices: Devices::default(),
            loading_devices: false,
            preview: None,
            camera: 0,
            microphone: 0,
            speaker: 0,
            joining: false,
            join_error: None,
            session: None,
            participant_id: String::new(),
            show_chat: false,
            draft: String::new(),
            ime: ImeGuard::default(),
            picker: None,
            textures: Textures::default(),
            painted: (0, Instant::now()),
            last_paint: Instant::now(),
            auth: None,
            signing_in: false,
            signin_invite_code: String::new(),
            signin_error: None,
            sync: None,
            tab: AppTab::Chat,
            conv_tab: ConversationTab::Messages,
            list_pane_open: true,
            selected_conversation: None,
            chat_draft: String::new(),
            chat_ime: ImeGuard::default(),
            search_query: String::new(),
            search: SearchState::default(),
            search_rect: None,
            activity_filter: Default::default(),
            show_account_menu: false,
            shown_tab: AppTab::default(),
            chat_list_shown: Vec::new(),
            account_button_rect: None,
            new_chat: NewChatDialog::default(),
            teams_api: Arc::new(V1Teams::new(v1.clone())),
            teams: TeamsState::default(),
            posts_api: Arc::new(V1Posts::new(v1.clone())),
            posts: PostsState::default(),
            meetings_api,
            room: RoomState::default(),
            recording: RecordingState::default(),
            calls: CallsState::default(),
            files: Default::default(),
            presence: Default::default(),
            notifier: notifier.0,
            session_store: if cfg!(test) || config_fake {
                Arc::new(crate::account::MemoryStore::default())
            } else {
                Arc::new(crate::account::KeyringStore::new(&data_dir))
            },
            account: Default::default(),
            admin: Default::default(),
            notify_clicks: notifier.1,
            device_check: DeviceCheck::default(),
            calendar: CalendarState::default(),
            meeting: None,
            pending_join: None,
            link_inbox: None,
            team_dialog: TeamDialog::default(),
            team_people: PeoplePicker::default(),
            replying_to: None,
            show_pins: false,
            reaction_picker_for: None,
            mention_selection: 0,
            scroll_to_message: None,
            highlighted_message: None,
            local_store: None,
            draft_dirty_since: None,
            editing_message: None,
            version_history_for: None,
        })
    }

    pub fn sign_in(&mut self) {
        let name = self.settings.name.trim().to_owned();
        let email = self.settings.email.trim().to_owned();
        if name.is_empty() {
            self.signin_error = Some("Nhập tên hiển thị để tiếp tục.");
            return;
        }
        if !email.contains('@') || email.starts_with('@') || email.ends_with('@') {
            self.signin_error = Some("Nhập địa chỉ email hợp lệ.");
            return;
        }
        let invite_code = self.signin_invite_code.trim();
        let v1 = if invite_code.is_empty() {
            self.v1.clone()
        } else {
            let Ok(client) = HttpV1Client::new(&self.config.api_url) else {
                self.signin_error = Some("Địa chỉ máy chủ không hợp lệ.");
                return;
            };
            Arc::new(client.with_invite_code(invite_code))
        };
        self.signin_error = None;
        self.signing_in = true;
        self.spawn(async move {
            Msg::SignedIn(
                v1.dev_sign_in(DevSignIn {
                    display_name: name,
                    email,
                })
                .await,
            )
        });
    }

    pub fn sign_out(&mut self) {
        self.flush_draft_now();
        self.cancel_outgoing();
        if let Some(auth) = self.auth.take() {
            let v1 = self.v1.clone();
            self.runtime.spawn(async move {
                let _ = v1.logout(&auth.token).await;
            });
        }
        // The next start asks for sign-in; the cached data stays on the machine.
        self.session_store.clear();
        self.account.notice = None;
        self.sync = None;
        self.local_store = None;
        self.selected_conversation = None;
        self.chat_draft.clear();
        self.chat_ime.reset();
        self.draft_dirty_since = None;
        self.editing_message = None;
        self.version_history_for = None;
        self.replying_to = None;
        self.show_pins = false;
        self.reaction_picker_for = None;
        self.mention_selection = 0;
        self.scroll_to_message = None;
        self.highlighted_message = None;
        self.show_account_menu = false;
        self.chat_list_shown.clear();
        self.search_query.clear();
        self.search.reset();
        self.new_chat.reset();
        self.teams = TeamsState::default();
        self.presence = Default::default();
        self.admin = Default::default();
        self.posts = PostsState::default();
        self.calendar = CalendarState::default();
        self.meeting = None;
        self.team_dialog = TeamDialog::default();
        self.team_people = PeoplePicker::default();
        self.activity_filter = Default::default();
        self.calls = CallsState::default();
        self.signing_in = false;
        self.signin_error = None;
        self.tab = AppTab::Chat;
    }

    /// Persist the current conversation's draft immediately (used on switch, sign-out, or send).
    pub fn flush_draft_now(&mut self) {
        if let Some((conv_id, _)) = self.draft_dirty_since.take() {
            if let Some(ls) = &self.local_store {
                ls.save_draft(&conv_id, &self.chat_draft);
            }
        } else if let Some(conv_id) = &self.selected_conversation
            && let Some(ls) = &self.local_store
        {
            ls.save_draft(conv_id, &self.chat_draft);
        }
    }

    /// Persist dirty draft 500 ms after the last keystroke (design.md §3.4).
    pub fn flush_draft_if_due(&mut self) {
        if let Some((conv_id, since)) = &self.draft_dirty_since
            && since.elapsed() >= Duration::from_millis(500)
        {
            let conv_id = conv_id.clone();
            self.draft_dirty_since = None;
            if let Some(ls) = &self.local_store {
                ls.save_draft(&conv_id, &self.chat_draft);
            }
        }
    }

    /// Switch the active conversation, saving the old draft and restoring the new one.
    pub fn select_conversation(&mut self, conv_id: String) {
        if self.selected_conversation.as_deref() == Some(conv_id.as_str()) {
            return;
        }
        self.flush_draft_now();
        self.replying_to = None;
        self.reaction_picker_for = None;
        self.show_pins = false;
        self.mention_selection = 0;
        self.editing_message = None;
        self.version_history_for = None;
        self.selected_conversation = Some(conv_id.clone());
        self.chat_draft = self
            .local_store
            .as_ref()
            .and_then(|ls| ls.load_draft(&conv_id))
            .unwrap_or_default();
        self.chat_ime.reset();
        self.draft_dirty_since = None;
    }

    /// Debounced top-bar search: device results at once, server results when online.
    pub fn search_tick(&mut self, ctx: &egui::Context) {
        let query = self.search_query.trim().to_owned();
        if !search::is_searchable(&query) {
            self.search.reset();
            return;
        }
        self.search.open = true;
        let Some(changed) = self.search.changed_at else {
            return;
        };
        if self.search.searched == query {
            self.search.changed_at = None;
            return;
        }
        if changed.elapsed() < search::DEBOUNCE {
            ctx.request_repaint_after(search::DEBOUNCE);
            return;
        }
        self.search.changed_at = None;
        self.search.searched = query.clone();
        self.search.error = None;
        // Device results are cheap and are the fallback when the server cannot answer.
        let store = self.sync.as_ref().map(|s| s.snapshot());
        self.search.messages = self
            .local_store
            .as_ref()
            .map(|ls| ls.search_messages(&query, search::GROUP_LIMIT))
            .unwrap_or_default();
        self.search.people = store
            .as_ref()
            .map(|st| search::local_people(st, &query, search::GROUP_LIMIT))
            .unwrap_or_default();
        let online = store
            .as_ref()
            .is_some_and(|st| st.status == SyncStatus::Online);
        let Some(auth) = &self.auth else { return };
        if !online {
            self.search.source = search::Source::Device;
            self.search.loading = false;
            return;
        }
        self.search.source = search::Source::Online;
        self.search.loading = true;
        let v1 = self.v1.clone();
        let token = auth.token.clone();
        self.spawn(async move {
            let request = SearchQuery {
                q: query.clone(),
                limit: Some(search::GROUP_LIMIT as u32),
                ..Default::default()
            };
            Msg::SearchDone(query.clone(), v1.search(&token, request).await)
        });
    }

    /// Close the result list and clear the box (after opening a hit).
    pub fn close_search(&mut self) {
        self.search_query.clear();
        self.search.reset();
    }

    /// Open the chat of a message hit and jump to the message.
    pub fn open_message_hit(&mut self, message: &Message) {
        self.select_conversation(message.conversation_id.clone());
        self.tab = AppTab::Chat;
        self.conv_tab = ConversationTab::Messages;
        self.scroll_to_message = Some(message.id.clone());
        self.highlighted_message = Some((message.id.clone(), Instant::now()));
        self.close_search();
    }

    /// Open the 1:1 chat with `user`, creating it when none exists.
    pub fn open_person_hit(&mut self, user: User) {
        let existing = self.sync.as_ref().and_then(|s| {
            let st = s.snapshot();
            st.conversations
                .values()
                .find(|c| {
                    c.summary.kind == ConversationKind::Direct
                        && c.members.iter().any(|m| m.id == user.id)
                })
                .map(|c| c.summary.id.clone())
        });
        self.close_search();
        match existing {
            Some(id) => {
                self.select_conversation(id);
                self.tab = AppTab::Chat;
                self.conv_tab = ConversationTab::Messages;
            }
            None => {
                self.new_chat.reset();
                self.new_chat.selected = vec![user];
                self.submit_new_chat();
            }
        }
    }

    /// React to what the socket brought: a team change reloads the list, an event in the open
    /// channel reloads its posts, note and links.
    pub(crate) fn poll_sync_events(&mut self) {
        let Some(sync) = &self.sync else { return };
        let (conversations, teams) = sync.take_dirty();
        if teams && self.teams.loaded {
            self.reload_teams();
        }
        for id in conversations {
            self.posts.mark_dirty(&id);
        }
    }

    /// Reload teams and channels (first visit to Nhóm, and after every change).
    pub fn reload_teams(&mut self) {
        self.teams_mutate(|_, _| async { Ok(None) });
    }

    /// Run a Teams change, then reload the list. `op` returns the team (and channel) to select.
    pub fn teams_mutate<Fut>(
        &mut self,
        op: impl FnOnce(Arc<dyn TeamsApi>, String) -> Fut + Send + 'static,
    ) where
        Fut: Future<Output = Result<Option<(String, Option<String>)>, ApiError>> + Send + 'static,
    {
        let Some(auth) = &self.auth else { return };
        self.teams.loading = true;
        self.team_dialog.busy = true;
        let api = self.teams_api.clone();
        let token = auth.token.clone();
        self.spawn(async move {
            let (op_error, select) = match op(api.clone(), token.clone()).await {
                Ok(select) => (None, select),
                Err(e) => (Some(e), None),
            };
            let loaded = teams::load_all(&*api, &token).await;
            Msg::TeamsDone(op_error, select, loaded)
        });
    }

    fn apply_teams_done(
        &mut self,
        op_error: Option<ApiError>,
        select: Option<(String, Option<String>)>,
        loaded: Result<Vec<(Team, Vec<Channel>)>, ApiError>,
    ) {
        self.teams.loading = false;
        self.team_dialog.busy = false;
        match loaded {
            Ok(list) => {
                self.teams.apply(list);
                self.teams.error = None;
            }
            Err(e) => {
                self.teams.loaded = true;
                self.teams.error = Some(teams::error_text(&e));
            }
        }
        match op_error {
            Some(e) => self.team_dialog.error = Some(teams::error_text(&e)),
            None => {
                self.team_dialog.close();
                if let Some((team_id, channel_id)) = select {
                    self.teams.expanded.insert(team_id.clone());
                    if let Some(channel_id) = channel_id {
                        self.select_channel(&team_id, &channel_id);
                    }
                }
            }
        }
    }

    /// Open a channel in the content pane (its conversation is the chat view).
    pub fn select_channel(&mut self, team_id: &str, channel_id: &str) {
        self.teams.members_of = None;
        self.teams.selected = Some((team_id.to_owned(), channel_id.to_owned()));
        let known = self
            .sync
            .as_ref()
            .is_some_and(|s| s.snapshot().conversations.contains_key(channel_id));
        if known {
            self.select_conversation(channel_id.to_owned());
            self.conv_tab = ConversationTab::Messages;
        }
    }

    pub fn search_team_people(&mut self, query: String) {
        let Some(auth) = &self.auth else { return };
        self.team_people.loading = true;
        let v1 = self.v1.clone();
        let token = auth.token.clone();
        self.spawn(async move {
            let res = v1.users(&token, &query, Some(50)).await;
            Msg::TeamPeople(query, res)
        });
    }

    pub fn open_new_chat(&mut self) {
        self.new_chat.reset();
        self.new_chat.open = true;
    }

    pub fn search_directory(&mut self, query: String) {
        let Some(auth) = &self.auth else { return };
        self.new_chat.loading = true;
        let v1 = self.v1.clone();
        let token = auth.token.clone();
        self.spawn(async move {
            let res = v1.users(&token, &query, Some(50)).await;
            Msg::DirectoryUsers(query, res)
        });
    }

    pub fn submit_new_chat(&mut self) {
        let Some(auth) = &self.auth else { return };
        if self.new_chat.selected.is_empty() || self.new_chat.creating {
            return;
        }
        self.new_chat.creating = true;
        self.new_chat.error = None;
        let member_ids: Vec<String> = self
            .new_chat
            .selected
            .iter()
            .map(|u| u.id.clone())
            .collect();
        let (kind, title) = if member_ids.len() == 1 {
            (ConversationKind::Direct, None)
        } else {
            let t = self.new_chat.group_title.trim();
            (
                ConversationKind::Group,
                if t.is_empty() {
                    None
                } else {
                    Some(t.to_owned())
                },
            )
        };
        let v1 = self.v1.clone();
        let token = auth.token.clone();
        self.spawn(async move {
            Msg::ConversationCreated(
                v1.create_conversation(
                    &token,
                    CreateConversation {
                        kind,
                        member_ids,
                        title,
                    },
                )
                .await,
            )
        });
    }

    pub fn set_dark(&mut self, ctx: &egui::Context, dark: bool) {
        self.settings.dark = Some(dark);
        theme::apply(ctx, dark);
    }

    /// Run `work` on the runtime and deliver its result back to the UI.
    /// What a worker thread needs to hand a message back to the window.
    pub(crate) fn channel(&self) -> (mpsc::Sender<(u64, Msg)>, Repaint, u64) {
        (self.outbox.clone(), self.repaint.clone(), self.generation)
    }

    pub(crate) fn spawn(&self, work: impl Future<Output = Msg> + Send + 'static) {
        let (outbox, repaint, generation) =
            (self.outbox.clone(), self.repaint.clone(), self.generation);
        self.runtime.spawn(async move {
            let msg = work.await;
            let _ = outbox.send((generation, msg));
            repaint();
        });
    }

    pub(crate) fn enter_prejoin(&mut self, code: String) {
        self.code = code;
        self.screen = Screen::PreJoin;
        self.join_error = None;
        self.load_devices();
        self.check_recording();
    }

    pub fn load_devices(&mut self) {
        self.preview = None;
        if self.config.synthetic || self.config.fake {
            self.update_preview();
            return;
        }
        self.devices = Devices::default();
        self.loading_devices = true;
        let (outbox, repaint, generation) =
            (self.outbox.clone(), self.repaint.clone(), self.generation);
        std::thread::spawn(move || {
            let cameras = list_cameras();
            let audio = PlatformAudio::new()
                .map_err(|e| log::warn!("audio devices unavailable: {e}"))
                .ok();
            let devices = devices::list(cameras, audio);
            let _ = outbox.send((generation, Msg::Devices(devices)));
            repaint();
        });
    }

    pub fn has_camera(&self) -> bool {
        self.config.synthetic || self.config.fake || !self.devices.cameras.is_empty()
    }

    pub fn preview_failed(&self) -> bool {
        self.preview.as_ref().and_then(|p| p.error()).is_some()
    }

    /// A camera that is present and could be opened.
    pub fn camera_usable(&self) -> bool {
        self.has_camera() && !self.preview_failed()
    }

    pub fn has_microphone(&self) -> bool {
        self.config.synthetic || self.config.fake || !self.devices.microphones.is_empty()
    }

    pub(crate) fn camera_choice(&self) -> Option<CameraChoice> {
        if self.config.synthetic || self.config.fake {
            // Different colours for instances on one machine.
            return Some(CameraChoice::Synthetic(std::process::id()));
        }
        self.devices
            .cameras
            .get(self.camera)
            .map(|(_, index)| CameraChoice::Device(index.clone()))
    }

    /// Start or stop the preview to match the camera switch and selection.
    pub fn update_preview(&mut self) {
        self.preview = None;
        // A call connects without a preview.
        if self.screen == Screen::PreJoin
            && !self.settings.camera_off
            && self.calls.current.is_none()
        {
            let repaint = self.repaint.clone();
            self.preview = self
                .camera_choice()
                .map(|choice| VideoCapture::start(choice, repaint));
        }
    }

    pub fn join(&mut self) {
        let Some(auth) = &self.auth else { return };
        let (v1, token, code) = (self.v1.clone(), auth.token.clone(), self.code.clone());
        self.joining = true;
        self.join_error = None;
        self.room = RoomState::default();
        self.spawn(async move { Msg::Joined(room::join(&*v1, &token, &code).await) });
    }

    pub(crate) fn v1_client(&self) -> Arc<dyn V1Client> {
        self.v1.clone()
    }

    pub(crate) fn runtime(&self) -> &Runtime {
        &self.runtime
    }

    pub(crate) fn token(&self) -> String {
        self.auth
            .as_ref()
            .map(|a| a.token.clone())
            .unwrap_or_default()
    }

    /// My role in the open meeting, once the participant list is loaded.
    pub fn my_role(&self) -> Option<Role> {
        let user = &self.auth.as_ref()?.user.id;
        room::me(&self.room.participants, user).map(|p| p.role)
    }

    pub(crate) fn connect(&mut self, joined: Joined) {
        let audio = if self.config.synthetic || self.config.fake {
            Audio::Synthetic(std::process::id())
        } else {
            match &self.devices.audio {
                Some(audio) => Audio::Platform {
                    audio: audio.clone(),
                    microphone: self
                        .devices
                        .microphones
                        .get(self.microphone)
                        .map(|(_, id)| id.clone()),
                    microphone_name: self.microphone_name(),
                    speaker: self.speaker_id(),
                },
                None => Audio::None,
            }
        };
        // The pre-join meter must release the microphone first.
        self.device_check.stop_meter();
        // A call is answered with or without video, whatever the last meeting used.
        let camera_wanted = self
            .calls
            .current
            .as_ref()
            .map_or(!self.settings.camera_off, |call| call.video);
        let setup = Setup {
            url: joined.livekit_url,
            token: joined.livekit_token,
            mic_on: !self.settings.mic_off && self.has_microphone() && !self.device_check.blocked,
            cam_on: camera_wanted && self.camera_usable(),
            noise_suppression: !self.settings.noise_suppression_off,
            camera: self.camera_choice(),
            audio,
            bus: self.recording.bus.clone(),
        };
        self.participant_id = joined.participant_id.clone();
        self.session = Some(Session::start(
            self.runtime.handle(),
            setup,
            self.repaint.clone(),
        ));
    }

    /// Close media and chat and release every device.
    pub fn leave(&mut self) {
        // The file is finished before anything else; the server drops the notice on leave.
        self.finish_recording(None);
        self.recording.reset_meeting();
        if let Some(session) = self.session.take() {
            session.send(Command::Leave);
        }
        self.device_check.reset();
        if let Some(current) = self.calls.current.take() {
            self.hang_up(current.call.id);
            self.tab = AppTab::Calls;
        } else if self.auth.is_some() && matches!(self.screen, Screen::Meeting | Screen::PreJoin) {
            let (v1, token, code) = (self.v1.clone(), self.token(), self.code.clone());
            self.runtime.spawn(async move {
                if let Err(e) = v1.leave_meeting(&token, &code).await {
                    log::warn!("could not leave the meeting: {}", e.code);
                }
            });
        }
        self.room = RoomState::default();
        self.preview = None;
        self.devices = Devices::default();
        self.textures.clear();
        self.picker = None;
        self.show_chat = false;
        self.draft.clear();
        self.ime.reset();
        self.joining = false;
        self.join_error = None;
        // The code typed in Lịch was used up by this meeting.
        self.calendar.join_input.clear();
        self.generation += 1;
        self.busy = false;
        self.meeting = None;
        self.screen = Screen::Start;
    }

    /// Join again with the same code and device choices after a lost connection.
    pub fn rejoin(&mut self) {
        self.session = None;
        self.picker = None;
        self.textures.clear();
        if self.calls.current.is_some() {
            self.retry_call();
            return;
        }
        self.stop_recording(None);
        self.screen = Screen::PreJoin;
        self.update_preview();
        self.join();
    }

    pub fn share_clicked(&mut self) {
        let Some(session) = &self.session else { return };
        if session.view().sharing {
            session.send(Command::StopShare);
        } else if screen::uses_system_picker() {
            session.send(Command::Share(ShareTarget::System));
        } else {
            self.picker = Some(None);
            self.list_sources();
        }
    }

    fn list_sources(&self) {
        let (outbox, repaint, generation) =
            (self.outbox.clone(), self.repaint.clone(), self.generation);
        std::thread::spawn(move || {
            let _ = outbox.send((generation, Msg::Sources(screen::list_sources())));
            repaint();
        });
    }

    #[cfg(test)]
    pub(crate) fn v1_for_test(&self) -> Arc<dyn V1Client> {
        self.v1.clone()
    }

    #[cfg(test)]
    pub(crate) fn drive_for_test(&mut self) {
        self.receive();
        self.apply_meeting_events();
        let focused = self.presence.focused;
        self.presence_step(Instant::now(), focused, false);
        self.follow_session();
        self.watch_recorder();
        self.flush_draft_if_due();
    }

    fn receive(&mut self) {
        while let Ok((generation, msg)) = self.inbox.try_recv() {
            // A call outlives the screen it was placed from; its handler checks what still applies.
            if generation != self.generation && !matches!(msg, Msg::Calls(_)) {
                continue;
            }
            match msg {
                Msg::Found(result) => {
                    self.busy = false;
                    match result {
                        Ok(meeting) if meeting.cancelled => {
                            self.calendar.join_error = Some("Cuộc họp đã bị hủy.");
                        }
                        Ok(meeting) => self.join_meeting(meeting),
                        Err(e) => self.calendar.join_error = Some(meetings::error_text(&e)),
                    }
                }
                Msg::Joined(result) if self.screen == Screen::PreJoin => match result {
                    Ok(JoinOutcome::Admitted(joined)) => self.connect(joined),
                    Ok(JoinOutcome::Lobby { participant_id }) => {
                        self.joining = false;
                        self.room.waiting = Some(participant_id);
                        self.room.waiting_connects = self.socket_connects();
                    }
                    Err(e) => {
                        self.joining = false;
                        self.join_error = Some(room::error_text(&e));
                    }
                },
                Msg::Joined(_) => {}
                Msg::LobbyStatus(result) => self.apply_lobby_status(result),
                Msg::RoomPolled(result) => {
                    self.room.polling = false;
                    self.apply_room_snapshot(result);
                }
                Msg::RoomActed(error, result) => {
                    self.room.polling = false;
                    if let Some(e) = error {
                        self.room.error = Some(room::error_text(&e));
                    }
                    self.apply_room_snapshot(result);
                }
                Msg::Attendance(result) => self.apply_attendance(result),
                Msg::Devices(devices) => {
                    self.loading_devices = false;
                    self.devices = devices;
                    let settings = &self.settings;
                    self.camera = self
                        .devices
                        .cameras
                        .iter()
                        .position(|(name, _)| Some(name) == settings.camera.as_ref())
                        .unwrap_or(0);
                    self.microphone = self
                        .devices
                        .microphones
                        .iter()
                        .position(|(name, _)| Some(name) == settings.microphone.as_ref())
                        .unwrap_or(0);
                    self.speaker = 0;
                    self.select_saved_speaker();
                    self.update_preview();
                    self.connect_call();
                }
                Msg::DeviceList(devices) => self.apply_device_list(devices),
                Msg::Calls(msg) => self.apply_call_msg(msg),
                Msg::Files(msg) => self.apply_files_msg(msg),
                Msg::Presence(msg) => self.apply_presence_msg(msg),
                Msg::Sources(sources) => {
                    if let Some(picker) = &mut self.picker {
                        *picker = Some(sources);
                    }
                }
                Msg::SignedIn(result) => self.apply_signed_in(result),
                Msg::Account(msg) => self.apply_account_msg(msg),
                Msg::Admin(msg) => self.apply_admin_msg(msg),
                Msg::DirectoryUsers(query, result) => {
                    if self.new_chat.open && self.new_chat.query == query {
                        self.new_chat.loading = false;
                        match result {
                            Ok(users) => self.new_chat.results = users,
                            Err(e) => self.new_chat.error = Some(v1_error_text(&e)),
                        }
                    }
                }
                Msg::SearchDone(query, result) => {
                    if self.search.searched == query {
                        self.search.loading = false;
                        match result {
                            Ok(results) => self.search.apply_online(results),
                            // Keep the device results and say so.
                            Err(_) => self.search.source = search::Source::Device,
                        }
                    }
                }
                Msg::TeamPeople(query, result) => {
                    if self.team_people.last_queried.as_deref() == Some(query.as_str()) {
                        self.team_people.loading = false;
                        if let Ok(users) = result {
                            self.team_people.results = users;
                        }
                    }
                }
                Msg::CalendarDone(op, result, list) => self.apply_calendar_done(op, result, list),
                Msg::ChannelDone(channel, op, op_error, data) => {
                    self.apply_channel_done(channel, op, op_error, data);
                }
                Msg::TeamsDone(op_error, select, loaded) => {
                    self.apply_teams_done(op_error, select, loaded);
                }
                Msg::Record(msg) => self.apply_record_msg(msg),
                Msg::ConversationCreated(result) => {
                    self.new_chat.creating = false;
                    match result {
                        Ok(conv) => {
                            let id = conv.summary.id.clone();
                            if let Some(sync) = &self.sync {
                                sync.register_conversation(conv);
                            }
                            self.select_conversation(id);
                            self.tab = AppTab::Chat;
                            self.conv_tab = ConversationTab::Messages;
                            self.new_chat.reset();
                        }
                        Err(e) => {
                            self.new_chat.error = Some(v1_error_text(&e));
                        }
                    }
                }
            }
        }
    }

    fn apply_lobby_status(&mut self, result: Result<LobbyStatus, ApiError>) {
        self.room.lobby_checking = false;
        if self.room.waiting.is_none() || self.screen != Screen::PreJoin {
            return;
        }
        match result {
            Ok(LobbyStatus::Waiting) => {}
            Ok(LobbyStatus::Admitted(joined)) => {
                self.room.waiting = None;
                self.joining = true;
                self.connect(joined);
            }
            Ok(LobbyStatus::Denied) => {
                self.room.waiting = None;
                self.room.denied = true;
            }
            Err(e) => {
                self.room.waiting = None;
                self.join_error = Some(room::error_text(&e));
            }
        }
    }

    /// Leave the lobby screen and go back to the start.
    pub fn cancel_wait(&mut self) {
        self.leave();
    }

    pub(crate) fn apply_room_snapshot(&mut self, result: Result<RoomSnapshot, ApiError>) {
        match result {
            Ok(snapshot) => {
                self.room.participants = snapshot.participants;
                self.after_room_change();
            }
            // The server no longer counts me in: removed, or the meeting was cancelled.
            Err(e)
                if e.code == codes::FORBIDDEN
                    && self.screen == Screen::Meeting
                    && self.my_role().is_some() =>
            {
                self.leave_with_notice(room::error_text(&room::removed_error()));
            }
            // Keep what is shown; the next reload tries again.
            Err(_) => {}
        }
    }

    /// React to my own row: leave when removed, stop sharing when demoted.
    fn after_room_change(&mut self) {
        let Some(role) = self.my_role() else { return };
        if self.recording.active.is_some() && !role.can_record() {
            self.stop_recording(Some("Vai trò mới của bạn không được ghi hình."));
        }
        let removed = self.auth.as_ref().is_some_and(|a| {
            self.room
                .participants
                .iter()
                .any(|p| p.user.id == a.user.id && p.state == room::ParticipantState::Removed)
        });
        if removed && self.screen == Screen::Meeting {
            self.leave_with_notice(room::error_text(&room::removed_error()));
            return;
        }
        // Demoted while sharing: the share ends (the server also revokes the grant).
        if !role.can_share()
            && let Some(session) = &self.session
            && session.view().sharing
        {
            session.send(Command::StopShare);
        }
    }

    /// Leave the meeting and say why on the Lịch tab.
    fn leave_with_notice(&mut self, notice: &'static str) {
        self.leave();
        self.tab = AppTab::Calendar;
        self.calendar.join_error = Some(notice);
    }

    fn socket_connects(&self) -> u64 {
        self.sync.as_ref().map_or(0, |s| s.snapshot().connects)
    }

    /// Apply the meeting events the socket brought.
    pub(crate) fn apply_meeting_events(&mut self) {
        let Some(sync) = &self.sync else { return };
        for event in sync.take_meeting_events() {
            match event {
                ServerEvent::MeetingUpdated { meeting } => {
                    let meeting = MeetingDetail::from(*meeting);
                    let open = self
                        .meeting
                        .as_ref()
                        .is_some_and(|m| m.code == meeting.code);
                    if open && meeting.cancelled && self.screen != Screen::Start {
                        self.leave_with_notice("Cuộc họp đã bị hủy.");
                    } else if open {
                        self.meeting = Some(meeting);
                    }
                    if self.calendar.loaded && !self.calendar.loading {
                        self.reload_calendar();
                    }
                }
                ServerEvent::LobbyChanged { code, waiting }
                    if code == self.code && self.screen == Screen::Meeting =>
                {
                    self.room
                        .participants
                        .retain(|p| p.state != room::ParticipantState::Waiting);
                    self.room
                        .participants
                        .extend(waiting.into_iter().map(Into::into));
                }
                ServerEvent::ParticipantChanged { code, participant }
                    if code == self.code && self.screen == Screen::Meeting =>
                {
                    let row = room::RoomParticipant::from(participant);
                    self.room.participants.retain(|p| p.id != row.id);
                    self.room.participants.push(row);
                    self.after_room_change();
                    // Only people in the meeting or its lobby are listed.
                    self.room.participants.retain(|p| {
                        matches!(
                            p.state,
                            room::ParticipantState::Admitted | room::ParticipantState::Waiting
                        )
                    });
                    // Fetch the list again: it keeps the server's order.
                    self.room.last_poll = None;
                }
                // My own reaction is already on screen.
                ServerEvent::MeetingReaction {
                    code,
                    participant_id,
                    emoji,
                } if code == self.code
                    && self.screen == Screen::Meeting
                    && participant_id != self.participant_id =>
                {
                    let name = self
                        .room
                        .participants
                        .iter()
                        .find(|p| p.id == participant_id)
                        .map(|p| p.user.display_name.clone())
                        .unwrap_or_default();
                    self.float_reaction(emoji, name);
                }
                ServerEvent::CallRinging { call } => {
                    if call.caller.id != self.me_user_id() {
                        let focused = self.presence.focused;
                        self.notify_call(&call.caller.display_name, &call.id, focused);
                    }
                    self.apply_call(call);
                }
                ServerEvent::CallUpdated { call } => {
                    self.apply_call(call);
                }
                ServerEvent::RecordingChanged { code, by } if code == self.code => {
                    self.apply_recording_by(by);
                }
                ServerEvent::LobbyDecision {
                    code,
                    admitted,
                    joined,
                } if code == self.code && self.room.waiting.is_some() => {
                    match (admitted, joined) {
                        (true, Some(joined)) => {
                            self.apply_lobby_status(Ok(LobbyStatus::Admitted(joined)));
                        }
                        // Admitted without credentials: ask for them.
                        (true, None) => self.room.waiting_connects = 0,
                        (false, _) => self.apply_lobby_status(Ok(LobbyStatus::Denied)),
                    }
                }
                _ => {}
            }
        }
    }

    /// Reload the room every [`room::POLL_EVERY`]; ask for the lobby answer again when the
    /// socket reconnected and the decision may be lost.
    pub(crate) fn room_tick(&mut self, ctx: &egui::Context) {
        let due = self
            .room
            .last_poll
            .is_none_or(|at| at.elapsed() >= room::POLL_EVERY);
        // A call has no participant list, lobby or recording.
        if self.calls.current.is_some() {
            return;
        }
        // The pre-join notice must be right before anyone enters.
        if self.screen == Screen::PreJoin && self.auth.is_some() {
            ctx.request_repaint_after(room::POLL_EVERY);
            if self
                .recording
                .checked_at
                .is_none_or(|at| at.elapsed() >= room::POLL_EVERY)
            {
                self.check_recording();
            }
        }
        match self.screen {
            Screen::PreJoin if self.room.waiting.is_some() => {
                ctx.request_repaint_after(room::POLL_EVERY);
                let connects = self.socket_connects();
                if connects != self.room.waiting_connects && !self.room.lobby_checking {
                    self.room.lobby_checking = true;
                    self.room.waiting_connects = connects;
                    let (v1, token, code) = (self.v1.clone(), self.token(), self.code.clone());
                    self.spawn(async move {
                        Msg::LobbyStatus(room::join(&*v1, &token, &code).await.map(|outcome| {
                            match outcome {
                                JoinOutcome::Admitted(joined) => LobbyStatus::Admitted(joined),
                                JoinOutcome::Lobby { .. } => LobbyStatus::Waiting,
                            }
                        }))
                    });
                }
            }
            Screen::Meeting if self.auth.is_some() => {
                self.room.expire(Instant::now());
                ctx.request_repaint_after(if self.room.floating.is_empty() {
                    room::POLL_EVERY
                } else {
                    Duration::from_millis(50)
                });
                if due && !self.room.polling {
                    self.room.polling = true;
                    self.room.last_poll = Some(Instant::now());
                    // A reconnect may have lost `recording_changed`.
                    self.check_recording();
                    let (v1, token, code) = (self.v1.clone(), self.token(), self.code.clone());
                    self.spawn(async move {
                        Msg::RoomPolled(room::snapshot(&*v1, &token, &code).await)
                    });
                }
            }
            _ => {}
        }
    }

    /// Run a room change, then reload the room.
    pub(crate) fn room_act<Fut>(
        &mut self,
        op: impl FnOnce(Arc<dyn V1Client>, String, String) -> Fut + Send + 'static,
    ) where
        Fut: Future<Output = Result<(), ApiError>> + Send + 'static,
    {
        self.room.error = None;
        self.room.polling = true;
        let (v1, token, code) = (self.v1.clone(), self.token(), self.code.clone());
        self.spawn(async move {
            let error = op(v1.clone(), token.clone(), code.clone()).await.err();
            Msg::RoomActed(error, room::snapshot(&*v1, &token, &code).await)
        });
    }

    pub fn admit(&mut self, participant_id: String) {
        self.room_act(move |v1, t, c| async move {
            v1.admit_participant(&t, &c, &participant_id)
                .await
                .map(drop)
        });
    }

    pub fn deny(&mut self, participant_id: String) {
        self.room_act(move |v1, t, c| async move {
            v1.deny_participant(&t, &c, &participant_id).await.map(drop)
        });
    }

    pub fn change_role(&mut self, participant_id: String, role: Role) {
        self.room_act(move |v1, t, c| async move {
            v1.set_participant_role(&t, &c, &participant_id, role.into())
                .await
                .map(drop)
        });
    }

    pub fn remove_participant(&mut self, participant_id: String) {
        self.room_act(move |v1, t, c| async move {
            v1.remove_participant(&t, &c, &participant_id).await
        });
    }

    pub fn set_hand(&mut self, raised: bool) {
        self.room_act(move |v1, t, c| async move { v1.set_hand(&t, &c, raised).await.map(drop) });
    }

    pub fn lower_hand(&mut self, participant_id: String) {
        self.room_act(move |v1, t, c| async move {
            v1.lower_hand(&t, &c, &participant_id).await.map(drop)
        });
    }

    /// Show my reaction at once and tell the server (5 a second at most).
    pub fn send_reaction(&mut self, emoji: &str) {
        if !room::may_send_reaction(&mut self.room.recent_sends, Instant::now()) {
            return;
        }
        let name = self.settings.name.trim().to_owned();
        self.float_reaction(emoji.to_owned(), name);
        let emoji = emoji.to_owned();
        self.room_act(
            move |v1, t, c| async move { v1.send_meeting_reaction(&t, &c, &emoji).await },
        );
    }

    fn float_reaction(&mut self, emoji: String, name: String) {
        self.room.floating.push(Floating {
            emoji,
            name,
            at: Instant::now(),
            lane: (self.room.floating.len() % 7) as f32 / 7.0,
        });
    }

    pub fn export_attendance(&mut self) {
        if self.room.exporting {
            return;
        }
        self.room.exporting = true;
        self.room.export_note = None;
        self.room.error = None;
        let (v1, token, code) = (self.v1.clone(), self.token(), self.code.clone());
        self.spawn(async move { Msg::Attendance(v1.attendance_csv(&token, &code).await) });
    }

    fn apply_attendance(&mut self, result: Result<Vec<u8>, ApiError>) {
        self.room.exporting = false;
        let csv = match result {
            Ok(csv) => csv,
            Err(e) => {
                self.room.error = Some(room::error_text(&e));
                return;
            }
        };
        let dir = self.config.data_dir.join("exports");
        let path = dir.join(format!("diem-danh-{}.csv", self.code));
        match std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&path, csv)) {
            Ok(()) => {
                self.room.export_note = Some(format!("Đã lưu bảng điểm danh: {}", path.display()));
            }
            Err(e) => {
                log::warn!("could not save the attendance file: {e}");
                self.room.error = Some("Không lưu được tệp điểm danh.");
            }
        }
    }

    /// Move between pre-join and meeting as the media connection changes.
    fn follow_session(&mut self) {
        if self.screen != Screen::PreJoin {
            return;
        }
        let Some(session) = &self.session else { return };
        match session.view().status {
            Status::Connected => {
                self.preview = None;
                self.textures.clear();
                self.joining = false;
                self.screen = Screen::Meeting;
            }
            Status::Failed => {
                self.session = None;
                self.joining = false;
                self.join_error = Some(
                    "Không kết nối được máy chủ âm thanh và hình ảnh. Mã phòng và thiết bị đã chọn được giữ nguyên.",
                );
            }
            _ => {}
        }
    }
}

impl eframe::App for App {
    // Nothing here schedules frames on a timer: capture threads, the session and
    // chat ask for a repaint when what is on screen changes.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.receive();
        self.apply_meeting_events();
        self.follow_session();
        self.room_tick(ctx);
        self.recording_tick(ctx);
        self.calls_tick(ctx);
        self.device_tick(ctx);
        self.presence_tick(ctx);
        self.flush_draft_if_due();
        if self.settings != self.saved {
            self.saved = self.settings.clone();
            self.settings.save(&self.config.data_dir);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if let Some(wait) = FRAME_TIME.checked_sub(self.last_paint.elapsed()) {
            std::thread::sleep(wait);
        }
        self.last_paint = Instant::now();
        self.painted.0 += 1;
        if self.painted.1.elapsed() >= Duration::from_secs(10) {
            let seconds = self.painted.1.elapsed().as_secs_f32();
            log::debug!("painted {:.1} frames/s", self.painted.0 as f32 / seconds);
            self.painted = (0, Instant::now());
        }
        match self.screen {
            Screen::Start => {
                if self.auth.is_none() {
                    self.signin_screen(ui);
                } else {
                    self.shell_screen(ui);
                }
            }
            Screen::PreJoin if self.room.waiting.is_some() || self.room.denied => {
                self.lobby_wait_screen(ui);
            }
            Screen::PreJoin => self.prejoin_screen(ui),
            Screen::Meeting => self.meeting_screen(ui),
        }
        self.recording_windows(ui);
        self.device_window(ui);
        self.call_windows(ui);
    }

    fn on_exit(&mut self) {
        self.finish_recording(None);
        // A call I am in or still ringing must not outlive the window.
        let call = self
            .calls
            .current
            .take()
            .map(|c| c.call.id)
            .or_else(|| self.calls.outgoing.take().map(|c| c.id));
        let in_meeting = self.session.take().map(|session| session.leave_and_wait());
        if call.is_some() || in_meeting.is_some() {
            // Otherwise the others keep seeing me in the participant list.
            let (v1, token, code) = (self.v1.clone(), self.token(), self.code.clone());
            let leave = async move {
                tokio::time::timeout(Duration::from_secs(3), async {
                    match call {
                        Some(id) => v1.end_call(&token, &id).await,
                        None => v1.leave_meeting(&token, &code).await,
                    }
                })
                .await
            };
            let _ = self.runtime.block_on(leave);
        }
    }
}

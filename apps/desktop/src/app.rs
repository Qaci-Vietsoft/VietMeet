//! Screen state and the transitions between start, pre-join and meeting.
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use eframe::egui;
use livekit::{PlatformAudio, RecordingDeviceId};
use nokhwa::utils::CameraIndex;
use tokio::runtime::Runtime;
use vietmeet_client::{
    ApiError, FakeClient, HttpMeetingClient, JoinRequest, Joined, Meeting, MeetingClient,
};

use crate::chat::{ChatSession, ImeGuard};
use crate::config::{AutoJoin, Config, Settings};
use crate::media::{
    screen::{self, ShareTarget, Source},
    session::{Audio, Command, Repaint, Session, Setup, Status},
    video::{CameraChoice, VideoCapture, list_cameras},
};
use crate::widgets::Textures;
use crate::{fonts, theme};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Screen {
    Start,
    PreJoin,
    Meeting,
}

/// Shortest time between two painted frames (about 30 per second), whatever asks
/// for them: video streams, pointer movement or chat.
const FRAME_TIME: Duration = Duration::from_millis(33);

/// Results of work done off the UI thread.
enum Msg {
    Room(Result<Meeting, ApiError>),
    Joined(Result<Joined, ApiError>),
    Devices(Devices),
    Sources(Vec<Source>),
}

#[derive(Default)]
pub struct Devices {
    pub cameras: Vec<(String, CameraIndex)>,
    pub microphones: Vec<(String, RecordingDeviceId)>,
    /// Keeps the audio module alive; also plays the other participants.
    pub audio: Option<PlatformAudio>,
}

pub fn error_text(error: &ApiError) -> &'static str {
    match error.code.as_str() {
        "room_not_found" => "Không tìm thấy phòng",
        "invalid_request" => "Thông tin không hợp lệ. Hãy kiểm tra tên hiển thị.",
        "transport_error" | "invalid_url" => {
            "Không kết nối được máy chủ VietMeet. Hãy kiểm tra mạng rồi thử lại."
        }
        _ => "Máy chủ VietMeet đang gặp lỗi. Hãy thử lại.",
    }
}

pub struct App {
    runtime: Runtime,
    client: Arc<dyn MeetingClient>,
    pub config: Config,
    pub settings: Settings,
    saved: Settings,
    repaint: Repaint,
    inbox: mpsc::Receiver<(u64, Msg)>,
    outbox: mpsc::Sender<(u64, Msg)>,
    /// Bumped on navigation so late results from an abandoned screen are ignored.
    generation: u64,

    pub screen: Screen,
    pub busy: bool,
    pub code_input: String,
    pub code_error: Option<&'static str>,
    pub start_error: Option<&'static str>,

    pub code: String,
    pub devices: Devices,
    pub loading_devices: bool,
    pub preview: Option<VideoCapture>,
    pub camera: usize,
    pub microphone: usize,
    pub joining: bool,
    pub join_error: Option<&'static str>,

    pub session: Option<Session>,
    pub chat: Option<ChatSession>,
    pub participant_id: String,
    pub show_chat: bool,
    pub read_messages: usize,
    pub draft: String,
    pub ime: ImeGuard,
    /// Share picker: `None` closed, `Some(None)` still listing.
    pub picker: Option<Option<Vec<Source>>>,
    pub textures: Textures,
    autojoin: AutoJoin,
    last_paint: Instant,
    /// Painted frames since the instant, logged at debug level to check CPU use.
    painted: (u32, Instant),
}

impl App {
    pub fn new(
        ctx: &egui::Context,
        config: Config,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .enable_all()
            .build()?;
        let client: Arc<dyn MeetingClient> = if config.fake {
            Arc::new(FakeClient)
        } else {
            Arc::new(
                HttpMeetingClient::new(&config.api_url)
                    .map_err(|_| "VIETMEET_API_URL is not a server root URL")?,
            )
        };
        let mut settings = Settings::load(&config.data_dir);
        let saved = settings.clone();
        if let Some(name) = &config.name {
            settings.name = name.clone();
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
            client,
            code_input: config.room.clone().unwrap_or_default(),
            autojoin: config.autojoin,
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
            code_error: None,
            start_error: None,
            code: String::new(),
            devices: Devices::default(),
            loading_devices: false,
            preview: None,
            camera: 0,
            microphone: 0,
            joining: false,
            join_error: None,
            session: None,
            chat: None,
            participant_id: String::new(),
            show_chat: false,
            read_messages: 0,
            draft: String::new(),
            ime: ImeGuard::default(),
            picker: None,
            textures: Textures::default(),
            painted: (0, Instant::now()),
            last_paint: Instant::now(),
        })
    }

    pub fn set_dark(&mut self, ctx: &egui::Context, dark: bool) {
        self.settings.dark = Some(dark);
        theme::apply(ctx, dark);
    }

    /// Run `work` on the runtime and deliver its result back to the UI.
    fn spawn(&self, work: impl Future<Output = Msg> + Send + 'static) {
        let (outbox, repaint, generation) =
            (self.outbox.clone(), self.repaint.clone(), self.generation);
        self.runtime.spawn(async move {
            let msg = work.await;
            let _ = outbox.send((generation, msg));
            repaint();
        });
    }

    pub fn create_room(&mut self) {
        if !self.check_name() {
            return;
        }
        self.busy = true;
        let client = self.client.clone();
        self.spawn(async move { Msg::Room(client.create().await) });
    }

    pub fn find_room(&mut self) {
        if !self.check_name() {
            return;
        }
        let code = self.code_input.trim().to_lowercase();
        if code.is_empty() {
            self.code_error = Some("Nhập mã phòng");
            return;
        }
        // The fake fixture and real codes share this path; anything odd is unknown.
        if !code.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            self.code_error = Some("Không tìm thấy phòng");
            return;
        }
        self.busy = true;
        let client = self.client.clone();
        self.spawn(async move { Msg::Room(client.get(&code).await) });
    }

    fn check_name(&mut self) -> bool {
        self.start_error = None;
        self.code_error = None;
        if self.settings.name.trim().is_empty() {
            self.start_error = Some("Nhập tên hiển thị để tiếp tục.");
            return false;
        }
        true
    }

    fn enter_prejoin(&mut self, code: String) {
        self.code = code;
        self.screen = Screen::PreJoin;
        self.join_error = None;
        self.load_devices();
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
            let microphones = audio
                .iter()
                .flat_map(|a| a.recording_devices())
                .map(|d| (d.name, d.id))
                .collect();
            let devices = Devices {
                cameras,
                microphones,
                audio,
            };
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

    fn camera_choice(&self) -> Option<CameraChoice> {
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
        if self.screen == Screen::PreJoin && !self.settings.camera_off {
            let repaint = self.repaint.clone();
            self.preview = self
                .camera_choice()
                .map(|choice| VideoCapture::start(choice, repaint));
        }
    }

    pub fn join(&mut self) {
        self.joining = true;
        self.join_error = None;
        let client = self.client.clone();
        let code = self.code.clone();
        let request = JoinRequest {
            display_name: self.settings.name.trim().to_owned(),
        };
        self.spawn(async move { Msg::Joined(client.join(&code, request).await) });
    }

    fn connect(&mut self, joined: Joined) {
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
                },
                None => Audio::None,
            }
        };
        let setup = Setup {
            url: joined.livekit_url,
            token: joined.livekit_token,
            mic_on: !self.settings.mic_off && self.has_microphone(),
            cam_on: !self.settings.camera_off && self.camera_usable(),
            camera: self.camera_choice(),
            audio,
        };
        self.participant_id = joined.participant_id.clone();
        self.session = Some(Session::start(
            self.runtime.handle(),
            setup,
            self.repaint.clone(),
        ));
        // Chat starts once media is up; keep its credentials until then.
        self.chat = Some(ChatSession::start(
            self.runtime.handle(),
            self.client.clone(),
            self.code.clone(),
            joined.chat_token,
            joined.participant_id,
            self.repaint.clone(),
        ));
    }

    /// Close media and chat and release every device.
    pub fn leave(&mut self) {
        if let Some(session) = self.session.take() {
            session.send(Command::Leave);
        }
        self.chat = None;
        self.preview = None;
        self.devices = Devices::default();
        self.textures.clear();
        self.picker = None;
        self.show_chat = false;
        self.read_messages = 0;
        self.draft.clear();
        self.ime.reset();
        self.joining = false;
        self.join_error = None;
        self.generation += 1;
        self.busy = false;
        self.screen = Screen::Start;
    }

    /// Join again with the same code and device choices after a lost connection.
    pub fn rejoin(&mut self) {
        self.session = None;
        self.chat = None;
        self.picker = None;
        self.textures.clear();
        self.read_messages = 0;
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

    fn receive(&mut self) {
        while let Ok((generation, msg)) = self.inbox.try_recv() {
            if generation != self.generation {
                continue;
            }
            match msg {
                Msg::Room(result) => {
                    self.busy = false;
                    match result {
                        Ok(meeting) => self.enter_prejoin(meeting.code),
                        Err(e) if e.code == "room_not_found" => {
                            self.code_error = Some(error_text(&e));
                        }
                        Err(e) => self.start_error = Some(error_text(&e)),
                    }
                }
                Msg::Joined(result) if self.screen == Screen::PreJoin => match result {
                    Ok(joined) => self.connect(joined),
                    Err(e) => {
                        self.joining = false;
                        self.join_error = Some(error_text(&e));
                    }
                },
                Msg::Joined(_) => {}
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
                    self.update_preview();
                }
                Msg::Sources(sources) => {
                    if let Some(picker) = &mut self.picker {
                        *picker = Some(sources);
                    }
                }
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
                self.chat = None;
                self.joining = false;
                self.join_error = Some(
                    "Không kết nối được máy chủ âm thanh và hình ảnh. Mã phòng và thiết bị đã chọn được giữ nguyên.",
                );
            }
            _ => {}
        }
    }

    fn drive_autojoin(&mut self) {
        if self.autojoin == AutoJoin::Off {
            return;
        }
        match self.screen {
            Screen::Start if !self.busy => {
                if self.start_error.is_some() || self.code_error.is_some() {
                    self.autojoin = AutoJoin::Off;
                } else {
                    self.find_room();
                }
            }
            Screen::PreJoin if !self.loading_devices => {
                let wanted = std::mem::take(&mut self.autojoin);
                if wanted == AutoJoin::Join {
                    self.join();
                }
            }
            _ => {}
        }
    }
}

impl eframe::App for App {
    // Nothing here schedules frames on a timer: capture threads, the session and
    // chat ask for a repaint when what is on screen changes.
    fn logic(&mut self, _ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.receive();
        self.follow_session();
        self.drive_autojoin();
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
            Screen::Start => self.start_screen(ui),
            Screen::PreJoin => self.prejoin_screen(ui),
            Screen::Meeting => self.meeting_screen(ui),
        }
    }

    fn on_exit(&mut self) {
        if let Some(session) = self.session.take() {
            session.leave_and_wait();
        }
    }
}

//! Devices (M12): the check before joining (microphone level, speaker test) and switching
//! microphone, speaker and camera or noise suppression while in a meeting.
use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering},
};
use std::time::{Duration, Instant};

use eframe::egui::{self, Align2, Sense, Ui, vec2};
use livekit::{PlatformAudio, PlayoutDeviceId};
use nokhwa::utils::CameraIndex;

use crate::app::{App, Devices, Msg, Screen};
use crate::media::{
    audio_io::{self, Capture},
    session::Command,
    video::list_cameras,
};
use crate::theme::{Tokens, ds};
use crate::views::prejoin::device_picker;
use crate::widgets::{Tone, banner, secondary_button};

/// How often the device lists are read again while they are on screen.
const LIST_EVERY: Duration = Duration::from_secs(3);
const BLOCKED: &str = "VietMeet không mở được mic. Hãy cho phép ứng dụng dùng mic trong cài đặt \
     quyền riêng tư của hệ điều hành rồi chọn \"Thử lại mic\". Bạn vẫn có thể tham gia với mic tắt.";

#[derive(Default)]
pub struct DeviceCheck {
    /// The pre-join microphone meter.
    meter: Option<Capture>,
    /// Peak level of the last frame, as `f32` bits.
    level: Arc<AtomicU32>,
    /// The operating system refused the microphone.
    pub blocked: bool,
    /// The in-meeting device window.
    pub open: bool,
    listed_at: Option<Instant>,
    listing: bool,
    /// Speaker tests asked for (test runs open no device).
    pub chimes: u32,
}

impl DeviceCheck {
    pub(crate) fn stop_meter(&mut self) {
        self.meter = None;
        self.level.store(0, Ordering::Relaxed);
    }

    /// Back to the state of a new pre-join screen.
    pub(crate) fn reset(&mut self) {
        self.stop_meter();
        self.blocked = false;
        self.open = false;
        self.listed_at = None;
        // A listing still under way belongs to the screen being left and is dropped.
        self.listing = false;
    }
}

/// The devices of this machine.
pub(crate) fn list(cameras: Vec<(String, CameraIndex)>, audio: Option<PlatformAudio>) -> Devices {
    let microphones = audio
        .iter()
        .flat_map(|a| a.recording_devices())
        .map(|d| (d.name, d.id))
        .collect();
    let speakers = audio
        .iter()
        .flat_map(|a| a.playout_devices())
        .map(|d| (d.name, d.id))
        .collect();
    Devices {
        cameras,
        microphones,
        speakers,
        audio,
    }
}

impl App {
    fn test_media(&self) -> bool {
        self.config.synthetic || self.config.fake
    }

    pub(crate) fn speaker_id(&self) -> Option<PlayoutDeviceId> {
        self.devices
            .speakers
            .get(self.speaker)
            .map(|(_, id)| id.clone())
    }

    /// The name our own playback opens: a PulseAudio name on Linux, a device name elsewhere.
    pub(crate) fn speaker_name(&self) -> Option<String> {
        self.devices.speakers.get(self.speaker).map(|(name, id)| {
            if cfg!(target_os = "linux") {
                id.as_str().to_owned()
            } else {
                name.clone()
            }
        })
    }

    /// The same for the microphone.
    pub(crate) fn microphone_name(&self) -> Option<String> {
        self.devices
            .microphones
            .get(self.microphone)
            .map(|(name, id)| {
                if cfg!(target_os = "linux") {
                    id.as_str().to_owned()
                } else {
                    name.clone()
                }
            })
    }

    pub(crate) fn select_saved_speaker(&mut self) {
        let saved = self.settings.speaker.as_ref();
        self.speaker = self
            .devices
            .speakers
            .iter()
            .position(|(name, _)| Some(name) == saved)
            .unwrap_or(0);
    }

    fn command_session(&self, command: Command) {
        if let Some(session) = &self.session {
            session.send(command);
        }
    }

    fn send_microphone(&mut self) {
        let Some((_, id)) = self.devices.microphones.get(self.microphone) else {
            return;
        };
        let id = id.clone();
        let name = self.microphone_name();
        self.command_session(Command::SelectMicrophone(id, name));
        // A running recording has its own capture: move it too.
        if self.recording.mic.take().is_some() {
            self.open_recording_mic();
        }
    }

    pub fn choose_microphone(&mut self, index: usize) {
        let Some((name, _)) = self.devices.microphones.get(index) else {
            return;
        };
        self.settings.microphone = Some(name.clone());
        self.microphone = index;
        self.device_check.stop_meter();
        self.device_check.blocked = false;
        self.send_microphone();
    }

    pub fn choose_speaker(&mut self, index: usize) {
        let Some((name, id)) = self.devices.speakers.get(index) else {
            return;
        };
        self.settings.speaker = Some(name.clone());
        let id = id.clone();
        self.speaker = index;
        self.command_session(Command::SelectSpeaker(id));
    }

    pub fn choose_camera(&mut self, index: usize) {
        let Some((name, _)) = self.devices.cameras.get(index) else {
            return;
        };
        self.settings.camera = Some(name.clone());
        self.camera = index;
        if self.session.is_some() {
            if let Some(choice) = self.camera_choice() {
                self.command_session(Command::SelectCamera(choice));
            }
        } else {
            self.update_preview();
        }
    }

    pub fn set_noise_suppression(&mut self, on: bool) {
        self.settings.noise_suppression_off = !on;
        self.command_session(Command::NoiseSuppression(on));
    }

    pub fn test_speaker(&mut self) {
        self.device_check.chimes += 1;
        if !self.test_media() {
            audio_io::play(self.speaker_name(), audio_io::chime());
        }
    }

    /// Microphone level for the meter, 0..=1.
    pub(crate) fn mic_level(&self) -> f32 {
        if self.test_media() {
            return if self.settings.mic_off { 0.0 } else { 0.4 };
        }
        f32::from_bits(self.device_check.level.load(Ordering::Relaxed))
    }

    /// Keep the meter running on the pre-join screen and the device lists current.
    pub(crate) fn device_tick(&mut self, ctx: &egui::Context) {
        let prejoin = self.screen == Screen::PreJoin && self.calls.current.is_none();
        let meter_wanted = prejoin
            && !self.joining
            && self.room.waiting.is_none()
            && !self.room.denied
            && !self.loading_devices
            && self.session.is_none()
            && !self.test_media()
            && self.has_microphone();
        if !meter_wanted {
            self.device_check.stop_meter();
        } else if self.device_check.meter.is_none() && !self.device_check.blocked {
            let level = self.device_check.level.clone();
            match Capture::start(self.microphone_name(), move |frame| {
                level.store(audio_io::level(frame).to_bits(), Ordering::Relaxed);
            }) {
                Ok(meter) => self.device_check.meter = Some(meter),
                Err(e) => {
                    log::warn!("could not open the microphone: {e}");
                    self.device_check.blocked = true;
                }
            }
        }
        if self.device_check.meter.is_some() {
            ctx.request_repaint_after(Duration::from_millis(66));
        }
        self.follow_recording_mic();

        if !(prejoin || self.device_check.open) || self.test_media() || self.loading_devices {
            return;
        }
        ctx.request_repaint_after(LIST_EVERY);
        let now = Instant::now();
        let listed = *self.device_check.listed_at.get_or_insert(now);
        if self.device_check.listing || now.duration_since(listed) < LIST_EVERY {
            return;
        }
        self.device_check.listed_at = Some(now);
        self.device_check.listing = true;
        let audio = self.devices.audio.clone();
        self.spawn(async move {
            let devices = tokio::task::spawn_blocking(move || {
                let mut devices = list(list_cameras(), audio);
                devices.audio = None;
                devices
            })
            .await
            .unwrap_or_default();
            Msg::DeviceList(devices)
        });
    }

    /// With noise suppression off the meeting's own capture feeds the recording; otherwise the
    /// recording opens the microphone itself.
    fn follow_recording_mic(&mut self) {
        if self.recording.active.is_none() {
            return;
        }
        let own = self.recording.bus.own_capture.load(Ordering::Relaxed);
        if own && self.recording.mic.is_some() {
            self.recording.mic = None;
            self.recording.mic_from_session = true;
        } else if !own && self.recording.mic_from_session {
            self.recording.mic_from_session = false;
            self.open_recording_mic();
        }
    }

    /// New device lists: keep the chosen devices, fall back when one is gone.
    pub(crate) fn apply_device_list(&mut self, listed: Devices) {
        self.device_check.listing = false;
        let name = |list: &[(String, _)], index: usize| list.get(index).map(|d| d.0.clone());
        let camera = name(&self.devices.cameras, self.camera);
        let microphone = self
            .devices
            .microphones
            .get(self.microphone)
            .map(|d| d.0.clone());
        let speaker = self.devices.speakers.get(self.speaker).map(|d| d.0.clone());
        self.devices.cameras = listed.cameras;
        self.devices.microphones = listed.microphones;
        self.devices.speakers = listed.speakers;
        let found = self
            .devices
            .cameras
            .iter()
            .position(|d| Some(&d.0) == camera.as_ref());
        self.camera = found.unwrap_or(0);
        let found = self
            .devices
            .microphones
            .iter()
            .position(|d| Some(&d.0) == microphone.as_ref());
        self.microphone = found.unwrap_or(0);
        if microphone.is_some() && found.is_none() {
            // Unplugged: carry on with another one.
            self.device_check.stop_meter();
            self.send_microphone();
        }
        let found = self
            .devices
            .speakers
            .iter()
            .position(|d| Some(&d.0) == speaker.as_ref());
        self.speaker = found.unwrap_or(0);
        if speaker.is_some()
            && found.is_none()
            && let Some(id) = self.speaker_id()
        {
            self.command_session(Command::SelectSpeaker(id));
        }
    }

    /// Speaker choice, speaker test, level meter and noise suppression of the pre-join screen.
    pub(crate) fn prejoin_audio_check(&mut self, ui: &mut Ui) {
        let synthetic = self.test_media();
        let names: Vec<String> = self.devices.speakers.iter().map(|d| d.0.clone()).collect();
        if let Some(index) = device_picker(
            ui,
            "Loa",
            &names,
            self.speaker,
            synthetic.then_some("Loa thử (giả lập)"),
            "Loa mặc định",
        ) {
            self.choose_speaker(index);
        }
        let width = ui.available_width();
        if secondary_button(ui, "Thử loa", width).clicked() {
            self.test_speaker();
        }
        if self.device_check.blocked {
            banner(ui, Tone::Warn, BLOCKED);
            if secondary_button(ui, "Thử lại mic", width).clicked() {
                self.device_check.blocked = false;
            }
        } else if self.has_microphone() {
            level_bar(ui, self.mic_level());
        }
        self.noise_checkbox(ui);
    }

    fn noise_checkbox(&mut self, ui: &mut Ui) {
        let mut on = !self.settings.noise_suppression_off;
        if ui.checkbox(&mut on, "Khử tiếng ồn").changed() {
            self.set_noise_suppression(on);
        }
    }

    /// The device window of a meeting or call.
    pub(crate) fn device_window(&mut self, ui: &mut Ui) {
        if !self.device_check.open || self.screen != Screen::Meeting {
            return;
        }
        let synthetic = self.test_media();
        let mut close = false;
        egui::Window::new("Thiết bị")
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -96.0))
            .show(ui.ctx(), |ui| {
                ui.set_width(300.0);
                let microphones: Vec<String> = self
                    .devices
                    .microphones
                    .iter()
                    .map(|d| d.0.clone())
                    .collect();
                if let Some(index) = device_picker(
                    ui,
                    "Mic",
                    &microphones,
                    self.microphone,
                    synthetic.then_some("Âm thử (giả lập)"),
                    "Không tìm thấy mic",
                ) {
                    self.choose_microphone(index);
                }
                let speakers: Vec<String> =
                    self.devices.speakers.iter().map(|d| d.0.clone()).collect();
                if let Some(index) = device_picker(
                    ui,
                    "Loa",
                    &speakers,
                    self.speaker,
                    synthetic.then_some("Loa thử (giả lập)"),
                    "Loa mặc định",
                ) {
                    self.choose_speaker(index);
                }
                let cameras: Vec<String> =
                    self.devices.cameras.iter().map(|d| d.0.clone()).collect();
                if let Some(index) = device_picker(
                    ui,
                    "Camera",
                    &cameras,
                    self.camera,
                    synthetic.then_some("Hình thử (giả lập)"),
                    "Không tìm thấy camera",
                ) {
                    self.choose_camera(index);
                }
                self.noise_checkbox(ui);
                ui.add_space(ds::GAP_COMPACT);
                if secondary_button(ui, "Thử loa", 300.0).clicked() {
                    self.test_speaker();
                }
                close = secondary_button(ui, "Đóng thiết bị", 300.0).clicked();
            });
        if close {
            self.device_check.open = false;
        }
    }
}

/// A thin bar that follows the voice.
fn level_bar(ui: &mut Ui, level: f32) {
    let t = Tokens::of(ui);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 8.0), Sense::hover());
    let percent = (level * 100.0).round();
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::Role::ProgressIndicator,
            true,
            format!("Mức âm mic {percent}%"),
        )
    });
    ui.painter().rect_filled(rect, ds::RADIUS_SM, t.muted_bg);
    let mut filled = rect;
    filled.set_width(rect.width() * level.clamp(0.0, 1.0));
    ui.painter().rect_filled(filled, ds::RADIUS_SM, t.ok_fg);
}

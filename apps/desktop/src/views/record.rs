//! Local meeting recording (M11): the notice everyone sees, start and stop for those allowed,
//! the folder choice, capture of the stage and the saved file.
use std::path::{Path, PathBuf};
use std::sync::{Arc, atomic::Ordering};
use std::time::{Duration, Instant};

use eframe::egui::{self, Rect, RichText, Ui};
use vietmeet_client::ApiError;
use vietmeet_client::v1::{UserRef, codes};

use crate::app::{App, Msg, Screen};
use crate::config::default_recording_folder;
use crate::fonts::font_bold;
use crate::icons::Icon;
use crate::media::{audio_io::Capture, session::Status};
use crate::recording::{AudioBus, FPS, Picture, Recorder};
use crate::theme::{Tokens, ds};
use crate::widgets::{Tone, ToolStyle, banner, primary_button, secondary_button, tool_button};

const BETWEEN_PICTURES: Duration = Duration::from_millis(1000 / FPS as u64);

pub enum RecordMsg {
    /// The notice as the server had it when asked at the instant.
    Status(Instant, Result<Option<UserRef>, ApiError>),
    /// The server's answer to "I am about to record into this folder".
    Started(PathBuf, Result<(), ApiError>),
}

#[derive(Default)]
pub struct RecordingState {
    /// Who is recording, as the server says.
    pub by: Option<UserRef>,
    /// My own recording.
    pub active: Option<Recorder>,
    pub starting: bool,
    /// The folder choice is open.
    pub choosing: bool,
    pub folder: String,
    /// The organisation's policy refused: the button stays off with this reason.
    pub blocked: Option<&'static str>,
    /// What went wrong, or why the recording ended.
    pub note: Option<String>,
    /// The finished file, offered for opening.
    pub saved: Option<PathBuf>,
    /// The part of the window that is recorded.
    pub stage: Option<Rect>,
    pub bus: Arc<AudioBus>,
    /// The recording takes my voice from the meeting's own capture.
    pub mic_from_session: bool,
    pub checked_at: Option<Instant>,
    /// When the server accepted my recording: older answers about the notice are stale.
    confirmed: Option<Instant>,
    pub(crate) mic: Option<Capture>,
    shot_at: Option<Instant>,
}

impl RecordingState {
    /// Forget what belongs to the meeting that was left; the saved file stays on offer.
    pub(crate) fn reset_meeting(&mut self) {
        let saved = self.saved.take();
        let note = self.note.take();
        *self = Self {
            saved,
            note,
            ..Default::default()
        };
    }
}

/// The banner text (spec: Recording notice).
pub fn notice_text(name: &str) -> String {
    format!("{name} đang ghi hình cuộc họp")
}

fn start_error_text(error: &ApiError) -> &'static str {
    match error.code.as_str() {
        codes::RECORDING_DISABLED => "Tổ chức của bạn không cho phép ghi hình.",
        codes::RECORDING_ACTIVE => "Đã có người khác đang ghi hình cuộc họp.",
        codes::FORBIDDEN => "Chỉ người tổ chức hoặc người trình bày được ghi hình.",
        "transport_error" | "invalid_url" => {
            "Không kết nối được máy chủ VietMeet. Hãy kiểm tra mạng rồi thử lại."
        }
        _ => "Không bắt đầu ghi hình được. Hãy thử lại.",
    }
}

/// Create the folder and check a file can be made in it, before anyone is told of a recording.
fn check_folder(folder: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    let probe = folder.join(format!(".vietmeet-{}", uuid::Uuid::new_v4()));
    std::fs::File::create(&probe)?;
    std::fs::remove_file(probe)
}

/// Open a file or folder with the desktop's own application.
pub(crate) fn open_path(path: &Path) {
    let program = if cfg!(target_os = "windows") {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    match std::process::Command::new(program).arg(path).spawn() {
        // Collect the exit status so no zombie stays behind.
        Ok(mut child) => {
            std::thread::spawn(move || child.wait());
        }
        Err(e) => log::warn!("could not open the recording: {e}"),
    }
}

/// The pixels of `area` (in points) of a window screenshot.
fn crop(image: &egui::ColorImage, area: Rect, pixels_per_point: f32) -> Option<Picture> {
    let [width, height] = image.size;
    let pixel = |v: f32, max: usize| ((v * pixels_per_point).round().max(0.0) as usize).min(max);
    let (left, right) = (pixel(area.left(), width), pixel(area.right(), width));
    let (top, bottom) = (pixel(area.top(), height), pixel(area.bottom(), height));
    if right <= left || bottom <= top {
        return None;
    }
    let raw = image.as_raw();
    let rgba = (top..bottom)
        .flat_map(|row| &raw[(row * width + left) * 4..(row * width + right) * 4])
        .copied()
        .collect();
    Some(Picture {
        width: (right - left) as u32,
        height: (bottom - top) as u32,
        rgba,
    })
}

impl App {
    /// Ask the server who is recording (it is part of the meeting's details).
    pub(crate) fn check_recording(&mut self) {
        if self.auth.is_none() || self.code.is_empty() {
            return;
        }
        self.recording.checked_at = Some(Instant::now());
        let (api, token, code) = (self.meetings_api.clone(), self.token(), self.code.clone());
        let asked = Instant::now();
        self.spawn(async move {
            let by = api.get(&token, &code).await.map(|m| m.recording_by);
            Msg::Record(RecordMsg::Status(asked, by))
        });
    }

    /// Take the server's word on who records. My recording never runs without the notice.
    pub(crate) fn apply_recording_by(&mut self, by: Option<UserRef>) {
        let me = self.auth.as_ref().map(|a| a.user.id.clone());
        let mine = by.as_ref().is_some_and(|u| Some(&u.id) == me.as_ref());
        self.recording.by = by;
        if self.recording.active.is_some() && !mine {
            self.finish_recording(Some("Thông báo ghi hình đã bị gỡ nên VietMeet dừng ghi."));
        }
    }

    pub(crate) fn apply_record_msg(&mut self, msg: RecordMsg) {
        match msg {
            RecordMsg::Status(asked, result) => {
                let stale = self.recording.confirmed.is_some_and(|at| asked < at);
                if let Ok(by) = result
                    && !stale
                    && !self.recording.starting
                {
                    self.apply_recording_by(by);
                }
            }
            RecordMsg::Started(folder, result) => {
                self.recording.starting = false;
                if let Err(e) = result {
                    let text = start_error_text(&e);
                    if e.code == codes::RECORDING_DISABLED {
                        self.recording.blocked = Some(text);
                    }
                    self.recording.note = Some(text.to_owned());
                    return;
                }
                self.begin_recording(&folder);
            }
        }
    }

    /// The server shows the notice; now record.
    fn begin_recording(&mut self, folder: &Path) {
        self.recording.confirmed = Some(Instant::now());
        let mixer = self.recording.bus.mix.clone();
        match Recorder::start(folder, &self.code, mixer) {
            Ok(recorder) => {
                self.recording.active = Some(recorder);
                self.recording.by = self.auth.as_ref().map(|a| UserRef {
                    id: a.user.id.clone(),
                    display_name: a.user.display_name.clone(),
                });
                self.recording.bus.recording.store(true, Ordering::Relaxed);
                self.open_recording_mic();
            }
            Err(e) => {
                log::warn!("could not start recording: {e}");
                self.recording.note = Some("Không tạo được tệp ghi hình.".into());
                self.announce_stopped();
            }
        }
    }

    /// WebRTC keeps the device audio to itself, so the recording opens the microphone too.
    pub(crate) fn open_recording_mic(&mut self) {
        if self.config.synthetic || self.config.fake {
            return;
        }
        // With noise suppression off the meeting's capture already feeds the recording.
        if self.recording.bus.own_capture.load(Ordering::Relaxed) {
            self.recording.mic_from_session = true;
            return;
        }
        let device = self.microphone_name();
        let bus = self.recording.bus.clone();
        match Capture::start(device, move |frame| bus.mic(frame)) {
            Ok(mic) => self.recording.mic = Some(mic),
            Err(e) => {
                log::warn!("could not record the microphone: {e}");
                self.recording.note =
                    Some("Không mở được mic để ghi: bản ghi sẽ không có tiếng của bạn.".into());
            }
        }
    }

    /// Ask the server to show the notice, then record into the chosen folder.
    pub fn start_recording(&mut self) {
        if self.recording.starting || self.recording.active.is_some() {
            return;
        }
        let folder = PathBuf::from(self.recording.folder.trim());
        if self.recording.folder.trim().is_empty() || check_folder(&folder).is_err() {
            self.recording.note = Some("Không ghi được vào thư mục này.".into());
            return;
        }
        self.settings.recording_folder = Some(folder.display().to_string());
        self.recording.choosing = false;
        self.recording.starting = true;
        self.recording.note = None;
        self.recording.saved = None;
        let (v1, token, code) = (self.v1_client(), self.token(), self.code.clone());
        self.spawn(async move {
            let result = v1.set_recording(&token, &code, true).await;
            Msg::Record(RecordMsg::Started(folder, result))
        });
    }

    /// Stop and keep the file, without touching the notice.
    pub(crate) fn finish_recording(&mut self, why: Option<&str>) -> bool {
        let Some(recorder) = self.recording.active.take() else {
            return false;
        };
        self.recording.mic = None;
        self.recording.bus.recording.store(false, Ordering::Relaxed);
        let path = recorder.path.clone();
        let failure = recorder.stop();
        self.recording.note = failure.map(|f| f.text()).or(why.map(str::to_owned));
        self.recording.saved = Some(path);
        true
    }

    fn announce_stopped(&mut self) {
        self.recording.by = None;
        let (v1, token, code) = (self.v1_client(), self.token(), self.code.clone());
        self.runtime().spawn(async move {
            if let Err(e) = v1.set_recording(&token, &code, false).await {
                log::warn!("could not remove the recording notice: {}", e.code);
            }
        });
    }

    /// Stop my recording and remove the notice.
    pub fn stop_recording(&mut self, why: Option<&str>) {
        if self.finish_recording(why) {
            self.announce_stopped();
        }
    }

    /// Stop when the file cannot be written any more or the meeting is gone.
    pub(crate) fn watch_recorder(&mut self) {
        let Some(recorder) = &self.recording.active else {
            return;
        };
        let failed = recorder.failure().is_some();
        let lost = self
            .session
            .as_ref()
            .is_none_or(|s| matches!(s.view().status, Status::Failed | Status::Closed));
        if failed {
            self.stop_recording(None);
        } else if lost && self.screen == Screen::Meeting {
            self.stop_recording(Some("Mất kết nối cuộc họp nên VietMeet dừng ghi."));
        }
    }

    /// Feed the recorder with pictures of the stage.
    pub(crate) fn recording_tick(&mut self, ctx: &egui::Context) {
        self.watch_recorder();
        let Some(recorder) = &self.recording.active else {
            return;
        };
        // A dialog over the stage (such as the list of my windows) is not recorded.
        let covered = self.picker.is_some() || self.recording.choosing;
        if covered || self.screen != Screen::Meeting {
            return;
        }
        let Some(stage) = self.recording.stage else {
            return;
        };
        if self
            .recording
            .shot_at
            .is_none_or(|at| at.elapsed() >= BETWEEN_PICTURES)
        {
            self.recording.shot_at = Some(Instant::now());
            let (feed, scale) = (recorder.feed(), ctx.pixels_per_point());
            // Asking also makes a hidden or minimised window paint, so the video keeps moving.
            ctx.request_screenshot(move |image| {
                if let Some(picture) = crop(&image, stage, scale) {
                    feed.picture(picture);
                }
            });
        }
        ctx.request_repaint_after(BETWEEN_PICTURES);
    }

    /// The red banner: every participant sees who records.
    pub(crate) fn recording_banner(&mut self, ui: &mut Ui) {
        if let Some(by) = &self.recording.by {
            banner(ui, Tone::Error, &notice_text(&by.display_name));
        }
        if self.screen == Screen::Meeting
            && self.recording.active.is_none()
            && let Some(note) = &self.recording.note
            && self.recording.saved.is_none()
        {
            banner(ui, Tone::Warn, note);
        }
        if self.recording.active.is_some()
            && let Some(note) = &self.recording.note
        {
            banner(ui, Tone::Warn, note);
        }
    }

    /// Why the record button is off for me, if it is.
    fn record_block(&self) -> Option<&'static str> {
        if self.recording.active.is_some() {
            return None;
        }
        if let Some(reason) = self.recording.blocked {
            return Some(reason);
        }
        if !self.my_role().is_some_and(crate::room::Role::can_record) {
            return Some("Chỉ người tổ chức hoặc người trình bày được ghi hình.");
        }
        self.recording
            .by
            .is_some()
            .then_some("Đã có người khác đang ghi hình cuộc họp.")
    }

    pub(crate) fn record_button(&mut self, ui: &mut Ui, connected: bool, compact: bool) {
        let block = self.record_block();
        let recording = self.recording.active.is_some();
        let enabled = recording || (connected && block.is_none() && !self.recording.starting);
        ui.add_enabled_ui(enabled, |ui| {
            let (hint, style) = if recording {
                ("Dừng ghi hình", ToolStyle::Danger)
            } else {
                (block.unwrap_or("Ghi hình"), ToolStyle::Normal)
            };
            if tool_button(ui, Icon::Record, "Ghi hình", hint, style, compact).clicked() {
                if recording {
                    self.stop_recording(None);
                } else {
                    self.open_record_dialog();
                }
            }
        });
    }

    pub fn open_record_dialog(&mut self) {
        self.recording.folder = self
            .settings
            .recording_folder
            .clone()
            .unwrap_or_else(|| default_recording_folder().display().to_string());
        self.recording.note = None;
        self.recording.saved = None;
        self.recording.choosing = true;
    }

    /// The folder choice before recording, and the saved file after it.
    pub(crate) fn recording_windows(&mut self, ui: &mut Ui) {
        if self.recording.choosing {
            self.folder_dialog(ui);
        }
        if let Some(path) = self.recording.saved.clone() {
            self.saved_dialog(ui, &path);
        }
    }

    fn folder_dialog(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        let width = (ui.ctx().content_rect().width() - 80.0).min(460.0);
        let frame = egui::Frame::popup(ui.style()).inner_margin(ds::PAD_COMPACT as i8);
        let response = egui::Modal::new(egui::Id::unique("record_folder"))
            .frame(frame)
            .show(ui.ctx(), |ui| {
                ui.set_width(width);
                ui.label(
                    RichText::new("Ghi hình cuộc họp")
                        .font(font_bold(ds::TEXT_H3))
                        .color(t.heading),
                );
                ui.label("Bản ghi được lưu trên máy này. Mọi người sẽ thấy thông báo đang ghi.");
                let label = ui.label("Thư mục lưu");
                ui.add(
                    egui::TextEdit::singleline(&mut self.recording.folder)
                        .desired_width(f32::INFINITY),
                )
                .labelled_by(label.id);
                if let Some(note) = &self.recording.note {
                    banner(ui, Tone::Error, note);
                }
                if primary_button(ui, "Bắt đầu ghi hình", width).clicked() {
                    self.start_recording();
                }
                if secondary_button(ui, "Huỷ", width).clicked() {
                    self.recording.choosing = false;
                    self.recording.note = None;
                }
            });
        if response.should_close() {
            self.recording.choosing = false;
        }
    }

    fn saved_dialog(&mut self, ui: &mut Ui, path: &Path) {
        let t = Tokens::of(ui);
        let width = 320.0;
        egui::Window::new("Bản ghi đã lưu")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-16.0, -96.0))
            .show(ui.ctx(), |ui| {
                ui.set_width(width);
                if let Some(note) = &self.recording.note {
                    banner(ui, Tone::Warn, note);
                }
                ui.add(
                    egui::Label::new(RichText::new(path.display().to_string()).color(t.fg)).wrap(),
                );
                if primary_button(ui, "Mở bản ghi", width).clicked() {
                    open_path(path);
                }
                if secondary_button(ui, "Mở thư mục", width).clicked()
                    && let Some(folder) = path.parent()
                {
                    open_path(folder);
                }
                if secondary_button(ui, "Đóng", width).clicked() {
                    self.recording.saved = None;
                    self.recording.note = None;
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screenshot_is_cropped_to_the_stage() {
        let mut image = egui::ColorImage::filled([8, 6], egui::Color32::BLACK);
        image.pixels[2 * 8 + 2] = egui::Color32::WHITE;
        // Points at 2x: the area starts at pixel (2, 2).
        let area = Rect::from_min_max(egui::pos2(1.0, 1.0), egui::pos2(3.0, 2.5));
        let picture = crop(&image, area, 2.0).unwrap();
        assert_eq!((picture.width, picture.height), (4, 3));
        assert_eq!(&picture.rgba[..8], [255, 255, 255, 255, 0, 0, 0, 255]);
        assert_eq!(picture.rgba.len(), 4 * 3 * 4);
        assert!(crop(&image, Rect::NOTHING, 2.0).is_none());
    }

    #[test]
    fn the_notice_names_the_recorder() {
        assert_eq!(notice_text("Hà"), "Hà đang ghi hình cuộc họp");
    }
}

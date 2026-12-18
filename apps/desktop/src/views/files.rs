//! Files (M13): attach files to a message, receive and save them, and the "Tệp" tab of chats
//! and channels. Upload goes begin → PUT → complete (design.md §3.11), then a message with the
//! attachments is sent; the message reaches everybody, including this window, through the socket.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
use std::time::{Duration, Instant};

use chrono::DateTime;
use eframe::egui::{self, Align, Layout, RichText, Ui};
use sha2::{Digest, Sha256};
use vietmeet_client::v1::Progress;
use vietmeet_client::v1::{
    Attachment, AttachmentRef, BeginFileUpload, FileSummary, MAX_FILE_ATTACHMENTS, Message,
    SendMessage, codes,
};
use vietmeet_client::{ApiError, V1Client};

use crate::app::{App, Msg};
use crate::fonts::{font_bold, font_medium};
use crate::icons::Icon;
use crate::meetings::display_offset;
use crate::theme::{Tokens, ds};
use crate::views::shell::empty_state;
use crate::widgets::{Tone, banner, primary_button, secondary_button};

/// The per-file limit of the server (design.md §3.11); checked here first so a big file is not
/// read or sent at all.
pub const MAX_FILE_BYTES: u64 = 25_000_000;
/// The list is read again after this long, in case a socket event was missed.
const RELOAD_EVERY: Duration = Duration::from_secs(15);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StagedState {
    Uploading,
    Ready { file_id: String, version: u32 },
    Failed(String),
}

/// A file picked for a message and on its way to the server.
#[derive(Clone, Debug)]
pub struct Staged {
    pub id: u64,
    pub name: String,
    pub size: u64,
    pub state: StagedState,
    /// The "Tệp" tab sends it as soon as it is uploaded.
    pub auto_send: bool,
    /// Where it came from, for "Thử lại".
    pub path: PathBuf,
    /// Bytes sent so far.
    pub sent: Arc<AtomicU64>,
}

#[derive(Default)]
pub struct FileList {
    pub files: Vec<FileSummary>,
    loaded_seq: Option<u64>,
    loaded_at: Option<Instant>,
    loading: bool,
    pub failed: bool,
}

pub enum FilesMsg {
    Listed(String, Option<u64>, Result<Vec<FileSummary>, ApiError>),
    /// Conversation, staged id, and the file id and version or the error text.
    Uploaded(String, u64, Result<(String, u32), String>),
    Posted(String, Vec<Staged>, Box<Result<Message, ApiError>>),
    /// `file_id:version` and where it was saved, or the error text.
    Saved(String, Result<PathBuf, String>),
    /// Files chosen in the system dialog (none when it was cancelled).
    Picked(String, Vec<PathBuf>, bool, bool),
    /// Versions and comments of a file (M14).
    Detail(
        String,
        Result<Vec<vietmeet_client::v1::FileVersionInfo>, ApiError>,
        Result<Vec<vietmeet_client::v1::FileComment>, ApiError>,
    ),
    /// Preview of a file version, or why there is none.
    Preview(
        String,
        u32,
        Box<Result<crate::views::file_detail::Preview, String>>,
    ),
    CommentAdded(
        String,
        Box<Result<vietmeet_client::v1::FileComment, ApiError>>,
    ),
}

#[derive(Default)]
pub struct FilesState {
    pub lists: HashMap<String, FileList>,
    pub staged: HashMap<String, Vec<Staged>>,
    next_id: u64,
    /// `(is_error, text, saved file)`.
    pub notice: Option<(bool, String, Option<PathBuf>)>,
    pub(crate) saving: HashMap<String, (Arc<AtomicU64>, u64)>,
    /// The "Đính kèm tệp" dialog: the conversation and the typed path.
    pub path_dialog: Option<(String, String)>,
    /// Where downloads go; the system downloads folder when unset (tests set it).
    pub download_dir: Option<PathBuf>,
    /// The system dialog is open.
    pub picking: bool,
    /// The path dialog has had its first frame (the field takes focus on it).
    pub dialog_seen: bool,
    /// The file whose details are open (M14).
    pub detail: Option<crate::views::file_detail::Detail>,
    pub comment_ime: crate::chat::ImeGuard,
    /// Dialogs asked for in test runs.
    pub picks_asked: u32,
}

/// Media type for the extension; the server stores what is declared.
pub fn mime_for(name: &str) -> &'static str {
    let ext = Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "pdf" => "application/pdf",
        "txt" | "log" => "text/plain",
        "md" => "text/markdown",
        "csv" => "text/csv",
        "json" => "application/json",
        "zip" => "application/zip",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "mp4" => "video/mp4",
        "mp3" => "audio/mpeg",
        _ => "application/octet-stream",
    }
}

/// Whole percent of `total` done, at most 100.
pub fn percent(done: u64, total: u64) -> u64 {
    done.saturating_mul(100)
        .checked_div(total)
        .unwrap_or(0)
        .min(100)
}

/// "1,2 MB" style size.
pub fn size_text(bytes: u64) -> String {
    let b = bytes as f64;
    let text = if bytes >= 1_000_000 {
        format!("{:.1} MB", b / 1_000_000.0)
    } else if bytes >= 1_000 {
        format!("{:.0} KB", b / 1_000.0)
    } else {
        format!("{bytes} B")
    };
    text.replace('.', ",")
}

pub fn error_text(code: &str) -> String {
    match code {
        codes::PAYLOAD_TOO_LARGE => "Tệp lớn hơn 25 MB.".into(),
        codes::QUOTA_EXCEEDED => "Đã hết dung lượng lưu tệp. Hãy xóa bớt tệp rồi thử lại.".into(),
        codes::RATE_LIMITED => "Bạn tải lên quá nhanh. Hãy đợi một phút rồi thử lại.".into(),
        codes::UPLOAD_INCOMPLETE => "Tệp chưa tải lên xong. Hãy thử lại.".into(),
        codes::FILE_NOT_FOUND => "Không tìm thấy tệp (đã bị xóa hoặc bạn không còn quyền).".into(),
        codes::FORBIDDEN => "Bạn không có quyền gửi tệp ở đây.".into(),
        "transport_error" => "Không kết nối được máy chủ. Hãy thử lại khi có mạng.".into(),
        _ => "Không xử lý được tệp. Hãy thử lại.".into(),
    }
}

/// The folder downloads are saved in.
pub fn downloads_folder() -> PathBuf {
    let home = std::env::var("USERPROFILE")
        .ok()
        .filter(|_| cfg!(target_os = "windows"))
        .or_else(|| std::env::var("HOME").ok())
        .map(PathBuf::from)
        .unwrap_or_else(|| ".".into());
    home.join("Downloads")
}

/// A file name that cannot leave the folder.
fn safe_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\0' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let clean = clean.trim().trim_start_matches('.').to_owned();
    if clean.is_empty() {
        "tep".into()
    } else {
        clean
    }
}

/// `dir/name`, or `dir/name (2).ext` when it exists.
pub fn free_path(dir: &Path, name: &str) -> PathBuf {
    let name = safe_name(name);
    let first = dir.join(&name);
    if !first.exists() {
        return first;
    }
    let path = Path::new(&name);
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("tep");
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{e}"))
        .unwrap_or_default();
    (2..)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|p| !p.exists())
        .unwrap_or(first)
}

async fn upload(
    v1: Arc<dyn V1Client>,
    token: String,
    conversation: String,
    path: PathBuf,
    name: String,
    progress: Progress,
) -> Result<(String, u32), String> {
    let bytes = tokio::task::spawn_blocking(move || std::fs::read(path))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|_| "Không đọc được tệp.".to_owned())?;
    let size = bytes.len() as u64;
    if size == 0 {
        return Err("Tệp rỗng.".into());
    }
    if size > MAX_FILE_BYTES {
        return Err(error_text(codes::PAYLOAD_TOO_LARGE));
    }
    let sha256 = format!("{:x}", Sha256::digest(&bytes));
    let request = BeginFileUpload {
        conversation_id: conversation,
        mime: mime_for(&name).into(),
        name,
        size,
        sha256,
    };
    let fail = |e: ApiError| error_text(&e.code);
    let upload = v1.begin_file_upload(&token, request).await.map_err(fail)?;
    v1.put_file_progress(&token, &upload, bytes, progress)
        .await
        .map_err(fail)?;
    v1.complete_file_upload(&token, &upload.file_id, upload.version)
        .await
        .map_err(fail)?;
    Ok((upload.file_id, upload.version))
}

impl App {
    /// A transfer callback that stores the byte count and asks for a repaint.
    fn progress_to(&self, bytes: Arc<AtomicU64>) -> Progress {
        let repaint = self.repaint.clone();
        Arc::new(move |n| {
            bytes.store(n, Ordering::Relaxed);
            repaint();
        })
    }

    /// Open the system file dialog; the chosen files come back as `FilesMsg::Picked`.
    pub fn pick_files(&mut self, conversation: &str, auto_send: bool) {
        if self.files.picking {
            return;
        }
        if self.config.fake || self.config.synthetic {
            // Test runs open no dialog.
            self.files.picks_asked += 1;
            return;
        }
        self.files.picking = true;
        let conv = conversation.to_owned();
        self.spawn(async move {
            let started = Instant::now();
            let picked = rfd::AsyncFileDialog::new()
                .set_title("Chọn tệp để gửi")
                .pick_files()
                .await;
            // A dialog that "closes" at once never opened (no portal, no zenity): offer the
            // typed path instead. A real cancel takes the user longer than this.
            let unavailable = picked.is_none() && started.elapsed() < Duration::from_millis(400);
            let paths = picked
                .unwrap_or_default()
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect();
            Msg::Files(FilesMsg::Picked(conv, paths, auto_send, unavailable))
        });
    }

    fn file_notice(&mut self, error: bool, text: impl Into<String>, saved: Option<PathBuf>) {
        self.files.notice = Some((error, text.into(), saved));
    }

    /// Start uploading `path` for a message in `conversation`.
    pub fn stage_file(&mut self, conversation: &str, path: &Path, auto_send: bool) {
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("tep")
            .to_owned();
        let size = match std::fs::metadata(path) {
            Ok(m) if m.is_file() => m.len(),
            _ => {
                self.file_notice(true, format!("Không mở được tệp \"{name}\"."), None);
                return;
            }
        };
        if size == 0 {
            self.file_notice(true, format!("Tệp \"{name}\" rỗng."), None);
            return;
        }
        if size > MAX_FILE_BYTES {
            self.file_notice(
                true,
                format!(
                    "Tệp \"{name}\" ({}) lớn hơn 25 MB nên không gửi được.",
                    size_text(size)
                ),
                None,
            );
            return;
        }
        let staged = self
            .files
            .staged
            .entry(conversation.to_owned())
            .or_default();
        if staged.len() >= MAX_FILE_ATTACHMENTS {
            self.file_notice(
                true,
                format!("Mỗi tin nhắn đính kèm tối đa {MAX_FILE_ATTACHMENTS} tệp."),
                None,
            );
            return;
        }
        self.files.notice = None;
        self.files.next_id += 1;
        let id = self.files.next_id;
        let sent = Arc::new(AtomicU64::new(0));
        self.files
            .staged
            .entry(conversation.to_owned())
            .or_default()
            .push(Staged {
                id,
                name: name.clone(),
                size,
                state: StagedState::Uploading,
                auto_send,
                path: path.to_owned(),
                sent: sent.clone(),
            });
        let (v1, token, conv) = (self.v1_client(), self.token(), conversation.to_owned());
        let path = path.to_owned();
        let progress = self.progress_to(sent);
        self.spawn(async move {
            let result = upload(v1, token, conv.clone(), path, name, progress).await;
            Msg::Files(FilesMsg::Uploaded(conv, id, result))
        });
    }

    pub fn unstage_file(&mut self, conversation: &str, id: u64) {
        if let Some(list) = self.files.staged.get_mut(conversation) {
            list.retain(|s| s.id != id);
        }
    }

    /// Upload a failed file again.
    pub fn retry_file(&mut self, conversation: &str, id: u64) {
        let Some(staged) = self
            .files
            .staged
            .get(conversation)
            .and_then(|l| l.iter().find(|s| s.id == id))
            .cloned()
        else {
            return;
        };
        self.unstage_file(conversation, id);
        self.stage_file(conversation, &staged.path, staged.auto_send);
    }

    pub fn has_staged(&self, conversation: &str) -> bool {
        self.files
            .staged
            .get(conversation)
            .is_some_and(|l| l.iter().any(|s| !matches!(s.state, StagedState::Failed(_))))
    }

    /// Send the uploaded files with `body`. False when nothing is ready yet.
    pub fn send_staged(&mut self, conversation: &str, body: &str) -> bool {
        let Some(list) = self.files.staged.get_mut(conversation) else {
            return false;
        };
        if list.iter().any(|s| s.state == StagedState::Uploading) {
            self.file_notice(false, "Đang tải tệp lên. Hãy gửi khi tải xong.", None);
            return false;
        }
        let (ready, rest): (Vec<_>, Vec<_>) = std::mem::take(list)
            .into_iter()
            .partition(|s| matches!(s.state, StagedState::Ready { .. }));
        *list = rest;
        if ready.is_empty() {
            return false;
        }
        self.post_files(conversation, body, ready);
        true
    }

    fn post_files(&mut self, conversation: &str, body: &str, ready: Vec<Staged>) {
        let attachments = ready
            .iter()
            .filter_map(|s| match &s.state {
                StagedState::Ready { file_id, version } => Some(AttachmentRef {
                    file_id: file_id.clone(),
                    version: *version,
                }),
                _ => None,
            })
            .collect();
        let mut request = SendMessage::new(uuid::Uuid::new_v4().to_string(), body.trim());
        request.attachments = attachments;
        let (v1, token, conv) = (self.v1_client(), self.token(), conversation.to_owned());
        self.spawn(async move {
            let result = v1.send_message(&token, &conv, request).await;
            Msg::Files(FilesMsg::Posted(conv, ready, Box::new(result)))
        });
    }

    /// Save an attachment or a listed file in the downloads folder.
    pub fn download_file(&mut self, file_id: &str, version: u32, name: &str, size: u64) {
        let key = format!("{file_id}:{version}");
        if self.files.saving.contains_key(&key) {
            return;
        }
        let got = Arc::new(AtomicU64::new(0));
        self.files.saving.insert(key.clone(), (got.clone(), size));
        let progress = self.progress_to(got);
        let (v1, token) = (self.v1_client(), self.token());
        let (file_id, name) = (file_id.to_owned(), name.to_owned());
        let dir = self
            .files
            .download_dir
            .clone()
            .unwrap_or_else(downloads_folder);
        self.spawn(async move {
            let result = async {
                let grant = v1
                    .file_download(&token, &file_id, Some(version))
                    .await
                    .map_err(|e| error_text(&e.code))?;
                let bytes = v1
                    .get_file_progress(&token, &grant, progress)
                    .await
                    .map_err(|e| error_text(&e.code))?;
                tokio::task::spawn_blocking(move || {
                    std::fs::create_dir_all(&dir)?;
                    let path = free_path(&dir, &name);
                    std::fs::write(&path, bytes)?;
                    Ok::<_, std::io::Error>(path)
                })
                .await
                .map_err(|e| e.to_string())?
                .map_err(|_| "Không lưu được tệp vào thư mục Tải xuống.".to_owned())
            }
            .await;
            Msg::Files(FilesMsg::Saved(key, result))
        });
    }

    pub(crate) fn apply_files_msg(&mut self, msg: FilesMsg) {
        match msg {
            FilesMsg::Listed(conv, seq, result) => {
                let list = self.files.lists.entry(conv).or_default();
                list.loading = false;
                list.loaded_at = Some(Instant::now());
                match result {
                    Ok(files) => {
                        list.files = files;
                        list.loaded_seq = seq;
                        list.failed = false;
                    }
                    Err(_) => list.failed = true,
                }
            }
            FilesMsg::Uploaded(conv, id, result) => {
                let mut send_now = None;
                if let Some(staged) = self
                    .files
                    .staged
                    .get_mut(&conv)
                    .and_then(|l| l.iter_mut().find(|s| s.id == id))
                {
                    staged.state = match result {
                        Ok((file_id, version)) => StagedState::Ready { file_id, version },
                        Err(text) => StagedState::Failed(text),
                    };
                    if staged.auto_send && matches!(staged.state, StagedState::Ready { .. }) {
                        send_now = Some(id);
                    }
                }
                if let Some(id) = send_now {
                    let list = self.files.staged.entry(conv.clone()).or_default();
                    if let Some(at) = list.iter().position(|s| s.id == id) {
                        let staged = list.remove(at);
                        self.post_files(&conv, "", vec![staged]);
                    }
                }
            }
            FilesMsg::Posted(conv, ready, result) => match *result {
                Ok(_) => {
                    // The Files tab shows the new file at once.
                    if let Some(list) = self.files.lists.get_mut(&conv) {
                        list.loaded_at = None;
                    }
                }
                Err(e) => {
                    self.file_notice(
                        true,
                        format!("Chưa gửi được tệp. {}", error_text(&e.code)),
                        None,
                    );
                    // Keep the uploaded files so a second try does not upload again.
                    self.files.staged.entry(conv).or_default().extend(ready);
                }
            },
            msg @ (FilesMsg::Detail(..) | FilesMsg::Preview(..) | FilesMsg::CommentAdded(..)) => {
                self.apply_detail_msg(msg);
            }
            FilesMsg::Picked(conv, paths, auto, unavailable) => {
                self.files.picking = false;
                if unavailable {
                    self.file_notice(
                        false,
                        "Không mở được hộp thoại chọn tệp. Hãy nhập đường dẫn.",
                        None,
                    );
                    self.files.dialog_seen = false;
                    self.files.path_dialog = Some((conv.clone(), String::new()));
                }
                for path in paths {
                    self.stage_file(&conv, &path, auto);
                }
            }
            FilesMsg::Saved(key, result) => {
                self.files.saving.remove(&key);
                match result {
                    Ok(path) => {
                        let text = format!("Đã lưu {}", path.display());
                        self.file_notice(false, text, Some(path));
                    }
                    Err(text) => self.file_notice(true, text, None),
                }
            }
        }
    }

    /// Read the file list of `conversation` when it is missing, stale, or the conversation has a
    /// newer message than the one it was read at.
    fn refresh_files(&mut self, ui: &Ui, conversation: &str, last_seq: Option<u64>) {
        let list = self.files.lists.entry(conversation.to_owned()).or_default();
        let stale = list.loaded_at.is_none_or(|at| at.elapsed() > RELOAD_EVERY)
            || (last_seq.is_some() && list.loaded_seq != last_seq);
        ui.ctx().request_repaint_after(RELOAD_EVERY);
        if list.loading || !stale {
            return;
        }
        list.loading = true;
        let (v1, token, conv) = (self.v1_client(), self.token(), conversation.to_owned());
        self.spawn(async move {
            let result = v1.files(&token, &conv).await;
            Msg::Files(FilesMsg::Listed(conv, last_seq, result))
        });
    }

    /// Files dropped on the window go to the open conversation.
    pub(crate) fn take_dropped_files(&mut self, ui: &Ui, conversation: &str, auto_send: bool) {
        let dropped = ui.input(|i| i.raw.dropped_files.clone());
        for file in dropped {
            self.stage_file(conversation, file.path(), auto_send);
        }
        if ui.input(|i| !i.raw.hovered_files.is_empty()) {
            let rect = ui.ctx().content_rect();
            let t = Tokens::of(ui);
            ui.painter().rect_stroke(
                rect.shrink(6.0),
                ds::RADIUS,
                egui::Stroke::new(2.0, t.primary_strong),
                egui::StrokeKind::Inside,
            );
        }
    }

    /// Notice line (saved, failed) of the last file action.
    pub(crate) fn file_notice_bar(&mut self, ui: &mut Ui) {
        let Some((error, text, saved)) = self.files.notice.clone() else {
            return;
        };
        let mut close = false;
        ui.horizontal_wrapped(|ui| {
            banner(ui, if error { Tone::Error } else { Tone::Info }, &text);
            if let Some(path) = &saved
                && ui.button("Mở thư mục").clicked()
                && let Some(dir) = path.parent()
            {
                crate::views::record::open_path(dir);
            }
            close = ui.button("Đóng").clicked();
        });
        if close {
            self.files.notice = None;
        }
        ui.add_space(6.0);
    }

    /// Chips of the files waiting under the composer, and the button to add more.
    pub(crate) fn attachment_chips(&mut self, ui: &mut Ui, conversation: &str) {
        let t = Tokens::of(ui);
        let staged = self
            .files
            .staged
            .get(conversation)
            .cloned()
            .unwrap_or_default();
        let (mut remove, mut retry) = (None, None);
        for s in &staged {
            ui.horizontal(|ui| {
                let (state, color) = match &s.state {
                    StagedState::Uploading => (
                        format!(
                            "đang tải lên {}%",
                            percent(s.sent.load(Ordering::Relaxed), s.size)
                        ),
                        t.muted_fg,
                    ),
                    StagedState::Ready { .. } => ("sẵn sàng".to_owned(), t.ok_fg),
                    StagedState::Failed(e) => (e.clone(), t.bad_fg),
                };
                ui.label(
                    RichText::new(format!("{}  ({})", s.name, size_text(s.size)))
                        .font(font_medium(ds::TEXT_SMALL))
                        .color(t.heading),
                );
                ui.label(RichText::new(state).color(color).small());
                if s.state == StagedState::Uploading {
                    ui.add(
                        egui::ProgressBar::new(
                            percent(s.sent.load(Ordering::Relaxed), s.size) as f32 / 100.0,
                        )
                        .desired_width(90.0),
                    );
                }
                if matches!(s.state, StagedState::Failed(_)) && ui.small_button("Thử lại").clicked()
                {
                    retry = Some(s.id);
                }
                if ui.small_button("Bỏ").clicked() {
                    remove = Some(s.id);
                }
            });
        }
        if let Some(id) = remove {
            self.unstage_file(conversation, id);
        }
        if let Some(id) = retry {
            self.retry_file(conversation, id);
        }
    }

    /// "Đính kèm tệp" dialog: a typed or pasted path (a file dropped on the window also works).
    pub(crate) fn attach_dialog(&mut self, ui: &mut Ui) {
        let Some((conversation, mut path)) = self.files.path_dialog.clone() else {
            return;
        };
        let (mut attach, mut cancel) = (false, false);
        egui::Window::new("Đính kèm tệp")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
            .show(ui.ctx(), |ui| {
                ui.set_width(380.0);
                ui.label("Dán đường dẫn tệp, hoặc kéo tệp thả vào cửa sổ. Tối đa 25 MB mỗi tệp.");
                let response = ui.add(
                    egui::TextEdit::singleline(&mut path)
                        .hint_text("Đường dẫn tệp")
                        .desired_width(f32::INFINITY),
                );
                if !self.files.dialog_seen {
                    response.request_focus();
                    self.files.dialog_seen = true;
                }
                attach = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.horizontal(|ui| {
                    attach |= primary_button(ui, "Đính kèm", 120.0).clicked();
                    cancel = secondary_button(ui, "Hủy", 80.0).clicked();
                });
            });
        if attach && !path.trim().is_empty() {
            let typed = path.trim().trim_matches('"').to_owned();
            let auto = self.conv_tab == crate::app::ConversationTab::Files
                || self.posts.tab == crate::posts::ChannelTab::Files;
            self.stage_file(&conversation, Path::new(&typed), auto);
            self.files.path_dialog = None;
        } else if cancel {
            self.files.path_dialog = None;
        } else {
            self.files.path_dialog = Some((conversation, path));
        }
    }

    /// The "Tệp" tab of a chat or channel.
    pub(crate) fn files_tab(&mut self, ui: &mut Ui, conversation: &str, last_seq: Option<u64>) {
        let t = Tokens::of(ui);
        if self.file_detail_page(ui, conversation) {
            return;
        }
        self.refresh_files(ui, conversation, last_seq);
        self.take_dropped_files(ui, conversation, true);
        self.file_notice_bar(ui);
        ui.horizontal(|ui| {
            if primary_button(ui, "Tải tệp lên", 140.0).clicked() {
                self.pick_files(conversation, true);
            }
            if ui.small_button("Gõ đường dẫn").clicked() {
                self.files.dialog_seen = false;
                self.files.path_dialog = Some((conversation.to_owned(), String::new()));
            }
            ui.label(
                RichText::new("Hoặc kéo tệp thả vào cửa sổ")
                    .color(t.muted_fg)
                    .small(),
            );
        });
        ui.add_space(8.0);
        self.attachment_chips(ui, conversation);
        let list = self.files.lists.get(conversation);
        let files = list.map(|l| l.files.clone()).unwrap_or_default();
        if list.is_some_and(|l| l.failed) {
            banner(ui, Tone::Warn, "Không tải được danh sách tệp. Sẽ thử lại.");
            ui.add_space(6.0);
        }
        if files.is_empty() {
            if list.is_some_and(|l| l.loaded_at.is_some() && !l.failed) {
                empty_state(
                    ui,
                    Icon::Folder,
                    "Chưa có tệp nào",
                    "Tệp gửi trong cuộc trò chuyện này sẽ hiện ở đây.",
                );
            }
            return;
        }
        egui::ScrollArea::vertical().show(ui, |ui| {
            for file in &files {
                self.file_row(ui, conversation, file);
                ui.add_space(4.0);
            }
        });
    }

    fn file_row(&mut self, ui: &mut Ui, conversation: &str, file: &FileSummary) {
        let t = Tokens::of(ui);
        let saving = self
            .files
            .saving
            .get(&format!("{}:{}", file.id, file.current_version))
            .map(|(got, total)| percent(got.load(Ordering::Relaxed), *total));
        egui::Frame::new()
            .fill(t.card)
            .stroke(egui::Stroke::new(1.0, t.border))
            .corner_radius(ds::RADIUS)
            .inner_margin(egui::Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new(&file.name)
                                .font(font_bold(ds::TEXT_SMALL))
                                .color(t.heading),
                        );
                        let when = DateTime::parse_from_rfc3339(&file.updated_at)
                            .map(|d| {
                                d.with_timezone(&display_offset())
                                    .format("%d/%m/%Y %H:%M")
                                    .to_string()
                            })
                            .unwrap_or_default();
                        ui.label(
                            RichText::new(format!(
                                "{} · {} · {when}",
                                size_text(file.size),
                                file.uploaded_by.display_name
                            ))
                            .color(t.muted_fg)
                            .small(),
                        );
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let label = match saving {
                            Some(p) => format!("Đang tải {p}%"),
                            None => "Tải xuống".to_owned(),
                        };
                        ui.add_enabled_ui(saving.is_none(), |ui| {
                            if secondary_button(ui, &label, 130.0).clicked() {
                                self.download_file(
                                    &file.id,
                                    file.current_version,
                                    &file.name,
                                    file.size,
                                );
                            }
                        });
                        if secondary_button(ui, "Chi tiết", 90.0).clicked() {
                            self.open_file_detail(
                                conversation,
                                &file.id,
                                &file.name,
                                &file.mime,
                                file.size,
                                file.current_version,
                            );
                        }
                    });
                });
            });
    }
}

/// What was asked on an attachment row.
pub enum AttachAction {
    Download(Attachment),
    /// Show preview, versions and comments.
    Open(Attachment),
}

/// The attachments of a message, one row each; returns what was clicked.
pub fn attachment_rows(
    ui: &mut Ui,
    attachments: &[Attachment],
    color: egui::Color32,
) -> Option<AttachAction> {
    let mut save = None;
    for a in attachments {
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("{}  ({})", a.name, size_text(a.size)))
                    .font(font_medium(ds::TEXT_SMALL))
                    .color(color),
            );
            if ui.small_button("Xem").clicked() {
                save = Some(AttachAction::Open(a.clone()));
            }
            if ui.small_button("Tải xuống").clicked() {
                save = Some(AttachAction::Download(a.clone()));
            }
        });
    }
    save
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_types() {
        assert_eq!(size_text(512), "512 B");
        assert_eq!(size_text(12_000), "12 KB");
        assert_eq!(size_text(1_260_000), "1,3 MB");
        assert_eq!(mime_for("Báo cáo.PDF"), "application/pdf");
        assert_eq!(percent(50, 200), 25);
        assert_eq!(percent(5, 0), 0);
        assert_eq!(percent(300, 200), 100);
        assert_eq!(mime_for("noext"), "application/octet-stream");
    }

    #[test]
    fn saved_names_stay_in_the_folder_and_do_not_overwrite() {
        assert_eq!(safe_name("../../etc/passwd"), "_.._etc_passwd");
        assert_eq!(safe_name("..."), "tep");
        let dir = std::env::temp_dir().join(format!("vm-files-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let first = free_path(&dir, "a.txt");
        std::fs::write(&first, "x").unwrap();
        assert_eq!(free_path(&dir, "a.txt"), dir.join("a (2).txt"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

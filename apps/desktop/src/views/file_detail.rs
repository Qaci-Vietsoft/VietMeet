//! File details (M14): preview, versions and comments of one file, opened from the "Tệp" tab or
//! from an attachment. Preview is client side: PNG and JPEG as an image, Markdown with the M2
//! renderer, plain text as text; anything else (and a file that fails to decode) falls back to
//! download.
use std::time::{Duration, Instant};

use chrono::DateTime;
use eframe::egui::{self, Align, ColorImage, Layout, RichText, TextureHandle, Ui};
use vietmeet_client::ApiError;
use vietmeet_client::v1::{AddFileComment, FileComment, FileVersionInfo, codes};

use crate::app::{App, Msg};
use crate::fonts::{font_bold, font_medium};
use crate::markdown::render_markdown;
use crate::meetings::display_offset;
use crate::theme::{Tokens, ds};
use crate::views::chat_panel::ime_composer;
use crate::views::files::{FilesMsg, error_text, percent, size_text};
use crate::widgets::{Tone, banner, secondary_button};

/// Largest file that is fetched just to be previewed.
const IMAGE_LIMIT: u64 = 8_000_000;
const TEXT_LIMIT: u64 = 1_000_000;
const PDF_LIMIT: u64 = 25_000_000;
/// Comments and versions are read again after this long (a new comment also arrives that way).
const RELOAD_EVERY: Duration = Duration::from_secs(6);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewKind {
    Image,
    Markdown,
    Text,
    Pdf,
    None,
}

pub fn preview_kind(name: &str, mime: &str) -> PreviewKind {
    let ext = name.rsplit('.').next().unwrap_or("").to_lowercase();
    match (mime, ext.as_str()) {
        ("image/png" | "image/jpeg", _) | (_, "png" | "jpg" | "jpeg") => PreviewKind::Image,
        ("text/markdown", _) | (_, "md") => PreviewKind::Markdown,
        ("text/plain" | "text/csv" | "application/json", _)
        | (_, "txt" | "log" | "csv" | "json") => PreviewKind::Text,
        ("application/pdf", _) | (_, "pdf") => PreviewKind::Pdf,
        _ => PreviewKind::None,
    }
}

pub enum Preview {
    Loading,
    Image {
        size: [usize; 2],
        rgba: Vec<u8>,
        texture: Option<TextureHandle>,
    },
    Markdown(String),
    Text(String),
    /// Rendered pages of a PDF, first page first.
    Pages(Vec<PdfPage>),
    /// Why there is none; the file can still be downloaded.
    Unavailable(String),
}

/// Decode downloaded bytes for preview.
pub fn decode_preview(kind: PreviewKind, bytes: &[u8]) -> Result<Preview, String> {
    match kind {
        PreviewKind::Image => {
            let image = image::load_from_memory(bytes)
                .map_err(|_| "Không xem trước được ảnh này.".to_owned())?
                .to_rgba8();
            let size = [image.width() as usize, image.height() as usize];
            Ok(Preview::Image {
                size,
                rgba: image.into_raw(),
                texture: None,
            })
        }
        PreviewKind::Markdown | PreviewKind::Text => {
            let text = String::from_utf8(bytes.to_vec())
                .map_err(|_| "Tệp không phải văn bản UTF-8.".to_owned())?;
            Ok(if kind == PreviewKind::Markdown {
                Preview::Markdown(text)
            } else {
                Preview::Text(text)
            })
        }
        PreviewKind::Pdf => render_pdf(bytes),
        PreviewKind::None => Err("Không có bản xem trước cho loại tệp này.".into()),
    }
}

pub struct PdfPage {
    pub size: [usize; 2],
    pub rgba: Vec<u8>,
    pub texture: Option<TextureHandle>,
}

/// Only the first pages are drawn; a long PDF is for downloading.
const PDF_PAGES: usize = 20;
/// Pixel width pages are drawn at (the pane scales them down to fit).
const PDF_WIDTH: f32 = 900.0;

fn render_pdf(bytes: &[u8]) -> Result<Preview, String> {
    use hayro::hayro_interpret::InterpreterSettings;
    use hayro::hayro_syntax::Pdf;
    use hayro::vello_cpu::color::palette::css::WHITE;
    use hayro::{PixmapSettings, RenderCache, RenderSettings, render};
    let fail = || "Không xem trước được PDF này.".to_owned();
    let pdf = Pdf::new(bytes.to_vec()).map_err(|_| fail())?;
    let cache = RenderCache::new();
    let settings = InterpreterSettings::default();
    let mut pages = Vec::new();
    for page in pdf.pages().iter().take(PDF_PAGES) {
        let (w, h) = page.render_dimensions();
        if !(w.is_finite() && h.is_finite()) || w < 1.0 || h < 1.0 {
            return Err(fail());
        }
        let scale = (PDF_WIDTH / w).clamp(0.1, 3.0);
        let pixmap = render(
            page,
            &cache,
            &settings,
            &RenderSettings::default(),
            &PixmapSettings {
                x_scale: scale,
                y_scale: scale,
                bg_color: WHITE,
            },
        );
        pages.push(PdfPage {
            size: [pixmap.width() as usize, pixmap.height() as usize],
            rgba: pixmap.data_as_u8_slice().to_vec(),
            texture: None,
        });
    }
    if pages.is_empty() {
        return Err(fail());
    }
    Ok(Preview::Pages(pages))
}

pub struct Detail {
    pub conversation: String,
    pub file_id: String,
    pub name: String,
    pub mime: String,
    pub size: u64,
    pub version: u32,
    pub versions: Vec<FileVersionInfo>,
    pub comments: Vec<FileComment>,
    /// The file was deleted (every message that shared it) or is no longer reachable.
    pub gone: bool,
    pub error: Option<String>,
    pub preview: Preview,
    pub draft: String,
    pub sending: bool,
    loading: bool,
    loaded_at: Option<Instant>,
}

impl Detail {
    pub fn new(
        conversation: &str,
        file_id: &str,
        name: &str,
        mime: &str,
        size: u64,
        version: u32,
    ) -> Self {
        Self {
            conversation: conversation.to_owned(),
            file_id: file_id.to_owned(),
            name: name.to_owned(),
            mime: mime.to_owned(),
            size,
            version,
            versions: Vec::new(),
            comments: Vec::new(),
            gone: false,
            error: None,
            preview: Preview::Loading,
            draft: String::new(),
            sending: false,
            loading: false,
            loaded_at: None,
        }
    }
}

impl App {
    /// Show the details of a file in the "Tệp" tab of its conversation.
    pub fn open_file_detail(
        &mut self,
        conversation: &str,
        file_id: &str,
        name: &str,
        mime: &str,
        size: u64,
        version: u32,
    ) {
        let detail = Detail::new(conversation, file_id, name, mime, size, version);
        self.files.detail = Some(detail);
        self.files.comment_ime.reset();
        self.load_preview();
    }

    pub fn close_file_detail(&mut self) {
        self.files.detail = None;
    }

    fn load_preview(&mut self) {
        let Some(d) = &mut self.files.detail else {
            return;
        };
        let kind = preview_kind(&d.name, &d.mime);
        let limit = match kind {
            PreviewKind::Image => IMAGE_LIMIT,
            PreviewKind::Pdf => PDF_LIMIT,
            _ => TEXT_LIMIT,
        };
        if kind == PreviewKind::None {
            d.preview = Preview::Unavailable("Không có bản xem trước cho loại tệp này.".into());
            return;
        }
        if d.size > limit {
            d.preview = Preview::Unavailable("Tệp quá lớn để xem trước. Hãy tải xuống.".into());
            return;
        }
        d.preview = Preview::Loading;
        let (file, version) = (d.file_id.clone(), d.version);
        let (v1, token) = (self.v1_client(), self.token());
        self.spawn(async move {
            let result = async {
                let grant = v1
                    .file_download(&token, &file, Some(version))
                    .await
                    .map_err(|e| error_text(&e.code))?;
                let bytes = v1
                    .get_file(&token, &grant)
                    .await
                    .map_err(|e| error_text(&e.code))?;
                tokio::task::spawn_blocking(move || decode_preview(kind, &bytes))
                    .await
                    .map_err(|e| e.to_string())?
            }
            .await;
            Msg::Files(FilesMsg::Preview(file, version, Box::new(result)))
        });
    }

    fn refresh_detail(&mut self, ui: &Ui) {
        let Some(d) = &mut self.files.detail else {
            return;
        };
        ui.ctx().request_repaint_after(RELOAD_EVERY);
        if d.loading || d.loaded_at.is_some_and(|at| at.elapsed() < RELOAD_EVERY) {
            return;
        }
        d.loading = true;
        let file = d.file_id.clone();
        let (v1, token) = (self.v1_client(), self.token());
        self.spawn(async move {
            let versions = v1.file_versions(&token, &file).await;
            let comments = v1.file_comments(&token, &file).await;
            Msg::Files(FilesMsg::Detail(file, versions, comments))
        });
    }

    pub(crate) fn apply_detail_msg(&mut self, msg: FilesMsg) {
        let Some(d) = &mut self.files.detail else {
            return;
        };
        match msg {
            FilesMsg::Detail(file, versions, comments) if file == d.file_id => {
                d.loading = false;
                d.loaded_at = Some(Instant::now());
                let gone =
                    |e: &ApiError| e.code == codes::FILE_DELETED || e.code == codes::FILE_NOT_FOUND;
                match (versions, comments) {
                    (Ok(v), Ok(c)) => {
                        d.versions = v;
                        d.comments = c;
                        d.error = None;
                    }
                    (Err(e), _) | (_, Err(e)) if gone(&e) => d.gone = true,
                    _ => d.error = Some("Không tải được chi tiết tệp. Sẽ thử lại.".into()),
                }
            }
            FilesMsg::Preview(file, version, result)
                if file == d.file_id && version == d.version =>
            {
                d.preview = match *result {
                    Ok(preview) => preview,
                    Err(text) => Preview::Unavailable(text),
                };
            }
            FilesMsg::CommentAdded(file, result) if file == d.file_id => {
                d.sending = false;
                match *result {
                    Ok(comment) => {
                        if !d.comments.iter().any(|c| c.id == comment.id) {
                            d.comments.push(comment);
                        }
                        d.draft.clear();
                        d.loaded_at = None;
                    }
                    Err(e) if e.code == codes::FILE_DELETED => d.gone = true,
                    Err(e) => d.error = Some(error_text(&e.code)),
                }
            }
            _ => {}
        }
    }

    fn send_comment(&mut self) {
        let Some(d) = &mut self.files.detail else {
            return;
        };
        let request = AddFileComment {
            body: d.draft.clone(),
        };
        if d.sending || request.cleaned().is_none() {
            return;
        }
        d.sending = true;
        d.error = None;
        let file = d.file_id.clone();
        let (v1, token) = (self.v1_client(), self.token());
        self.spawn(async move {
            let result = v1.add_file_comment(&token, &file, request).await;
            Msg::Files(FilesMsg::CommentAdded(file, Box::new(result)))
        });
    }

    /// The detail page of the open file; false when none is open for `conversation`.
    pub(crate) fn file_detail_page(&mut self, ui: &mut Ui, conversation: &str) -> bool {
        if self
            .files
            .detail
            .as_ref()
            .is_none_or(|d| d.conversation != conversation)
        {
            return false;
        }
        self.refresh_detail(ui);
        let t = Tokens::of(ui);
        self.file_notice_bar(ui);
        let (mut back, mut download, mut send) = (false, None, false);
        let saving = self.files.detail.as_ref().and_then(|d| {
            self.files
                .saving
                .get(&format!("{}:{}", d.file_id, d.version))
                .map(|(got, total)| percent(got.load(std::sync::atomic::Ordering::Relaxed), *total))
        });
        {
            let d = self.files.detail.as_ref().expect("checked above");
            ui.horizontal(|ui| {
                back = secondary_button(ui, "← Danh sách tệp", 150.0).clicked();
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(&d.name)
                            .font(font_bold(ds::TEXT_LABEL))
                            .color(t.heading),
                    );
                    ui.label(
                        RichText::new(format!("{} · phiên bản {}", size_text(d.size), d.version))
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
                            download = Some((d.file_id.clone(), d.version, d.name.clone(), d.size));
                        }
                    });
                });
            });
            if d.gone {
                ui.add_space(8.0);
                banner(ui, Tone::Warn, "Tệp này đã bị xóa khỏi cuộc trò chuyện.");
            }
            if let Some(e) = &d.error {
                ui.add_space(8.0);
                banner(ui, Tone::Warn, e);
            }
        }
        ui.add_space(8.0);
        let mut pick_version = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            self.preview_section(ui);
            ui.add_space(12.0);
            pick_version = self.versions_section(ui);
            ui.add_space(12.0);
            send = self.comments_section(ui);
        });
        if back {
            self.close_file_detail();
        }
        if let Some((file, version, name, size)) = download {
            self.download_file(&file, version, &name, size);
        }
        if let Some((version, size)) = pick_version {
            self.download_version(version, size);
        }
        if send {
            self.send_comment();
        }
        true
    }

    fn download_version(&mut self, version: u32, size: u64) {
        let Some(d) = &self.files.detail else {
            return;
        };
        let name = versioned_name(&d.name, version);
        let file = d.file_id.clone();
        self.download_file(&file, version, &name, size);
    }

    fn preview_section(&mut self, ui: &mut Ui) {
        let t = Tokens::of(ui);
        section_title(ui, "Xem trước");
        let Some(d) = &mut self.files.detail else {
            return;
        };
        match &mut d.preview {
            Preview::Loading => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(RichText::new("Đang tải bản xem trước…").color(t.muted_fg));
                });
            }
            Preview::Unavailable(text) => {
                banner(ui, Tone::Info, text);
            }
            Preview::Image {
                size,
                rgba,
                texture,
            } => {
                let handle = texture.get_or_insert_with(|| {
                    ui.ctx().load_texture(
                        "file-preview",
                        ColorImage::from_rgba_unmultiplied(*size, rgba),
                        egui::TextureOptions::LINEAR,
                    )
                });
                let width = ui.available_width().min(size[0] as f32).max(40.0);
                let height = width * size[1] as f32 / size[0].max(1) as f32;
                ui.add(egui::Image::new(&*handle).fit_to_exact_size(egui::vec2(width, height)));
            }
            Preview::Pages(pages) => {
                let count = pages.len();
                for (i, page) in pages.iter_mut().enumerate() {
                    let handle = page.texture.get_or_insert_with(|| {
                        ui.ctx().load_texture(
                            format!("pdf-page-{i}"),
                            ColorImage::from_rgba_unmultiplied(page.size, &page.rgba),
                            egui::TextureOptions::LINEAR,
                        )
                    });
                    let width = ui.available_width().min(page.size[0] as f32).max(40.0);
                    let height = width * page.size[1] as f32 / page.size[0].max(1) as f32;
                    ui.add(egui::Image::new(&*handle).fit_to_exact_size(egui::vec2(width, height)));
                    ui.label(RichText::new(format!("Trang {} / {count}", i + 1)).color(t.muted_fg));
                    ui.add_space(6.0);
                }
            }
            Preview::Markdown(text) => {
                egui::Frame::new()
                    .fill(t.card)
                    .corner_radius(ds::RADIUS)
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| render_markdown(ui, text, &[], t.heading));
            }
            Preview::Text(text) => {
                egui::Frame::new()
                    .fill(t.card)
                    .corner_radius(ds::RADIUS)
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.add(egui::Label::new(RichText::new(text.as_str()).monospace()).wrap());
                    });
            }
        }
    }

    /// Versions, newest first; returns the one whose download was asked for.
    fn versions_section(&mut self, ui: &mut Ui) -> Option<(u32, u64)> {
        let t = Tokens::of(ui);
        section_title(ui, "Các phiên bản");
        let d = self.files.detail.as_ref()?;
        let mut pick = None;
        if d.versions.is_empty() {
            ui.label(RichText::new("Chưa có phiên bản nào khác.").color(t.muted_fg));
        }
        for v in &d.versions {
            let saving = self
                .files
                .saving
                .contains_key(&format!("{}:{}", d.file_id, v.version));
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(format!("v{}", v.version))
                        .font(font_bold(ds::TEXT_SMALL))
                        .color(t.heading),
                );
                ui.label(
                    RichText::new(format!(
                        "{} · {} · {}",
                        size_text(v.size),
                        v.uploaded_by.display_name,
                        time_text(&v.created_at)
                    ))
                    .color(t.muted_fg)
                    .small(),
                );
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_enabled_ui(!saving, |ui| {
                        let label = format!("Tải v{}", v.version);
                        if ui.small_button(label).clicked() {
                            pick = Some((v.version, v.size));
                        }
                    });
                });
            });
        }
        pick
    }

    /// The comment thread and its composer; true when a comment is to be sent.
    fn comments_section(&mut self, ui: &mut Ui) -> bool {
        let t = Tokens::of(ui);
        section_title(ui, "Bình luận");
        let Some(d) = &mut self.files.detail else {
            return false;
        };
        if d.comments.is_empty() {
            ui.label(RichText::new("Chưa có bình luận nào.").color(t.muted_fg));
        }
        for c in &d.comments {
            egui::Frame::new()
                .fill(t.card)
                .stroke(egui::Stroke::new(1.0, t.border))
                .corner_radius(ds::RADIUS)
                .inner_margin(egui::Margin::symmetric(10, 6))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(format!(
                            "{} · {}",
                            c.author.display_name,
                            time_text(&c.created_at)
                        ))
                        .font(font_medium(ds::TEXT_BADGE))
                        .color(t.muted_fg),
                    );
                    ui.add(egui::Label::new(RichText::new(&c.body).color(t.heading)).wrap());
                });
            ui.add_space(4.0);
        }
        if d.gone {
            return false;
        }
        ui.add_space(6.0);
        let submitted = ime_composer(
            ui,
            "file_comment_composer",
            &mut d.draft,
            &mut self.files.comment_ime,
            false,
        );
        submitted && !d.sending
    }
}

fn section_title(ui: &mut Ui, text: &str) {
    let t = Tokens::of(ui);
    ui.label(
        RichText::new(text)
            .font(font_bold(ds::TEXT_SMALL))
            .color(t.heading),
    );
    ui.add_space(4.0);
}

fn time_text(rfc3339: &str) -> String {
    DateTime::parse_from_rfc3339(rfc3339)
        .map(|d| {
            d.with_timezone(&display_offset())
                .format("%d/%m/%Y %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

/// `bao-cao.docx` and 2 → `bao-cao (v2).docx`.
pub fn versioned_name(name: &str, version: u32) -> String {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => format!("{stem} (v{version}).{ext}"),
        _ => format!("{name} (v{version})"),
    }
}

#[cfg(test)]
impl App {
    pub(crate) fn send_comment_for_test(&mut self) {
        self.send_comment();
    }

    /// Make the next frame read versions and comments again.
    pub(crate) fn refresh_detail_now_for_test(&mut self) {
        if let Some(d) = &mut self.files.detail {
            d.loaded_at = None;
            d.loading = false;
        }
        let ctx = egui::Context::default();
        egui::__run_test_ui(|ui| self.refresh_detail(ui));
        drop(ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_follow_type_then_extension() {
        assert_eq!(
            preview_kind("a.PNG", "application/octet-stream"),
            PreviewKind::Image
        );
        assert_eq!(preview_kind("x", "image/jpeg"), PreviewKind::Image);
        assert_eq!(
            preview_kind("ghi-chu.md", "application/octet-stream"),
            PreviewKind::Markdown
        );
        assert_eq!(preview_kind("a.txt", "text/plain"), PreviewKind::Text);
        assert_eq!(preview_kind("a.pdf", "application/pdf"), PreviewKind::Pdf);
        assert_eq!(preview_kind("a.zip", "application/zip"), PreviewKind::None);
    }

    #[test]
    fn a_damaged_or_unsupported_file_has_no_preview() {
        assert!(decode_preview(PreviewKind::Image, b"\x89PNG\r\n\x1a\nnot really").is_err());
        assert!(decode_preview(PreviewKind::Image, &[]).is_err());
        assert!(decode_preview(PreviewKind::Text, &[0xff, 0xfe, 0x00]).is_err());
        assert!(decode_preview(PreviewKind::Pdf, b"%PDF-1.4 damaged").is_err());
        assert!(decode_preview(PreviewKind::Pdf, &[]).is_err());
        assert!(decode_preview(PreviewKind::Pdf, &[0u8; 300]).is_err());
        assert!(matches!(
            decode_preview(PreviewKind::Markdown, "# Chào".as_bytes()),
            Ok(Preview::Markdown(_))
        ));
    }

    /// A valid PDF with `n` empty A4 pages.
    fn sample_pdf(n: usize) -> Vec<u8> {
        let mut out = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        let kids = (0..n)
            .map(|i| format!("{} 0 R", 3 + i))
            .collect::<Vec<_>>()
            .join(" ");
        let mut objects = vec![
            "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
            format!("<< /Type /Pages /Kids [{kids}] /Count {n} >>"),
        ];
        for _ in 0..n {
            objects.push("<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] >>".to_owned());
        }
        for (i, body) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend(format!("{} 0 obj\n{body}\nendobj\n", i + 1).bytes());
        }
        let xref = out.len();
        out.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).bytes());
        for at in offsets {
            out.extend(format!("{at:010} 00000 n \n").bytes());
        }
        out.extend(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objects.len() + 1
            )
            .bytes(),
        );
        out
    }

    #[test]
    fn a_three_page_pdf_renders_three_pages() {
        let Ok(Preview::Pages(pages)) = decode_preview(PreviewKind::Pdf, &sample_pdf(3)) else {
            panic!("the PDF should render");
        };
        assert_eq!(pages.len(), 3);
        assert_eq!(pages[0].size[0], 900);
        assert_eq!(pages[0].rgba.len(), pages[0].size[0] * pages[0].size[1] * 4);
        // Empty pages are white and opaque.
        assert_eq!(&pages[0].rgba[..4], &[255, 255, 255, 255]);
    }

    #[test]
    fn a_long_pdf_shows_only_the_first_pages() {
        let Ok(Preview::Pages(pages)) = decode_preview(PreviewKind::Pdf, &sample_pdf(30)) else {
            panic!("the PDF should render");
        };
        assert_eq!(pages.len(), PDF_PAGES);
    }

    #[test]
    fn a_real_png_decodes() {
        let mut png = Vec::new();
        let pixels = image::RgbaImage::from_pixel(3, 2, image::Rgba([10, 20, 30, 255]));
        pixels
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        assert!(matches!(
            decode_preview(PreviewKind::Image, &png),
            Ok(Preview::Image { size: [3, 2], .. })
        ));
        // The same file cut short is damaged.
        assert!(decode_preview(PreviewKind::Image, &png[..png.len() / 2]).is_err());
    }

    #[test]
    fn version_names_keep_the_extension() {
        assert_eq!(versioned_name("bao-cao.docx", 2), "bao-cao (v2).docx");
        assert_eq!(versioned_name("README", 3), "README (v3)");
        assert_eq!(versioned_name(".env", 2), ".env (v2)");
    }
}

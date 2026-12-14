//! VietSoft components: buttons, fields, banners, avatars and video pictures.
use std::collections::HashMap;
use std::sync::Arc;

use eframe::egui::{
    self, Align2, Color32, ColorImage, Frame, Margin, Rect, Response, RichText, Sense, Stroke,
    StrokeKind, TextureHandle, TextureOptions, Ui, Vec2, WidgetInfo,
    epaint::text::{LayoutJob, TextWrapping},
    pos2, vec2,
};

use crate::fonts::{font_bold, font_medium};
use crate::icons::{self, Icon};
use crate::media::FrameSlot;
use crate::theme::{Tokens, ds};

fn button(
    ui: &mut Ui,
    label: &str,
    fill: Color32,
    text: Color32,
    stroke: Stroke,
    width: f32,
) -> Response {
    let button = egui::Button::new(
        RichText::new(label)
            .font(font_bold(ds::TEXT_LABEL))
            .color(text),
    )
    .fill(fill)
    .stroke(stroke)
    .corner_radius(ds::RADIUS)
    .min_size(vec2(width, ds::CONTROL_HEIGHT));
    // A left-aligned parent would push the label to the edge of a wide button.
    ui.allocate_ui_with_layout(
        vec2(width, ds::CONTROL_HEIGHT),
        egui::Layout::centered_and_justified(egui::Direction::LeftToRight),
        |ui| ui.add(button),
    )
    .inner
}

pub fn primary_button(ui: &mut Ui, label: &str, width: f32) -> Response {
    let t = Tokens::of(ui);
    button(
        ui,
        label,
        t.primary_strong,
        t.on_primary,
        Stroke::NONE,
        width,
    )
}

pub fn secondary_button(ui: &mut Ui, label: &str, width: f32) -> Response {
    let t = Tokens::of(ui);
    button(
        ui,
        label,
        t.muted_bg,
        t.heading,
        Stroke::new(1.0, t.border),
        width,
    )
}

/// Labelled single-line field, 48px high.
pub fn text_field(
    ui: &mut Ui,
    label: &str,
    value: &mut String,
    hint: &str,
    width: f32,
) -> Response {
    let t = Tokens::of(ui);
    let title = ui.label(
        RichText::new(label)
            .font(font_medium(ds::TEXT_SMALL))
            .color(t.heading),
    );
    ui.add(
        egui::TextEdit::singleline(value)
            .hint_text(RichText::new(hint).color(t.muted_fg))
            .margin(Margin::symmetric(14, 12))
            .align(egui::Align2::LEFT_CENTER)
            .desired_width(width - 28.0)
            .min_size(vec2(width, ds::CONTROL_HEIGHT)),
    )
    .labelled_by(title.id)
}

#[derive(Debug, Clone, Copy)]
pub enum Tone {
    Info,
    Warn,
    Error,
}

pub fn banner(ui: &mut Ui, tone: Tone, text: &str) {
    let t = Tokens::of(ui);
    let (bg, fg) = match tone {
        Tone::Info => (t.info_bg, t.info_fg),
        Tone::Warn => (t.wait_bg, t.wait_fg),
        Tone::Error => (t.bad_bg, t.bad_fg),
    };
    Frame::new()
        .fill(bg)
        .corner_radius(ds::RADIUS)
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.add(egui::Label::new(RichText::new(text).color(fg)).wrap());
        });
}

pub fn card() -> impl Fn(&Tokens) -> Frame {
    |t: &Tokens| {
        Frame::new()
            .fill(t.card)
            .stroke(Stroke::new(1.0, t.border))
            .corner_radius(ds::RADIUS_LG)
            .inner_margin(Margin::same(ds::PAD_COMPACT as i8))
    }
}

/// 44×44 icon-only button with a tooltip.
pub fn icon_button(ui: &mut Ui, icon: Icon, label: &str) -> Response {
    let t = Tokens::of(ui);
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(ds::TAP_TARGET), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Button, true, label));
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(rect, ds::RADIUS, t.muted_bg);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            ds::RADIUS,
            Stroke::new(2.0, t.primary),
            StrokeKind::Inside,
        );
    }
    icons::paint(ui.painter(), rect.shrink(11.0), icon, t.heading);
    response.on_hover_text(label)
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ToolStyle {
    Normal,
    /// Muted / camera off.
    Off,
    /// Toggled on (sharing, chat open).
    Active,
    Danger,
}

/// Compact controls drop the caption; the tooltip still names them.
pub const fn tool_size(compact: bool) -> Vec2 {
    if compact {
        Vec2::new(52.0, ds::TAP_TARGET)
    } else {
        Vec2::new(88.0, 60.0)
    }
}

/// Toolbar control: icon over a caption, or the icon alone when compact.
pub fn tool_button(
    ui: &mut Ui,
    icon: Icon,
    label: &str,
    hint: &str,
    style: ToolStyle,
    compact: bool,
) -> Response {
    let t = Tokens::of(ui);
    let (rect, response) = ui.allocate_exact_size(tool_size(compact), Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(egui::Role::Button, enabled, hint));
    let (mut fill, mut fg) = match style {
        ToolStyle::Normal => (t.muted_bg, t.heading),
        ToolStyle::Off => (t.bad_bg, t.bad_fg),
        ToolStyle::Active => (t.primary_strong, t.on_primary),
        ToolStyle::Danger => (t.danger, Color32::WHITE),
    };
    if !enabled {
        (fill, fg) = (t.muted_bg, t.muted_fg);
    }
    ui.painter().rect_filled(rect, ds::RADIUS, fill);
    if enabled && (response.hovered() || response.has_focus()) {
        ui.painter().rect_stroke(
            rect,
            ds::RADIUS,
            Stroke::new(2.0, t.primary),
            StrokeKind::Inside,
        );
    }
    let icon_y = if compact {
        rect.center().y
    } else {
        rect.top() + 21.0
    };
    let icon_rect = Rect::from_center_size(pos2(rect.center().x, icon_y), Vec2::splat(22.0));
    icons::paint(ui.painter(), icon_rect, icon, fg);
    if !compact {
        ui.painter().text(
            pos2(rect.center().x, rect.bottom() - 13.0),
            Align2::CENTER_CENTER,
            label,
            font_medium(ds::TEXT_BADGE),
            fg,
        );
    }
    response.on_hover_text(hint).on_disabled_hover_text(hint)
}

/// One line of text cut with "…" at `max_width`.
pub fn elided(
    ui: &Ui,
    text: &str,
    font: egui::FontId,
    color: Color32,
    max_width: f32,
) -> Arc<egui::Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = TextWrapping::truncate_at_width(max_width.max(0.0));
    ui.painter().layout_job(job)
}

/// First letters of the first and last word ("Nguyễn Văn An" → "NA").
pub fn initials(name: &str) -> String {
    let mut words = name.split_whitespace();
    let first = words.next().and_then(|w| w.chars().next());
    let last = words.last().and_then(|w| w.chars().next());
    first
        .into_iter()
        .chain(last)
        .flat_map(char::to_uppercase)
        .collect()
}

pub fn paint_initials(ui: &Ui, rect: Rect, name: &str) {
    let t = Tokens::of(ui);
    let radius = (rect.height().min(rect.width()) * 0.22).clamp(20.0, 56.0);
    ui.painter()
        .circle_filled(rect.center(), radius, t.primary_strong);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        initials(name),
        font_bold(radius * 0.75),
        t.on_primary,
    );
}

/// GPU textures for live video, re-uploaded only when a new frame arrived.
#[derive(Default)]
pub struct Textures(HashMap<String, (u64, TextureHandle)>);

impl Textures {
    pub fn update(
        &mut self,
        ctx: &egui::Context,
        key: &str,
        slot: &FrameSlot,
    ) -> Option<TextureHandle> {
        let (seq, frame) = slot.latest()?;
        // Video is opaque, so no per-pixel alpha multiplication is needed.
        let image =
            || ColorImage::from_rgba_premultiplied([frame.width, frame.height], &frame.rgba);
        match self.0.get_mut(key) {
            Some((seen, texture)) => {
                if *seen != seq {
                    texture.set(image(), TextureOptions::LINEAR);
                    *seen = seq;
                }
                Some(texture.clone())
            }
            None => {
                let texture = ctx.load_texture(key, image(), TextureOptions::LINEAR);
                self.0.insert(key.to_owned(), (seq, texture.clone()));
                Some(texture)
            }
        }
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

/// Fill `rect`, cropping the overflow (camera pictures).
pub fn paint_cover(ui: &Ui, rect: Rect, texture: &TextureHandle) {
    let size = texture.size_vec2();
    let have = size.x / size.y;
    let want = rect.width() / rect.height();
    let uv = if have > want {
        let w = want / have;
        Rect::from_min_max(pos2((1.0 - w) / 2.0, 0.0), pos2((1.0 + w) / 2.0, 1.0))
    } else {
        let h = have / want;
        Rect::from_min_max(pos2(0.0, (1.0 - h) / 2.0), pos2(1.0, (1.0 + h) / 2.0))
    };
    egui::Image::from_texture((texture.id(), size))
        .uv(uv)
        .corner_radius(ds::RADIUS)
        .paint_at(ui, rect);
}

/// Show the whole picture inside `rect` (shared screens).
pub fn paint_contain(ui: &Ui, rect: Rect, texture: &TextureHandle) {
    let size = texture.size_vec2();
    let scale = (rect.width() / size.x).min(rect.height() / size.y);
    let fitted = Rect::from_center_size(rect.center(), size * scale);
    egui::Image::from_texture((texture.id(), size)).paint_at(ui, fitted);
}

#[cfg(test)]
mod tests {
    use super::initials;

    #[test]
    fn initials_use_first_and_last_word() {
        assert_eq!(initials("Nguyễn Văn An"), "NA");
        assert_eq!(initials("  đào  "), "Đ");
        assert_eq!(initials(""), "");
    }
}

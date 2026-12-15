//! VietSoft design tokens, shared with VietCalendar's desktop app (light and dark).
use eframe::egui::{self, Color32, CornerRadius, FontId, Stroke, Style, TextStyle, Visuals};

use crate::fonts::{font_bold, font_medium, font_regular};

pub mod ds {
    use eframe::egui::CornerRadius;

    pub const PAD: f32 = 32.0;
    pub const GAP: f32 = 16.0;
    pub const PAD_COMPACT: f32 = 20.0;
    pub const GAP_COMPACT: f32 = 10.0;

    pub const RADIUS_SM: CornerRadius = CornerRadius::same(8);
    pub const RADIUS: CornerRadius = CornerRadius::same(12);
    pub const RADIUS_LG: CornerRadius = CornerRadius::same(20);
    pub const RADIUS_PILL: CornerRadius = CornerRadius::same(255);

    pub const TOPBAR_HEIGHT: f32 = 64.0;
    pub const TAP_TARGET: f32 = 44.0;
    pub const CONTROL_HEIGHT: f32 = 48.0;

    pub const TEXT_H1: f32 = 28.0;
    pub const TEXT_H2: f32 = 21.6;
    pub const TEXT_H3: f32 = 18.4;
    pub const TEXT_LABEL: f32 = 15.2;
    pub const TEXT_SMALL: f32 = 14.0;
    pub const TEXT_BADGE: f32 = 12.5;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tokens {
    pub dark: bool,
    pub bg: Color32,
    pub card: Color32,
    pub heading: Color32,
    pub fg: Color32,
    pub muted_bg: Color32,
    pub muted_fg: Color32,
    pub border: Color32,
    pub primary_strong: Color32,
    pub primary: Color32,
    pub secondary: Color32,
    pub on_primary: Color32,
    pub danger: Color32,
    pub danger_fg: Color32,
    pub ok_bg: Color32,
    pub ok_fg: Color32,
    pub wait_bg: Color32,
    pub wait_fg: Color32,
    pub bad_bg: Color32,
    pub bad_fg: Color32,
    pub info_bg: Color32,
    pub info_fg: Color32,
}

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

impl Tokens {
    pub const fn new(dark: bool) -> Self {
        if dark {
            Self {
                dark,
                bg: rgb(0x000000),
                card: rgb(0x1c1c1e),
                heading: rgb(0xf5f5f7),
                fg: rgb(0xd1d1d6),
                muted_bg: rgb(0x2c2c2e),
                muted_fg: rgb(0xa1a1a6),
                border: rgb(0x38383a),
                primary_strong: rgb(0x5e5ce6),
                primary: rgb(0x8e8cf5),
                secondary: rgb(0xa5a4f7),
                on_primary: rgb(0xffffff),
                danger: rgb(0xdc2626),
                danger_fg: rgb(0xfca5a5),
                ok_bg: rgb(0x163a24),
                ok_fg: rgb(0xbbf7d0),
                wait_bg: rgb(0x3d2a06),
                wait_fg: rgb(0xfde68a),
                bad_bg: rgb(0x3f1010),
                bad_fg: rgb(0xfecaca),
                info_bg: rgb(0x25244a),
                info_fg: rgb(0xd6d5fb),
            }
        } else {
            Self {
                dark,
                bg: rgb(0xf5f5f7),
                card: rgb(0xffffff),
                heading: rgb(0x1d1d1f),
                fg: rgb(0x3a3a3c),
                muted_bg: rgb(0xefeff2),
                muted_fg: rgb(0x626267),
                border: rgb(0xe0e0e5),
                primary_strong: rgb(0x4338ca),
                primary: rgb(0x5b5bd6),
                secondary: rgb(0x6366f1),
                on_primary: rgb(0xffffff),
                danger: rgb(0xdc2626),
                danger_fg: rgb(0xb91c1c),
                ok_bg: rgb(0xe8f5ec),
                ok_fg: rgb(0x166534),
                wait_bg: rgb(0xfdf3dc),
                wait_fg: rgb(0x8a4b08),
                bad_bg: rgb(0xfdecec),
                bad_fg: rgb(0x991b1b),
                info_bg: rgb(0xececfb),
                info_fg: rgb(0x3730a3),
            }
        }
    }

    pub fn of(ui: &egui::Ui) -> Self {
        Self::new(ui.visuals().dark_mode)
    }
}

/// Apply the tokens to egui. Follows VietCalendar's `apply_theme`.
pub fn apply(ctx: &egui::Context, dark: bool) {
    let t = Tokens::new(dark);
    let mut v = if dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };
    v.panel_fill = t.bg;
    v.window_fill = t.card;
    v.extreme_bg_color = t.card;
    v.faint_bg_color = t.muted_bg;
    v.override_text_color = Some(t.fg);
    v.error_fg_color = t.danger_fg;
    v.warn_fg_color = t.wait_fg;
    v.selection.bg_fill = t.info_bg;
    v.selection.stroke = Stroke::new(2.0, if dark { t.secondary } else { t.primary_strong });
    for (w, fill, stroke) in [
        (&mut v.widgets.noninteractive, t.card, t.border),
        (&mut v.widgets.inactive, t.muted_bg, t.border),
        (&mut v.widgets.hovered, t.muted_bg, t.secondary),
        (&mut v.widgets.active, t.info_bg, t.primary),
        (&mut v.widgets.open, t.muted_bg, t.primary),
    ] {
        w.bg_fill = fill;
        w.weak_bg_fill = fill;
        w.bg_stroke = Stroke::new(1.0, stroke);
        w.fg_stroke = Stroke::new(1.0, t.heading);
        w.corner_radius = CornerRadius::same(12);
    }
    v.window_corner_radius = ds::RADIUS_LG;
    v.window_stroke = Stroke::new(1.0, t.border);
    v.menu_corner_radius = ds::RADIUS;

    let mut style = Style {
        visuals: v,
        ..Default::default()
    };
    for (text, font) in [
        (TextStyle::Heading, font_bold(ds::TEXT_H3)),
        (TextStyle::Body, font_regular(ds::TEXT_SMALL)),
        (TextStyle::Button, font_medium(ds::TEXT_SMALL)),
        (TextStyle::Small, font_medium(ds::TEXT_BADGE)),
        (TextStyle::Monospace, FontId::monospace(ds::TEXT_SMALL)),
    ] {
        style.text_styles.insert(text, font);
    }
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(14.0, 8.0);
    style.spacing.interact_size = egui::vec2(ds::TAP_TARGET, ds::TAP_TARGET);
    style.spacing.combo_height = 240.0;
    // Selectable labels would swallow clicks on tiles and headers.
    style.interaction.selectable_labels = false;

    let theme = if dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };
    ctx.set_theme(theme);
    ctx.set_style_of(theme, style);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(c: Color32) -> f32 {
        let f = |c: u8| {
            let v = c as f32 / 255.0;
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * f(c.r()) + 0.7152 * f(c.g()) + 0.0722 * f(c.b())
    }

    #[test]
    fn text_pairs_meet_contrast() {
        for dark in [false, true] {
            let t = Tokens::new(dark);
            for (fg, bg) in [
                (t.heading, t.bg),
                (t.fg, t.card),
                (t.muted_fg, t.card),
                (t.on_primary, t.primary_strong),
                (t.bad_fg, t.bad_bg),
                (t.wait_fg, t.wait_bg),
                (t.info_fg, t.info_bg),
            ] {
                let (a, b) = (luminance(fg), luminance(bg));
                let ratio = (a.max(b) + 0.05) / (a.min(b) + 0.05);
                assert!(ratio >= 4.5, "{fg:?} on {bg:?}: {ratio}");
            }
        }
    }
}

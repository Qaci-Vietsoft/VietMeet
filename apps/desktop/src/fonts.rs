//! Be Vietnam Pro (SIL OFL 1.1, see assets/fonts) with egui's fonts as fallback.
use std::sync::Arc;

use eframe::egui::epaint::text::MissingGlyphPolicy;
use eframe::egui::{self, FontData, FontDefinitions, FontFamily, FontId};

pub fn font_regular(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn font_medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("vs_medium".into()))
}

pub fn font_bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("vs_bold".into()))
}

/// Where the operating system keeps its colour emoji font.
const SYSTEM_EMOJI_FONTS: [&str; 7] = [
    "/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf",
    "/usr/share/fonts/noto/NotoColorEmoji.ttf",
    "/usr/share/fonts/google-noto-color-emoji/NotoColorEmoji.ttf",
    "/usr/share/fonts/truetype/noto-color-emoji/NotoColorEmoji.ttf",
    "/usr/share/fonts/NotoColorEmoji.ttf",
    r"C:\Windows\Fonts\seguiemj.ttf",
    "/System/Library/Fonts/Apple Color Emoji.ttc",
];

fn system_emoji_font() -> Option<Vec<u8>> {
    SYSTEM_EMOJI_FONTS
        .iter()
        .find_map(|path| std::fs::read(path).ok())
}

pub fn install(ctx: &egui::Context) {
    // User messages and emoji reactions may contain glyphs outside Be Vietnam Pro;
    // render tofu instead of panicking in debug builds.
    ctx.set_missing_glyph_policy(MissingGlyphPolicy::Tofu);
    let mut fonts = FontDefinitions::default();
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    let faces: [(&str, FontFamily, &'static [u8]); 3] = [
        (
            "bvp400",
            FontFamily::Proportional,
            include_bytes!("../assets/fonts/BeVietnamPro-Regular.ttf"),
        ),
        (
            "bvp500",
            FontFamily::Name("vs_medium".into()),
            include_bytes!("../assets/fonts/BeVietnamPro-Medium.ttf"),
        ),
        (
            "bvp700",
            FontFamily::Name("vs_bold".into()),
            include_bytes!("../assets/fonts/BeVietnamPro-Bold.ttf"),
        ),
    ];
    for (name, family, bytes) in faces {
        fonts
            .font_data
            .insert(name.into(), Arc::new(FontData::from_static(bytes)));
        let mut stack = vec![name.to_owned()];
        stack.extend(fallback.iter().cloned());
        fonts.families.insert(family, stack);
    }
    // Reactions and message text show emoji in colour when the system has such a font; without
    // one egui's bundled monochrome emoji font (already in `fallback`) draws them.
    if let Some(bytes) = system_emoji_font() {
        fonts
            .font_data
            .insert("emoji_color".into(), Arc::new(FontData::from_owned(bytes)));
        for family in [
            FontFamily::Proportional,
            FontFamily::Name("vs_medium".into()),
            FontFamily::Name("vs_bold".into()),
        ] {
            if let Some(stack) = fonts.families.get_mut(&family) {
                stack.insert(1, "emoji_color".into());
            }
        }
    }
    ctx.set_fonts(fonts);
}

#[cfg(test)]
mod tests {
    use eframe::egui::{self, Color32};
    use vietmeet_client::v1::{MEETING_REACTION_EMOJI, REACTION_EMOJI};

    use super::*;

    #[test]
    fn reaction_emoji_have_visible_glyphs() {
        let ctx = egui::Context::default();
        install(&ctx);
        let mut output = ctx.run_ui(Default::default(), |_| {});
        output.textures_delta.clear();
        for emoji in REACTION_EMOJI.into_iter().chain(MEETING_REACTION_EMOJI) {
            let galley = ctx.fonts_mut(|fonts| {
                fonts.layout_no_wrap(emoji.to_owned(), font_regular(14.0), Color32::BLACK)
            });
            let glyph = &galley.rows[0].glyphs[0];
            assert!(
                glyph.uv_rect.size.x > 0.0,
                "{emoji} is drawn as blank space"
            );
        }
    }
}

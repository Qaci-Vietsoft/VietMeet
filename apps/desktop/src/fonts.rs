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
    ctx.set_fonts(fonts);
}

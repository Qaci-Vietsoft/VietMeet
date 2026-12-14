use desktop::{app::App, config::Config};
use eframe::egui;

fn main() -> eframe::Result {
    env_logger::Builder::from_env(
        env_logger::Env::default()
            .default_filter_or("warn,libwebrtc=error,egui_wgpu=error,desktop=info"),
    )
    .init();
    // macOS asks for camera access before any capture can start.
    #[cfg(target_os = "macos")]
    nokhwa::nokhwa_initialize(|granted| log::info!("camera access granted: {granted}"));

    let config = Config::from_env();
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/vietmeet-icon-128.png"))
        .expect("embedded icon");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("VietMeet")
            .with_app_id("vietmeet")
            .with_icon(icon)
            .with_inner_size([1100.0, 720.0])
            .with_min_inner_size([900.0, 600.0]),
        ..Default::default()
    };
    eframe::run_native(
        "VietMeet",
        options,
        Box::new(move |cc| Ok(Box::new(App::new(&cc.egui_ctx, config)?))),
    )
}

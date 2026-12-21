use desktop::{app::App, config::Config, single_instance};
use eframe::egui;

fn main() -> eframe::Result {
    match std::env::args_os()
        .nth(1)
        .as_deref()
        .and_then(|arg| arg.to_str())
    {
        Some("--version" | "-V") => {
            println!("VietMeet {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Some("--help" | "-h") => {
            println!(
                "Usage: vietmeet [OPTIONS] [vietmeet://LINK]\n\n\
                 Options:\n  -h, --help     Print help\n  -V, --version  Print version"
            );
            return Ok(());
        }
        _ => {}
    }

    env_logger::Builder::from_env(
        env_logger::Env::default()
            .default_filter_or("warn,libwebrtc=error,egui_wgpu=error,desktop=info"),
    )
    .init();
    // macOS asks for camera access before any capture can start.
    #[cfg(target_os = "macos")]
    nokhwa::nokhwa_initialize(|granted| log::info!("camera access granted: {granted}"));

    let config = Config::from_env();
    // A deep link goes to the running instance, if there is one.
    if let Some(link) = std::env::args()
        .skip(1)
        .find(|a| a.to_lowercase().starts_with("vietmeet://"))
        && single_instance::forward(&config.data_dir, &link)
    {
        return Ok(());
    }
    let data_dir = config.data_dir.clone();
    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/vietmeet-icon-128.png"))
        .expect("embedded icon");
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("VietMeet")
            .with_app_id("vietmeet")
            .with_icon(icon)
            .with_inner_size([1100.0, 720.0])
            .with_min_inner_size([640.0, 480.0]),
        ..Default::default()
    };
    eframe::run_native(
        "VietMeet",
        options,
        Box::new(move |cc| {
            let mut app = App::new(&cc.egui_ctx, config)?;
            let ctx = cc.egui_ctx.clone();
            app.link_inbox = single_instance::listen(&data_dir, move || ctx.request_repaint());
            Ok(Box::new(app))
        }),
    )
}

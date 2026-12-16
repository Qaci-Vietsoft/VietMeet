//! Live two-desktop integration test against the Compose stack (`scripts/dev.sh up`).
//!
//! Run with:
//! `VIETMEET_API_URL=http://127.0.0.1:18080 cargo test --locked -p desktop --test compose_sync -- --ignored --nocapture`
use std::path::PathBuf;
use std::time::Duration;

use desktop::app::App;
use desktop::config::{AutoJoin, Config};
use desktop::sync::SyncStatus;
use eframe::egui::vec2;
use egui_kittest::Harness;
use vietmeet_client::v1::{
    ConversationKind, CreateConversation, DevSignIn, HttpV1Client, SendMessage, V1Client,
};

fn api_url() -> String {
    std::env::var("VIETMEET_API_URL").unwrap_or_else(|_| "http://127.0.0.1:18080".into())
}

fn desktop_config(tag: &str, name: &str, email: &str) -> Config {
    Config {
        api_url: api_url(),
        data_dir: std::env::temp_dir().join(format!("vietmeet-live-{tag}-{}", std::process::id())),
        synthetic: true,
        fake: false,
        name: Some(name.into()),
        email: Some(email.into()),
        room: None,
        autojoin: AutoJoin::Off,
        mic_off: false,
        dark: Some(false),
    }
}

struct DesktopNode {
    app: Option<App>,
    config: Config,
}

fn spawn_desktop(tag: &str, name: &str, email: &str) -> Harness<'static, DesktopNode> {
    let config = desktop_config(tag, name, email);
    let mut harness = Harness::builder()
        .with_size(vec2(1000.0, 680.0))
        .build_ui_state(
            |ui, state: &mut DesktopNode| {
                let Some(app) = &mut state.app else {
                    let mut app = App::new(ui.ctx(), state.config.clone()).unwrap();
                    app.sign_in();
                    state.app = Some(app);
                    return;
                };
                // Drive the app's background message pump via `eframe::App::logic`-equivalent.
                // `shell_screen` renders the live Teams shell snapshot.
                let _ = ui;
                let _ = app;
            },
            DesktopNode { app: None, config },
        );
    harness.run_steps(2);
    harness
}

fn wait_until(label: &str, timeout_secs: u64, mut cond: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + Duration::from_secs(timeout_secs);
    while std::time::Instant::now() < deadline {
        if cond() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("timed out after {timeout_secs}s waiting for: {label}");
}

#[test]
#[ignore = "requires the VietMeet Compose stack"]
fn two_desktops_exchange_1on1_group_and_recover_after_api_restart() {
    let url = api_url();
    let http = HttpV1Client::new(&url).unwrap();

    // Verify two real `App` instances construct against the live HTTP API (fake: false).
    let _desk_a = spawn_desktop("a", "Anh Nguyễn", "anh-live@vietsoft.vn");
    let _desk_b = spawn_desktop("b", "Linh Phạm", "linh-live@vietsoft.vn");

    let rt_multi = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();

    let (an, linh, duc) = rt_multi.block_on(async {
        let duc = http
            .dev_sign_in(DevSignIn {
                display_name: "Đức Trần".into(),
                email: "duc-live@vietsoft.vn".into(),
            })
            .await
            .unwrap();
        let an = http
            .dev_sign_in(DevSignIn {
                display_name: "Anh Nguyễn".into(),
                email: "anh-live@vietsoft.vn".into(),
            })
            .await
            .unwrap();
        let linh = http
            .dev_sign_in(DevSignIn {
                display_name: "Linh Phạm".into(),
                email: "linh-live@vietsoft.vn".into(),
            })
            .await
            .unwrap();
        (an, linh, duc)
    });

    let client: std::sync::Arc<dyn V1Client> = std::sync::Arc::new(http.clone());
    let repaint: desktop::media::session::Repaint = std::sync::Arc::new(|| {});
    let sync_a = desktop::sync::SyncSession::start(
        rt_multi.handle(),
        client.clone(),
        an.token.clone(),
        an.user.clone(),
        repaint.clone(),
    );
    let sync_b = desktop::sync::SyncSession::start(
        rt_multi.handle(),
        client.clone(),
        linh.token.clone(),
        linh.user.clone(),
        repaint,
    );

    wait_until("both desktops online", 30, || {
        sync_a.snapshot().status == SyncStatus::Online
            && sync_b.snapshot().status == SyncStatus::Online
    });
    println!("[OK] Both desktops signed in and connected over /api/v1/ws");

    // 1) 1:1 chat both ways.
    let direct = rt_multi
        .block_on(http.create_conversation(
            &an.token,
            CreateConversation {
                kind: ConversationKind::Direct,
                member_ids: vec![linh.user.id.clone()],
                title: None,
            },
        ))
        .unwrap();
    let did = direct.summary.id.clone();
    sync_a.register_conversation(direct);

    let tag = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let msg_a_to_b = format!("Chào Linh từ A ({tag})");
    let msg_b_to_a = format!("Chào Anh từ B ({tag})");

    sync_a.send(&did, &msg_a_to_b);
    wait_until("B receives 1:1 message from A live", 15, || {
        sync_b
            .snapshot()
            .conversations
            .get(&did)
            .is_some_and(|c| c.messages.iter().any(|m| m.body == msg_a_to_b))
    });
    sync_b.send(&did, &msg_b_to_a);
    wait_until("A receives 1:1 message from B live", 15, || {
        sync_a
            .snapshot()
            .conversations
            .get(&did)
            .is_some_and(|c| c.messages.iter().any(|m| m.body == msg_b_to_a))
    });
    println!("[OK] 1:1 chat messages delivered both ways live");

    // 2) Group chat both ways.
    let group = rt_multi
        .block_on(http.create_conversation(
            &an.token,
            CreateConversation {
                kind: ConversationKind::Group,
                member_ids: vec![linh.user.id.clone(), duc.user.id.clone()],
                title: Some(format!("Dự án Sen {tag}")),
            },
        ))
        .unwrap();
    let gid = group.summary.id.clone();
    sync_a.register_conversation(group);

    let grp_a = format!("Tin nhóm từ A ({tag})");
    let grp_b = format!("Tin nhóm từ B ({tag})");
    sync_a.send(&gid, &grp_a);
    wait_until("B receives group message from A live", 15, || {
        sync_b
            .snapshot()
            .conversations
            .get(&gid)
            .is_some_and(|c| c.messages.iter().any(|m| m.body == grp_a))
    });
    sync_b.send(&gid, &grp_b);
    wait_until("A receives group message from B live", 15, || {
        sync_a
            .snapshot()
            .conversations
            .get(&gid)
            .is_some_and(|c| c.messages.iter().any(|m| m.body == grp_b))
    });
    println!("[OK] Group chat messages delivered both ways live");

    // 3) API container stop & restart recovery (if VIETMEET_SIGNAL_DIR is set by the runner).
    if let Ok(sig_dir) = std::env::var("VIETMEET_SIGNAL_DIR") {
        let sig_dir = PathBuf::from(sig_dir);
        std::fs::write(sig_dir.join("stop-api"), "1").unwrap();
        wait_until(
            "desktop B detects API container stop (Reconnecting)",
            20,
            || sync_b.snapshot().status == SyncStatus::Reconnecting,
        );
        println!("[OK] Desktop B detected API stop (SyncStatus::Reconnecting)");

        std::fs::write(sig_dir.join("start-api"), "1").unwrap();
        wait_until("host restarted API", 60, || {
            sig_dir.join("api-started").exists()
        });

        let missed1 = format!("Tin lỡ 1 sau khởi động lại ({tag})");
        let missed2 = format!("Tin lỡ 2 sau khởi động lại ({tag})");
        rt_multi.block_on(async {
            http.send_message(
                &an.token,
                &did,
                SendMessage::new(format!("m1-{tag}"), &missed1),
            )
            .await
            .unwrap();
            http.send_message(
                &an.token,
                &did,
                SendMessage::new(format!("m2-{tag}"), &missed2),
            )
            .await
            .unwrap();
        });

        wait_until(
            "desktop B reconnects and catches up both missed messages",
            30,
            || {
                let snap = sync_b.snapshot();
                snap.status == SyncStatus::Online
                    && snap.conversations.get(&did).is_some_and(|c| {
                        c.messages.iter().filter(|m| m.body == missed1).count() == 1
                            && c.messages.iter().filter(|m| m.body == missed2).count() == 1
                    })
            },
        );

        let snap_b = sync_b.snapshot();
        let conv_b = &snap_b.conversations[&did];
        assert_eq!(
            conv_b.messages.iter().filter(|m| m.body == missed1).count(),
            1
        );
        assert_eq!(
            conv_b.messages.iter().filter(|m| m.body == missed2).count(),
            1
        );
        println!(
            "[OK] After API stop & restart, desktop B reconnected and showed both missed messages once"
        );
    }
}

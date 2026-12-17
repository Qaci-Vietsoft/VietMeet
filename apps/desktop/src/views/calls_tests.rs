//! M12 on screen: two apps (and a second device) calling through one shared fake server, the
//! Calls tab, the ringing window, the pre-join device check and the network indicator.
use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{self, accesskit::Role, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use vietmeet_client::v1::{DevSignIn, FakeV1Client, V1Client};

use crate::app::{App, AppTab, Devices, Screen};
use crate::config::{Config, Settings};
use crate::media::session::{Quality, Status, View};
use crate::sync::SyncStatus;
use crate::{fonts, theme};

fn config() -> Config {
    Config {
        api_url: String::new(),
        data_dir: std::env::temp_dir().join(format!(
            "vietmeet-call-test-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        )),
        synthetic: true,
        fake: true,
        name: Some("Tôi".into()),
        email: None,
        mic_off: false,
        dark: Some(false),
    }
}

struct World {
    ctx: egui::Context,
    v1: Arc<FakeV1Client>,
}

impl World {
    fn new() -> Self {
        Self {
            ctx: egui::Context::default(),
            v1: Arc::default(),
        }
    }

    /// A signed-in app with its socket connected.
    fn app(&self, name: &str, email: &str) -> App {
        let mut app = App::with_v1_client(&self.ctx, config(), self.v1.clone()).unwrap();
        app.settings.name = name.into();
        app.settings.email = email.into();
        app.sign_in();
        wait(&mut [&mut app], |apps| {
            apps[0]
                .sync
                .as_ref()
                .is_some_and(|s| s.snapshot().status == SyncStatus::Online)
        });
        app
    }
}

fn id(app: &App) -> String {
    app.auth.as_ref().unwrap().user.id.clone()
}

#[track_caller]
fn wait(apps: &mut [&mut App], done: impl Fn(&[&mut App]) -> bool) {
    for _ in 0..200 {
        for app in apps.iter_mut() {
            app.drive_for_test();
        }
        if done(apps) {
            return;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    panic!("timed out");
}

fn current(app: &App) -> Option<&str> {
    app.calls.current.as_ref().map(|c| c.call.id.as_str())
}

#[test]
fn a_declined_call_tells_the_caller_and_stops_ringing() {
    let world = World::new();
    let mut ha = world.app("Hà", "ha@example.test");
    let mut linh = world.app("Linh", "linh@example.test");

    ha.call_users(vec![id(&linh)], false);
    wait(&mut [&mut ha, &mut linh], |a| {
        a[0].calls.outgoing.is_some() && a[1].calls.incoming.len() == 1
    });
    assert_eq!(linh.calls.incoming[0].caller.display_name, "Hà");

    // A second call while one rings is refused.
    ha.call_users(vec![id(&linh)], false);
    assert!(ha.calls.note.as_deref().unwrap().contains("cuộc gọi khác"));

    let call = linh.calls.incoming[0].id.clone();
    linh.decline_call(&call);
    wait(&mut [&mut ha, &mut linh], |a| a[0].calls.outgoing.is_none());
    assert_eq!(ha.calls.note.as_deref(), Some("Không nhận cuộc gọi"));
    assert!(linh.calls.incoming.is_empty());
}

#[test]
fn answering_connects_both_and_stops_the_other_device() {
    let world = World::new();
    let mut ha = world.app("Hà", "ha@example.test");
    let mut desk = world.app("Linh", "linh@example.test");
    let mut laptop = world.app("Linh", "linh@example.test");

    ha.call_users(vec![id(&desk)], true);
    wait(&mut [&mut ha, &mut desk, &mut laptop], |a| {
        a[1].calls.incoming.len() == 1 && a[2].calls.incoming.len() == 1
    });
    let call = desk.calls.incoming[0].id.clone();
    desk.answer_call(&call, false);
    wait(&mut [&mut ha, &mut desk, &mut laptop], |a| {
        current(a[0]).is_some() && current(a[1]).is_some() && a[2].calls.incoming.is_empty()
    });
    assert!(laptop.calls.current.is_none());
    assert_eq!(ha.code, desk.code);
    assert!(ha.calls.current.as_ref().unwrap().video);
    assert!(!desk.calls.current.as_ref().unwrap().video);
    assert_eq!(desk.call_title(), "Cuộc gọi với Hà");
    assert_eq!(desk.screen, Screen::PreJoin);

    // The caller hangs up: the callee leaves too.
    ha.leave();
    assert_eq!(ha.tab, AppTab::Calls);
    wait(&mut [&mut ha, &mut desk], |a| a[1].calls.current.is_none());
    assert_eq!(desk.screen, Screen::Start);
    assert_eq!(desk.calls.note.as_deref(), Some("Cuộc gọi đã kết thúc."));
}

#[test]
fn an_offline_person_is_unavailable_and_the_call_is_in_the_history() {
    let world = World::new();
    let mut ha = world.app("Hà", "ha@example.test");
    let away = ha
        .runtime()
        .block_on(world.v1.dev_sign_in(DevSignIn {
            email: "linh@example.test".into(),
            display_name: "Linh".into(),
        }))
        .unwrap()
        .user
        .id;

    ha.call_users(vec![away], false);
    wait(&mut [&mut ha], |a| a[0].calls.note.is_some());
    assert_eq!(
        ha.calls.note.as_deref(),
        Some("Người được gọi hiện không liên lạc được.")
    );
    assert!(ha.calls.outgoing.is_none());

    ha.open_calls_tab();
    wait(&mut [&mut ha], |a| !a[0].calls.history.is_empty());
    assert_eq!(ha.calls.history[0].parties[0].user.display_name, "Linh");
}

#[test]
fn speed_dial_adds_and_removes_people() {
    let world = World::new();
    let mut ha = world.app("Hà", "ha@example.test");
    let linh = world.app("Linh", "linh@example.test");
    ha.open_calls_tab();
    ha.set_speed_dial(id(&linh), true);
    wait(&mut [&mut ha], |a| a[0].calls.speed_dial.len() == 1);
    assert_eq!(ha.calls.speed_dial[0].display_name, "Linh");
    ha.set_speed_dial(id(&linh), false);
    wait(&mut [&mut ha], |a| a[0].calls.speed_dial.is_empty());
}

/// Show one part of the app's window.
fn show(app: App, part: fn(&mut App, &mut egui::Ui)) -> Harness<'static, App> {
    let mut ready = false;
    let mut harness = Harness::builder()
        .with_size(vec2(1280.0, 800.0))
        .build_ui_state(
            move |ui, app: &mut App| {
                // Fonts become usable on the frame after they are installed.
                if !ready {
                    fonts::install(ui.ctx());
                    theme::apply(ui.ctx(), false);
                    ready = true;
                    return;
                }
                part(app, ui);
            },
            app,
        );
    harness.run_steps(4);
    harness
}

#[test]
fn the_ringing_window_and_the_calls_tab_show_who_and_offer_actions() {
    let world = World::new();
    let mut ha = world.app("Hà", "ha@example.test");
    let mut linh = world.app("Linh", "linh@example.test");
    ha.call_users(vec![id(&linh)], true);
    wait(&mut [&mut ha, &mut linh], |a| {
        a[1].calls.incoming.len() == 1
    });

    let mut ringing = show(linh, App::call_windows);
    for label in ["Trả lời", "Trả lời bằng video", "Từ chối"] {
        ringing.get_by_role_and_label(Role::Button, label);
    }
    ringing
        .get_by_role_and_label(Role::Button, "Từ chối")
        .click();
    ringing.run_steps(2);
    assert!(ringing.state().calls.incoming.is_empty());

    wait(&mut [&mut ha], |a| a[0].calls.outgoing.is_none());
    ha.open_calls_tab();
    wait(&mut [&mut ha], |a| !a[0].calls.history.is_empty());
    let tab = show(ha, App::calls_pane);
    tab.get_by_label("Quay số nhanh");
    tab.get_by_label("Lịch sử cuộc gọi");
    tab.get_by_label("Bị từ chối");
    tab.get_by_role_and_label(Role::Button, "Gọi lại");
}

fn prejoin_app(world: &World) -> App {
    let mut app = world.app("Hà", "ha@example.test");
    app.enter_prejoin("abc-defg-hij".into());
    app
}

#[test]
fn prejoin_tests_the_speaker_and_explains_a_blocked_microphone() {
    let world = World::new();
    let mut harness = show(prejoin_app(&world), App::prejoin_screen);
    harness
        .get_by_role_and_label(Role::Button, "Thử loa")
        .click();
    harness.run_steps(2);
    assert_eq!(harness.state().device_check.chimes, 1);
    harness.get_by_label("Mức âm mic 40%");

    harness.state_mut().device_check.blocked = true;
    harness.run_steps(2);
    harness.get_by_label_contains("tham gia với mic tắt");
}

#[test]
fn noise_suppression_is_on_at_first_and_stays_off_once_turned_off() {
    let world = World::new();
    let app = prejoin_app(&world);
    assert!(!app.settings.noise_suppression_off);
    let mut harness = show(app, App::prejoin_screen);
    harness.get_by_label("Khử tiếng ồn").click();
    harness.run_steps(2);
    let app = harness.state_mut();
    assert!(app.settings.noise_suppression_off);
    app.settings.save(&app.config.data_dir);
    assert!(Settings::load(&app.config.data_dir).noise_suppression_off);
}

#[test]
fn an_unplugged_device_falls_back_and_the_others_stay_chosen() {
    let world = World::new();
    let mut app = world.app("Hà", "ha@example.test");
    let camera = |name: &str, i: u32| (name.to_owned(), nokhwa::utils::CameraIndex::Index(i));
    app.devices.cameras = vec![camera("Laptop", 0), camera("USB", 1)];
    app.camera = 1;
    let listed = |cameras| Devices {
        cameras,
        ..Default::default()
    };
    // Another one is plugged in ahead of the chosen camera.
    app.apply_device_list(listed(vec![
        camera("Mới", 2),
        camera("Laptop", 0),
        camera("USB", 1),
    ]));
    assert_eq!(app.camera, 2);
    app.apply_device_list(listed(vec![camera("Laptop", 0)]));
    assert_eq!(app.camera, 0);
}

#[test]
fn the_meeting_says_how_the_connection_is_and_opens_the_device_window() {
    let world = World::new();
    let mut app = world.app("Hà", "ha@example.test");
    app.screen = Screen::Meeting;
    app.code = "abc-defg-hij".into();
    let meeting = |app: &mut App, ui: &mut egui::Ui| {
        let quality = match app.draft.as_str() {
            "poor" => Quality::Poor,
            _ => Quality::Good,
        };
        let status = match app.draft.as_str() {
            "lost" => Status::Reconnecting,
            _ => Status::Connected,
        };
        let view = View {
            status,
            quality,
            ..Default::default()
        };
        app.room.last_poll = Some(std::time::Instant::now());
        app.meeting_layout(ui, &view, true);
        app.device_window(ui);
    };
    let mut harness = show(app, meeting);
    harness.get_by_label("Kết nối tốt");
    for (state, label) in [
        ("poor", "Mạng yếu"),
        ("lost", "Mất kết nối"),
        ("", "Kết nối tốt"),
    ] {
        harness.state_mut().draft = state.into();
        harness.run_steps(2);
        harness.get_by_label(label);
    }
    harness
        .get_by_role_and_label(Role::Button, "Đổi mic, loa, camera")
        .click();
    harness.run_steps(6);
    harness.get_by_role_and_label(Role::Button, "Thử loa");
    harness
        .get_by_role_and_label(Role::Button, "Đóng thiết bị")
        .click();
    harness.run_steps(4);
    assert!(!harness.state().device_check.open);
}

#[test]
fn the_device_window_mutes_the_mic_and_tests_it_without_leaving_the_meeting() {
    let world = World::new();
    let mut app = world.app("Hà", "ha@example.test");
    app.screen = Screen::Meeting;
    app.code = "abc-defg-hij".into();
    app.device_check.open = true;
    let mut harness = show(app, |app, ui| app.device_window(ui));
    harness.run_steps(2);
    harness.get_by_label("Mic của bạn đang bật");
    harness
        .get_by_role_and_label(Role::Button, "Tắt tiếng mic")
        .click();
    harness.run_steps(2);
    assert!(harness.state().settings.mic_off);
    harness.get_by_label("Mic của bạn đang tắt");
    harness.get_by_role_and_label(Role::Button, "Bật tiếng mic");
    harness
        .get_by_role_and_label(Role::Button, "Thử mic")
        .click();
    harness.run_steps(2);
    assert!(matches!(
        harness.state().device_check.mic_test,
        crate::views::devices::MicTest::Recording { .. }
    ));
    harness.get_by_label("Đang ghi âm thử… nói vài câu");
    // Still in the meeting; closing the window drops the test.
    harness
        .get_by_role_and_label(Role::Button, "Đóng thiết bị")
        .click();
    harness.run_steps(2);
    assert!(matches!(
        harness.state().device_check.mic_test,
        crate::views::devices::MicTest::Idle
    ));
    assert_eq!(harness.state().screen, Screen::Meeting);
}

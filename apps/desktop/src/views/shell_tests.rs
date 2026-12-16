//! Headless egui tests for the M1 Teams shell, dev sign-in, chat list,
//! collapsible list pane, new chat dialog and PoC Lịch tab.
use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{self, accesskit::Role, vec2};
use egui_kittest::{Harness, kittest::Queryable};

use crate::app::{App, AppTab};
use crate::config::{AutoJoin, Config};
use crate::sync::SyncStatus;
use crate::v1_client::FakeV1Client;
use crate::{fonts, theme};

fn test_config() -> Config {
    Config {
        api_url: String::new(),
        data_dir: std::env::temp_dir().join(format!("vietmeet-shell-test-{}", std::process::id())),
        synthetic: true,
        fake: true,
        name: Some("Nguyễn Văn An".into()),
        email: Some("an@vietsoft.vn".into()),
        room: None,
        autojoin: AutoJoin::Off,
        mic_off: false,
        dark: Some(false),
    }
}

struct ShellHarness {
    app: Option<App>,
    signed_in: bool,
    fake: Arc<FakeV1Client>,
}

fn open_shell(size: egui::Vec2, signed_in: bool) -> Harness<'static, ShellHarness> {
    let fake = Arc::new(FakeV1Client::new());
    let mut harness = Harness::builder().with_size(size).build_ui_state(
        |ui, state: &mut ShellHarness| {
            let Some(app) = &mut state.app else {
                let mut app =
                    App::with_v1_client(ui.ctx(), test_config(), state.fake.clone()).unwrap();
                fonts::install(ui.ctx());
                theme::apply(ui.ctx(), false);
                if state.signed_in {
                    app.sign_in();
                }
                state.app = Some(app);
                return;
            };
            app.drive_for_test();
            if app.auth.is_none() {
                app.signin_screen(ui);
            } else {
                app.shell_screen(ui);
            }
        },
        ShellHarness {
            app: None,
            signed_in,
            fake,
        },
    );
    harness.run_steps(4);
    if signed_in {
        // Wait briefly for the async FakeV1Client sign-in and initial sync to complete.
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(15));
            harness.run_steps(2);
            let ready = harness.state().app.as_ref().is_some_and(|a| {
                a.sync
                    .as_ref()
                    .is_some_and(|s| s.snapshot().status == SyncStatus::Online)
            });
            if ready {
                break;
            }
        }
        harness.run_steps(2);
    }
    harness
}

#[test]
fn signin_screen_validates_and_signs_in() {
    let mut harness = open_shell(vec2(1000.0, 680.0), false);
    assert!(harness.query_by_label("Đăng nhập").is_some());
    harness
        .get_by_role_and_label(Role::Button, "Đăng nhập")
        .click();
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(15));
        harness.run_steps(2);
        if harness
            .state()
            .app
            .as_ref()
            .is_some_and(|a| a.auth.is_some())
        {
            break;
        }
    }
    assert!(harness.state().app.as_ref().unwrap().auth.is_some());
}

#[test]
fn shell_shows_all_app_bar_buttons_and_chat_list() {
    let harness = open_shell(vec2(1100.0, 700.0), true);
    for label in [
        "Hoạt động",
        "Trò chuyện",
        "Nhóm",
        "Lịch",
        "Cuộc gọi",
        "Tệp",
        "Cài đặt",
    ] {
        assert!(
            harness
                .query_by_role_and_label(Role::Button, label)
                .is_some(),
            "missing app bar button: {label}"
        );
    }
    // Seeded 1:1 and group conversations appear in the list pane.
    assert!(
        harness
            .query_by_role_and_label(Role::Button, "Trần Thị Linh")
            .is_some(),
        "seeded 1:1 chat should appear"
    );
    assert!(
        harness
            .query_by_role_and_label(Role::Button, "Dự án Sen")
            .is_some(),
        "seeded group chat should appear"
    );
}

#[test]
fn narrow_window_collapses_list_pane_and_toggles_via_sidebar_button() {
    let mut harness = open_shell(vec2(800.0, 600.0), true);
    // Start with list pane collapsed on a narrow window.
    harness.state_mut().app.as_mut().unwrap().list_pane_open = false;
    harness.run_steps(2);
    assert!(
        harness
            .query_by_role_and_label(Role::Button, "Hiện danh sách trò chuyện")
            .is_some(),
        "narrow window should show sidebar toggle button"
    );
    assert!(
        harness
            .query_by_role_and_label(Role::Button, "Dự án Sen")
            .is_none(),
        "list pane should be hidden when collapsed under 900 px"
    );

    // Clicking the sidebar toggle re-opens the list pane.
    harness
        .get_by_role_and_label(Role::Button, "Hiện danh sách trò chuyện")
        .click();
    harness.run_steps(2);
    assert!(harness.state().app.as_ref().unwrap().list_pane_open);
    assert!(
        harness
            .query_by_role_and_label(Role::Button, "Dự án Sen")
            .is_some(),
        "list pane should appear after toggling open"
    );
}

#[test]
fn lich_tab_reaches_poc_meeting_start_form() {
    let mut harness = open_shell(vec2(1100.0, 700.0), true);
    harness.get_by_role_and_label(Role::Button, "Lịch").click();
    harness.run_steps(2);
    assert_eq!(harness.state().app.as_ref().unwrap().tab, AppTab::Calendar);
    assert!(
        harness
            .query_by_role_and_label(Role::Button, "Tạo phòng")
            .is_some(),
        "Lịch tab should show PoC Tạo phòng button"
    );
    assert!(
        harness
            .query_by_role_and_label(Role::Button, "Vào phòng bằng mã")
            .is_some(),
        "Lịch tab should show PoC Vào phòng bằng mã button"
    );
}

#[test]
fn new_chat_dialog_opens_and_lists_org_people() {
    let mut harness = open_shell(vec2(1100.0, 700.0), true);
    harness
        .get_by_role_and_label(Role::Button, "Trò chuyện mới")
        .click();
    for _ in 0..30 {
        std::thread::sleep(Duration::from_millis(15));
        harness.run_steps(2);
        if !harness
            .state()
            .app
            .as_ref()
            .unwrap()
            .new_chat
            .results
            .is_empty()
        {
            break;
        }
    }
    assert!(harness.state().app.as_ref().unwrap().new_chat.open);
    assert!(
        harness
            .query_by_role_and_label(Role::Button, "Lê Minh Quân")
            .is_some(),
        "people picker should list directory users"
    );
}

#[test]
fn other_tabs_render_empty_state() {
    let mut harness = open_shell(vec2(1100.0, 700.0), true);
    for (label, expected) in [
        ("Hoạt động", AppTab::Activity),
        ("Nhóm", AppTab::Teams),
        ("Cuộc gọi", AppTab::Calls),
        ("Tệp", AppTab::Files),
        ("Cài đặt", AppTab::Settings),
    ] {
        harness.get_by_role_and_label(Role::Button, label).click();
        harness.run_steps(2);
        assert_eq!(harness.state().app.as_ref().unwrap().tab, expected);
    }
}

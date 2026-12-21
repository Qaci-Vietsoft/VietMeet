//! Headless egui tests for the desktop fixes of the v0.1.0 user test
//! (`openspec/changes/fix-desktop-ui-issues`).
use std::time::Duration;

use eframe::egui::{self, accesskit::Role, vec2};
use egui_kittest::kittest::Queryable;

use super::shell_tests::{app_mut, linh_mentions_anh, open_shell, wait_for_activity};
use crate::app::AppTab;

fn pump(harness: &mut egui_kittest::Harness<'static, super::shell_tests::ShellHarness>) {
    for _ in 0..10 {
        std::thread::sleep(Duration::from_millis(15));
        harness.run_steps(2);
    }
}

#[test]
fn profile_menu_closes_on_escape_and_keeps_sign_out_in_view() {
    let mut harness = open_shell(vec2(1100.0, 720.0), true);
    harness
        .get_by_role_and_label(Role::Button, "Tài khoản")
        .click();
    harness.run_steps(3);
    let sign_out = harness.get_by_role_and_label(Role::Button, "Đăng xuất");
    assert!(
        sign_out.rect().bottom() <= 720.0,
        "Đăng xuất is below the window: {:?}",
        sign_out.rect()
    );
    // The theme button of the top bar stays uncovered.
    let theme = harness.get_by_role_and_label(Role::Button, "Chuyển sang giao diện tối");
    assert!(theme.rect().top() < 64.0);

    harness.key_press(egui::Key::Escape);
    harness.run_steps(3);
    assert!(!app_mut(&mut harness).show_account_menu);
    assert!(
        harness
            .query_by_role_and_label(Role::Button, "Đăng xuất")
            .is_none()
    );
}

#[test]
fn own_message_actions_fit_one_row_with_the_rest_in_a_menu() {
    let mut harness = open_shell(vec2(1100.0, 720.0), true);
    let react = harness
        .get_all_by_role_and_label(Role::Button, "Cảm xúc")
        .next()
        .expect("a message");
    let more = harness
        .get_all_by_role_and_label(Role::Button, "…")
        .next()
        .expect("the … menu");
    assert!((react.rect().center().y - more.rect().center().y).abs() < 4.0);
    assert!(
        harness
            .query_by_role_and_label(Role::Button, "Xóa")
            .is_none(),
        "Xóa lives in the … menu"
    );
    more.click();
    harness.run_steps(3);
    harness.get_by_role_and_label(Role::Button, "Xóa");
    harness.get_by_role_and_label(Role::Button, "Sửa");
}

#[test]
fn leaving_activity_clears_its_badge() {
    let mut harness = open_shell(vec2(1100.0, 720.0), true);
    linh_mentions_anh(&harness, "@Anh Nguyễn xem giúp");
    wait_for_activity(&mut harness, 1);
    harness
        .get_by_role_and_label(Role::Button, "Hoạt động")
        .click();
    harness.run_steps(3);
    assert_eq!(
        snapshot_unread(&mut harness),
        1,
        "still unread while viewing"
    );
    harness
        .get_by_role_and_label(Role::Button, "Trò chuyện")
        .click();
    pump(&mut harness);
    assert_eq!(snapshot_unread(&mut harness), 0);
}

fn snapshot_unread(
    harness: &mut egui_kittest::Harness<'static, super::shell_tests::ShellHarness>,
) -> u64 {
    app_mut(harness)
        .sync
        .as_ref()
        .unwrap()
        .snapshot()
        .activity
        .unread
}

#[test]
fn call_ended_note_seen_in_calls_tab_does_not_pop_up_elsewhere() {
    let mut harness = open_shell(vec2(1100.0, 720.0), true);
    app_mut(&mut harness).tab = AppTab::Calls;
    app_mut(&mut harness).calls.note = Some("Cuộc gọi đã kết thúc.".into());
    harness.run_steps(3);
    harness.get_by_label("Cuộc gọi đã kết thúc.");

    harness
        .get_by_role_and_label(Role::Button, "Trò chuyện")
        .click();
    harness.run_steps(3);
    assert!(app_mut(&mut harness).calls.note.is_none());
    assert!(harness.query_by_label("Cuộc gọi đã kết thúc.").is_none());
}

#[test]
fn a_note_nobody_saw_still_pops_up() {
    let mut harness = open_shell(vec2(1100.0, 720.0), true);
    app_mut(&mut harness).calls.note = Some("Không có người trả lời".into());
    harness.run_steps(3);
    harness.get_by_label("Không có người trả lời");
}

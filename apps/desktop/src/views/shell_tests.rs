//! Headless egui tests for the M1 Teams shell, dev sign-in, chat list,
//! collapsible list pane, new chat dialog and PoC Lịch tab.
use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{self, accesskit::Role, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use vietmeet_client::v1::{
    ConversationKind, CreateConversation, DevSignIn, FakeV1Client, SendMessage, V1Client,
};

use crate::app::{App, AppTab};
use crate::config::{AutoJoin, Config};
use crate::sync::SyncStatus;
use crate::{fonts, theme};

fn test_config() -> Config {
    Config {
        api_url: String::new(),
        data_dir: std::env::temp_dir().join(format!(
            "vietmeet-shell-test-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        )),
        synthetic: true,
        fake: true,
        name: Some("Anh Nguyễn".into()),
        email: Some("anh@example.test".into()),
        room: None,
        autojoin: AutoJoin::Off,
        mic_off: false,
        dark: Some(false),
    }
}

/// Seed the shared `FakeV1Client` with a 1:1 chat with Linh Phạm and a group chat "Dự án Sen".
fn seeded_fake() -> Arc<FakeV1Client> {
    let fake = Arc::new(FakeV1Client::default());
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let an = fake
            .dev_sign_in(DevSignIn {
                display_name: "Anh Nguyễn".into(),
                email: "anh@example.test".into(),
            })
            .await
            .unwrap();
        let users = fake.users(&an.token, "", Some(50)).await.unwrap();
        let linh = users
            .iter()
            .find(|u| u.email == "linh@example.test")
            .unwrap()
            .clone();
        let duc = users
            .iter()
            .find(|u| u.email == "duc@example.test")
            .unwrap()
            .clone();
        let direct = fake
            .create_conversation(
                &an.token,
                CreateConversation {
                    kind: ConversationKind::Direct,
                    member_ids: vec![linh.id.clone()],
                    title: None,
                },
            )
            .await
            .unwrap();
        let _ = fake
            .send_message(
                &an.token,
                &direct.summary.id,
                SendMessage::new("seed-1", "Chào Linh!"),
            )
            .await
            .unwrap();
        let _ = fake
            .create_conversation(
                &an.token,
                CreateConversation {
                    kind: ConversationKind::Group,
                    member_ids: vec![linh.id, duc.id],
                    title: Some("Dự án Sen".into()),
                },
            )
            .await
            .unwrap();
    });
    fake
}

struct ShellHarness {
    app: Option<App>,
    signed_in: bool,
    fake: Arc<FakeV1Client>,
}

fn open_shell(size: egui::Vec2, signed_in: bool) -> Harness<'static, ShellHarness> {
    let fake = seeded_fake();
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
    assert!(
        harness
            .query_by_role_and_label(Role::Button, "Linh Phạm")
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
            .query_by_role_and_label(Role::Button, "Đức Trần")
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

#[test]
fn rich_chat_reactions_reply_quote_pins_and_mention_popup() {
    let mut harness = open_shell(vec2(1100.0, 720.0), true);
    // Select the seeded 1:1 chat with Linh Phạm ("Chào Linh!").
    harness
        .get_by_role_and_label(Role::Button, "Linh Phạm")
        .click();
    harness.run_steps(3);

    // Add and toggle 👍 reaction via picker.
    harness
        .get_by_role_and_label(Role::Button, "Cảm xúc")
        .click();
    harness.run_steps(2);
    harness.get_by_role_and_label(Role::Button, "👍").click();
    harness.run_steps(3);
    assert!(
        harness
            .query_by_role_and_label(Role::Button, "👍 1")
            .is_some(),
        "reaction pill 👍 1 should appear"
    );
    harness.get_by_role_and_label(Role::Button, "👍 1").click();
    harness.run_steps(3);
    assert!(
        harness
            .query_by_role_and_label(Role::Button, "👍 1")
            .is_none(),
        "reaction pill should disappear after removing own reaction"
    );

    // Pin message and open pinned list from header.
    harness.get_by_role_and_label(Role::Button, "Ghim").click();
    harness.run_steps(3);
    assert!(
        harness
            .query_by_role_and_label(Role::Button, "Đã ghim (1)")
            .is_some(),
        "header should show Đã ghim (1)"
    );
    harness
        .get_by_role_and_label(Role::Button, "Đã ghim (1)")
        .click();
    harness.run_steps(2);
    assert!(harness.state().app.as_ref().unwrap().show_pins);

    // Start reply with quote.
    harness
        .get_by_role_and_label(Role::Button, "Trả lời")
        .click();
    harness.run_steps(2);
    assert!(harness.state().app.as_ref().unwrap().replying_to.is_some());
    assert!(harness.query_by_label("Hủy trả lời").is_some());

    // Type `@Lin` and verify mention popup inserts `@[Linh Phạm](id) `.
    harness
        .state_mut()
        .app
        .as_mut()
        .unwrap()
        .chat_draft
        .push_str("Chào @Lin");
    harness.run_steps(2);
    assert!(
        harness.query_by_label("Nhắc tên thành viên").is_some(),
        "@ mention popup should appear"
    );
    harness
        .get_by_role_and_label(Role::Button, "Linh Phạm  (linh@example.test)")
        .click();
    harness.run_steps(2);
    let draft = &harness.state().app.as_ref().unwrap().chat_draft;
    assert!(
        draft.starts_with("Chào @[Linh Phạm](") && draft.ends_with(") "),
        "mention should be inserted into draft, got: {draft:?}"
    );
}

#[test]
fn edit_version_history_delete_and_draft_switch() {
    let mut harness = open_shell(vec2(1100.0, 720.0), true);
    harness
        .get_by_role_and_label(Role::Button, "Linh Phạm")
        .click();
    harness.run_steps(3);

    // Edit the seeded message twice.
    for new_text in ["Chào Linh lần 2!", "Chào Linh lần 3!"] {
        harness.get_by_role_and_label(Role::Button, "Sửa").click();
        harness.run_steps(2);
        if let Some((_, buf)) = &mut harness.state_mut().app.as_mut().unwrap().editing_message {
            *buf = new_text.to_owned();
        }
        harness.run_steps(2);
        harness.get_by_role_and_label(Role::Button, "Lưu").click();
        for _ in 0..20 {
            std::thread::sleep(Duration::from_millis(15));
            harness.run_steps(2);
            let done = harness.state().app.as_ref().is_some_and(|a| {
                a.sync.as_ref().is_some_and(|s| {
                    s.snapshot()
                        .conversations
                        .values()
                        .any(|c| c.messages.iter().any(|m| m.body == new_text))
                })
            });
            if done {
                break;
            }
        }
    }

    // Open version history panel via "Đã chỉnh sửa".
    harness
        .get_by_role_and_label(Role::Button, "Đã chỉnh sửa")
        .click();
    harness.run_steps(2);
    assert!(
        harness
            .state()
            .app
            .as_ref()
            .unwrap()
            .version_history_for
            .is_some()
    );
    assert!(
        harness.query_by_label("Lịch sử chỉnh sửa (3)").is_some(),
        "version history should list current + 2 previous versions"
    );

    // Draft saved on conversation switch and restored when switching back.
    harness.state_mut().app.as_mut().unwrap().chat_draft = "Bản nháp cho Linh".into();
    harness
        .get_by_role_and_label(Role::Button, "Dự án Sen")
        .click();
    harness.run_steps(2);
    assert!(
        harness.state().app.as_ref().unwrap().chat_draft.is_empty(),
        "group chat should start with empty draft"
    );
    harness
        .get_by_role_and_label(Role::Button, "Linh Phạm")
        .click();
    harness.run_steps(2);
    assert_eq!(
        harness.state().app.as_ref().unwrap().chat_draft,
        "Bản nháp cho Linh"
    );

    // Delete message and verify placeholder + cleared versions.
    harness.get_by_role_and_label(Role::Button, "Xóa").click();
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(15));
        harness.run_steps(2);
        let deleted = harness.state().app.as_ref().is_some_and(|a| {
            a.sync.as_ref().is_some_and(|s| {
                s.snapshot()
                    .conversations
                    .values()
                    .any(|c| c.messages.iter().any(|m| m.deleted))
            })
        });
        if deleted {
            break;
        }
    }
    assert!(harness.query_by_label("Tin nhắn đã bị xóa").is_some());
}

/// Send `body` into Anh's 1:1 chat with Linh through the shared fake and wait until the app
/// has applied (and cached) it.
fn send_via_fake(harness: &mut Harness<'static, ShellHarness>, body: &str) {
    let fake = harness.state().fake.clone();
    let conv_id = harness
        .state()
        .app
        .as_ref()
        .unwrap()
        .sync
        .as_ref()
        .unwrap()
        .snapshot()
        .conversations
        .values()
        .find(|c| c.summary.kind == ConversationKind::Direct)
        .unwrap()
        .summary
        .id
        .clone();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let token = rt.block_on(async {
        fake.dev_sign_in(DevSignIn {
            display_name: "Anh Nguyễn".into(),
            email: "anh@example.test".into(),
        })
        .await
        .unwrap()
        .token
    });
    rt.block_on(fake.send_message(
        &token,
        &conv_id,
        SendMessage::new(&uuid::Uuid::new_v4().to_string(), body),
    ))
    .unwrap();
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(15));
        harness.run_steps(2);
        let seen = harness.state().app.as_ref().is_some_and(|a| {
            a.sync.as_ref().is_some_and(|s| {
                s.snapshot()
                    .conversations
                    .values()
                    .any(|c| c.messages.iter().any(|m| m.body == body))
            })
        });
        if seen {
            break;
        }
    }
}

fn type_search(harness: &mut Harness<'static, ShellHarness>, query: &str) {
    let app = harness.state_mut().app.as_mut().unwrap();
    app.search_query = query.into();
    app.search.changed_at = Some(std::time::Instant::now());
    for _ in 0..60 {
        std::thread::sleep(Duration::from_millis(15));
        harness.run_steps(2);
        let app = harness.state().app.as_ref().unwrap();
        if app.search.searched == query.trim() && !app.search.loading {
            break;
        }
    }
    harness.run_steps(2);
}

#[test]
fn top_bar_search_finds_unaccented_message_online_and_opens_it() {
    let mut harness = open_shell(vec2(1100.0, 720.0), true);
    send_via_fake(&mut harness, "Biên bản họp tuần này");
    send_via_fake(&mut harness, "Đã duyệt kế hoạch");
    harness
        .get_by_role_and_label(Role::Button, "Dự án Sen")
        .click();
    harness.run_steps(2);

    type_search(&mut harness, "bien ban hop");
    {
        let app = harness.state().app.as_ref().unwrap();
        assert_eq!(app.search.source, crate::search::Source::Online);
        assert_eq!(app.search.messages.len(), 1);
    }
    assert!(harness.query_by_label("Tin nhắn").is_some(), "group header");
    assert!(
        harness
            .query_by_label("Kết quả chỉ từ thiết bị này.")
            .is_none(),
        "online results carry no device-only note"
    );
    // `đ` folds to `d`.
    type_search(&mut harness, "da duyet");
    assert_eq!(
        harness.state().app.as_ref().unwrap().search.messages.len(),
        1
    );

    // People group lists matching directory people.
    type_search(&mut harness, "linh");
    {
        let people = &harness.state().app.as_ref().unwrap().search.people;
        assert!(people.iter().any(|u| u.display_name == "Linh Phạm"));
    }
    assert!(
        harness.query_by_label("Mọi người").is_some(),
        "group header"
    );

    // Opening a message hit selects its chat and clears the box.
    type_search(&mut harness, "bien ban");
    let hit = "Linh Phạm, Anh Nguyễn: Biên bản họp tuần này";
    harness.get_by_role_and_label(Role::Button, hit).click();
    harness.run_steps(3);
    let app = harness.state().app.as_ref().unwrap();
    assert!(app.search_query.is_empty() && !app.search.open);
    assert!(app.scroll_to_message.is_some() || app.highlighted_message.is_some());
}

#[test]
fn top_bar_search_offline_uses_device_cache_and_says_so() {
    let mut harness = open_shell(vec2(1100.0, 720.0), true);
    send_via_fake(&mut harness, "Lịch họp dự án Sen");
    // Searching the device store directly: this is what the offline path shows.
    {
        let app = harness.state_mut().app.as_mut().unwrap();
        let hits = app
            .local_store
            .as_ref()
            .unwrap()
            .search_messages("hop du an", 20);
        assert_eq!(hits.len(), 1);
        app.search_query = "hop du an".into();
        app.search.open = true;
        app.search.searched = "hop du an".into();
        app.search.source = crate::search::Source::Device;
        app.search.messages = hits;
    }
    harness.run_steps(3);
    assert!(
        harness
            .query_by_label("Kết quả chỉ từ thiết bị này.")
            .is_some()
    );
}

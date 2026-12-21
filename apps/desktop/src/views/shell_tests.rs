//! Headless egui tests for the M1 Teams shell, dev sign-in, chat list,
//! collapsible list pane, new chat dialog and Lịch tab.
use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{self, accesskit::Role, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use vietmeet_client::v1::{
    ConversationKind, CreateConversation, DevSignIn, FakeV1Client, SendMessage, V1Client,
};

use crate::app::{App, AppTab};
use crate::config::Config;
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

/// Open the "…" menu (pin, edit, delete) of the first message.
fn open_message_menu(harness: &mut Harness<'static, ShellHarness>) {
    harness
        .get_all_by_role_and_label(Role::Button, "…")
        .next()
        .expect("a message with a \"…\" menu")
        .click();
    harness.run_steps(3);
}

pub(super) struct ShellHarness {
    pub(super) app: Option<App>,
    signed_in: bool,
    pub(super) fake: Arc<FakeV1Client>,
    /// Draw only the in-meeting chat panel.
    meeting_panel: bool,
}

pub(super) fn open_shell(size: egui::Vec2, signed_in: bool) -> Harness<'static, ShellHarness> {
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
            if state.meeting_panel && app.auth.is_some() {
                app.chat_panel(ui);
            } else if app.auth.is_none() {
                app.signin_screen(ui);
            } else {
                app.shell_screen(ui);
                app.call_windows(ui);
            }
        },
        ShellHarness {
            app: None,
            signed_in,
            fake,
            meeting_panel: false,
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
fn lich_tab_shows_meet_now_schedule_and_join_by_code() {
    let mut harness = open_shell(vec2(1100.0, 700.0), true);
    harness.get_by_role_and_label(Role::Button, "Lịch").click();
    settle(&mut harness, |a| a.calendar.loaded);
    assert_eq!(harness.state().app.as_ref().unwrap().tab, AppTab::Calendar);
    harness.get_by_role_and_label(Role::Button, "Họp ngay");
    harness.get_by_role_and_label(Role::Button, "Lên lịch họp");
    harness.get_by_role_and_label(Role::Button, "Vào bằng mã");
    harness.get_by_role_and_label(Role::Button, "Hôm nay");
    assert!(harness.get_all_by_label("Không có cuộc họp").count() >= 7);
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
    open_message_menu(&mut harness);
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
        open_message_menu(&mut harness);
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
        // The store can change after the last frame: redraw so the next click hits the
        // button where it is now.
        harness.run_steps(2);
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
    open_message_menu(&mut harness);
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
    harness.run_steps(2);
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
        SendMessage::new(uuid::Uuid::new_v4().to_string(), body),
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
fn picked_mention_keeps_the_composer_focused_at_the_end() {
    let mut harness = open_shell(vec2(1100.0, 720.0), true);
    harness
        .get_by_role_and_label(Role::Button, "Linh Phạm")
        .click();
    harness.run_steps(3);
    harness.get_by_role(Role::MultilineTextInput).click();
    harness.run_steps(2);
    let type_text = |harness: &mut Harness<'static, ShellHarness>, text: &str| {
        harness
            .input_mut()
            .events
            .push(egui::Event::Text(text.into()));
        harness.run_steps(2);
    };
    for part in ["Chào ", "@", "Lin"] {
        type_text(&mut harness, part);
    }
    assert_eq!(
        harness.state().app.as_ref().unwrap().chat_draft,
        "Chào @Lin",
        "the field keeps focus while the suggestions are open"
    );
    // The panel takes a few frames to fit the shorter list.
    harness.run_steps(4);
    harness
        .get_by_role_and_label(Role::Button, "Linh Phạm  (linh@example.test)")
        .click();
    harness.run_steps(3);
    type_text(&mut harness, "nhé");
    let draft = &harness.state().app.as_ref().unwrap().chat_draft;
    assert!(
        draft.ends_with(") nhé"),
        "typing should continue after the mention, got: {draft:?}"
    );
}

#[test]
fn search_preview_is_plain_text_with_mentions_as_names() {
    let mut harness = open_shell(vec2(1100.0, 720.0), true);
    send_via_fake(&mut harness, "@[Linh Phạm](u-linh) xem **báo cáo** `v2`");
    harness.state_mut().app.as_mut().unwrap().search.open = true;
    type_search(&mut harness, "bao cao");
    assert!(
        harness
            .query_by_label_contains(": @Linh Phạm xem báo cáo v2")
            .is_some()
    );
}

#[test]
fn top_bar_search_panel_grows_to_show_a_whole_result() {
    let mut harness = open_shell(vec2(1100.0, 720.0), true);
    send_via_fake(&mut harness, "Biên bản họp tuần này");
    // The panel first appears with the one-line "searching" state.
    let app = harness.state_mut().app.as_mut().unwrap();
    app.search.open = true;
    app.search.loading = true;
    harness.run_steps(3);
    type_search(&mut harness, "bien ban hop");
    let panel = harness
        .ctx
        .memory(|m| m.area_rect(egui::Id::unique("shell_search_results")))
        .expect("search panel");
    let row = harness
        .get_by_label_contains(": Biên bản họp tuần này")
        .rect();
    assert!(
        row.bottom() <= panel.bottom(),
        "result row {row:?} is cut off by the panel {panel:?}"
    );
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

/// Linh Phạm mentions Anh in the 1:1 chat through the shared fake; returns the message id.
pub(super) fn linh_mentions_anh(harness: &Harness<'static, ShellHarness>, body: &str) -> String {
    let fake = harness.state().fake.clone();
    let app = harness.state().app.as_ref().unwrap();
    let store = app.sync.as_ref().unwrap().snapshot();
    let me = store.me.id.clone();
    let conv_id = store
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
    rt.block_on(async {
        let linh = fake
            .dev_sign_in(DevSignIn {
                display_name: "Linh Phạm".into(),
                email: "linh@example.test".into(),
            })
            .await
            .unwrap();
        let mut request = SendMessage::new(uuid::Uuid::new_v4().to_string(), body);
        request.mentions = vec![me];
        fake.send_message(&linh.token, &conv_id, request)
            .await
            .unwrap()
            .id
    })
}

pub(super) fn wait_for_activity(harness: &mut Harness<'static, ShellHarness>, count: usize) {
    for _ in 0..60 {
        std::thread::sleep(Duration::from_millis(15));
        harness.run_steps(2);
        let n = harness
            .state()
            .app
            .as_ref()
            .and_then(|a| a.sync.as_ref())
            .map_or(0, |s| s.snapshot().activity.items.len());
        if n >= count {
            break;
        }
    }
    harness.run_steps(2);
}

#[test]
fn activity_mention_arrives_live_filters_and_opens_the_message() {
    let mut harness = open_shell(vec2(1100.0, 720.0), true);
    let message_id = linh_mentions_anh(&harness, "@Anh Nguyễn xem giúp báo cáo nhé");
    wait_for_activity(&mut harness, 1);
    {
        let snap = harness
            .state()
            .app
            .as_ref()
            .unwrap()
            .sync
            .as_ref()
            .unwrap()
            .snapshot();
        assert_eq!(snap.activity.unread, 1);
    }

    harness
        .get_by_role_and_label(Role::Button, "Hoạt động")
        .click();
    harness.run_steps(3);
    assert_eq!(harness.state().app.as_ref().unwrap().tab, AppTab::Activity);
    harness.get_by_label_contains("Linh Phạm đã nhắc đến bạn");
    harness.get_by_label("1 chưa đọc");

    // The Reactions filter hides the mention; Mentions shows it again.
    harness
        .get_by_role_and_label(Role::Button, "Cảm xúc")
        .click();
    harness.run_steps(3);
    assert!(
        harness
            .query_by_label_contains("Linh Phạm đã nhắc đến bạn")
            .is_none()
    );
    harness.get_by_label("Không có hoạt động nào trong mục này.");
    harness
        .get_by_role_and_label(Role::Button, "Nhắc đến tôi")
        .click();
    harness.run_steps(3);

    harness
        .get_by_label_contains("Linh Phạm đã nhắc đến bạn")
        .click();
    harness.run_steps(3);
    let app = harness.state().app.as_ref().unwrap();
    assert_eq!(app.tab, AppTab::Chat);
    assert_eq!(
        app.highlighted_message.as_ref().map(|(id, _)| id.as_str()),
        Some(message_id.as_str())
    );
    let snap = app.sync.as_ref().unwrap().snapshot();
    assert_eq!(snap.activity.unread, 0);
    assert!(snap.activity.items.iter().all(|i| i.read));
}

#[test]
fn activity_mark_all_read_clears_badge_and_survives_the_server_echo() {
    let mut harness = open_shell(vec2(1100.0, 720.0), true);
    linh_mentions_anh(&harness, "@Anh Nguyễn một");
    linh_mentions_anh(&harness, "@Anh Nguyễn hai");
    wait_for_activity(&mut harness, 2);
    harness
        .get_by_role_and_label(Role::Button, "Hoạt động")
        .click();
    harness.run_steps(3);
    harness.get_by_label("2 chưa đọc");
    harness
        .get_by_role_and_label(Role::Button, "Đánh dấu tất cả đã đọc")
        .click();
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(15));
        harness.run_steps(2);
    }
    let snap = harness
        .state()
        .app
        .as_ref()
        .unwrap()
        .sync
        .as_ref()
        .unwrap()
        .snapshot();
    assert_eq!(snap.activity.unread, 0);
    assert!(snap.activity.items.iter().all(|i| i.read));
    // The unread filter is now empty and the button is gone.
    harness
        .get_by_role_and_label(Role::Button, "Chưa đọc")
        .click();
    harness.run_steps(3);
    harness.get_by_label("Bạn đã đọc hết mọi hoạt động.");
    assert!(
        harness
            .query_by_role_and_label(Role::Button, "Đánh dấu tất cả đã đọc")
            .is_none()
    );
}

#[test]
fn activity_read_on_another_device_updates_this_one() {
    let mut harness = open_shell(vec2(1100.0, 720.0), true);
    linh_mentions_anh(&harness, "@Anh Nguyễn xem nhé");
    wait_for_activity(&mut harness, 1);
    let fake = harness.state().fake.clone();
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
        fake.mark_all_activity_read(&an.token).await.unwrap();
    });
    for _ in 0..40 {
        std::thread::sleep(Duration::from_millis(15));
        harness.run_steps(2);
        let snap = harness
            .state()
            .app
            .as_ref()
            .unwrap()
            .sync
            .as_ref()
            .unwrap()
            .snapshot();
        if snap.activity.unread == 0 {
            break;
        }
    }
    let snap = harness
        .state()
        .app
        .as_ref()
        .unwrap()
        .sync
        .as_ref()
        .unwrap()
        .snapshot();
    assert_eq!(snap.activity.unread, 0);
}

fn settle(harness: &mut Harness<'static, ShellHarness>, done: impl Fn(&App) -> bool) {
    for _ in 0..60 {
        std::thread::sleep(Duration::from_millis(15));
        harness.run_steps(2);
        if done(harness.state().app.as_ref().unwrap()) {
            break;
        }
    }
    harness.run_steps(2);
}

/// Run frames until a button with this label exists (a dialog can take a few frames to show).
fn wait_for_button(harness: &mut Harness<'static, ShellHarness>, label: &str) {
    for _ in 0..400 {
        if harness
            .query_by_role_and_label(Role::Button, label)
            .is_some()
        {
            return;
        }
        std::thread::sleep(Duration::from_millis(15));
        harness.run_steps(2);
    }
}

pub(super) fn app_mut<'a>(harness: &'a mut Harness<'static, ShellHarness>) -> &'a mut App {
    harness.state_mut().app.as_mut().unwrap()
}

#[test]
fn teams_create_team_add_members_and_open_a_channel() {
    let mut harness = open_shell(vec2(1200.0, 760.0), true);
    harness.get_by_role_and_label(Role::Button, "Nhóm").click();
    settle(&mut harness, |a| a.teams.loaded);
    harness.get_by_label("Bạn chưa thuộc nhóm nào.");

    harness
        .get_by_role_and_label(Role::Button, "Tạo nhóm đầu tiên")
        .click();
    harness.run_steps(3);
    app_mut(&mut harness).team_dialog.name = "Dự án Hoa".into();
    harness.run_steps(2);
    harness
        .get_by_role_and_label(Role::Button, "Tạo nhóm")
        .click();
    settle(&mut harness, |a| !a.teams.teams.is_empty());
    {
        let app = harness.state().app.as_ref().unwrap();
        assert_eq!(
            app.team_dialog.kind,
            crate::views::teams::TeamDialogKind::Closed
        );
        assert_eq!(app.teams.teams[0].name, "Dự án Hoa");
        assert_eq!(app.teams.channels[&app.teams.teams[0].id][0].name, "Chung");
    }
    harness.get_by_role_and_label(Role::Button, "Kênh Chung");

    // Members: the owner adds Linh and Đức.
    harness
        .get_by_role_and_label(Role::Button, "Thành viên")
        .click();
    settle(&mut harness, |a| !a.team_people.results.is_empty());
    for name in ["Linh Phạm", "Đức Trần"] {
        harness
            .get_by_role_and_label(Role::Button, &format!("Thêm {name}"))
            .click();
        settle(&mut harness, |_| false);
    }
    assert_eq!(
        harness.state().app.as_ref().unwrap().teams.teams[0]
            .members
            .len(),
        3
    );
    harness.get_by_label_contains("Chủ nhóm");

    // A new channel opens on its Posts tab.
    harness
        .get_by_role_and_label(Role::Button, "Quay lại")
        .click();
    harness.run_steps(2);
    harness
        .get_by_role_and_label(Role::Button, "Thêm kênh")
        .click();
    harness.run_steps(3);
    app_mut(&mut harness).team_dialog.name = "Thiết kế".into();
    harness.run_steps(2);
    wait_for_button(&mut harness, "Tạo kênh");
    harness
        .get_by_role_and_label(Role::Button, "Tạo kênh")
        .click();
    settle(&mut harness, |a| a.teams.selected.is_some());
    settle(&mut harness, |a| a.posts.loaded);
    let app = harness.state().app.as_ref().unwrap();
    let (_, channel) = app.teams.selected_channel().unwrap();
    assert_eq!(channel.name, "Thiết kế");
    assert_eq!(app.posts.channel.as_deref(), Some(channel.id.as_str()));
    harness.get_by_label("Chưa có bài đăng");
    harness.get_by_role_and_label(Role::Button, "Ghi chú");
}

#[test]
fn teams_private_channel_is_marked_and_duplicate_name_is_refused() {
    let mut harness = open_shell(vec2(1200.0, 760.0), true);
    harness.get_by_role_and_label(Role::Button, "Nhóm").click();
    settle(&mut harness, |a| a.teams.loaded);
    harness
        .get_by_role_and_label(Role::Button, "Tạo nhóm đầu tiên")
        .click();
    harness.run_steps(2);
    app_mut(&mut harness).team_dialog.name = "Nhóm Sen".into();
    harness.run_steps(2);
    harness
        .get_by_role_and_label(Role::Button, "Tạo nhóm")
        .click();
    settle(&mut harness, |a| !a.teams.teams.is_empty());

    harness
        .get_by_role_and_label(Role::Button, "Thêm kênh")
        .click();
    harness.run_steps(2);
    {
        let a = app_mut(&mut harness);
        a.team_dialog.name = "Ban điều hành".into();
        a.team_dialog.private = true;
    }
    harness.run_steps(2);
    wait_for_button(&mut harness, "Tạo kênh");
    harness
        .get_by_role_and_label(Role::Button, "Tạo kênh")
        .click();
    settle(&mut harness, |a| a.teams.selected.is_some());
    // The row appears when the channel list has been reloaded, a little after the selection.
    wait_for_button(&mut harness, "Kênh Ban điều hành, riêng tư");
    harness.get_by_role_and_label(Role::Button, "Kênh Ban điều hành, riêng tư");

    // Same name in another case: the server says already_exists and the dialog stays open.
    harness
        .get_by_role_and_label(Role::Button, "Thêm kênh")
        .click();
    harness.run_steps(2);
    app_mut(&mut harness).team_dialog.name = "ban điều hành".into();
    harness.run_steps(2);
    wait_for_button(&mut harness, "Tạo kênh");
    harness
        .get_by_role_and_label(Role::Button, "Tạo kênh")
        .click();
    settle(&mut harness, |a| a.team_dialog.error.is_some());
    harness.get_by_label("Tên này đã được dùng trong nhóm. Hãy chọn tên khác.");
}

#[test]
fn teams_last_owner_cannot_leave() {
    let mut harness = open_shell(vec2(1200.0, 760.0), true);
    harness.get_by_role_and_label(Role::Button, "Nhóm").click();
    settle(&mut harness, |a| a.teams.loaded);
    harness
        .get_by_role_and_label(Role::Button, "Tạo nhóm đầu tiên")
        .click();
    harness.run_steps(2);
    app_mut(&mut harness).team_dialog.name = "Nhóm Sen".into();
    harness.run_steps(2);
    harness
        .get_by_role_and_label(Role::Button, "Tạo nhóm")
        .click();
    settle(&mut harness, |a| !a.teams.teams.is_empty());
    harness
        .get_by_role_and_label(Role::Button, "Thành viên")
        .click();
    harness.run_steps(3);
    harness
        .get_by_role_and_label(Role::Button, "Rời nhóm")
        .click();
    settle(&mut harness, |a| a.team_dialog.error.is_some());
    harness.get_by_label("Nhóm phải có ít nhất một chủ nhóm.");
    assert_eq!(harness.state().app.as_ref().unwrap().teams.teams.len(), 1);
}

#[test]
fn teams_member_actions_fit_the_default_window() {
    let mut harness = open_shell(vec2(1100.0, 720.0), true);
    harness.get_by_role_and_label(Role::Button, "Nhóm").click();
    settle(&mut harness, |a| a.teams.loaded);
    harness
        .get_by_role_and_label(Role::Button, "Tạo nhóm đầu tiên")
        .click();
    harness.run_steps(2);
    app_mut(&mut harness).team_dialog.name = "Nhóm Sen".into();
    harness.run_steps(2);
    harness
        .get_by_role_and_label(Role::Button, "Tạo nhóm")
        .click();
    settle(&mut harness, |a| !a.teams.teams.is_empty());
    harness
        .get_by_role_and_label(Role::Button, "Thành viên")
        .click();
    harness.run_steps(3);
    let leave = harness
        .get_by_role_and_label(Role::Button, "Rời nhóm")
        .rect();
    assert!(
        leave.right() <= 1100.0,
        "member actions overflow the window: {leave:?}"
    );
}

/// Create a team, open its `Chung` channel and wait for the channel data.
fn open_general_channel() -> Harness<'static, ShellHarness> {
    let mut harness = open_shell(vec2(1200.0, 760.0), true);
    harness.get_by_role_and_label(Role::Button, "Nhóm").click();
    settle(&mut harness, |a| a.teams.loaded);
    harness
        .get_by_role_and_label(Role::Button, "Tạo nhóm đầu tiên")
        .click();
    harness.run_steps(2);
    app_mut(&mut harness).team_dialog.name = "Kế toán".into();
    harness.run_steps(2);
    harness
        .get_by_role_and_label(Role::Button, "Tạo nhóm")
        .click();
    settle(&mut harness, |a| !a.teams.teams.is_empty());
    harness
        .get_by_role_and_label(Role::Button, "Kênh Chung")
        .click();
    settle(&mut harness, |a| a.posts.loaded);
    harness
}

#[test]
fn posts_announcement_needs_headline_then_publishes_with_banner() {
    let mut harness = open_general_channel();
    {
        let a = app_mut(&mut harness);
        a.posts.new_post = "Công ty nghỉ từ 28/01.".into();
        a.posts.announce = true;
    }
    harness.run_steps(2);
    harness.get_by_role_and_label(Role::Button, "Đăng").click();
    harness.run_steps(2);
    harness.get_by_label("Hãy nhập tiêu đề cho thông báo.");
    assert!(app_mut(&mut harness).posts.posts.is_empty());

    app_mut(&mut harness).posts.headline = "Nghỉ Tết".into();
    harness.run_steps(2);
    harness.get_by_role_and_label(Role::Button, "Đăng").click();
    settle(&mut harness, |a| !a.posts.posts.is_empty());
    harness.get_by_label("📢 Nghỉ Tết");
    assert!(app_mut(&mut harness).posts.new_post.is_empty());
}

#[test]
fn posts_reply_shows_under_the_post_and_owner_can_lock() {
    let mut harness = open_general_channel();
    app_mut(&mut harness).posts.new_post = "Họp tuần".into();
    harness.run_steps(2);
    harness.get_by_role_and_label(Role::Button, "Đăng").click();
    settle(&mut harness, |a| !a.posts.posts.is_empty());
    let id = app_mut(&mut harness).posts.posts[0].root.id.clone();
    app_mut(&mut harness)
        .posts
        .replies
        .entry(id)
        .or_default()
        .text = "Em xác nhận".into();
    harness.run_steps(2);
    harness.get_by_role_and_label(Role::Button, "Gửi").click();
    settle(&mut harness, |a| a.posts.posts[0].reply_count == 1);
    harness.get_by_label("Em xác nhận");

    harness
        .get_by_role_and_label(Role::Button, "Khóa trả lời")
        .click();
    settle(&mut harness, |a| a.posts.posts[0].root.replies_locked);
    harness.get_by_role_and_label(Role::Button, "Mở khóa trả lời");
    harness.get_by_label("Chỉ chủ nhóm được trả lời");
}

#[test]
fn notes_save_keeps_the_old_version_and_a_stale_save_conflicts() {
    let mut harness = open_general_channel();
    harness
        .get_by_role_and_label(Role::Button, "Ghi chú")
        .click();
    harness.run_steps(2);
    harness.get_by_label("Kênh chưa có ghi chú.");
    harness
        .get_by_role_and_label(Role::Button, "Chỉnh sửa")
        .click();
    harness.run_steps(2);
    app_mut(&mut harness).posts.note_draft = "# Quy trình\nBước 1".into();
    harness.run_steps(2);
    harness.get_by_role_and_label(Role::Button, "Lưu").click();
    settle(&mut harness, |a| {
        a.posts.note.as_ref().is_some_and(|n| n.version == 1)
    });
    assert!(!app_mut(&mut harness).posts.note_editing);

    // Edit again, but someone else saves version 2 first.
    harness
        .get_by_role_and_label(Role::Button, "Chỉnh sửa")
        .click();
    harness.run_steps(2);
    app_mut(&mut harness).posts.note_draft = "Của tôi".into();
    {
        let a = app_mut(&mut harness);
        let (token, channel) = (
            a.auth.as_ref().unwrap().token.clone(),
            a.posts.channel.clone().unwrap(),
        );
        let api = a.posts_api.clone();
        tokio::runtime::Runtime::new()
            .unwrap()
            .block_on(api.put_note(&token, &channel, "Của người khác", 1))
            .unwrap();
    }
    // The newer-version warning moves "Lưu" down: wait for it before clicking.
    settle(&mut harness, |a| a.posts.note_outdated());
    harness.get_by_role_and_label(Role::Button, "Lưu").click();
    settle(&mut harness, |a| a.posts.note_conflict.is_some());
    harness.get_by_label("Ghi chú đã được người khác cập nhật.");
    // The draft is kept; reloading shows the other version.
    assert_eq!(app_mut(&mut harness).posts.note_draft, "Của tôi");
    harness.get_by_role_and_label(Role::Button, "Sao chép nội dung của tôi");
    harness
        .get_by_role_and_label(Role::Button, "Tải lại bản mới")
        .click();
    settle(&mut harness, |a| a.posts.note_conflict.is_none());
    let a = app_mut(&mut harness);
    assert_eq!(a.posts.note_draft, "Của người khác");
    assert_eq!(a.posts.note.as_ref().unwrap().version, 2);
}

#[test]
fn pinned_link_must_be_https_and_becomes_a_tab() {
    let mut harness = open_general_channel();
    harness
        .get_by_role_and_label(Role::Button, "Ghim liên kết")
        .click();
    harness.run_steps(3);
    {
        let a = app_mut(&mut harness);
        a.posts.link_title = "Báo cáo".into();
        a.posts.link_url = "http://example.vn/bao-cao".into();
    }
    harness.run_steps(2);
    harness.get_by_role_and_label(Role::Button, "Ghim").click();
    harness.run_steps(2);
    harness.get_by_label("Chỉ ghim được liên kết bắt đầu bằng https://.");
    assert!(app_mut(&mut harness).posts.links.is_empty());

    app_mut(&mut harness).posts.link_url = "https://example.vn/bao-cao".into();
    harness.run_steps(2);
    harness.get_by_role_and_label(Role::Button, "Ghim").click();
    settle(&mut harness, |a| !a.posts.links.is_empty());
    assert!(!app_mut(&mut harness).posts.link_dialog);
    harness.get_by_label("Báo cáo").click();
    harness.run_steps(2);
    harness.get_by_role_and_label(Role::Button, "Mở trong trình duyệt");
}

#[test]
fn channel_reloads_on_socket_events_from_other_devices() {
    use crate::posts::{PostsApi, V1Posts};
    let mut harness = open_general_channel();
    let fake = harness.state().fake.clone();
    let channel = app_mut(&mut harness).posts.channel.clone().unwrap();
    let rt = tokio::runtime::Runtime::new().unwrap();
    let api = V1Posts::new(fake.clone());
    let token = rt.block_on(async {
        fake.dev_sign_in(DevSignIn {
            display_name: "Anh Nguyễn".into(),
            email: "anh@example.test".into(),
        })
        .await
        .unwrap()
        .token
    });
    // A post, a lock and a note saved elsewhere reach the open channel without a manual reload.
    let post = rt
        .block_on(api.create_post(&token, &channel, "Từ máy khác", None))
        .unwrap();
    settle(&mut harness, |a| !a.posts.posts.is_empty());
    harness.get_by_label("Từ máy khác");
    rt.block_on(api.set_replies_locked(&token, &channel, &post.id, true))
        .unwrap();
    settle(&mut harness, |a| a.posts.posts[0].root.replies_locked);
    rt.block_on(api.put_note(&token, &channel, "Ghi chú mới", 0))
        .unwrap();
    settle(&mut harness, |a| {
        a.posts.note.as_ref().is_some_and(|n| n.version == 1)
    });
}

fn open_calendar() -> Harness<'static, ShellHarness> {
    let mut harness = open_shell(vec2(1100.0, 760.0), true);
    harness.get_by_role_and_label(Role::Button, "Lịch").click();
    settle(&mut harness, |a| a.calendar.loaded);
    harness
}

#[test]
fn meet_now_opens_pre_join_with_the_meeting_link() {
    let mut harness = open_calendar();
    harness
        .get_by_role_and_label(Role::Button, "Họp ngay")
        .click();
    settle(&mut harness, |a| a.screen == crate::app::Screen::PreJoin);
    let app = harness.state().app.as_ref().unwrap();
    let meeting = app.meeting.as_ref().unwrap();
    assert_eq!(app.code, meeting.code);
    assert_eq!(meeting.deep_link, format!("vietmeet://join/{}", app.code));
    assert!(meeting.join_url.ends_with(&format!("/m/{}", app.code)));
}

/// An instant meeting made on the server, returning its code.
fn server_meeting(harness: &mut Harness<'static, ShellHarness>) -> String {
    use crate::meetings::{DEFAULT_ZONE, MeetingKind, NewMeeting};
    let a = app_mut(harness);
    let (token, api) = (a.token(), a.meetings_api.clone());
    let request = NewMeeting {
        kind: MeetingKind::Instant,
        title: None,
        starts_at: None,
        ends_at: None,
        time_zone: DEFAULT_ZONE.into(),
        invitee_ids: vec![],
    };
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(api.create(&token, request)).unwrap().code
}

#[test]
fn schedule_dialog_checks_times_then_saves_and_the_organizer_can_cancel() {
    let mut harness = open_calendar();
    harness
        .get_by_role_and_label(Role::Button, "Lên lịch họp")
        .click();
    harness.run_steps(3);
    let date = {
        let a = app_mut(&mut harness);
        let day = a.calendar.week + chrono::Duration::days(2);
        day.format("%d/%m/%Y").to_string()
    };
    {
        let d = &mut app_mut(&mut harness).calendar.dialog;
        d.title = "Giao ban".into();
        d.date = date;
        d.start = "09:30".into();
        d.end = "09:00".into();
    }
    harness.run_steps(2);
    harness.get_by_role_and_label(Role::Button, "Lưu").click();
    harness.run_steps(2);
    harness.get_by_label("Giờ kết thúc phải sau giờ bắt đầu.");
    assert!(app_mut(&mut harness).calendar.meetings.is_empty());

    app_mut(&mut harness).calendar.dialog.end = "10:00".into();
    harness.run_steps(2);
    harness.get_by_role_and_label(Role::Button, "Lưu").click();
    settle(&mut harness, |a| !a.calendar.meetings.is_empty());
    assert!(!app_mut(&mut harness).calendar.dialog.open);
    harness.get_by_label("Giao ban");
    harness.get_by_label("09:30–10:00");
    harness.get_by_role_and_label(Role::Button, "Sao chép liên kết");
    // Days away: no Join button.
    assert!(
        harness
            .query_by_role_and_label(Role::Button, "Tham gia")
            .is_none()
            || app_mut(&mut harness).calendar.week + chrono::Duration::days(2)
                <= chrono::Utc::now().date_naive() + chrono::Duration::days(1)
    );

    harness
        .get_by_role_and_label(Role::Button, "Hủy họp")
        .click();
    harness.run_steps(2);
    harness.get_by_label("Hủy cuộc họp này?");
    harness
        .get_by_role_and_label(Role::Button, "Hủy cuộc họp")
        .click();
    settle(&mut harness, |a| a.calendar.meetings[0].cancelled);
    harness.get_by_label("Đã hủy");
}

#[test]
fn join_button_shows_only_inside_the_ten_minute_window() {
    use crate::meetings::{DEFAULT_ZONE, MeetingKind, NewMeeting};
    // A fixed clock at noon on a Wednesday (Vietnam time): the meetings an hour apart never
    // cross midnight or the week edge, whatever time the test runs.
    let noon = chrono::DateTime::parse_from_rfc3339("2026-12-16T12:00:00+07:00")
        .unwrap()
        .with_timezone(&chrono::Utc);
    crate::views::calendar::set_test_now(Some(noon));
    let mut harness = open_calendar();
    let (token, api) = {
        let a = app_mut(&mut harness);
        (
            a.auth.as_ref().unwrap().token.clone(),
            a.meetings_api.clone(),
        )
    };
    let now = crate::views::calendar::now();
    let make = |title: &str, from: i64, minutes: i64| NewMeeting {
        kind: MeetingKind::Scheduled,
        title: Some(title.into()),
        starts_at: Some((now + chrono::Duration::minutes(from)).to_rfc3339()),
        ends_at: Some((now + chrono::Duration::minutes(from + minutes)).to_rfc3339()),
        time_zone: DEFAULT_ZONE.into(),
        invitee_ids: vec![],
    };
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(api.create(&token, make("Sắp bắt đầu", 5, 30)))
        .unwrap();
    rt.block_on(api.create(&token, make("Còn lâu", 60, 30)))
        .unwrap();
    app_mut(&mut harness).reload_calendar();
    settle(&mut harness, |a| a.calendar.meetings.len() == 2);
    // Only the meeting that starts in 5 minutes can be joined; the one in an hour cannot.
    let joins = harness
        .query_all_by_role_and_label(Role::Button, "Tham gia")
        .count();
    assert_eq!(joins, 1);
    harness
        .get_by_role_and_label(Role::Button, "Tham gia")
        .click();
    settle(&mut harness, |a| a.screen == crate::app::Screen::PreJoin);
    assert_eq!(
        app_mut(&mut harness).meeting.as_ref().unwrap().title,
        "Sắp bắt đầu"
    );
}

#[test]
fn join_by_code_or_link_goes_to_pre_join_and_unknown_codes_are_refused() {
    let mut harness = open_calendar();
    app_mut(&mut harness).calendar.join_input = "khong-co-phong".into();
    harness.run_steps(2);
    harness
        .get_by_role_and_label(Role::Button, "Vào bằng mã")
        .click();
    settle(&mut harness, |a| a.calendar.join_error.is_some());
    harness.get_by_label("Cuộc họp không tồn tại hoặc đã bị hủy.");
    assert_eq!(app_mut(&mut harness).screen, crate::app::Screen::Start);

    let code = server_meeting(&mut harness);
    app_mut(&mut harness).calendar.join_input = format!("vietmeet://join/{code}");
    harness.run_steps(2);
    harness
        .get_by_role_and_label(Role::Button, "Vào bằng mã")
        .click();
    settle(&mut harness, |a| a.screen == crate::app::Screen::PreJoin);
    assert_eq!(app_mut(&mut harness).code, code);
}

#[test]
fn a_deep_link_from_the_command_line_opens_pre_join_after_sign_in() {
    let mut harness = open_calendar();
    let code = server_meeting(&mut harness);
    app_mut(&mut harness).pending_join = Some(format!("vietmeet://join/{code}"));
    settle(&mut harness, |a| a.screen == crate::app::Screen::PreJoin);
    let a = app_mut(&mut harness);
    assert_eq!(a.code, code);
    assert!(a.pending_join.is_none());
}

#[test]
fn meeting_chat_uses_the_meeting_conversation_when_there_is_one() {
    let mut harness = open_shell(vec2(500.0, 600.0), true);
    harness.state_mut().meeting_panel = true;
    // Stand in for the meeting's conversation with the seeded group chat.
    let (conv_id, mut detail) = {
        let a = app_mut(&mut harness);
        let store = a.sync.as_ref().unwrap().snapshot();
        let conv = store
            .conversations
            .values()
            .find(|c| c.summary.kind == ConversationKind::Group)
            .unwrap();
        let detail = crate::meetings::MeetingDetail {
            code: "demo-room".into(),
            kind: crate::meetings::MeetingKind::Instant,
            title: "Cuộc họp nhanh".into(),
            organizer: vietmeet_client::v1::UserRef {
                id: store.me.id.clone(),
                display_name: store.me.display_name.clone(),
            },
            starts_at: None,
            ends_at: None,
            time_zone: crate::meetings::DEFAULT_ZONE.into(),
            conversation_id: "not-synced-yet".into(),
            join_url: String::new(),
            deep_link: String::new(),
            cancelled: false,
            invitees: Vec::new(),
            recording_by: None,
        };
        (conv.summary.id.clone(), detail)
    };
    // The conversation is not synced yet.
    app_mut(&mut harness).meeting = Some(detail.clone());
    harness.run_steps(3);
    harness.get_by_label("Đang tải cuộc trò chuyện…");
    // With the conversation id, the panel shows that conversation and sends into it.
    detail.conversation_id = conv_id.clone();
    app_mut(&mut harness).meeting = Some(detail);
    harness.run_steps(3);
    app_mut(&mut harness).draft = "Xin chào cả họp".into();
    harness.run_steps(2);
    harness.get_by_role_and_label(Role::Button, "Gửi").click();
    settle(&mut harness, |a| {
        a.sync
            .as_ref()
            .unwrap()
            .snapshot()
            .conversations
            .get(&conv_id)
            .is_some_and(|c| c.messages.iter().any(|m| m.body == "Xin chào cả họp"))
    });
    harness.get_by_label("Xin chào cả họp");
}

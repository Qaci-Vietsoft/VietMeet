//! The room in small windows: nothing overlaps, "Rời phòng" stays usable.
use eframe::egui::{self, Rect, accesskit::Role, vec2};
use egui_kittest::{Harness, kittest::Queryable};

use crate::app::{App, Screen};
use crate::chat::ChatView;
use crate::config::{AutoJoin, Config};
use crate::media::session::{Peer, Status, View};
use crate::{fonts, theme};

const BUTTONS: [&str; 5] = [
    "Tắt mic",
    "Tắt camera",
    "Chia sẻ màn hình hoặc cửa sổ",
    "Trò chuyện",
    "Rời phòng",
];

struct Room {
    app: Option<App>,
    view: View,
    chat: ChatView,
    show_chat: bool,
}

fn room(chat_online: bool, show_chat: bool) -> Room {
    let peers = (1..4)
        .map(|i| Peer {
            id: i.to_string(),
            name: format!("Nguyễn Thị Phương Thảo {i}"),
            mic_on: false,
            cam_on: false,
            speaking: false,
            video: None,
        })
        .collect();
    Room {
        app: None,
        view: View {
            status: Status::Connected,
            peers,
            mic_on: true,
            cam_on: true,
            mic_available: true,
            camera_available: true,
            ..Default::default()
        },
        chat: ChatView {
            online: chat_online,
            ..Default::default()
        },
        show_chat,
    }
}

fn open(size: egui::Vec2, scale: f32, room: Room) -> Harness<'static, Room> {
    let mut harness = Harness::builder()
        .with_size(size)
        .with_pixels_per_point(scale)
        .build_ui_state(
            |ui, room: &mut Room| {
                let Some(app) = &mut room.app else {
                    // Fonts become usable on the frame after they are installed.
                    let config = Config {
                        api_url: String::new(),
                        data_dir: std::env::temp_dir().join("vietmeet-layout-test"),
                        synthetic: true,
                        fake: true,
                        name: Some("Trần Văn Bình".into()),
                        email: None,
                        room: None,
                        autojoin: AutoJoin::Off,
                        mic_off: false,
                        dark: Some(false),
                    };
                    let mut app = App::new(ui.ctx(), config).unwrap();
                    fonts::install(ui.ctx());
                    theme::apply(ui.ctx(), false);
                    app.screen = Screen::Meeting;
                    app.code = "de8fcb57".into();
                    app.show_chat = room.show_chat;
                    room.app = Some(app);
                    return;
                };
                if app.screen == Screen::Meeting {
                    app.meeting_layout(ui, &room.view, &room.chat);
                }
            },
            room,
        );
    harness.run_steps(4);
    harness
}

/// Widgets of the header row, and the five toolbar buttons.
fn check(harness: &Harness<'_, Room>, size: egui::Vec2) {
    let screen = Rect::from_min_size(egui::Pos2::ZERO, size);
    let mut header: Vec<(String, Rect)> = Vec::new();
    for label in [
        "de8fcb57",
        "Sao chép mã phòng",
        "Mã phòng",
        "4 người",
        "Chế độ thử",
        "VietMeet",
        "Đang kết nối lại trò chuyện…",
        "Đang nối lại…",
        "Chuyển sang giao diện tối",
    ] {
        if let Some(node) = harness.query_by_label(label) {
            header.push((label.to_owned(), node.rect()));
        }
    }
    for (index, (name, a)) in header.iter().enumerate() {
        assert!(
            screen.contains_rect(*a),
            "{size:?}: {name} is cut off: {a:?}"
        );
        for (other, b) in &header[index + 1..] {
            assert!(
                !a.shrink(0.5).intersects(*b),
                "{size:?}: {name} {a:?} overlaps {other} {b:?}"
            );
        }
    }
    for hint in BUTTONS {
        let button = harness.get_by_role_and_label(Role::Button, hint).rect();
        assert!(screen.contains_rect(button), "{size:?}: {hint}: {button:?}");
    }
}

#[test]
fn small_windows_keep_the_header_apart_and_every_button_visible() {
    // 640x480 is the minimum window; 400x300 covers window managers ignoring it.
    for size in [vec2(640.0, 480.0), vec2(400.0, 300.0), vec2(900.0, 600.0)] {
        for scale in [1.0, 1.25, 1.5] {
            for (online, chat) in [(true, false), (true, true), (false, true)] {
                check(&open(size, scale, room(online, chat)), size);
            }
        }
    }
}

#[test]
fn leave_is_clickable_in_the_minimum_window_with_chat_open() {
    let mut harness = open(vec2(640.0, 480.0), 1.5, room(false, true));
    harness
        .get_by_role_and_label(Role::Button, "Rời phòng")
        .click();
    harness.run_steps(2);
    assert_eq!(harness.state().app.as_ref().unwrap().screen, Screen::Start);
}

#[test]
fn header_shows_the_most_important_items_first() {
    let full = open(vec2(900.0, 600.0), 1.0, room(true, false));
    for label in ["VietMeet", "Mã phòng", "Chế độ thử", "4 người"] {
        assert!(full.query_by_label(label).is_some(), "{label}");
    }
    let tiny = open(vec2(400.0, 300.0), 1.0, room(false, false));
    assert!(tiny.query_by_label("VietMeet").is_none());
    assert!(tiny.query_by_label("de8fcb57").is_some());
    assert!(tiny.query_by_label("Đang nối lại…").is_some());
}

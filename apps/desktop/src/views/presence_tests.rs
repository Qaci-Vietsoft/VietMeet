//! M15 on screen: status, status message, idle, mute and OS notifications, with two or three
//! apps sharing one fake server (it applies the same rules as the API).
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use vietmeet_client::v1::{
    ConversationKind, CreateConversation, MAX_STATUS_MESSAGE_CHARS, PresenceStatus, V1Client,
};

use super::calls_tests::{World, id, show, wait};
use super::presence::{Expiry, StatusForm};
use crate::app::App;
use crate::notify::{RecordingNotifier, Target};

/// A direct chat between the two apps.
fn chat_between(a: &App, b: &App, v1: &impl V1Client) -> String {
    a.runtime()
        .block_on(v1.create_conversation(
            &a.token(),
            CreateConversation {
                kind: ConversationKind::Direct,
                member_ids: vec![id(b)],
                title: None,
            },
        ))
        .unwrap()
        .summary
        .id
}

fn recorder(app: &mut App) -> RecordingNotifier {
    let rec = RecordingNotifier::default();
    app.notifier = Arc::new(rec.clone());
    rec
}

fn status_of(app: &App, user: &str) -> Option<PresenceStatus> {
    app.presence_of(user).map(|p| p.status)
}

#[test]
fn a_status_set_by_one_person_reaches_the_other() {
    let world = World::new();
    let mut ha = world.app("Hà", "ha@example.test");
    let mut linh = world.app("Linh", "linh@example.test");
    chat_between(&ha, &linh, &*world.v1);
    let ha_id = id(&ha);
    wait(&mut [&mut ha, &mut linh], |a| {
        status_of(a[1], &ha_id) == Some(PresenceStatus::Available)
    });

    ha.presence.form.status = Some(PresenceStatus::Dnd);
    ha.presence.form.message = "Đang công tác Đà Nẵng".into();
    ha.presence.form.expiry = Expiry::OneHour;
    ha.save_status();
    wait(&mut [&mut ha, &mut linh], |a| {
        status_of(a[1], &ha_id) == Some(PresenceStatus::Dnd)
    });
    let seen = linh.presence_of(&ha_id).unwrap();
    assert_eq!(seen.message.as_deref(), Some("Đang công tác Đà Nẵng"));
    assert!(seen.message_expires_at.is_some());
    assert_eq!(ha.my_status(), PresenceStatus::Dnd);

    // Back to automatic: the message goes with it.
    ha.presence.form = StatusForm::default();
    ha.save_status();
    wait(&mut [&mut ha, &mut linh], |a| {
        status_of(a[1], &ha_id) == Some(PresenceStatus::Available)
            && a[1].presence_of(&ha_id).unwrap().message.is_none()
    });
}

#[test]
fn a_status_message_over_the_limit_is_not_saved_and_the_limit_is_shown() {
    let world = World::new();
    let mut ha = world.app("Hà", "ha@example.test");
    ha.presence.form.message = "x".repeat(MAX_STATUS_MESSAGE_CHARS + 1);
    assert!(ha.presence.form.too_long());
    ha.save_status();
    assert!(!ha.presence.saving, "nothing is sent");

    let harness = show(ha, |app, ui| app.status_section(ui));
    assert!(
        harness
            .query_by_label_contains("tối đa 280 ký tự")
            .is_some(),
        "the limit is shown"
    );
    assert!(harness.query_by_label("281/280").is_some());
}

#[test]
fn the_status_form_offers_every_status_and_expiry() {
    let world = World::new();
    let ha = world.app("Hà", "ha@example.test");
    let harness = show(ha, |app, ui| app.status_section(ui));
    for label in ["Tự động", "Rảnh", "Bận", "Không làm phiền", "Vắng mặt"] {
        assert!(
            harness
                .query_by_role_and_label(Role::RadioButton, label)
                .is_some(),
            "{label}"
        );
    }
    assert!(
        harness
            .query_by_role_and_label(Role::Button, "Lưu trạng thái")
            .is_some()
    );
}

#[test]
fn an_expiry_needs_a_message_and_none_means_no_end() {
    let mut form = StatusForm {
        status: Some(PresenceStatus::Busy),
        message: "  ".into(),
        expiry: Expiry::Today,
    };
    let request = form.request();
    assert!(request.message.is_none() && request.message_expires_at.is_none());
    form.message = " Họp ".into();
    assert_eq!(form.request().message.as_deref(), Some("Họp"));
    assert!(form.request().message_expires_at.is_some());
    form.expiry = Expiry::Never;
    assert!(form.request().message_expires_at.is_none());
    assert!(form.request().cleaned().is_some());
}

#[test]
fn ten_minutes_without_input_shows_away_and_input_restores_available() {
    let world = World::new();
    let mut ha = world.app("Hà", "ha@example.test");
    let mut linh = world.app("Linh", "linh@example.test");
    chat_between(&ha, &linh, &*world.v1);
    let ha_id = id(&ha);
    wait(&mut [&mut ha, &mut linh], |a| {
        status_of(a[1], &ha_id) == Some(PresenceStatus::Available)
    });

    let start = Instant::now();
    ha.presence_step(start, true, true);
    // Nine minutes in: still there.
    ha.presence_step(start + Duration::from_secs(540), true, false);
    assert!(!ha.presence.idle);
    ha.presence_step(start + Duration::from_secs(601), true, false);
    assert!(ha.presence.idle);
    wait(&mut [&mut ha, &mut linh], |a| {
        status_of(a[1], &ha_id) == Some(PresenceStatus::Away)
    });

    ha.presence_step(start + Duration::from_secs(700), true, true);
    assert!(!ha.presence.idle);
    wait(&mut [&mut ha, &mut linh], |a| {
        status_of(a[1], &ha_id) == Some(PresenceStatus::Available)
    });
}

#[test]
fn a_message_notifies_an_unfocused_window_and_opens_that_chat() {
    let world = World::new();
    let mut ha = world.app("Hà", "ha@example.test");
    let mut linh = world.app("Linh", "linh@example.test");
    let chat = chat_between(&ha, &linh, &*world.v1);
    let rec = recorder(&mut linh);
    linh.presence.focused = false;
    wait(&mut [&mut ha, &mut linh], |a| {
        a[1].sync.as_ref().is_some_and(|s| {
            s.snapshot()
                .conversations
                .get(&chat)
                .is_some_and(|c| !c.members.is_empty())
        })
    });

    ha.sync.as_ref().unwrap().send(&chat, "Chào Linh");
    wait(&mut [&mut ha, &mut linh], |_| {
        !rec.shown.lock().unwrap().is_empty()
    });
    let shown = rec.shown.lock().unwrap().clone();
    assert_eq!(shown.len(), 1, "one notice per message");
    assert_eq!(shown[0].body, "Chào Linh");
    assert!(shown[0].title.contains("Hà"));
    assert_eq!(shown[0].target, Target::Conversation(chat.clone()));

    // A click opens the chat.
    linh.selected_conversation = None;
    linh.open_notice_target(shown[0].target.clone());
    assert_eq!(linh.selected_conversation.as_deref(), Some(chat.as_str()));
}

#[test]
fn a_focused_window_and_do_not_disturb_get_no_notice() {
    let world = World::new();
    let mut ha = world.app("Hà", "ha@example.test");
    let mut linh = world.app("Linh", "linh@example.test");
    let chat = chat_between(&ha, &linh, &*world.v1);
    let rec = recorder(&mut linh);
    wait(&mut [&mut ha, &mut linh], |a| {
        a[1].sync.as_ref().is_some_and(|s| {
            s.snapshot()
                .conversations
                .get(&chat)
                .is_some_and(|c| !c.members.is_empty())
        })
    });

    // Focused: nothing, but the message still arrives.
    ha.sync.as_ref().unwrap().send(&chat, "một");
    wait(&mut [&mut ha, &mut linh], |a| {
        a[1].sync.as_ref().is_some_and(|s| {
            s.snapshot().conversations[&chat]
                .messages
                .iter()
                .any(|m| m.body == "một")
        })
    });
    assert!(rec.shown.lock().unwrap().is_empty());

    // Do not disturb with the window in the background.
    linh.presence.focused = false;
    linh.presence.form.status = Some(PresenceStatus::Dnd);
    linh.save_status();
    wait(&mut [&mut ha, &mut linh], |a| {
        a[1].my_status() == PresenceStatus::Dnd
    });
    ha.sync.as_ref().unwrap().send(&chat, "hai");
    wait(&mut [&mut ha, &mut linh], |a| {
        a[1].sync.as_ref().is_some_and(|s| {
            s.snapshot().conversations[&chat]
                .messages
                .iter()
                .any(|m| m.body == "hai")
        })
    });
    assert!(rec.shown.lock().unwrap().is_empty());
}

#[test]
fn a_muted_chat_is_silent_except_for_a_mention() {
    let world = World::new();
    let mut ha = world.app("Hà", "ha@example.test");
    let mut linh = world.app("Linh", "linh@example.test");
    let chat = chat_between(&ha, &linh, &*world.v1);
    let rec = recorder(&mut linh);
    linh.presence.focused = false;
    wait(&mut [&mut ha, &mut linh], |a| {
        a[1].sync.as_ref().is_some_and(|s| {
            s.snapshot()
                .conversations
                .get(&chat)
                .is_some_and(|c| !c.members.is_empty())
        })
    });

    linh.set_conversation_muted(&chat, true);
    wait(&mut [&mut ha, &mut linh], |a| a[1].is_muted(&chat));

    ha.sync.as_ref().unwrap().send(&chat, "im lặng");
    wait(&mut [&mut ha, &mut linh], |a| {
        a[1].sync.as_ref().is_some_and(|s| {
            s.snapshot().conversations[&chat]
                .messages
                .iter()
                .any(|m| m.body == "im lặng")
        })
    });
    assert!(rec.shown.lock().unwrap().is_empty());

    let linh_id = id(&linh);
    ha.sync.as_ref().unwrap().send_rich(
        &chat,
        &format!("@[Linh]({linh_id}) xem giúp"),
        None,
        vec![linh_id.clone()],
    );
    wait(&mut [&mut ha, &mut linh], |_| {
        !rec.shown.lock().unwrap().is_empty()
    });
    let shown = rec.shown.lock().unwrap().clone();
    assert_eq!(shown.len(), 1);
    assert!(shown[0].title.contains("nhắc đến bạn"));

    // Unmuting is remembered too.
    linh.set_conversation_muted(&chat, false);
    wait(&mut [&mut ha, &mut linh], |a| !a[1].is_muted(&chat));
}

#[test]
fn an_incoming_call_notifies_once_and_a_click_opens_the_calls_tab() {
    let world = World::new();
    let mut ha = world.app("Hà", "ha@example.test");
    let mut linh = world.app("Linh", "linh@example.test");
    let rec = recorder(&mut linh);
    linh.presence.focused = false;

    ha.call_users(vec![id(&linh)], false);
    wait(&mut [&mut ha, &mut linh], |a| {
        a[1].calls.incoming.len() == 1
    });
    let shown = rec.shown.lock().unwrap().clone();
    assert_eq!(shown.len(), 1);
    assert!(shown[0].title.contains("Hà"));
    assert_eq!(shown[0].target, Target::Calls);

    linh.tab = crate::app::AppTab::Chat;
    linh.open_notice_target(Target::Calls);
    assert_eq!(linh.tab, crate::app::AppTab::Calls);
}

#[test]
fn the_chat_header_shows_the_other_persons_status_and_the_mute_button() {
    let world = World::new();
    let mut ha = world.app("Hà", "ha@example.test");
    let mut linh = world.app("Linh", "linh@example.test");
    let chat = chat_between(&ha, &linh, &*world.v1);
    let linh_id = id(&linh);
    linh.presence.form.status = Some(PresenceStatus::Busy);
    linh.presence.form.message = "Đang họp".into();
    linh.save_status();
    wait(&mut [&mut ha, &mut linh], |a| {
        status_of(a[0], &linh_id) == Some(PresenceStatus::Busy)
            && a[0].sync.as_ref().is_some_and(|s| {
                s.snapshot()
                    .conversations
                    .get(&chat)
                    .is_some_and(|c| !c.members.is_empty())
            })
    });
    ha.select_conversation(chat);
    let harness = super::calls_tests::show(ha, |app, ui| {
        let store = app.sync.as_ref().unwrap().snapshot();
        app.conversation_pane(ui, &store);
    });
    assert!(harness.query_by_label("Bận · Đang họp").is_some());
    assert!(
        harness
            .query_by_role_and_label(Role::Button, "Tắt thông báo")
            .is_some()
    );
}

/// The same flow against a running stack (`VIETMEET_API_URL`): status, idle, mute, notices.
#[test]
#[ignore = "needs a running stack (scripts/dev.sh up)"]
fn presence_against_a_real_server() {
    use vietmeet_client::v1::HttpV1Client;
    let url = std::env::var("VIETMEET_API_URL").expect("VIETMEET_API_URL");
    let ctx = eframe::egui::Context::default();
    let v1 = Arc::new(HttpV1Client::new(&url).unwrap());
    let run = uuid::Uuid::new_v4().simple().to_string();
    let make = |name: &str| {
        let mut app = App::with_v1_client(&ctx, super::calls_tests::config(), v1.clone()).unwrap();
        app.settings.name = name.into();
        app.settings.email = format!("{name}-{run}@example.test");
        app.sign_in();
        app
    };
    let (mut ha, mut linh) = (make("ha"), make("linh"));
    wait(&mut [&mut ha, &mut linh], |a| {
        a.iter().all(|x| {
            x.sync
                .as_ref()
                .is_some_and(|s| s.snapshot().status == crate::sync::SyncStatus::Online)
        })
    });
    let chat = chat_between(&ha, &linh, &*v1);
    let (ha_id, linh_id) = (id(&ha), id(&linh));
    wait(&mut [&mut ha, &mut linh], |a| {
        status_of(a[1], &ha_id) == Some(PresenceStatus::Available)
    });

    ha.presence.form.status = Some(PresenceStatus::Busy);
    ha.presence.form.message = "Đang công tác".into();
    ha.presence.form.expiry = Expiry::OneHour;
    ha.save_status();
    wait(&mut [&mut ha, &mut linh], |a| {
        status_of(a[1], &ha_id) == Some(PresenceStatus::Busy)
            && a[1].presence_of(&ha_id).unwrap().message.as_deref() == Some("Đang công tác")
    });

    // Idle: Hà goes back to automatic, then reports 10 minutes without input.
    ha.presence.form = StatusForm::default();
    ha.save_status();
    wait(&mut [&mut ha, &mut linh], |a| {
        status_of(a[1], &ha_id) == Some(PresenceStatus::Available)
    });
    let start = Instant::now();
    ha.presence_step(start, true, true);
    ha.presence_step(start + Duration::from_secs(601), true, false);
    wait(&mut [&mut ha, &mut linh], |a| {
        status_of(a[1], &ha_id) == Some(PresenceStatus::Away)
    });
    ha.presence_step(start + Duration::from_secs(700), true, true);
    wait(&mut [&mut ha, &mut linh], |a| {
        status_of(a[1], &ha_id) == Some(PresenceStatus::Available)
    });

    // A notice, then mute, then a mention still gets through.
    let rec = recorder(&mut linh);
    linh.presence.focused = false;
    ha.sync.as_ref().unwrap().send(&chat, "Chào Linh");
    wait(&mut [&mut ha, &mut linh], |_| {
        rec.shown.lock().unwrap().len() == 1
    });
    linh.set_conversation_muted(&chat, true);
    wait(&mut [&mut ha, &mut linh], |a| a[1].is_muted(&chat));
    ha.sync.as_ref().unwrap().send(&chat, "im lặng");
    ha.sync.as_ref().unwrap().send_rich(
        &chat,
        &format!("@[linh]({linh_id}) xem giúp"),
        None,
        vec![linh_id.clone()],
    );
    wait(&mut [&mut ha, &mut linh], |_| {
        rec.shown.lock().unwrap().len() == 2
    });
    let shown = rec.shown.lock().unwrap().clone();
    assert!(shown[1].title.contains("nhắc đến bạn"), "{shown:?}");
}

#[test]
fn a_meeting_that_just_started_is_announced_once_to_a_background_window() {
    use crate::meetings::MeetingDetail;
    use chrono::{Duration as Span, TimeZone, Utc};
    let world = World::new();
    let mut ha = world.app("Hà", "ha@example.test");
    let rec = recorder(&mut ha);
    let start = Utc.with_ymd_and_hms(2026, 12, 16, 5, 0, 0).unwrap();
    let detail = |code: &str, at: chrono::DateTime<Utc>| MeetingDetail {
        code: code.into(),
        kind: crate::meetings::MeetingKind::Scheduled,
        title: "Họp tuần".into(),
        organizer: vietmeet_client::v1::UserRef {
            id: "u".into(),
            display_name: "Linh".into(),
        },
        starts_at: Some(at.to_rfc3339()),
        ends_at: None,
        time_zone: "Asia/Ho_Chi_Minh".into(),
        conversation_id: String::new(),
        join_url: String::new(),
        deep_link: String::new(),
        cancelled: false,
        invitees: Vec::new(),
        recording_by: None,
    };
    ha.calendar.meetings = vec![
        detail("aaa", start),
        detail("old", start - Span::minutes(30)),
    ];
    let clock = |t| super::calendar::set_test_now(Some(t));

    // Not yet started.
    clock(start - Span::minutes(1));
    ha.notify_meeting_starts(false);
    assert!(rec.shown.lock().unwrap().is_empty());
    // Started a minute ago: announced, but only once; the old one never is.
    clock(start + Span::minutes(1));
    ha.notify_meeting_starts(false);
    ha.notify_meeting_starts(false);
    clock(start + Span::minutes(2));
    ha.notify_meeting_starts(false);
    let shown = rec.shown.lock().unwrap().clone();
    assert_eq!(shown.len(), 1, "{shown:?}");
    assert!(shown[0].title.contains("Họp tuần"));
    assert_eq!(shown[0].target, Target::Calendar);
    super::calendar::set_test_now(None);

    // A focused window is not bothered.
    ha.presence.notified_meetings.clear();
    clock(start + Span::minutes(1));
    ha.notify_meeting_starts(true);
    assert_eq!(rec.shown.lock().unwrap().len(), 1);
    super::calendar::set_test_now(None);
}

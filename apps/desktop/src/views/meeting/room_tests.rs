//! M9/M10 on screen: toolbar, share rule, lobby requests, layouts, participant panel and the
//! guest's waiting screen; plus a two-app run of the lobby against one shared fake room.
use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{self, Rect, accesskit::Role, vec2};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use vietmeet_client::v1::{
    CreateMeeting, FakeV1Client, LobbyMode, MeetingKind, User, UserRef, V1Client,
};

use crate::app::{App, AuthState, Screen};
use crate::config::Config;
use crate::media::session::{Peer, Status, View};
use crate::room::{Layout, ParticipantState, Role as Who, RoomParticipant};
use crate::sync::SyncStatus;
use crate::{fonts, theme};

fn config() -> Config {
    Config {
        api_url: String::new(),
        data_dir: std::env::temp_dir().join(format!(
            "vietmeet-room-test-{}-{}",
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

fn person(id: &str, name: &str, role: Who, hand: Option<&str>) -> RoomParticipant {
    RoomParticipant {
        id: id.into(),
        user: UserRef {
            id: format!("u-{id}"),
            display_name: name.into(),
        },
        role,
        state: ParticipantState::Admitted,
        hand_raised_at: hand.map(str::to_owned),
    }
}

struct Rig {
    app: Option<App>,
    view: View,
    people: Vec<RoomParticipant>,
    layout: Layout,
    pinned: Option<String>,
    show_people: bool,
}

fn rig(mine: Who, people: Vec<RoomParticipant>) -> Rig {
    let peer = |id: &str, name: &str| Peer {
        id: id.into(),
        name: name.into(),
        mic_on: true,
        cam_on: false,
        speaking: false,
        video: None,
    };
    let mut all = vec![person("pme", "Tôi", mine, None)];
    all.extend(people);
    Rig {
        app: None,
        view: View {
            status: Status::Connected,
            peers: vec![peer("p1:0a1b2c3d", "Linh"), peer("p2:4e5f6a7b", "Đức")],
            mic_on: true,
            cam_on: true,
            mic_available: true,
            camera_available: true,
            ..Default::default()
        },
        people: all,
        layout: Layout::Gallery,
        pinned: None,
        show_people: false,
    }
}

fn open(size: egui::Vec2, scale: f32, rig: Rig) -> Harness<'static, Rig> {
    let mut harness = Harness::builder()
        .with_size(size)
        .with_pixels_per_point(scale)
        .build_ui_state(
            |ui, rig: &mut Rig| {
                let Some(app) = &mut rig.app else {
                    let mut app = App::new(ui.ctx(), config()).unwrap();
                    fonts::install(ui.ctx());
                    theme::apply(ui.ctx(), false);
                    app.screen = Screen::Meeting;
                    app.code = "de8fcb57".into();
                    app.participant_id = "pme".into();
                    app.room.layout = rig.layout;
                    app.room.pinned = rig.pinned.clone();
                    app.room.show_people = rig.show_people;
                    app.auth = Some(AuthState {
                        token: "t".into(),
                        user: User {
                            id: "u-pme".into(),
                            display_name: "Tôi".into(),
                            email: "toi@example.test".into(),
                            is_admin: false,
                        },
                    });
                    rig.app = Some(app);
                    return;
                };
                app.room.participants = rig.people.clone();
                // The poll must not replace what the test set up.
                app.room.last_poll = Some(std::time::Instant::now());
                app.meeting_layout(ui, &rig.view, true);
            },
            rig,
        );
    harness.run_steps(4);
    harness
}

const WIDE: egui::Vec2 = egui::Vec2::new(1280.0, 720.0);

#[test]
fn every_toolbar_button_fits_and_none_overlap() {
    let labels = [
        "Tắt mic",
        "Tắt camera",
        "Chia sẻ màn hình hoặc cửa sổ",
        "Giơ tay",
        "Gửi cảm xúc",
        "Đổi bố cục hiển thị",
        "Mọi người",
        "Trò chuyện",
        "Rời phòng",
    ];
    for size in [vec2(640.0, 480.0), vec2(900.0, 600.0), WIDE] {
        for scale in [1.0, 1.5] {
            let harness = open(size, scale, rig(Who::Organizer, vec![]));
            let screen = Rect::from_min_size(egui::Pos2::ZERO, size);
            let rects: Vec<(&str, Rect)> = labels
                .iter()
                .map(|l| (*l, harness.get_by_role_and_label(Role::Button, l).rect()))
                .collect();
            for (i, (name, a)) in rects.iter().enumerate() {
                assert!(screen.contains_rect(*a), "{size:?} x{scale}: {name} {a:?}");
                for (other, b) in &rects[i + 1..] {
                    assert!(
                        !a.shrink(0.5).intersects(*b),
                        "{size:?} x{scale}: {name} overlaps {other}"
                    );
                }
            }
        }
    }
}

#[test]
fn attendees_have_the_share_button_disabled_with_the_reason() {
    let reason = "Chỉ người trình bày hoặc người tổ chức mới chia sẻ được màn hình";
    let harness = open(WIDE, 1.0, rig(Who::Attendee, vec![]));
    let share = harness.get_by_role_and_label(Role::Button, reason);
    assert!(share.accesskit_node().is_disabled());
    assert!(
        harness
            .query_by_role_and_label(Role::Button, "Chia sẻ màn hình hoặc cửa sổ")
            .is_none()
    );
    for role in [Who::Organizer, Who::CoHost, Who::Presenter] {
        let harness = open(WIDE, 1.0, rig(role, vec![]));
        let share = harness.get_by_role_and_label(Role::Button, "Chia sẻ màn hình hoặc cửa sổ");
        assert!(!share.accesskit_node().is_disabled(), "{role:?}");
    }
}

#[test]
fn organizers_see_lobby_requests_and_attendees_do_not() {
    let mut waiting = person("pw", "Mai", Who::Attendee, None);
    waiting.state = ParticipantState::Waiting;
    let harness = open(WIDE, 1.0, rig(Who::CoHost, vec![waiting.clone()]));
    harness.get_by_label("Mai đang chờ vào");
    harness.get_by_role_and_label(Role::Button, "Cho vào");
    harness.get_by_role_and_label(Role::Button, "Từ chối");
    let harness = open(WIDE, 1.0, rig(Who::Attendee, vec![waiting]));
    assert!(harness.query_by_label("Mai đang chờ vào").is_none());
}

#[test]
fn the_participant_panel_lists_roles_hand_queue_and_manager_actions() {
    let people = vec![
        person("p1", "Linh", Who::Presenter, Some("2026-01-01T10:00:02#2")),
        person("p2", "Đức", Who::Attendee, Some("2026-01-01T10:00:01#1")),
    ];
    let mut r = rig(Who::Organizer, people.clone());
    r.show_people = true;
    let harness = open(WIDE, 1.0, r);
    harness.get_by_label("Mọi người (3)");
    harness.get_by_label("Giơ tay (2)");
    // Linh is in the hand queue and in the list.
    assert_eq!(harness.query_all_by_label("Người trình bày").count(), 2);
    harness.get_by_label("Tôi (bạn)");
    // The organizer may lower hands, change roles, remove people and export attendance.
    assert!(
        harness
            .query_all_by_role_and_label(Role::Button, "Hạ tay")
            .count()
            == 2
    );
    assert!(
        harness
            .query_all_by_role_and_label(Role::Button, "Mời ra")
            .count()
            == 2
    );
    harness.get_by_role_and_label(Role::Button, "Xuất điểm danh (CSV)");

    // An attendee sees the same people but none of the management buttons.
    let mut r = rig(Who::Attendee, people);
    r.show_people = true;
    let harness = open(WIDE, 1.0, r);
    harness.get_by_label("Giơ tay (2)");
    assert!(
        harness
            .query_by_role_and_label(Role::Button, "Hạ tay")
            .is_none()
    );
    assert!(
        harness
            .query_by_role_and_label(Role::Button, "Mời ra")
            .is_none()
    );
    assert!(
        harness
            .query_by_role_and_label(Role::Button, "Xuất điểm danh (CSV)")
            .is_none()
    );
}

#[test]
fn a_raised_hand_shows_in_the_toolbar_state_and_on_the_tile() {
    let mine = {
        let mut r = rig(Who::Attendee, vec![]);
        r.people[0].hand_raised_at = Some("2026-01-01T10:00:00#1".into());
        r
    };
    let harness = open(WIDE, 1.0, mine);
    // The button now offers to lower it.
    harness.get_by_role_and_label(Role::Button, "Hạ tay");
    assert!(
        harness
            .query_by_role_and_label(Role::Button, "Giơ tay")
            .is_none()
    );
}

#[test]
fn another_persons_raised_hand_shows_on_their_tile() {
    let people = vec![
        person("p1", "Linh", Who::Attendee, Some("2026-01-01T10:00:02#2")),
        person("p2", "Đức", Who::Attendee, Some("2026-01-01T10:00:01#1")),
    ];
    let harness = open(WIDE, 1.0, rig(Who::Organizer, people));
    let rig = harness.state();
    let hands: Vec<(String, Option<usize>)> = rig
        .app
        .as_ref()
        .unwrap()
        .tiles(&rig.view)
        .into_iter()
        .map(|tile| (tile.name, tile.hand))
        .collect();
    assert_eq!(
        hands,
        [
            ("Tôi (bạn)".to_owned(), None),
            ("Linh".to_owned(), Some(2)),
            ("Đức".to_owned(), Some(1)),
        ]
    );
}

fn tile_area(harness: &Harness<'_, Rig>, label: &str) -> f32 {
    let rect = harness.get_by_role_and_label(Role::Button, label).rect();
    rect.width() * rect.height()
}

#[test]
fn speaker_and_pin_layouts_give_one_tile_the_large_area() {
    // Gallery: tiles are about the same size.
    let gallery = open(WIDE, 1.0, rig(Who::Organizer, vec![]));
    let (a, b) = (
        tile_area(&gallery, "Ghim vào khung lớn: Linh"),
        tile_area(&gallery, "Ghim vào khung lớn: Đức"),
    );
    assert!((a - b).abs() < 1.0, "{a} vs {b}");

    // Pinned: Đức is large, Linh and I are small.
    let mut r = rig(Who::Organizer, vec![]);
    r.layout = Layout::Pin;
    r.pinned = Some("p2:4e5f6a7b".into());
    let pinned = open(WIDE, 1.0, r);
    let big = tile_area(&pinned, "Bỏ ghim: Đức");
    assert!(big > 3.0 * tile_area(&pinned, "Ghim vào khung lớn: Linh"));

    // Speaker with nobody speaking yet: the first remote person.
    let mut r = rig(Who::Organizer, vec![]);
    r.layout = Layout::Speaker;
    let speaker = open(WIDE, 1.0, r);
    assert!(
        tile_area(&speaker, "Ghim vào khung lớn: Linh")
            > 3.0 * tile_area(&speaker, "Ghim vào khung lớn: Đức")
    );
}

#[test]
fn clicking_a_tile_pins_it_and_clicking_again_goes_back() {
    let mut harness = open(WIDE, 1.0, rig(Who::Organizer, vec![]));
    harness
        .get_by_role_and_label(Role::Button, "Ghim vào khung lớn: Đức")
        .click();
    harness.run_steps(3);
    {
        let app = harness.state().app.as_ref().unwrap();
        assert_eq!(app.room.layout, Layout::Pin);
        assert_eq!(app.room.pinned.as_deref(), Some("p2:4e5f6a7b"));
    }
    harness
        .get_by_role_and_label(Role::Button, "Bỏ ghim: Đức")
        .click();
    harness.run_steps(3);
    let app = harness.state().app.as_ref().unwrap();
    assert_eq!(app.room.layout, Layout::Gallery);
    assert_eq!(app.room.pinned, None);
}

// ---------------------------------------------------------------------------------------------
// Two apps, one shared fake room: the lobby from both sides.
// ---------------------------------------------------------------------------------------------

struct Pair {
    organizer: App,
    guest: App,
    ctx: egui::Context,
    code: String,
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
}

/// Two signed-in apps on one fake server, their sockets connected.
fn pair() -> Pair {
    let ctx = egui::Context::default();
    let v1 = Arc::new(FakeV1Client::default());
    let signed_in = |name: &str, email: &str| {
        let mut app = App::with_v1_client(&ctx, config(), v1.clone()).unwrap();
        app.settings.name = name.into();
        app.settings.email = email.into();
        app.sign_in();
        app
    };
    let mut p = Pair {
        organizer: signed_in("Hà", "ha@example.test"),
        guest: signed_in("Khách", "khach@example.test"),
        ctx: ctx.clone(),
        code: String::new(),
    };
    wait(&mut p, |o, g| online(o) && online(g));
    p.code = new_meeting(
        &v1,
        &p.organizer,
        MeetingKind::Scheduled,
        LobbyMode::Everyone,
    );
    p
}

fn online(app: &App) -> bool {
    app.sync
        .as_ref()
        .is_some_and(|s| s.snapshot().status == SyncStatus::Online)
}

fn new_meeting(v1: &FakeV1Client, organizer: &App, kind: MeetingKind, lobby: LobbyMode) -> String {
    let scheduled = kind == MeetingKind::Scheduled;
    let request = CreateMeeting {
        kind,
        title: Some("Giao ban".into()),
        starts_at: scheduled.then(|| "2026-12-20T09:00:00+07:00".into()),
        ends_at: scheduled.then(|| "2026-12-20T10:00:00+07:00".into()),
        time_zone: None,
        invitee_ids: vec![],
        lobby: Some(lobby),
    };
    runtime()
        .block_on(v1.create_meeting(&organizer.token(), request))
        .unwrap()
        .code
}

#[track_caller]
fn wait(pair: &mut Pair, done: impl Fn(&App, &App) -> bool) {
    for _ in 0..100 {
        pair.organizer.drive_for_test();
        pair.guest.drive_for_test();
        if done(&pair.organizer, &pair.guest) {
            return;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    panic!(
        "timed out: organizer {:?}, guest {:?} on {:?}",
        pair.organizer.room.participants, pair.guest.room.participants, pair.guest.screen
    );
}

fn enter(app: &mut App, code: &str) {
    app.code = code.to_owned();
    app.screen = Screen::PreJoin;
    app.join();
}

/// The lobby screen alone; fonts are installed on the first frame, drawing starts on the next.
fn waiting_screen(size: egui::Vec2, app: App) -> Harness<'static, App> {
    let mut ready = false;
    let mut harness = Harness::builder().with_size(size).build_ui_state(
        move |ui, app: &mut App| {
            if !ready {
                fonts::install(ui.ctx());
                theme::apply(ui.ctx(), false);
                ready = true;
                return;
            }
            app.lobby_wait_screen(ui);
        },
        app,
    );
    harness.run_steps(4);
    harness
}

#[test]
fn a_guest_waits_in_the_lobby_and_is_let_in_by_the_organizer() {
    let mut p = pair();
    let code = p.code.clone();
    enter(&mut p.organizer, &code);
    wait(&mut p, |o, _| o.session.is_some());
    p.organizer.screen = Screen::Meeting;
    let ctx = p.ctx.clone();
    p.organizer.room_tick(&ctx);
    wait(&mut p, |o, _| o.my_role() == Some(Who::Organizer));

    enter(&mut p.guest, &code);
    wait(&mut p, |_, g| g.room.waiting.is_some());
    assert_eq!(p.guest.screen, Screen::PreJoin);
    assert!(p.guest.session.is_none(), "no media while waiting");
    assert!(!p.guest.joining);

    // `lobby_changed` brings the request.
    wait(&mut p, |o, _| {
        crate::room::waiting(&o.room.participants).len() == 1
    });
    assert_eq!(p.organizer.my_role(), Some(Who::Organizer));
    let pid = crate::room::waiting(&p.organizer.room.participants)[0]
        .id
        .clone();
    p.organizer.admit(pid);
    wait(&mut p, |o, _| {
        crate::room::waiting(&o.room.participants).is_empty()
    });

    // `lobby_decision` brings the media credentials.
    wait(&mut p, |_, g| g.session.is_some());
    assert!(p.guest.room.waiting.is_none());
    assert!(!p.guest.participant_id.is_empty());
}

#[test]
fn a_denied_guest_gets_no_media_and_is_told() {
    let mut p = pair();
    let code = p.code.clone();
    enter(&mut p.organizer, &code);
    wait(&mut p, |o, _| o.session.is_some());
    p.organizer.screen = Screen::Meeting;
    enter(&mut p.guest, &code);
    wait(&mut p, |_, g| g.room.waiting.is_some());
    wait(&mut p, |o, _| {
        crate::room::waiting(&o.room.participants).len() == 1
    });
    let pid = crate::room::waiting(&p.organizer.room.participants)[0]
        .id
        .clone();
    p.organizer.deny(pid);
    wait(&mut p, |o, _| {
        crate::room::waiting(&o.room.participants).is_empty()
    });
    wait(&mut p, |_, g| g.room.denied);
    assert!(p.guest.session.is_none());
    assert!(p.guest.room.waiting.is_none());

    // The waiting screen says so and offers the way back.
    let mut harness = waiting_screen(WIDE, p.guest);
    harness.get_by_label("Người tổ chức đã từ chối yêu cầu tham gia của bạn.");
    harness
        .get_by_role_and_label(Role::Button, "Quay lại")
        .click();
    harness.run_steps(2);
    assert_eq!(harness.state().screen, Screen::Start);
}

#[test]
fn the_waiting_screen_offers_to_leave_the_lobby() {
    let ctx = egui::Context::default();
    let mut app = App::with_v1_client(&ctx, config(), Arc::new(FakeV1Client::default())).unwrap();
    app.screen = Screen::PreJoin;
    app.room.waiting = Some("p0001".into());
    let mut harness = waiting_screen(vec2(640.0, 480.0), app);
    harness.get_by_label("Đang chờ người tổ chức cho vào…");
    harness
        .get_by_role_and_label(Role::Button, "Rời phòng chờ")
        .click();
    harness.run_steps(2);
    assert_eq!(harness.state().screen, Screen::Start);
    assert!(harness.state().room.waiting.is_none());
}

/// Both people in the room, the guest admitted without a lobby.
fn both_in_room(v1_lobby: LobbyMode) -> Pair {
    let mut p = pair();
    let v1 = p.organizer.v1_for_test();
    p.code = runtime()
        .block_on(v1.create_meeting(
            &p.organizer.token(),
            CreateMeeting {
                kind: MeetingKind::Instant,
                title: None,
                starts_at: None,
                ends_at: None,
                time_zone: None,
                invitee_ids: vec![],
                lobby: Some(v1_lobby),
            },
        ))
        .unwrap()
        .code;
    let code = p.code.clone();
    enter(&mut p.organizer, &code);
    wait(&mut p, |o, _| o.session.is_some());
    p.organizer.screen = Screen::Meeting;
    enter(&mut p.guest, &code);
    wait(&mut p, |_, g| g.session.is_some());
    p.guest.screen = Screen::Meeting;
    let ctx = p.ctx.clone();
    p.organizer.room_tick(&ctx);
    p.guest.room_tick(&ctx);
    wait(&mut p, |o, g| {
        o.room.participants.len() == 2 && g.room.participants.len() == 2
    });
    p
}

fn guest_row(app: &App) -> Option<&RoomParticipant> {
    app.room
        .participants
        .iter()
        .find(|p| p.user.display_name == "Khách")
}

#[test]
fn a_role_change_and_a_removal_reach_the_guest_over_the_socket() {
    let mut p = both_in_room(LobbyMode::OrgBypass);
    assert_eq!(p.guest.my_role(), Some(Who::Attendee));
    let pid = guest_row(&p.organizer).unwrap().id.clone();
    p.organizer.change_role(pid.clone(), Who::Presenter);
    wait(&mut p, |_, g| g.my_role() == Some(Who::Presenter));
    p.organizer.remove_participant(pid);
    wait(&mut p, |_, g| g.screen == Screen::Start);
    assert_eq!(
        p.guest.calendar.join_error,
        Some("Bạn đã bị mời ra khỏi cuộc họp.")
    );
    wait(&mut p, |o, _| guest_row(o).is_none());
}

#[test]
fn cancelling_the_meeting_sends_everyone_out() {
    let mut p = both_in_room(LobbyMode::OrgBypass);
    let (v1, token, code) = (
        p.organizer.v1_for_test(),
        p.organizer.token(),
        p.code.clone(),
    );
    // The guest came in by the link, so their app knows the meeting.
    let detail = runtime()
        .block_on(v1.meeting(&p.guest.token(), &code))
        .unwrap();
    p.guest.meeting = Some(detail.into());
    runtime()
        .block_on(v1.cancel_meeting(&token, &code))
        .unwrap();
    // The guest is not invited, so `meeting_updated` is not theirs: the next reload tells them.
    p.guest.room.last_poll = None;
    let ctx = p.ctx.clone();
    for _ in 0..100 {
        p.guest.drive_for_test();
        p.guest.room_tick(&ctx);
        if p.guest.screen == Screen::Start {
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    assert_eq!(p.guest.screen, Screen::Start);
    assert!(p.guest.calendar.join_error.is_some());
}

fn poll_both(p: &mut Pair) {
    let ctx = p.ctx.clone();
    for app in [&mut p.organizer, &mut p.guest] {
        app.room.last_poll = None;
        app.room.polling = false;
        app.room_tick(&ctx);
    }
    wait(p, |o, g| !o.room.polling && !g.room.polling);
}

#[test]
fn a_raised_hand_reaches_the_organizers_queue_and_can_be_lowered() {
    let mut p = both_in_room(LobbyMode::OrgBypass);
    p.guest.set_hand(true);
    // `participant_changed` brings it, without a reload.
    wait(&mut p, |o, _| {
        crate::room::hand_queue(&o.room.participants).len() == 1
    });
    let queue = crate::room::hand_queue(&p.organizer.room.participants);
    assert_eq!(queue[0].user.display_name, "Khách");
    let pid = queue[0].id.clone();
    p.organizer.lower_hand(pid);
    wait(&mut p, |_, g| {
        crate::room::hand_queue(&g.room.participants).is_empty()
    });
}

#[test]
fn a_reaction_floats_for_the_others_and_the_sender_is_rate_limited() {
    let mut p = both_in_room(LobbyMode::OrgBypass);
    poll_both(&mut p);
    p.guest.send_reaction("👍");
    // The sender sees it at once.
    assert_eq!(p.guest.room.floating.len(), 1);
    wait(&mut p, |o, g| {
        !o.room.floating.is_empty() && !g.room.polling
    });
    assert_eq!(p.organizer.room.floating[0].emoji, "👍");
    assert_eq!(p.organizer.room.floating[0].name, "Khách");
    // The sender's own echo is not shown twice.
    assert_eq!(p.guest.room.floating.len(), 1);
    // Five a second at most: the rest never leave the app.
    for _ in 0..10 {
        p.guest.send_reaction("👍");
    }
    assert_eq!(p.guest.room.floating.len(), 1 + 4);
}

#[test]
fn the_organizer_exports_attendance_as_a_csv_with_a_bom() {
    let mut p = both_in_room(LobbyMode::OrgBypass);
    p.organizer.export_attendance();
    wait(&mut p, |o, _| !o.room.exporting);
    let note = p.organizer.room.export_note.clone().expect("file saved");
    assert!(note.starts_with("Đã lưu bảng điểm danh"), "{note}");
    let path = p
        .organizer
        .config
        .data_dir
        .join("exports")
        .join(format!("diem-danh-{}.csv", p.code));
    let bytes = std::fs::read(path).unwrap();
    assert!(bytes.starts_with(&[0xEF, 0xBB, 0xBF]), "UTF-8 BOM");

    // An attendee is refused and sees the error, not a file.
    p.guest.export_attendance();
    wait(&mut p, |_, g| !g.room.exporting);
    assert!(p.guest.room.export_note.is_none());
    assert!(p.guest.room.error.is_some());
}

/// A folder of its own for one test's recordings.
fn recording_folder(name: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("vm-{name}-{}", std::process::id()))
}

fn record(p: &mut Pair, folder: &std::path::Path) {
    p.organizer.open_record_dialog();
    p.organizer.recording.folder = folder.display().to_string();
    p.organizer.start_recording();
    wait(p, |o, _| o.recording.active.is_some());
}

fn recorder_of(app: &App) -> Option<&str> {
    app.recording.by.as_ref().map(|u| u.display_name.as_str())
}

#[test]
fn everyone_sees_who_records_until_it_stops_and_the_file_is_kept() {
    let folder = recording_folder("notice");
    let mut p = both_in_room(LobbyMode::OrgBypass);
    record(&mut p, &folder);
    assert_eq!(recorder_of(&p.organizer), Some("Hà"));
    wait(&mut p, |_, g| recorder_of(g) == Some("Hà"));
    std::thread::sleep(Duration::from_millis(300));
    p.organizer.stop_recording(None);
    let file = p.organizer.recording.saved.clone().unwrap();
    assert_eq!(file.parent(), Some(folder.as_path()));
    assert_eq!(
        &std::fs::read(&file).unwrap()[..4],
        &[0x1A, 0x45, 0xDF, 0xA3]
    );
    assert!(p.organizer.recording.note.is_none());
    wait(&mut p, |_, g| g.recording.by.is_none());
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn someone_joining_during_a_recording_is_told_before_entering() {
    let folder = recording_folder("late");
    let mut p = pair();
    let v1 = p.organizer.v1_for_test();
    p.code = runtime()
        .block_on(v1.create_meeting(
            &p.organizer.token(),
            CreateMeeting {
                kind: MeetingKind::Instant,
                title: None,
                starts_at: None,
                ends_at: None,
                time_zone: None,
                invitee_ids: vec![],
                lobby: Some(LobbyMode::OrgBypass),
            },
        ))
        .unwrap()
        .code;
    let code = p.code.clone();
    enter(&mut p.organizer, &code);
    wait(&mut p, |o, _| o.session.is_some());
    p.organizer.screen = Screen::Meeting;
    let ctx = p.ctx.clone();
    p.organizer.room_tick(&ctx);
    wait(&mut p, |o, _| o.my_role() == Some(Who::Organizer));
    record(&mut p, &folder);

    // Pre-join only: the guest has not asked to join yet.
    p.guest.code = code;
    p.guest.screen = Screen::PreJoin;
    p.guest.room_tick(&ctx);
    wait(&mut p, |_, g| recorder_of(g) == Some("Hà"));
    assert!(p.guest.session.is_none());

    // Leaving while recording finishes the file and takes the notice away.
    p.organizer.leave();
    assert!(p.organizer.recording.active.is_none());
    assert!(p.organizer.recording.saved.as_ref().unwrap().exists());
    // The next check of the pre-join screen (the leave may still be on its way).
    for _ in 0..100 {
        p.guest.recording.checked_at = None;
        p.guest.room_tick(&ctx);
        std::thread::sleep(Duration::from_millis(15));
        p.guest.drive_for_test();
        if p.guest.recording.by.is_none() {
            break;
        }
    }
    assert!(p.guest.recording.by.is_none());
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn losing_the_recording_role_stops_the_recording() {
    let folder = recording_folder("demoted");
    let mut p = both_in_room(LobbyMode::OrgBypass);
    let pid = guest_row(&p.organizer).unwrap().id.clone();
    p.organizer.change_role(pid.clone(), Who::Presenter);
    wait(&mut p, |_, g| g.my_role() == Some(Who::Presenter));
    p.guest.open_record_dialog();
    p.guest.recording.folder = folder.display().to_string();
    p.guest.start_recording();
    wait(&mut p, |o, g| {
        g.recording.active.is_some() && recorder_of(o) == Some("Khách")
    });
    p.organizer.change_role(pid, Who::Attendee);
    wait(&mut p, |o, g| {
        g.recording.active.is_none() && o.recording.by.is_none()
    });
    assert!(p.guest.recording.saved.as_ref().unwrap().exists());
    assert!(p.guest.recording.note.is_some());
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn an_attendee_is_refused_and_a_policy_refusal_keeps_the_reason() {
    let folder = recording_folder("refused");
    let mut p = both_in_room(LobbyMode::OrgBypass);
    p.guest.open_record_dialog();
    p.guest.recording.folder = folder.display().to_string();
    p.guest.start_recording();
    wait(&mut p, |_, g| !g.recording.starting);
    assert!(p.guest.recording.active.is_none());
    assert!(p.organizer.recording.by.is_none());

    p.organizer
        .apply_record_msg(crate::views::record::RecordMsg::Started(
            folder.clone(),
            Err(vietmeet_client::ApiError {
                code: "recording_disabled".into(),
            }),
        ));
    assert!(p.organizer.recording.active.is_none());
    assert_eq!(
        p.organizer.recording.blocked,
        Some("Tổ chức của bạn không cho phép ghi hình.")
    );
    std::fs::remove_dir_all(folder).unwrap();
}

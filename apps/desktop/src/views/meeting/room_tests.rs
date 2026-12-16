//! M9 on screen: toolbar, share rule, lobby requests, participant panel and the
//! guest's waiting screen; plus a two-app run of the lobby against one shared fake room.
use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{self, Rect, accesskit::Role, vec2};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use vietmeet_client::v1::{DevSignIn, FakeV1Client, User, UserRef, V1Client};

use crate::app::{App, AuthState, Screen};
use crate::chat::ChatView;
use crate::config::{AutoJoin, Config};
use crate::media::session::{Peer, Status, View};
use crate::room::{ParticipantState, Role as Who, RoomParticipant};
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
        room: None,
        autojoin: AutoJoin::Off,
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
    chat: ChatView,
    people: Vec<RoomParticipant>,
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
            peers: vec![peer("p1", "Linh"), peer("p2", "Đức")],
            mic_on: true,
            cam_on: true,
            mic_available: true,
            camera_available: true,
            ..Default::default()
        },
        chat: ChatView {
            online: true,
            ..Default::default()
        },
        people: all,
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
                app.meeting_layout(ui, &rig.view, &rig.chat);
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
fn the_participant_panel_lists_roles_and_manager_actions() {
    let people = vec![
        person("p1", "Linh", Who::Presenter, None),
        person("p2", "Đức", Who::Attendee, None),
    ];
    let mut r = rig(Who::Organizer, people.clone());
    r.show_people = true;
    let harness = open(WIDE, 1.0, r);
    harness.get_by_label("Mọi người (3)");
    harness.get_by_label("Người trình bày");
    harness.get_by_label("Tôi (bạn)");
    // The organizer may change roles and remove people.
    assert_eq!(
        harness
            .query_all_by_role_and_label(Role::Button, "Vai trò")
            .count(),
        2
    );
    assert_eq!(
        harness
            .query_all_by_role_and_label(Role::Button, "Mời ra")
            .count(),
        2
    );

    // An attendee sees the same people but none of the management buttons.
    let mut r = rig(Who::Attendee, people);
    r.show_people = true;
    let harness = open(WIDE, 1.0, r);
    harness.get_by_label("Mọi người (3)");
    for label in ["Mời ra", "Vai trò"] {
        assert!(
            harness
                .query_by_role_and_label(Role::Button, label)
                .is_none()
        );
    }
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

fn pair() -> Pair {
    use crate::meetings::{DEFAULT_ZONE, MeetingKind, NewMeeting};
    let ctx = egui::Context::default();
    let v1 = Arc::new(FakeV1Client::default());
    let rt = runtime();
    let sign = |name: &str, email: &str| {
        let v1 = v1.clone();
        let (name, email) = (name.to_owned(), email.to_owned());
        rt.block_on(async move {
            v1.dev_sign_in(DevSignIn {
                display_name: name,
                email,
            })
            .await
            .unwrap()
        })
    };
    let (so, sg) = (
        sign("Hà", "ha@example.test"),
        sign("Khách", "khach@example.test"),
    );
    let mut organizer = App::with_v1_client(&ctx, config(), v1.clone()).unwrap();
    let mut guest = App::with_v1_client(&ctx, config(), v1.clone()).unwrap();
    guest.meetings_api = organizer.meetings_api.clone();
    guest.room_api = organizer.room_api.clone();
    organizer.settings.name = "Hà".into();
    guest.settings.name = "Khách".into();
    organizer.auth = Some(AuthState {
        token: so.token.clone(),
        user: so.user,
    });
    guest.auth = Some(AuthState {
        token: sg.token,
        user: sg.user.clone(),
    });
    let api = organizer.meetings_api.clone();
    let code = rt
        .block_on(async move {
            api.create(
                &so.token,
                NewMeeting {
                    kind: MeetingKind::Scheduled,
                    title: Some("Giao ban".into()),
                    starts_at: Some("2026-12-20T09:00:00+07:00".into()),
                    ends_at: Some("2026-12-20T10:00:00+07:00".into()),
                    time_zone: DEFAULT_ZONE.into(),
                    invitee_ids: vec![sg.user.id],
                },
            )
            .await
        })
        .unwrap()
        .code;
    Pair {
        organizer,
        guest,
        ctx,
        code,
    }
}

fn wait(pair: &mut Pair, done: impl Fn(&App, &App) -> bool) {
    for _ in 0..100 {
        pair.organizer.drive_for_test();
        pair.guest.drive_for_test();
        if done(&pair.organizer, &pair.guest) {
            return;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    panic!("timed out");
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

    enter(&mut p.guest, &code);
    wait(&mut p, |_, g| g.room.waiting.is_some());
    assert_eq!(p.guest.screen, Screen::PreJoin);
    assert!(p.guest.session.is_none(), "no media while waiting");
    assert!(!p.guest.joining);

    // The organizer's next poll shows the request.
    p.organizer.room.last_poll = None;
    let ctx = p.ctx.clone();
    p.organizer.room_tick(&ctx);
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

    // The guest's next lobby check brings the media credentials.
    p.guest.room.last_poll = None;
    p.guest.room_tick(&ctx);
    wait(&mut p, |_, g| g.session.is_some());
    assert!(p.guest.room.waiting.is_none());
    assert_eq!(
        p.guest.participant_id.len(),
        5,
        "p0002-style id from the fake"
    );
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
    let ctx = p.ctx.clone();
    p.organizer.room.last_poll = None;
    p.organizer.room_tick(&ctx);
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
    p.guest.room.last_poll = None;
    p.guest.room_tick(&ctx);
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

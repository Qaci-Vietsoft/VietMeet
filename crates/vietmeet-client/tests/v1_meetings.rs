//! M8 API tests (design.md §3.8): Meet now, scheduling, the calendar list, join by code,
//! the meeting chat and the session requirement. The `*_fake` tests run the same flows
//! against the in-memory fixture.
use std::{
    collections::HashSet,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use tokio::time::timeout;
use vietmeet_client::{FakeV1Client, HttpV1Client, V1Client, V1Socket};
use vietmeet_core::v1::*;

fn run_id() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

async fn sign_in(client: &dyn V1Client, key: &str, name: &str) -> Session {
    client
        .dev_sign_in(DevSignIn {
            display_name: name.into(),
            email: format!("{key}-{}@example.test", run_id()),
        })
        .await
        .unwrap()
}

struct Crew {
    ha: Session,
    linh: Session,
    minh: Session,
}

async fn crew(client: &dyn V1Client) -> Crew {
    Crew {
        ha: sign_in(client, "ha", "Hà").await,
        linh: sign_in(client, "linh", "Linh").await,
        minh: sign_in(client, "minh", "Minh").await,
    }
}

fn instant() -> CreateMeeting {
    CreateMeeting {
        kind: MeetingKind::Instant,
        title: None,
        starts_at: None,
        ends_at: None,
        time_zone: None,
        invitee_ids: Vec::new(),
        lobby: None,
    }
}

fn scheduled(title: &str, from: &str, to: &str, invitees: &[&Session]) -> CreateMeeting {
    CreateMeeting {
        kind: MeetingKind::Scheduled,
        title: Some(title.into()),
        starts_at: Some(from.into()),
        ends_at: Some(to.into()),
        time_zone: None,
        invitee_ids: invitees.iter().map(|s| s.user.id.clone()).collect(),
        lobby: None,
    }
}

/// Servers print times with a fraction and `Z` or `+00:00`; compare to the second.
fn second(time: &Option<String>) -> String {
    time.as_deref().unwrap()[..19].to_owned()
}

fn code_of<T: std::fmt::Debug>(result: vietmeet_client::Result<T>) -> String {
    result.unwrap_err().code
}

async fn drain(socket: &mut V1Socket) -> Vec<ServerEvent> {
    let mut events = Vec::new();
    while let Ok(Ok(Some(event))) = timeout(Duration::from_millis(400), socket.recv()).await {
        events.push(event);
    }
    events
}

async fn chat_ids(client: &dyn V1Client, user: &Session) -> HashSet<String> {
    client
        .conversations(&user.token, None)
        .await
        .unwrap()
        .into_iter()
        .map(|c| c.id)
        .collect()
}

/// Requirement: Meet now
/// Scenario: Start Meet now
async fn instant_flow(client: &dyn V1Client) {
    let c = crew(client).await;
    let meeting = client.create_meeting(&c.ha.token, instant()).await.unwrap();
    assert_eq!(meeting.code.len(), 8);
    assert_eq!(meeting.kind, MeetingKind::Instant);
    assert_eq!(meeting.title, "Họp ngay");
    assert_eq!(meeting.organizer.id, c.ha.user.id);
    assert_eq!(meeting.lobby, LobbyMode::InviteesBypass);
    assert_eq!(meeting.time_zone, "Asia/Ho_Chi_Minh");
    assert!(meeting.join_url.ends_with(&format!("/m/{}", meeting.code)));
    assert_eq!(
        meeting.deep_link,
        format!("vietmeet://join/{}", meeting.code)
    );
    assert!(!meeting.cancelled);
    assert!(meeting.recording_by.is_none());
    assert!(meeting.invitees.is_empty());
    assert!(meeting.starts_at.is_some() && meeting.ends_at.is_none());

    // The organizer joins their own meeting and is in its chat.
    let JoinResult::Admitted(joined) = client
        .join_meeting(&c.ha.token, &meeting.code)
        .await
        .unwrap()
    else {
        panic!("the organizer never waits");
    };
    assert!(!joined.livekit_token.is_empty() && !joined.livekit_url.is_empty());
    let chats = client.conversations(&c.ha.token, None).await.unwrap();
    let chat = chats
        .iter()
        .find(|chat| chat.id == meeting.conversation_id)
        .expect("meeting chat in the chat list");
    assert_eq!(chat.kind, ConversationKind::Meeting);
    assert_eq!(chat.title.as_deref(), Some("Họp ngay"));

    // Anyone in the organisation can look the code up for the pre-join screen.
    let seen = client.meeting(&c.linh.token, &meeting.code).await.unwrap();
    assert_eq!(seen.code, meeting.code);
    assert!(seen.invitees.is_empty());
    assert_eq!(
        code_of(client.meeting(&c.linh.token, "nosuchco").await),
        codes::ROOM_NOT_FOUND
    );
    // Meet now shows in the organizer's calendar list, not in someone else's.
    let mine = client
        .meetings(&c.ha.token, MeetingQuery::default())
        .await
        .unwrap();
    assert!(mine.iter().any(|m| m.code == meeting.code));
    let theirs = client
        .meetings(&c.minh.token, MeetingQuery::default())
        .await
        .unwrap();
    assert!(theirs.iter().all(|m| m.code != meeting.code));
}

/// Requirement: Schedule a meeting
/// Scenario: End before start
async fn validation_flow(client: &dyn V1Client) {
    let c = crew(client).await;
    let ha = &c.ha.token;
    let bad =
        |request: CreateMeeting| async move { code_of(client.create_meeting(ha, request).await) };
    let t = |from: &str, to: &str| scheduled("Giao ban", from, to, &[]);
    // End must be after start; times are required for a scheduled meeting.
    assert_eq!(
        bad(t("2030-01-02T09:30:00Z", "2030-01-02T09:00:00Z")).await,
        codes::INVALID_REQUEST
    );
    assert_eq!(
        bad(t("2030-01-02T09:00:00Z", "2030-01-02T09:00:00Z")).await,
        codes::INVALID_REQUEST
    );
    assert_eq!(
        bad(t("tomorrow", "2030-01-02T09:00:00Z")).await,
        codes::INVALID_REQUEST
    );
    let mut missing = t("2030-01-02T09:00:00Z", "2030-01-02T10:00:00Z");
    missing.ends_at = None;
    assert_eq!(bad(missing).await, codes::INVALID_REQUEST);
    let mut zone = t("2030-01-02T09:00:00Z", "2030-01-02T10:00:00Z");
    zone.time_zone = Some("Nowhere".into());
    assert_eq!(bad(zone).await, codes::INVALID_REQUEST);
    let mut title = t("2030-01-02T09:00:00Z", "2030-01-02T10:00:00Z");
    title.title = Some(" ".into());
    assert_eq!(bad(title).await, codes::INVALID_REQUEST);
    let mut long = t("2030-01-02T09:00:00Z", "2030-01-02T10:00:00Z");
    long.title = Some("x".repeat(MAX_MEETING_TITLE_CHARS + 1));
    assert_eq!(bad(long).await, codes::INVALID_REQUEST);
    let mut ghost = t("2030-01-02T09:00:00Z", "2030-01-02T10:00:00Z");
    ghost.invitee_ids = vec!["00000000-0000-4000-8000-00000000dead".into()];
    assert_eq!(bad(ghost).await, codes::INVALID_REQUEST);
    let mut junk = t("2030-01-02T09:00:00Z", "2030-01-02T10:00:00Z");
    junk.invitee_ids = vec!["not-an-id".into()];
    assert_eq!(bad(junk).await, codes::INVALID_REQUEST);
    let mut instant_with_time = instant();
    instant_with_time.starts_at = Some("2030-01-02T09:00:00Z".into());
    assert_eq!(bad(instant_with_time).await, codes::INVALID_REQUEST);
    // Not signed in.
    assert_eq!(
        code_of(client.create_meeting("bogus", instant()).await),
        codes::INVALID_TOKEN
    );
    // An organizer in the invitee list is ignored, a repeated invitee counts once.
    let mut dup = t("2030-01-02T09:00:00+07:00", "2030-01-02T10:00:00+07:00");
    dup.invitee_ids = vec![
        c.ha.user.id.clone(),
        c.linh.user.id.clone(),
        c.linh.user.id.clone(),
    ];
    let made = client.create_meeting(ha, dup).await.unwrap();
    assert_eq!(made.invitees.len(), 1);
    // +07:00 is stored as UTC.
    assert_eq!(second(&made.starts_at), "2030-01-02T02:00:00");
}

/// Requirement: Schedule a meeting
/// Scenario: Schedule a meeting
async fn schedule_flow(client: &dyn V1Client) {
    let c = crew(client).await;
    let mut linh_socket = client.socket(&c.linh.token).await.unwrap();
    let mut minh_socket = client.socket(&c.minh.token).await.unwrap();
    // 09:00-09:30 Hanoi time is 02:00-02:30 UTC.
    let mut request = scheduled(
        "Giao ban",
        "2030-03-05T02:00:00Z",
        "2030-03-05T02:30:00Z",
        &[&c.linh],
    );
    request.time_zone = Some("Asia/Ho_Chi_Minh".into());
    let meeting = client.create_meeting(&c.ha.token, request).await.unwrap();
    assert_eq!(meeting.kind, MeetingKind::Scheduled);
    assert_eq!(meeting.title, "Giao ban");
    assert_eq!(meeting.invitees.len(), 1);
    assert_eq!(meeting.invitees[0].id, c.linh.user.id);
    assert_eq!(second(&meeting.starts_at), "2030-03-05T02:00:00");
    assert_eq!(second(&meeting.ends_at), "2030-03-05T02:30:00");

    // The invitee sees it in their calendar, in their chat list, in Activity, and on the socket.
    let linh = client
        .meetings(&c.linh.token, MeetingQuery::default())
        .await
        .unwrap();
    let listed = linh
        .iter()
        .find(|m| m.code == meeting.code)
        .expect("invitee calendar");
    assert_eq!(listed.invitees.len(), 1);
    assert_eq!(listed.join_url, meeting.join_url);
    assert!(
        chat_ids(client, &c.linh)
            .await
            .contains(&meeting.conversation_id)
    );
    let activity = client
        .activity(&c.linh.token, ActivityQuery::default())
        .await
        .unwrap();
    let invite = activity
        .iter()
        .find(|item| item.meeting_code.as_deref() == Some(&meeting.code))
        .expect("meeting_invite item");
    assert_eq!(invite.kind, ActivityKind::MeetingInvite);
    assert_eq!(invite.actor.id, c.ha.user.id);
    assert_eq!(invite.preview, "Giao ban");
    assert!(!invite.read);
    let events = drain(&mut linh_socket).await;
    assert!(events.iter().any(|event| matches!(
        event, ServerEvent::MeetingUpdated { meeting: m } if m.code == meeting.code)));
    assert!(
        drain(&mut minh_socket)
            .await
            .iter()
            .all(|event| !matches!(event, ServerEvent::MeetingUpdated { .. }))
    );

    // Someone who is not invited does not see it but can look the code up, without invitees.
    let minh = client
        .meetings(&c.minh.token, MeetingQuery::default())
        .await
        .unwrap();
    assert!(minh.iter().all(|m| m.code != meeting.code));
    assert!(
        chat_ids(client, &c.minh)
            .await
            .is_disjoint(&HashSet::from([meeting.conversation_id.clone()]))
    );
    assert!(
        client
            .meeting(&c.minh.token, &meeting.code)
            .await
            .unwrap()
            .invitees
            .is_empty()
    );

    // Day windows: the 05 March meeting is in the window of that day only.
    let window = |from: &str, to: &str| MeetingQuery {
        from: Some(from.into()),
        to: Some(to.into()),
    };
    let on = |list: &Vec<MeetingDetail>| list.iter().any(|m| m.code == meeting.code);
    let day = client
        .meetings(
            &c.linh.token,
            window("2030-03-05T00:00:00Z", "2030-03-06T00:00:00Z"),
        )
        .await
        .unwrap();
    assert!(on(&day));
    for (from, to) in [
        ("2030-03-04T00:00:00Z", "2030-03-05T02:00:00Z"),
        ("2030-03-05T02:30:01Z", "2030-03-06T00:00:00Z"),
    ] {
        let other = client
            .meetings(&c.linh.token, window(from, to))
            .await
            .unwrap();
        assert!(!on(&other), "{from}..{to}");
    }
    assert_eq!(
        code_of(
            client
                .meetings(&c.linh.token, window("soon", "later"))
                .await
        ),
        codes::INVALID_REQUEST
    );
}

/// Requirement: Meetings calendar tab
/// Scenario: Meeting across midnight
async fn midnight_flow(client: &dyn V1Client) {
    let c = crew(client).await;
    // 23:30-00:30 Hanoi time: 16:30-17:30 UTC; a UTC+7 day boundary is at 17:00 UTC.
    let meeting = client
        .create_meeting(
            &c.ha.token,
            scheduled(
                "Họp đêm",
                "2030-06-01T16:30:00Z",
                "2030-06-01T17:30:00Z",
                &[],
            ),
        )
        .await
        .unwrap();
    for (from, to) in [
        ("2030-05-31T17:00:00Z", "2030-06-01T17:00:00Z"),
        ("2030-06-01T17:00:00Z", "2030-06-02T17:00:00Z"),
    ] {
        let day = client
            .meetings(
                &c.ha.token,
                MeetingQuery {
                    from: Some(from.into()),
                    to: Some(to.into()),
                },
            )
            .await
            .unwrap();
        assert!(day.iter().any(|m| m.code == meeting.code), "{from}");
    }
}

/// Requirement: Schedule a meeting
/// Scenario: Organizer edits or cancels
async fn update_flow(client: &dyn V1Client) {
    let c = crew(client).await;
    let meeting = client
        .create_meeting(
            &c.ha.token,
            scheduled(
                "Giao ban",
                "2030-03-05T02:00:00Z",
                "2030-03-05T02:30:00Z",
                &[&c.linh],
            ),
        )
        .await
        .unwrap();
    let mut linh_socket = client.socket(&c.linh.token).await.unwrap();
    let mut minh_socket = client.socket(&c.minh.token).await.unwrap();

    // Only the organizer changes it; an empty change is invalid.
    let rename = UpdateMeeting {
        title: Some("Giao ban tuần".into()),
        ..Default::default()
    };
    assert_eq!(
        code_of(
            client
                .update_meeting(&c.linh.token, &meeting.code, rename.clone())
                .await
        ),
        codes::FORBIDDEN
    );
    assert_eq!(
        code_of(
            client
                .update_meeting(&c.ha.token, &meeting.code, UpdateMeeting::default())
                .await
        ),
        codes::INVALID_REQUEST
    );
    assert_eq!(
        code_of(
            client
                .update_meeting(
                    &c.ha.token,
                    &meeting.code,
                    UpdateMeeting {
                        ends_at: Some("2030-03-05T01:00:00Z".into()),
                        ..Default::default()
                    },
                )
                .await
        ),
        codes::INVALID_REQUEST
    );
    // Move it, rename it and invite Minh.
    let moved = client
        .update_meeting(
            &c.ha.token,
            &meeting.code,
            UpdateMeeting {
                title: Some("Giao ban tuần".into()),
                starts_at: Some("2030-03-05T03:00:00Z".into()),
                ends_at: Some("2030-03-05T03:45:00Z".into()),
                invitee_ids: Some(vec![c.linh.user.id.clone(), c.minh.user.id.clone()]),
                lobby: Some(LobbyMode::Everyone),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(moved.title, "Giao ban tuần");
    assert_eq!(second(&moved.starts_at), "2030-03-05T03:00:00");
    assert_eq!(moved.invitees.len(), 2);
    assert_eq!(moved.lobby, LobbyMode::Everyone);
    // The change is in the invitee's calendar and Activity, and the chat follows the title.
    let linh = client.meeting(&c.linh.token, &meeting.code).await.unwrap();
    assert_eq!(second(&linh.starts_at), "2030-03-05T03:00:00");
    let activity = client
        .activity(&c.linh.token, ActivityQuery::default())
        .await
        .unwrap();
    assert!(
        activity
            .iter()
            .any(|item| item.kind == ActivityKind::MeetingChanged
                && item.meeting_code.as_deref() == Some(&meeting.code))
    );
    let minh_activity = client
        .activity(&c.minh.token, ActivityQuery::default())
        .await
        .unwrap();
    assert!(
        minh_activity
            .iter()
            .any(|item| item.kind == ActivityKind::MeetingInvite
                && item.meeting_code.as_deref() == Some(&meeting.code))
    );
    assert!(
        minh_activity
            .iter()
            .all(|item| item.kind != ActivityKind::MeetingChanged)
    );
    let chat = client
        .conversation(&c.linh.token, &meeting.conversation_id)
        .await
        .unwrap();
    assert_eq!(chat.summary.title.as_deref(), Some("Giao ban tuần"));
    assert_eq!(chat.members.len(), 3);
    assert!(drain(&mut linh_socket).await.iter().any(|event| matches!(
        event, ServerEvent::MeetingUpdated { meeting: m } if m.title == "Giao ban tuần")));
    assert!(
        drain(&mut minh_socket)
            .await
            .iter()
            .any(|event| matches!(event, ServerEvent::MeetingUpdated { .. }))
    );

    // Lobby alone changes no one's Activity; dropping an invitee takes the meeting away.
    client
        .update_meeting(
            &c.ha.token,
            &meeting.code,
            UpdateMeeting {
                invitee_ids: Some(vec![c.linh.user.id.clone()]),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    let minh = client
        .meetings(&c.minh.token, MeetingQuery::default())
        .await
        .unwrap();
    assert!(minh.iter().all(|m| m.code != meeting.code));
    assert!(
        !chat_ids(client, &c.minh)
            .await
            .contains(&meeting.conversation_id)
    );
    assert_eq!(
        code_of(
            client
                .conversation(&c.minh.token, &meeting.conversation_id)
                .await
        ),
        codes::CONVERSATION_NOT_FOUND
    );
}

async fn cancel_flow(client: &dyn V1Client) {
    let c = crew(client).await;
    let meeting = client
        .create_meeting(
            &c.ha.token,
            scheduled(
                "Giao ban",
                "2030-03-05T02:00:00Z",
                "2030-03-05T02:30:00Z",
                &[&c.linh],
            ),
        )
        .await
        .unwrap();
    let mut linh_socket = client.socket(&c.linh.token).await.unwrap();
    assert_eq!(
        code_of(client.cancel_meeting(&c.linh.token, &meeting.code).await),
        codes::FORBIDDEN
    );
    client
        .cancel_meeting(&c.ha.token, &meeting.code)
        .await
        .unwrap();
    client
        .cancel_meeting(&c.ha.token, &meeting.code)
        .await
        .unwrap();
    // Invitees see the cancellation in their calendar and Activity.
    let linh = client
        .meetings(&c.linh.token, MeetingQuery::default())
        .await
        .unwrap();
    assert!(
        linh.iter()
            .find(|m| m.code == meeting.code)
            .unwrap()
            .cancelled
    );
    assert!(
        client
            .meeting(&c.minh.token, &meeting.code)
            .await
            .unwrap()
            .cancelled
    );
    let activity = client
        .activity(&c.linh.token, ActivityQuery::default())
        .await
        .unwrap();
    assert!(
        activity
            .iter()
            .any(|item| item.kind == ActivityKind::MeetingChanged)
    );
    assert!(drain(&mut linh_socket).await.iter().any(|event| matches!(
        event, ServerEvent::MeetingUpdated { meeting: m } if m.cancelled)));
    // No media for a cancelled meeting, and no changes.
    assert_eq!(
        code_of(client.join_meeting(&c.linh.token, &meeting.code).await),
        codes::MEETING_CANCELLED
    );
    assert_eq!(
        code_of(client.join_meeting(&c.ha.token, &meeting.code).await),
        codes::MEETING_CANCELLED
    );
    assert_eq!(
        code_of(
            client
                .update_meeting(
                    &c.ha.token,
                    &meeting.code,
                    UpdateMeeting {
                        title: Some("Khác".into()),
                        ..Default::default()
                    },
                )
                .await
        ),
        codes::MEETING_CANCELLED
    );
    // The chat stays readable for its members.
    client
        .messages(&c.linh.token, &meeting.conversation_id, None, None)
        .await
        .unwrap();
}

/// Requirement: Join by link or code
/// Scenario: Unknown or cancelled meeting
async fn join_flow(client: &dyn V1Client) {
    let c = crew(client).await;
    let mut request = scheduled(
        "Giao ban",
        "2030-03-05T02:00:00Z",
        "2030-03-05T02:30:00Z",
        &[&c.linh],
    );
    request.lobby = Some(LobbyMode::InviteesBypass);
    let meeting = client.create_meeting(&c.ha.token, request).await.unwrap();
    let code = &meeting.code;

    // Not signed in: no credentials, whatever the code.
    assert_eq!(
        code_of(client.join_meeting("", code).await),
        codes::INVALID_TOKEN
    );
    assert_eq!(
        code_of(client.join_meeting("bogus", code).await),
        codes::INVALID_TOKEN
    );
    assert_eq!(
        code_of(client.join_meeting(&c.linh.token, "nosuchco").await),
        codes::ROOM_NOT_FOUND
    );
    for odd in ["", ".", ".."] {
        assert_eq!(
            code_of(client.join_meeting(&c.linh.token, odd).await),
            codes::ROOM_NOT_FOUND
        );
    }

    // The invitee enters directly and is in the chat; a stranger waits in the lobby.
    let JoinResult::Admitted(first) = client.join_meeting(&c.linh.token, code).await.unwrap()
    else {
        panic!("invitees bypass");
    };
    let ticket = match client.join_meeting(&c.minh.token, code).await.unwrap() {
        JoinResult::Lobby(ticket) => ticket,
        JoinResult::Admitted(_) => panic!("a stranger waits"),
    };
    assert!(!ticket.participant_id.is_empty());
    assert!(
        !chat_ids(client, &c.minh)
            .await
            .contains(&meeting.conversation_id)
    );
    // Waiting again returns the same place.
    let JoinResult::Lobby(again) = client.join_meeting(&c.minh.token, code).await.unwrap() else {
        panic!("still waiting");
    };
    assert_eq!(again.participant_id, ticket.participant_id);

    // Two devices of one user: one participant, two sets of credentials.
    let JoinResult::Admitted(second_device) =
        client.join_meeting(&c.linh.token, code).await.unwrap()
    else {
        panic!("second device");
    };
    assert_eq!(second_device.participant_id, first.participant_id);
    assert_ne!(second_device.livekit_token, first.livekit_token);

    // Lobby settings: everyone waits, or the whole organisation walks in.
    for (mode, who, expect_wait) in [
        (LobbyMode::Everyone, &c.linh, true),
        (LobbyMode::OrgBypass, &c.minh, false),
    ] {
        let other = client
            .create_meeting(
                &c.ha.token,
                CreateMeeting {
                    lobby: Some(mode),
                    invitee_ids: vec![c.linh.user.id.clone()],
                    ..instant()
                },
            )
            .await
            .unwrap();
        let result = client.join_meeting(&who.token, &other.code).await.unwrap();
        assert_eq!(
            matches!(result, JoinResult::Lobby(_)),
            expect_wait,
            "{mode:?}"
        );
        // The organizer never waits.
        assert!(matches!(
            client.join_meeting(&c.ha.token, &other.code).await.unwrap(),
            JoinResult::Admitted(_)
        ));
    }
}

/// Requirement: Meeting chat history
/// Scenario: Read after the meeting
async fn chat_flow(client: &dyn V1Client) {
    let c = crew(client).await;
    let meeting = client
        .create_meeting(
            &c.ha.token,
            CreateMeeting {
                lobby: Some(LobbyMode::OrgBypass),
                invitee_ids: vec![c.linh.user.id.clone()],
                title: Some("Họp dự án".into()),
                ..instant()
            },
        )
        .await
        .unwrap();
    let chat = &meeting.conversation_id;
    // Invitee chats before anyone has joined; the stranger cannot read it.
    client
        .send_message(&c.linh.token, chat, SendMessage::new("one", "Chào cả nhà"))
        .await
        .unwrap();
    assert_eq!(
        code_of(client.messages(&c.minh.token, chat, None, None).await),
        codes::CONVERSATION_NOT_FOUND
    );
    assert_eq!(
        code_of(
            client
                .send_message(&c.minh.token, chat, SendMessage::new("two", "Cho vào"))
                .await
        ),
        codes::CONVERSATION_NOT_FOUND
    );
    // Joining makes a participant a member, with the history.
    assert!(matches!(
        client
            .join_meeting(&c.minh.token, &meeting.code)
            .await
            .unwrap(),
        JoinResult::Admitted(_)
    ));
    let seen = client
        .messages(&c.minh.token, chat, None, None)
        .await
        .unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].body, "Chào cả nhà");
    client
        .send_message(&c.minh.token, chat, SendMessage::new("three", "Có mặt"))
        .await
        .unwrap();
    // The meeting chat is not a group: members and the title are managed by the meeting.
    assert_eq!(
        code_of(
            client
                .add_members(
                    &c.ha.token,
                    chat,
                    AddMembers {
                        user_ids: vec![c.minh.user.id.clone()]
                    }
                )
                .await
        ),
        codes::FORBIDDEN
    );
    assert_eq!(
        code_of(
            client
                .update_conversation(
                    &c.ha.token,
                    chat,
                    UpdateConversation {
                        title: "Đổi".into()
                    }
                )
                .await
        ),
        codes::FORBIDDEN
    );
    // After the meeting ends everyone keeps reading.
    client
        .cancel_meeting(&c.ha.token, &meeting.code)
        .await
        .unwrap();
    assert_eq!(
        client
            .messages(&c.linh.token, chat, None, None)
            .await
            .unwrap()
            .len(),
        2
    );
}

fn http() -> HttpV1Client {
    let url = std::env::var("VIETMEET_API_URL").unwrap_or_else(|_| "http://127.0.0.1:18080".into());
    HttpV1Client::new(&url).unwrap()
}

macro_rules! both {
    ($flow:ident, $fake:ident, $api:ident) => {
        #[tokio::test]
        async fn $fake() {
            $flow(&FakeV1Client::default()).await;
        }

        #[tokio::test]
        #[ignore = "requires the VietMeet Compose stack"]
        async fn $api() {
            $flow(&http()).await;
        }
    };
}

both!(instant_flow, instant_fake, instant_api);
both!(validation_flow, validation_fake, validation_api);
both!(schedule_flow, schedule_fake, schedule_api);
both!(midnight_flow, midnight_fake, midnight_api);
both!(update_flow, update_fake, update_api);
both!(cancel_flow, cancel_fake, cancel_api);
both!(join_flow, join_fake, join_api);
both!(chat_flow, chat_fake, chat_api);

//! M15 presence, status message, mute and F-Eco forwarding. The fixture and the API share the
//! presence flow; the Compose API runs with a 2 s offline grace and a failing first forward.
use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use chrono::DateTime;
use vietmeet_client::{FakeV1Client, HttpV1Client, V1Client, V1Socket};
use vietmeet_core::v1::*;

fn api() -> HttpV1Client {
    HttpV1Client::new(&std::env::var("VIETMEET_API_URL").expect("Compose API URL")).unwrap()
}

fn epoch() -> Duration {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap()
}

async fn person(client: &dyn V1Client, name: &str) -> Session {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    client
        .dev_sign_in(DevSignIn {
            display_name: name.into(),
            email: format!(
                "m15-{}-{}@example.test",
                epoch().as_nanos(),
                SEQUENCE.fetch_add(1, Ordering::Relaxed)
            ),
        })
        .await
        .unwrap()
}

async fn online(client: &dyn V1Client, session: &Session) -> V1Socket {
    let mut socket = client.presence_socket(&session.token).await.unwrap();
    socket.recv().await.unwrap();
    socket
}

fn plain(status: PresenceStatus) -> Presence {
    Presence {
        status,
        message: None,
        message_expires_at: None,
    }
}

async fn status_of(client: &dyn V1Client, viewer: &Session, user: &Session) -> Presence {
    client
        .presence(&viewer.token, std::slice::from_ref(&user.user.id))
        .await
        .unwrap()
        .remove(&user.user.id)
        .expect("same organisation")
}

/// Poll until `viewer` sees `want` for `user`, for at most ten seconds.
async fn becomes(client: &dyn V1Client, viewer: &Session, user: &Session, want: PresenceStatus) {
    let mut last = None;
    for _ in 0..50 {
        let seen = status_of(client, viewer, user).await;
        if seen.status == want {
            return;
        }
        last = Some(seen);
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    panic!("expected {want:?}, last saw {last:?}");
}

async fn presence_event(socket: &mut V1Socket, user: &Session, want: PresenceStatus) {
    for _ in 0..20 {
        let event = tokio::time::timeout(Duration::from_secs(8), socket.recv())
            .await
            .expect("presence event in time")
            .unwrap()
            .expect("socket open");
        if let ServerEvent::PresenceChanged { user_id, presence } = event
            && user_id == user.user.id
            && presence.status == want
        {
            return;
        }
    }
    panic!("no {want:?} event");
}

async fn instant_meeting(client: &dyn V1Client, organizer: &Session) -> String {
    client
        .create_meeting(
            &organizer.token,
            CreateMeeting {
                kind: MeetingKind::Instant,
                title: None,
                starts_at: None,
                ends_at: None,
                time_zone: None,
                invitee_ids: vec![],
                lobby: Some(LobbyMode::OrgBypass),
            },
        )
        .await
        .unwrap()
        .code
}

async fn flow(client: &dyn V1Client) {
    let ha = person(client, "Hà").await;
    let linh = person(client, "Linh").await;
    let mut ha_socket = online(client, &ha).await;
    let mut linh_socket = online(client, &linh).await;
    // A socket that did not ask for presence never receives it.
    let minh = person(client, "Minh").await;
    let mut minh_socket = client.socket(&minh.token).await.unwrap();
    minh_socket.recv().await.unwrap();

    // Set Do not disturb: Linh sees it on her socket and through the query.
    assert_eq!(
        status_of(client, &linh, &ha).await.status,
        PresenceStatus::Available
    );
    client
        .set_presence(
            &ha.token,
            SetPresence {
                status: Some(PresenceStatus::Dnd),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    presence_event(&mut linh_socket, &ha, PresenceStatus::Dnd).await;
    assert_eq!(
        status_of(client, &linh, &ha).await,
        plain(PresenceStatus::Dnd)
    );

    // Manual status wins over a meeting.
    let code = instant_meeting(client, &ha).await;
    client.join_meeting(&ha.token, &code).await.unwrap();
    tokio::time::sleep(Duration::from_millis(2500)).await;
    assert_eq!(
        status_of(client, &linh, &ha).await.status,
        PresenceStatus::Dnd
    );
    client.leave_meeting(&ha.token, &code).await.unwrap();

    // Back to automatic: busy while in a meeting, available after.
    let own = client
        .set_presence(&ha.token, SetPresence::default())
        .await
        .unwrap();
    assert_eq!(own, plain(PresenceStatus::Available));
    let code = instant_meeting(client, &ha).await;
    client.join_meeting(&ha.token, &code).await.unwrap();
    becomes(client, &linh, &ha, PresenceStatus::Busy).await;
    presence_event(&mut linh_socket, &ha, PresenceStatus::Busy).await;
    client.leave_meeting(&ha.token, &code).await.unwrap();
    becomes(client, &linh, &ha, PresenceStatus::Available).await;

    // Idle shows away; activity restores available.
    client.set_idle(&ha.token, true).await.unwrap();
    assert_eq!(
        status_of(client, &linh, &ha).await.status,
        PresenceStatus::Away
    );
    client.set_idle(&ha.token, false).await.unwrap();
    assert_eq!(
        status_of(client, &linh, &ha).await.status,
        PresenceStatus::Available
    );

    // Status message: validation, expiry.
    for request in [
        SetPresence {
            message: Some("x".repeat(MAX_STATUS_MESSAGE_CHARS + 1)),
            ..Default::default()
        },
        SetPresence {
            status: Some(PresenceStatus::Offline),
            ..Default::default()
        },
        SetPresence {
            message_expires_at: Some("2099-01-01T00:00:00Z".into()),
            ..Default::default()
        },
        SetPresence {
            message: Some("Past".into()),
            message_expires_at: Some("2001-01-01T00:00:00Z".into()),
            ..Default::default()
        },
        SetPresence {
            message: Some("Bad time".into()),
            message_expires_at: Some("tomorrow".into()),
            ..Default::default()
        },
    ] {
        assert_eq!(
            client
                .set_presence(&ha.token, request)
                .await
                .unwrap_err()
                .code,
            codes::INVALID_REQUEST
        );
    }
    let exactly = "Đ".repeat(MAX_STATUS_MESSAGE_CHARS);
    client
        .set_presence(
            &ha.token,
            SetPresence {
                message: Some(exactly.clone()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(
        status_of(client, &linh, &ha).await.message.as_deref(),
        Some(exactly.as_str())
    );
    let soon = DateTime::from_timestamp(epoch().as_secs() as i64 + 3, 0)
        .unwrap()
        .format("%Y-%m-%dT%H:%M:%SZ")
        .to_string();
    let own = client
        .set_presence(
            &ha.token,
            SetPresence {
                message: Some("  Đang công tác Đà Nẵng  ".into()),
                message_expires_at: Some(soon.clone()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(own.message.as_deref(), Some("Đang công tác Đà Nẵng"));
    assert_eq!(own.message_expires_at.as_deref(), Some(soon.as_str()));
    assert_eq!(status_of(client, &linh, &ha).await, own);
    tokio::time::sleep(Duration::from_millis(4200)).await;
    assert_eq!(
        status_of(client, &linh, &ha).await,
        plain(PresenceStatus::Available)
    );

    // Everything the query hides: other organisations and unknown people are left out; the
    // list is capped.
    let stranger = "00000000-0000-4000-8000-000000000000".to_owned();
    let seen = client
        .presence(&linh.token, &[ha.user.id.clone(), stranger])
        .await
        .unwrap();
    assert_eq!(seen.len(), 1);
    let many: Vec<String> = (0..=MAX_PRESENCE_IDS)
        .map(|n| format!("{n:032x}"))
        .collect();
    assert_eq!(
        client.presence(&linh.token, &many).await.unwrap_err().code,
        codes::INVALID_REQUEST
    );
    assert_eq!(
        client.presence("", &[]).await.unwrap_err().code,
        codes::INVALID_TOKEN
    );

    // All devices offline: others see Ngoại tuyến shortly after, and the dot returns on reconnect.
    drop(ha_socket);
    becomes(client, &linh, &ha, PresenceStatus::Offline).await;
    ha_socket = online(client, &ha).await;
    becomes(client, &linh, &ha, PresenceStatus::Available).await;
    drop(ha_socket);
    drop(linh_socket);
    while let Ok(event) = tokio::time::timeout(Duration::from_millis(300), minh_socket.recv()).await
    {
        assert!(
            !matches!(event, Ok(Some(ServerEvent::PresenceChanged { .. }))),
            "a plain socket got presence"
        );
    }
}

async fn listed(client: &dyn V1Client, user: &Session, id: &str) -> bool {
    client
        .conversations(&user.token, None)
        .await
        .unwrap()
        .into_iter()
        .find(|c| c.id == id)
        .unwrap()
        .muted
}

async fn mute(client: &dyn V1Client) {
    let ha = person(client, "Hà").await;
    let linh = person(client, "Linh").await;
    let outsider = person(client, "Ngoài").await;
    let id = client
        .create_conversation(
            &ha.token,
            CreateConversation {
                kind: ConversationKind::Direct,
                member_ids: vec![linh.user.id.clone()],
                title: None,
            },
        )
        .await
        .unwrap()
        .summary
        .id;
    let mut linh_socket = online(client, &linh).await;
    assert!(
        client
            .set_muted(&linh.token, &id, true)
            .await
            .unwrap()
            .muted
    );
    // The same user's other devices get the new summary; Hà's own flag is untouched.
    let event = loop {
        let event = tokio::time::timeout(Duration::from_secs(3), linh_socket.recv())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        // Presence changes of other people may arrive in between.
        if !matches!(event, ServerEvent::PresenceChanged { .. }) {
            break event;
        }
    };
    assert!(
        matches!(event, ServerEvent::ConversationUpserted { conversation } if conversation.id == id && conversation.muted)
    );
    assert!(listed(client, &linh, &id).await);
    assert!(!listed(client, &ha, &id).await);
    // Idempotent, and it can be undone.
    assert!(
        client
            .set_muted(&linh.token, &id, true)
            .await
            .unwrap()
            .muted
    );
    assert!(
        !client
            .set_muted(&linh.token, &id, false)
            .await
            .unwrap()
            .muted
    );
    assert!(!listed(client, &linh, &id).await);
    assert_eq!(
        client
            .set_muted(&outsider.token, &id, true)
            .await
            .unwrap_err()
            .code,
        codes::CONVERSATION_NOT_FOUND
    );
}

#[tokio::test]
async fn fixture_presence() {
    flow(&FakeV1Client::default()).await;
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn api_presence() {
    let client = api();
    flow(&client).await;
    // The API checks the shape of ids; the fixture's ids are not UUIDs.
    let linh = person(&client, "Linh").await;
    assert_eq!(
        client
            .presence(&linh.token, &["not-an-id".into()])
            .await
            .unwrap_err()
            .code,
        codes::INVALID_REQUEST
    );
}

#[tokio::test]
async fn fixture_mute() {
    mute(&FakeV1Client::default()).await;
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn api_mute() {
    mute(&api()).await;
}

/// A mention reaches F-Eco only while the user has no device connected, and a failed first
/// forward is retried without touching the Activity item.
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn api_forwards_mentions_to_offline_users_once() {
    let client = api();
    let ha = person(&client, "Hà").await;
    let offline = person(&client, "Linh").await;
    let connected = person(&client, "Minh").await;
    let _socket = online(&client, &connected).await;
    let id = client
        .create_conversation(
            &ha.token,
            CreateConversation {
                kind: ConversationKind::Group,
                member_ids: vec![offline.user.id.clone(), connected.user.id.clone()],
                title: Some("Forward".into()),
            },
        )
        .await
        .unwrap()
        .summary
        .id;
    let mut message = SendMessage::new("forward-1", "Xin chào cả hai");
    message.mentions = vec![offline.user.id.clone(), connected.user.id.clone()];
    client.send_message(&ha.token, &id, message).await.unwrap();

    let mut forwards = Vec::new();
    for _ in 0..40 {
        forwards = client.dev_notifications(&offline.token).await.unwrap();
        if forwards.first().is_some_and(|forward| forward.sent) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    assert_eq!(
        forwards,
        [ForwardedNotification {
            kind: "mention".into(),
            attempts: 2,
            sent: true
        }]
    );
    // Not forwarded to the connected device, and the scan does not repeat an item.
    assert!(
        client
            .dev_notifications(&connected.token)
            .await
            .unwrap()
            .is_empty()
    );
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(
        client
            .dev_notifications(&offline.token)
            .await
            .unwrap()
            .len(),
        1
    );
    let feed = client
        .activity(&offline.token, ActivityQuery::default())
        .await
        .unwrap();
    assert_eq!(
        feed.iter()
            .filter(|item| item.kind == ActivityKind::Mention)
            .count(),
        1
    );
}

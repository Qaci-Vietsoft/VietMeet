use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use chrono::DateTime;
use vietmeet_client::{HttpV1Client, V1Client, V1Socket};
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

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn set_do_not_disturb() {
    let client = &api();
    let ha = person(client, "Hà").await;
    let linh = person(client, "Linh").await;
    let _ha_socket = online(client, &ha).await;
    let mut linh_socket = online(client, &linh).await;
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
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn manual_status_wins() {
    let client = &api();
    let ha = person(client, "Hà").await;
    let linh = person(client, "Linh").await;
    let _ha_socket = online(client, &ha).await;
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
    let code = instant_meeting(client, &ha).await;
    client.join_meeting(&ha.token, &code).await.unwrap();
    tokio::time::sleep(Duration::from_millis(2500)).await;
    assert_eq!(
        status_of(client, &linh, &ha).await.status,
        PresenceStatus::Dnd
    );
    client.leave_meeting(&ha.token, &code).await.unwrap();
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn in_a_meeting() {
    let client = &api();
    let ha = person(client, "Hà").await;
    let linh = person(client, "Linh").await;
    let _ha_socket = online(client, &ha).await;
    let mut linh_socket = online(client, &linh).await;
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
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn all_devices_offline() {
    let client = &api();
    let ha = person(client, "Hà").await;
    let linh = person(client, "Linh").await;
    let ha_socket = online(client, &ha).await;

    let other_socket = online(client, &ha).await;
    becomes(client, &linh, &ha, PresenceStatus::Available).await;
    drop(other_socket);
    assert_eq!(
        status_of(client, &linh, &ha).await.status,
        PresenceStatus::Available
    );
    drop(ha_socket);
    becomes(client, &linh, &ha, PresenceStatus::Offline).await;
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn message_expires() {
    let client = &api();
    let ha = person(client, "Hà").await;
    let linh = person(client, "Linh").await;
    let _ha_socket = online(client, &ha).await;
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
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn message_too_long() {
    let client = &api();
    let ha = person(client, "Hà").await;
    let linh = person(client, "Linh").await;
    let _ha_socket = online(client, &ha).await;

    let before = status_of(client, &linh, &ha).await;
    assert_eq!(
        client
            .set_presence(
                &ha.token,
                SetPresence {
                    message: Some("Đ".repeat(281)),
                    ..Default::default()
                }
            )
            .await
            .unwrap_err()
            .code,
        codes::INVALID_REQUEST
    );
    assert_eq!(status_of(client, &linh, &ha).await, before);
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn offline_user_is_mentioned() {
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

    assert_eq!(forwards.len(), 1);
    assert_eq!(forwards[0].kind, "mention");
    assert!(forwards[0].sent);
    assert!(
        client
            .dev_notifications(&connected.token)
            .await
            .unwrap()
            .is_empty()
    );
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(
        client.dev_notifications(&offline.token).await.unwrap(),
        forwards
    );
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn f_eco_unavailable() {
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

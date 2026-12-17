//! M10 API integration tests. The fixture shares the hand and reaction flow.
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use jsonwebtoken::{DecodingKey, EncodingKey, Header, Validation, decode, encode};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use vietmeet_client::{FakeV1Client, HttpV1Client, V1Client};
use vietmeet_core::v1::*;

fn epoch() -> Duration {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap()
}

fn api_url() -> String {
    std::env::var("VIETMEET_API_URL").unwrap_or_else(|_| "http://127.0.0.1:18080".into())
}

async fn sign_in(client: &dyn V1Client, name: &str, prefix: &str) -> Session {
    client
        .dev_sign_in(DevSignIn {
            display_name: name.into(),
            email: format!("{prefix}-{}@example.test", epoch().as_nanos()),
        })
        .await
        .unwrap()
}

async fn meeting(client: &dyn V1Client, organizer: &Session, lobby: LobbyMode) -> String {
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
                lobby: Some(lobby),
            },
        )
        .await
        .unwrap()
        .code
}

async fn join(client: &dyn V1Client, session: &Session, code: &str) -> Joined {
    let JoinResult::Admitted(join) = client.join_meeting(&session.token, code).await.unwrap()
    else {
        panic!("expected admission");
    };
    join
}

async fn engagement(client: &dyn V1Client) {
    let ha = sign_in(client, "Hà", "ha").await;
    let linh = sign_in(client, "Linh", "linh").await;
    let minh = sign_in(client, "Minh", "minh").await;
    let code = meeting(client, &ha, LobbyMode::OrgBypass).await;
    join(client, &ha, &code).await;
    let minh_id = join(client, &minh, &code).await.participant_id;
    let linh_id = join(client, &linh, &code).await.participant_id;
    let mut socket = client.socket(&ha.token).await.unwrap();
    assert!(matches!(
        socket.recv().await.unwrap(),
        Some(ServerEvent::Hello { .. })
    ));

    let first = client.set_hand(&minh.token, &code, true).await.unwrap();
    let event = tokio::time::timeout(Duration::from_secs(3), socket.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        event,
        Some(ServerEvent::ParticipantChanged {
            code: code.clone(),
            participant: first.clone()
        })
    );
    client.set_hand(&linh.token, &code, true).await.unwrap();
    assert_eq!(
        client.set_hand(&minh.token, &code, true).await.unwrap(),
        first
    );
    let list = client.meeting_participants(&ha.token, &code).await.unwrap();
    assert_eq!((&list[0].id, &list[1].id), (&minh_id, &linh_id));
    assert_eq!(
        client
            .lower_hand(&linh.token, &code, &minh_id)
            .await
            .unwrap_err()
            .code,
        codes::FORBIDDEN
    );
    assert!(
        client
            .lower_hand(&ha.token, &code, &minh_id)
            .await
            .unwrap()
            .hand_raised_at
            .is_none()
    );
    let list = client.meeting_participants(&ha.token, &code).await.unwrap();
    assert_eq!(list[0].id, linh_id);
    client.leave_meeting(&linh.token, &code).await.unwrap();
    assert_eq!(join(client, &linh, &code).await.participant_id, linh_id);
    assert!(
        client
            .meeting_participants(&ha.token, &code)
            .await
            .unwrap()
            .iter()
            .all(|p| p.hand_raised_at.is_none())
    );

    for _ in 0..5 {
        client
            .send_meeting_reaction(&minh.token, &code, "❤️")
            .await
            .unwrap();
    }
    assert_eq!(
        client
            .send_meeting_reaction(&minh.token, &code, "❤️")
            .await
            .unwrap_err()
            .code,
        codes::RATE_LIMITED
    );
    let expected = ServerEvent::MeetingReaction {
        code: code.clone(),
        participant_id: minh_id,
        emoji: "❤️".into(),
    };
    tokio::time::timeout(Duration::from_secs(3), async {
        for _ in 0..5 {
            loop {
                if socket.recv().await.unwrap().unwrap() == expected {
                    break;
                }
            }
        }
    })
    .await
    .unwrap();
    let mut reconnect = client.socket(&ha.token).await.unwrap();
    assert!(matches!(
        reconnect.recv().await.unwrap(),
        Some(ServerEvent::Hello { .. })
    ));
    assert!(
        tokio::time::timeout(Duration::from_millis(200), reconnect.recv())
            .await
            .is_err()
    );

    let waiting_code = meeting(client, &ha, LobbyMode::Everyone).await;
    assert!(matches!(
        client
            .join_meeting(&linh.token, &waiting_code)
            .await
            .unwrap(),
        JoinResult::Lobby(_)
    ));
    assert_eq!(
        client
            .set_hand(&linh.token, &waiting_code, true)
            .await
            .unwrap_err()
            .code,
        codes::FORBIDDEN
    );
    assert_eq!(
        client
            .send_meeting_reaction(&linh.token, &waiting_code, "❤️")
            .await
            .unwrap_err()
            .code,
        codes::FORBIDDEN
    );
}

#[tokio::test]
async fn hand_queue_and_reactions_fake() {
    engagement(&FakeV1Client::default()).await;
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn hand_queue_and_reactions_api() {
    engagement(&HttpV1Client::new(&api_url()).unwrap()).await;
}

fn secret() -> String {
    std::env::var("VIETMEET_LIVEKIT_SECRET").unwrap_or_else(|_| "secret".into())
}

fn identity(join: &Joined) -> String {
    let claims = decode::<Value>(
        &join.livekit_token,
        &DecodingKey::from_secret(secret().as_bytes()),
        &Validation::default(),
    )
    .unwrap();
    claims.claims["sub"].as_str().unwrap().to_owned()
}

async fn webhook(
    room: &str,
    identity: &str,
    sid: &str,
    event: &str,
    time: u64,
    tamper: bool,
) -> reqwest::StatusCode {
    let payload = json!({
        "event": event,
        "room": { "name": room },
        "participant": { "identity": identity, "sid": sid },
        "createdAt": time.to_string(),
    })
    .to_string();
    let now = epoch().as_secs();
    let claims = json!({
        "iss": std::env::var("VIETMEET_LIVEKIT_KEY").unwrap_or_else(|_| "devkey".into()),
        "exp": now + 60,
        "sha256": STANDARD.encode(Sha256::digest(payload.as_bytes())),
    });
    let token = encode(
        &Header::default(),
        &claims,
        &EncodingKey::from_secret(secret().as_bytes()),
    )
    .unwrap();
    let body = if tamper {
        format!("{payload} ")
    } else {
        payload
    };
    reqwest::Client::new()
        .post(format!("{}/livekit/webhook", api_url()))
        .header("Authorization", token)
        .header("Content-Type", "application/webhook+json")
        .body(body)
        .send()
        .await
        .unwrap()
        .status()
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn attendance_merges_rejoins_and_overlapping_devices_api() {
    let client = HttpV1Client::new(&api_url()).unwrap();
    let ha = sign_in(&client, "Hà", "ha").await;
    let linh = sign_in(&client, "Trần Thị Linh, \"Linh\"", "linh").await;
    let minh = sign_in(&client, "Minh", "minh").await;
    let code = meeting(&client, &ha, LobbyMode::OrgBypass).await;
    let first = join(&client, &linh, &code).await;
    let second = join(&client, &linh, &code).await;
    let first_device = identity(&first);
    let second_device = identity(&second);
    let minh_join = join(&client, &minh, &code).await;
    let start = 1_767_258_000; // 2026-01-01T09:00:00Z
    assert_eq!(
        webhook(
            &code,
            &first_device,
            "tampered",
            "participant_joined",
            start,
            true
        )
        .await,
        401
    );
    for (device, sid, event, offset) in [
        (&first_device, "first", "participant_joined", 0),
        (&first_device, "first", "participant_left", 600),
        (&first_device, "first", "participant_left", 600),
        (&first_device, "rejoin", "participant_left", 1800),
        (&first_device, "rejoin", "participant_joined", 900),
        (&second_device, "overlap", "participant_joined", 960),
        (&second_device, "overlap", "participant_left", 1200),
    ] {
        assert_eq!(
            webhook(&code, device, sid, event, start + offset, false).await,
            204
        );
    }
    assert_eq!(
        client
            .attendance_csv(&minh.token, &code)
            .await
            .unwrap_err()
            .code,
        codes::FORBIDDEN
    );
    let csv = String::from_utf8(client.attendance_csv(&ha.token, &code).await.unwrap()).unwrap();
    assert!(csv.starts_with("\u{feff}Tên,Email,Vào lúc,Rời lúc,Tổng thời gian (phút)\r\n"));
    assert_eq!(csv.lines().count(), 2);
    assert!(csv.contains("\"Trần Thị Linh, \"\"Linh\"\"\""));
    assert!(
        csv.ends_with("\"2026-01-01T09:00:00.000000Z\",\"2026-01-01T09:30:00.000000Z\",\"25\"\r\n")
    );
    client
        .set_participant_role(
            &ha.token,
            &code,
            &minh_join.participant_id,
            MeetingRole::Cohost,
        )
        .await
        .unwrap();
    client.leave_meeting(&minh.token, &code).await.unwrap();
    assert_eq!(
        client.attendance_csv(&minh.token, &code).await.unwrap(),
        csv.as_bytes()
    );
}

/// An app that is closed or loses its network never calls `leave`: LiveKit's webhooks do.
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn participant_list_follows_livekit_connections_api() {
    let client = HttpV1Client::new(&api_url()).unwrap();
    let ha = sign_in(&client, "Hà", "ha").await;
    let linh = sign_in(&client, "Linh", "linh").await;
    let code = meeting(&client, &ha, LobbyMode::OrgBypass).await;
    join(&client, &ha, &code).await;
    let first = join(&client, &linh, &code).await;
    let second = join(&client, &linh, &code).await;
    let (first_device, second_device) = (identity(&first), identity(&second));
    let start = 1_767_258_000;
    let send = async |device: &str, sid: &str, event: &str, offset: u64| {
        let status = webhook(&code, device, sid, event, start + offset, false).await;
        assert_eq!(status, 204);
    };
    let listed = async || {
        client
            .meeting_participants(&ha.token, &code)
            .await
            .unwrap()
            .iter()
            .any(|p| p.id == first.participant_id)
    };

    send(&first_device, "a", "participant_joined", 0).await;
    send(&second_device, "b", "participant_joined", 1).await;
    send(&first_device, "a", "participant_left", 10).await;
    assert!(listed().await, "the other device is still connected");
    send(&second_device, "b", "participant_left", 11).await;
    assert!(!listed().await, "no connection left");

    // A reconnect may report the old connection's end before the new one's start.
    send(&second_device, "c", "participant_joined", 12).await;
    assert!(listed().await, "connected again");
    send(&second_device, "c", "participant_left", 20).await;
    assert!(!listed().await);
    // A repeated, late "joined" of an ended connection changes nothing.
    send(&second_device, "c", "participant_joined", 12).await;
    assert!(!listed().await);

    send(&second_device, "d", "participant_joined", 21).await;
    client
        .remove_participant(&ha.token, &code, &first.participant_id)
        .await
        .unwrap();
    send(&second_device, "d", "participant_left", 22).await;
    send(&second_device, "e", "participant_joined", 30).await;
    assert!(!listed().await, "a removed participant stays removed");
}

async fn recording(client: &dyn V1Client) -> (String, Session, Joined) {
    let ha = sign_in(client, "Hà", "ha-record").await;
    let linh = sign_in(client, "Linh", "linh-record").await;
    let code = meeting(client, &ha, LobbyMode::OrgBypass).await;
    assert_eq!(
        client
            .set_recording(&ha.token, &code, true)
            .await
            .unwrap_err()
            .code,
        codes::FORBIDDEN
    );
    join(client, &ha, &code).await;
    let media = join(client, &linh, &code).await;
    assert_eq!(
        client
            .set_recording(&linh.token, &code, true)
            .await
            .unwrap_err()
            .code,
        codes::FORBIDDEN
    );
    client
        .set_participant_role(
            &ha.token,
            &code,
            &media.participant_id,
            MeetingRole::Presenter,
        )
        .await
        .unwrap();
    let mut observer = client.socket(&ha.token).await.unwrap();
    observer.recv().await.unwrap();
    client
        .set_recording(&linh.token, &code, true)
        .await
        .unwrap();
    let event = tokio::time::timeout(Duration::from_secs(3), observer.recv())
        .await
        .unwrap()
        .unwrap();
    assert!(
        matches!(event, Some(ServerEvent::RecordingChanged { code: room, by: Some(user) }) if room == code && user.id == linh.user.id)
    );
    assert_eq!(
        client
            .set_recording(&ha.token, &code, true)
            .await
            .unwrap_err()
            .code,
        codes::RECORDING_ACTIVE
    );
    assert_eq!(
        client
            .meeting(&ha.token, &code)
            .await
            .unwrap()
            .recording_by
            .unwrap()
            .id,
        linh.user.id
    );
    client
        .set_recording(&linh.token, &code, false)
        .await
        .unwrap();
    assert!(
        client
            .meeting(&ha.token, &code)
            .await
            .unwrap()
            .recording_by
            .is_none()
    );
    client
        .set_recording(&linh.token, &code, true)
        .await
        .unwrap();
    (code, linh, media)
}

#[tokio::test]
async fn recording_notice_fake() {
    let client = FakeV1Client::default();
    let (code, linh, _) = recording(&client).await;
    client.leave_meeting(&linh.token, &code).await.unwrap();
    assert!(
        client
            .meeting(&linh.token, &code)
            .await
            .unwrap()
            .recording_by
            .is_none()
    );
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn recording_notice_clears_on_disconnect_api() {
    let client = HttpV1Client::new(&api_url()).unwrap();
    let (code, linh, media) = recording(&client).await;
    let seconds = epoch().as_secs();
    let device = identity(&media);
    assert_eq!(
        webhook(
            &code,
            &device,
            "recorder",
            "participant_left",
            seconds,
            false
        )
        .await,
        204
    );
    assert!(
        client
            .meeting(&linh.token, &code)
            .await
            .unwrap()
            .recording_by
            .is_none()
    );
    // The LiveKit disconnect also took Linh out of the participant list: she joins again.
    let again = join(&client, &linh, &code).await;
    assert_eq!(
        webhook(
            &code,
            &identity(&again),
            "again",
            "participant_joined",
            seconds + 1,
            false
        )
        .await,
        204
    );
    // A repeated disconnect of the old connection must not end a recording that started later.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    client
        .set_recording(&linh.token, &code, true)
        .await
        .unwrap();
    assert_eq!(
        webhook(
            &code,
            &device,
            "recorder",
            "participant_left",
            seconds,
            false
        )
        .await,
        204
    );
    assert!(
        client
            .meeting(&linh.token, &code)
            .await
            .unwrap()
            .recording_by
            .is_some()
    );
}

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use jsonwebtoken::{DecodingKey, EncodingKey, Header, Validation, decode, encode};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use vietmeet_client::{HttpV1Client, V1Client};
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

async fn notice(socket: &mut vietmeet_client::V1Socket, code: &str) -> Option<UserRef> {
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            if let ServerEvent::RecordingChanged { code: room, by } =
                socket.recv().await.unwrap().expect("socket open")
                && room == code
            {
                return by;
            }
        }
    })
    .await
    .expect("recording notice within five seconds")
}

async fn observer(client: &dyn V1Client, viewer: &Session) -> vietmeet_client::V1Socket {
    let mut socket = client.socket(&viewer.token).await.unwrap();
    assert!(matches!(
        socket.recv().await.unwrap(),
        Some(ServerEvent::Hello { .. })
    ));
    socket
}
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn notice_shown_to_everyone() {
    let client = &HttpV1Client::new(&api_url()).unwrap();
    let ha = sign_in(client, "Hà", "recorder").await;
    let linh = sign_in(client, "Linh", "viewer").await;
    let code = meeting(client, &ha, LobbyMode::OrgBypass).await;

    let minh = sign_in(client, "Minh", "viewer").await;
    join(client, &ha, &code).await;
    join(client, &linh, &code).await;
    join(client, &minh, &code).await;
    let mut first = observer(client, &linh).await;
    let mut second = observer(client, &minh).await;
    client.set_recording(&ha.token, &code, true).await.unwrap();

    for socket in [&mut first, &mut second] {
        let recorder = notice(socket, &code).await.unwrap();
        assert_eq!(recorder.id, ha.user.id);
        assert_eq!(recorder.display_name, "Hà");
    }
    client.set_recording(&ha.token, &code, false).await.unwrap();
    for socket in [&mut first, &mut second] {
        assert!(notice(socket, &code).await.is_none());
    }
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn joining_during_recording() {
    let client = &HttpV1Client::new(&api_url()).unwrap();
    let ha = sign_in(client, "Hà", "recorder").await;
    let linh = sign_in(client, "Linh", "viewer").await;
    let code = meeting(client, &ha, LobbyMode::OrgBypass).await;
    join(client, &ha, &code).await;
    client.set_recording(&ha.token, &code, true).await.unwrap();

    let detail = client.meeting(&linh.token, &code).await.unwrap();
    assert_eq!(detail.recording_by.unwrap().id, ha.user.id);
    join(client, &linh, &code).await;
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn recorder_disconnects() {
    let client = &HttpV1Client::new(&api_url()).unwrap();
    let ha = sign_in(client, "Hà", "recorder").await;
    let linh = sign_in(client, "Linh", "viewer").await;
    let code = meeting(client, &ha, LobbyMode::OrgBypass).await;

    let media = join(client, &ha, &code).await;
    join(client, &linh, &code).await;
    let mut socket = observer(client, &linh).await;
    client.set_recording(&ha.token, &code, true).await.unwrap();

    assert_eq!(notice(&mut socket, &code).await.unwrap().id, ha.user.id);
    let start = std::time::Instant::now();
    assert_eq!(
        webhook(
            &code,
            &identity(&media),
            "recorder",
            "participant_left",
            epoch().as_secs(),
            false
        )
        .await,
        204
    );
    assert!(notice(&mut socket, &code).await.is_none());
    assert!(start.elapsed() < Duration::from_secs(30));
    assert!(
        client
            .meeting(&linh.token, &code)
            .await
            .unwrap()
            .recording_by
            .is_none()
    );
}

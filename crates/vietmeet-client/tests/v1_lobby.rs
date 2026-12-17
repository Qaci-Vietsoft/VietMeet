//! M9 API tests (design.md §3.8): lobby, admit and deny, roles, removal and the grants in
//! media tokens. The `*_fake` tests run the same flows against the in-memory fixture; the grant
//! test needs the real API because the fixture's tokens are placeholders.
use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use tokio::time::timeout;
use vietmeet_client::{FakeV1Client, HttpV1Client, V1Client, V1Socket};
use vietmeet_core::v1::*;

fn unique() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("{nanos}-{}", COUNTER.fetch_add(1, Ordering::Relaxed))
}

async fn sign_in(client: &dyn V1Client, key: &str, name: &str) -> Session {
    client
        .dev_sign_in(DevSignIn {
            display_name: name.into(),
            email: format!("{key}-{}@example.test", unique()),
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

async fn meeting(client: &dyn V1Client, c: &Crew, lobby: LobbyMode) -> String {
    client
        .create_meeting(
            &c.ha.token,
            CreateMeeting {
                kind: MeetingKind::Instant,
                title: None,
                starts_at: None,
                ends_at: None,
                time_zone: None,
                invitee_ids: vec![c.linh.user.id.clone()],
                lobby: Some(lobby),
            },
        )
        .await
        .unwrap()
        .code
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

async fn admitted(client: &dyn V1Client, user: &Session, code: &str) -> Joined {
    match client.join_meeting(&user.token, code).await.unwrap() {
        JoinResult::Admitted(joined) => joined,
        JoinResult::Lobby(_) => panic!("expected to enter directly"),
    }
}

async fn waits(client: &dyn V1Client, user: &Session, code: &str) -> String {
    match client.join_meeting(&user.token, code).await.unwrap() {
        JoinResult::Lobby(ticket) => ticket.participant_id,
        JoinResult::Admitted(_) => panic!("expected to wait"),
    }
}

async fn roster(client: &dyn V1Client, user: &Session, code: &str) -> Vec<Participant> {
    client
        .meeting_participants(&user.token, code)
        .await
        .unwrap()
}

fn find<'a>(list: &'a [Participant], user: &Session) -> &'a Participant {
    list.iter()
        .find(|p| p.user.id == user.user.id)
        .unwrap_or_else(|| panic!("{} is not listed", user.user.display_name))
}

/// Requirement: Lobby
/// Scenario: Admit from the lobby
async fn lobby_flow(client: &dyn V1Client) {
    let c = crew(client).await;
    let code = meeting(client, &c, LobbyMode::Everyone).await;
    let mut ha_socket = client.socket(&c.ha.token).await.unwrap();
    let mut linh_socket = client.socket(&c.linh.token).await.unwrap();
    let mut minh_socket = client.socket(&c.minh.token).await.unwrap();

    // Linh waits although nobody is there to admit her yet.
    let linh_place = waits(client, &c.linh, &code).await;
    assert_eq!(
        code_of(client.meeting_participants(&c.linh.token, &code).await),
        codes::FORBIDDEN
    );
    // The organizer arrives and is told who has been waiting; then sees the lobby list.
    admitted(client, &c.ha, &code).await;
    let events = drain(&mut ha_socket).await;
    assert!(events.iter().any(|event| matches!(
        event,
        ServerEvent::LobbyChanged { code: c, waiting } if *c == code && waiting.len() == 1
            && waiting[0].id == linh_place && waiting[0].state == ParticipantState::Lobby
    )));
    let list = roster(client, &c.ha, &code).await;
    assert_eq!(list[0].role, MeetingRole::Organizer);
    assert_eq!(find(&list, &c.linh).state, ParticipantState::Lobby);
    assert_eq!(find(&list, &c.linh).id, linh_place);

    // Minh waits too; a waiting person cannot admit.
    let minh_place = waits(client, &c.minh, &code).await;
    assert_eq!(
        code_of(
            client
                .admit_participant(&c.minh.token, &code, &minh_place)
                .await
        ),
        codes::FORBIDDEN
    );
    assert_eq!(
        code_of(
            client
                .admit_participant(&c.ha.token, &code, "no-such-person")
                .await
        ),
        codes::PARTICIPANT_NOT_FOUND
    );
    drain(&mut ha_socket).await;

    // Admit Linh: she is told, with credentials; the list updates for the organizer.
    let admitted_linh = client
        .admit_participant(&c.ha.token, &code, &linh_place)
        .await
        .unwrap();
    assert_eq!(admitted_linh.state, ParticipantState::Admitted);
    assert_eq!(admitted_linh.role, MeetingRole::Attendee);
    let events = drain(&mut linh_socket).await;
    let decision = events
        .iter()
        .find_map(|event| match event {
            ServerEvent::LobbyDecision {
                code: c,
                admitted: true,
                joined: Some(joined),
            } if *c == code => Some(joined),
            _ => None,
        })
        .expect("lobby_decision with credentials");
    assert_eq!(decision.participant_id, linh_place);
    assert!(!decision.livekit_token.is_empty());
    let events = drain(&mut ha_socket).await;
    assert!(events.iter().any(|event| matches!(
        event,
        ServerEvent::LobbyChanged { waiting, .. } if waiting.len() == 1 && waiting[0].id == minh_place
    )));
    assert!(events.iter().any(|event| matches!(
        event,
        ServerEvent::ParticipantChanged { participant, .. }
            if participant.id == linh_place && participant.state == ParticipantState::Admitted
    )));
    // Admitting again changes nothing; she is in the chat now and can list the participants.
    let again = client
        .admit_participant(&c.ha.token, &code, &linh_place)
        .await
        .unwrap();
    assert_eq!(again.state, ParticipantState::Admitted);
    let list = roster(client, &c.linh, &code).await;
    assert!(list.iter().all(|p| p.state == ParticipantState::Admitted));
    assert_eq!(list.len(), 2);
    assert!(
        list.iter().all(|p| p.user.id != c.minh.user.id),
        "the lobby is for managers"
    );
    let detail = client.meeting(&c.linh.token, &code).await.unwrap();
    client
        .messages(&c.linh.token, &detail.conversation_id, None, None)
        .await
        .unwrap();

    // Deny Minh: no credentials, and he is told.
    let denied = client
        .deny_participant(&c.ha.token, &code, &minh_place)
        .await
        .unwrap();
    assert_eq!(denied.state, ParticipantState::Denied);
    let events = drain(&mut minh_socket).await;
    assert!(events.iter().any(|event| matches!(
        event,
        ServerEvent::LobbyDecision {
            admitted: false,
            joined: None,
            ..
        }
    )));
    assert!(events.iter().all(|event| !matches!(
        event,
        ServerEvent::LobbyDecision {
            joined: Some(_),
            ..
        }
    )));
    assert_eq!(
        code_of(
            client
                .admit_participant(&c.ha.token, &code, &minh_place)
                .await
        ),
        codes::NOT_IN_LOBBY
    );
    assert_eq!(
        client
            .deny_participant(&c.ha.token, &code, &minh_place)
            .await
            .unwrap()
            .state,
        ParticipantState::Denied
    );
    assert!(
        roster(client, &c.ha, &code)
            .await
            .iter()
            .all(|p| p.user.id != c.minh.user.id)
    );
    assert_eq!(
        code_of(client.meeting_participants(&c.minh.token, &code).await),
        codes::FORBIDDEN
    );
    // He may ask again.
    assert_eq!(waits(client, &c.minh, &code).await, minh_place);
    // ... and stop waiting.
    client.leave_meeting(&c.minh.token, &code).await.unwrap();
    client.leave_meeting(&c.minh.token, &code).await.unwrap();
    assert!(
        roster(client, &c.ha, &code)
            .await
            .iter()
            .all(|p| p.user.id != c.minh.user.id)
    );
    assert!(drain(&mut ha_socket).await.iter().any(|event| matches!(
        event,
        ServerEvent::LobbyChanged { waiting, .. } if waiting.is_empty()
    )));

    // Linh with two devices is one participant; leaving marks her as left.
    admitted(client, &c.linh, &code).await;
    admitted(client, &c.linh, &code).await;
    let list = roster(client, &c.ha, &code).await;
    assert_eq!(
        list.iter().filter(|p| p.user.id == c.linh.user.id).count(),
        1
    );
    client.leave_meeting(&c.linh.token, &code).await.unwrap();
    assert!(
        roster(client, &c.ha, &code)
            .await
            .iter()
            .all(|p| p.user.id != c.linh.user.id)
    );
    // Coming back needs no second admission.
    admitted(client, &c.linh, &code).await;
}

async fn cancel_lobby_flow(client: &dyn V1Client) {
    let c = crew(client).await;
    let code = meeting(client, &c, LobbyMode::Everyone).await;
    waits(client, &c.minh, &code).await;
    let mut minh_socket = client.socket(&c.minh.token).await.unwrap();
    client.cancel_meeting(&c.ha.token, &code).await.unwrap();
    assert!(drain(&mut minh_socket).await.iter().any(|event| matches!(
        event,
        ServerEvent::LobbyDecision {
            admitted: false,
            joined: None,
            ..
        }
    )));
    assert_eq!(
        code_of(client.join_meeting(&c.minh.token, &code).await),
        codes::MEETING_CANCELLED
    );
}

/// Requirement: Meeting roles
/// Scenario: Promote to presenter
async fn roles_flow(client: &dyn V1Client) {
    let c = crew(client).await;
    let code = meeting(client, &c, LobbyMode::OrgBypass).await;
    let ha = admitted(client, &c.ha, &code).await;
    let linh = admitted(client, &c.linh, &code).await.participant_id;
    let minh = admitted(client, &c.minh, &code).await.participant_id;
    let mut minh_socket = client.socket(&c.minh.token).await.unwrap();

    // Promote without rejoining; everyone present hears of it.
    let presenter = client
        .set_participant_role(&c.ha.token, &code, &linh, MeetingRole::Presenter)
        .await
        .unwrap();
    assert_eq!(presenter.role, MeetingRole::Presenter);
    assert_eq!(
        find(&roster(client, &c.minh, &code).await, &c.linh).role,
        MeetingRole::Presenter
    );
    assert!(drain(&mut minh_socket).await.iter().any(|event| matches!(
        event,
        ServerEvent::ParticipantChanged { participant, .. }
            if participant.id == linh && participant.role == MeetingRole::Presenter
    )));
    // An attendee or a presenter cannot change roles, admit, or remove.
    for who in [&c.minh, &c.linh] {
        assert_eq!(
            code_of(
                client
                    .set_participant_role(&who.token, &code, &minh, MeetingRole::Cohost)
                    .await
            ),
            codes::FORBIDDEN
        );
        assert_eq!(
            code_of(
                client
                    .remove_participant(&who.token, &code, &ha.participant_id)
                    .await
            ),
            codes::FORBIDDEN
        );
    }
    // The organizer's role is fixed.
    assert_eq!(
        code_of(
            client
                .set_participant_role(&c.ha.token, &code, &linh, MeetingRole::Organizer)
                .await
        ),
        codes::INVALID_REQUEST
    );
    assert_eq!(
        code_of(
            client
                .set_participant_role(
                    &c.ha.token,
                    &code,
                    &ha.participant_id,
                    MeetingRole::Attendee
                )
                .await
        ),
        codes::FORBIDDEN
    );
    assert_eq!(
        code_of(
            client
                .remove_participant(&c.ha.token, &code, &ha.participant_id)
                .await
        ),
        codes::INVALID_REQUEST
    );

    // A co-host manages, but only the organizer makes or removes co-hosts.
    client
        .set_participant_role(&c.ha.token, &code, &linh, MeetingRole::Cohost)
        .await
        .unwrap();
    let promoted = client
        .set_participant_role(&c.linh.token, &code, &minh, MeetingRole::Presenter)
        .await
        .unwrap();
    assert_eq!(promoted.role, MeetingRole::Presenter);
    assert_eq!(
        code_of(
            client
                .set_participant_role(&c.linh.token, &code, &minh, MeetingRole::Cohost)
                .await
        ),
        codes::FORBIDDEN
    );
    assert_eq!(
        code_of(
            client
                .set_participant_role(
                    &c.linh.token,
                    &code,
                    &ha.participant_id,
                    MeetingRole::Attendee
                )
                .await
        ),
        codes::FORBIDDEN
    );
    assert_eq!(
        code_of(
            client
                .remove_participant(&c.linh.token, &code, &ha.participant_id)
                .await
        ),
        codes::FORBIDDEN
    );
    // Demote.
    assert_eq!(
        client
            .set_participant_role(&c.linh.token, &code, &minh, MeetingRole::Attendee)
            .await
            .unwrap()
            .role,
        MeetingRole::Attendee
    );

    // The co-host removes Minh: he is out and must pass the lobby, even in an open meeting.
    drain(&mut minh_socket).await;
    client
        .remove_participant(&c.linh.token, &code, &minh)
        .await
        .unwrap();
    assert!(drain(&mut minh_socket).await.iter().any(|event| matches!(
        event,
        ServerEvent::ParticipantChanged { participant, .. }
            if participant.id == minh && participant.state == ParticipantState::Removed
    )));
    assert!(
        roster(client, &c.ha, &code)
            .await
            .iter()
            .all(|p| p.user.id != c.minh.user.id)
    );
    assert_eq!(waits(client, &c.minh, &code).await, minh);
    assert_eq!(
        code_of(client.meeting_participants(&c.minh.token, &code).await),
        codes::FORBIDDEN
    );
    // The co-host admits him; he comes back with the same role, same participant.
    client
        .admit_participant(&c.linh.token, &code, &minh)
        .await
        .unwrap();
    assert_eq!(
        find(&roster(client, &c.ha, &code).await, &c.minh).state,
        ParticipantState::Admitted
    );
    // Removing someone who waits turns them away.
    client
        .remove_participant(&c.ha.token, &code, &minh)
        .await
        .unwrap();
    waits(client, &c.minh, &code).await;
    client
        .remove_participant(&c.ha.token, &code, &minh)
        .await
        .unwrap();
    assert!(
        roster(client, &c.ha, &code)
            .await
            .iter()
            .all(|p| p.user.id != c.minh.user.id)
    );
    assert_eq!(
        code_of(
            client
                .remove_participant(&c.ha.token, &code, "no-such-person")
                .await
        ),
        codes::PARTICIPANT_NOT_FOUND
    );
}

fn http() -> HttpV1Client {
    let url = std::env::var("VIETMEET_API_URL").unwrap_or_else(|_| "http://127.0.0.1:18080".into());
    HttpV1Client::new(&url).unwrap()
}

/// `video.canPublishSources` of a LiveKit access token.
fn sources(token: &str) -> Vec<String> {
    let payload = token.split('.').nth(1).expect("JWT payload");
    let mut bits = 0u32;
    let mut count = 0;
    let mut bytes = Vec::new();
    for ch in payload.bytes() {
        let value = match ch {
            b'A'..=b'Z' => ch - b'A',
            b'a'..=b'z' => ch - b'a' + 26,
            b'0'..=b'9' => ch - b'0' + 52,
            b'-' => 62,
            b'_' => 63,
            _ => panic!("not base64url"),
        } as u32;
        bits = bits << 6 | value;
        count += 6;
        if count >= 8 {
            count -= 8;
            bytes.push((bits >> count) as u8);
            bits &= (1 << count) - 1;
        }
    }
    let claims: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    claims["video"]["canPublishSources"]
        .as_array()
        .expect("canPublishSources")
        .iter()
        .map(|source| source.as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
/// Requirement: Presenter-only sharing
/// Scenario: Demoted while sharing
async fn grants_follow_the_role_api() {
    let client = http();
    let c = crew(&client).await;
    let code = meeting(&client, &c, LobbyMode::OrgBypass).await;
    let organizer = admitted(&client, &c.ha, &code).await;
    assert!(sources(&organizer.livekit_token).contains(&"screen_share".to_string()));
    let attendee = admitted(&client, &c.linh, &code).await;
    assert_eq!(sources(&attendee.livekit_token), ["camera", "microphone"]);
    client
        .set_participant_role(
            &c.ha.token,
            &code,
            &attendee.participant_id,
            MeetingRole::Presenter,
        )
        .await
        .unwrap();
    let presenter = admitted(&client, &c.linh, &code).await;
    assert!(sources(&presenter.livekit_token).contains(&"screen_share".to_string()));
    client
        .set_participant_role(
            &c.ha.token,
            &code,
            &attendee.participant_id,
            MeetingRole::Attendee,
        )
        .await
        .unwrap();
    assert_eq!(
        sources(&admitted(&client, &c.linh, &code).await.livekit_token),
        ["camera", "microphone"]
    );
}

/// Role changes and removal reach the LiveKit server: a connected device's permission changes
/// without reconnecting, and a removed device is disconnected. Needs the Compose LiveKit
/// (`VIETMEET_LIVEKIT_URL`, key `devkey` / secret `secret` unless overridden).
mod livekit {
    use super::*;
    use futures_util::StreamExt;
    use tokio_tungstenite::{connect_async, tungstenite::Message as Frame};

    fn base() -> String {
        std::env::var("VIETMEET_LIVEKIT_URL").unwrap_or_else(|_| {
            format!(
                "http://127.0.0.1:{}",
                std::env::var("LIVEKIT_PORT").unwrap_or_else(|_| "17880".into())
            )
        })
    }

    fn admin(room: &str) -> String {
        let key = std::env::var("VIETMEET_LIVEKIT_KEY").unwrap_or_else(|_| "devkey".into());
        let secret = std::env::var("VIETMEET_LIVEKIT_SECRET").unwrap_or_else(|_| "secret".into());
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let claims = serde_json::json!({
            "iss": key, "sub": "test", "nbf": now, "exp": now + 60,
            "video": { "room": room, "roomAdmin": true, "roomList": true },
        });
        jsonwebtoken::encode(
            &jsonwebtoken::Header::default(),
            &claims,
            &jsonwebtoken::EncodingKey::from_secret(secret.as_bytes()),
        )
        .unwrap()
    }

    /// The server's view of the participants of `room`.
    async fn participants(room: &str) -> Vec<serde_json::Value> {
        let response = reqwest::Client::new()
            .post(format!(
                "{}/twirp/livekit.RoomService/ListParticipants",
                base()
            ))
            .bearer_auth(admin(room))
            .json(&serde_json::json!({ "room": room }))
            .send()
            .await
            .expect("LiveKit reachable");
        assert!(
            response.status().is_success(),
            "ListParticipants {}",
            response.status()
        );
        let body: serde_json::Value = response.json().await.unwrap();
        body["participants"].as_array().cloned().unwrap_or_default()
    }

    type Signal = tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >;

    /// Open the signalling connection: the server registers the participant on connect.
    async fn connect(joined: &Joined) -> Signal {
        let url = format!(
            "{}/rtc?access_token={}&protocol=16&sdk=rust&version=1.0.0&auto_subscribe=1",
            joined.livekit_url, joined.livekit_token
        )
        .replacen(
            &format!(
                "ws://127.0.0.1:{}",
                std::env::var("LIVEKIT_PORT").unwrap_or_else(|_| "17880".into())
            ),
            &base().replacen("http", "ws", 1),
            1,
        );
        let (mut socket, _) = connect_async(url).await.expect("LiveKit signalling");
        // The first frame is the join response.
        let first = timeout(Duration::from_secs(5), socket.next())
            .await
            .expect("join response");
        assert!(matches!(first, Some(Ok(Frame::Binary(_) | Frame::Text(_)))));
        socket
    }

    async fn find(room: &str, participant: &str) -> Option<serde_json::Value> {
        participants(room).await.into_iter().find(|p| {
            p["identity"]
                .as_str()
                .is_some_and(|identity| identity.starts_with(participant))
        })
    }

    /// The server prints protobuf JSON with snake_case names.
    fn sources(participant: &serde_json::Value) -> Vec<String> {
        participant["permission"]["can_publish_sources"]
            .as_array()
            .expect("can_publish_sources")
            .iter()
            .map(|s| s.as_str().unwrap().to_owned())
            .collect()
    }

    fn can_share(participant: &serde_json::Value) -> bool {
        sources(participant).iter().any(|s| s == "SCREEN_SHARE")
    }

    #[tokio::test]
    #[ignore = "requires the VietMeet Compose stack"]
    /// Requirement: Meeting roles
    /// Scenario: Remove a participant
    async fn roles_reach_livekit_api() {
        let client = http();
        let c = crew(&client).await;
        let code = meeting(&client, &c, LobbyMode::OrgBypass).await;
        let linh = admitted(&client, &c.linh, &code).await;
        let mut signal = connect(&linh).await;
        let id = linh.participant_id.clone();

        let before = find(&code, &id).await.expect("connected");
        assert_eq!(
            sources(&before),
            ["CAMERA", "MICROPHONE"],
            "attendee: {before}"
        );
        admitted(&client, &c.ha, &code).await;
        client
            .set_participant_role(&c.ha.token, &code, &id, MeetingRole::Presenter)
            .await
            .unwrap();
        let now = find(&code, &id).await.unwrap();
        assert!(can_share(&now), "presenter: {now}");
        // Demoting a sharer removes the grant on the connected device.
        client
            .set_participant_role(&c.ha.token, &code, &id, MeetingRole::Attendee)
            .await
            .unwrap();
        assert!(!can_share(&find(&code, &id).await.unwrap()), "demoted");
        // Removal disconnects the device.
        client
            .remove_participant(&c.ha.token, &code, &id)
            .await
            .unwrap();
        assert!(find(&code, &id).await.is_none(), "removed from the room");
        let closed = timeout(Duration::from_secs(5), async {
            while let Some(frame) = signal.next().await {
                if frame.is_err() || matches!(frame, Ok(Frame::Close(_))) {
                    return;
                }
            }
        })
        .await;
        assert!(closed.is_ok(), "signalling connection closed");
    }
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

both!(lobby_flow, lobby_fake, lobby_api);
both!(cancel_lobby_flow, cancel_lobby_fake, cancel_lobby_api);
both!(roles_flow, roles_fake, roles_api);

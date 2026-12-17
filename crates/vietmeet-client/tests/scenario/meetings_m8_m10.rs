//! M8–M10 meeting scenarios against the Compose stack.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use jsonwebtoken::{DecodingKey, EncodingKey, Header, Validation, decode, encode};
use reqwest::{Client, StatusCode};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::time::timeout;
use vietmeet_client::{HttpV1Client, V1Client};
use vietmeet_core::v1::*;

use super::helpers::{
    WsSocket, api, connect_ws, dev_sign_in, next_server_event, parse_api_error, unique_email,
};

struct Crew {
    ha: Session,
    linh: Session,
    minh: Session,
}

async fn crew() -> Crew {
    let http = Client::new();
    Crew {
        ha: dev_sign_in(&http, "Hà", &unique_email("ha")).await,
        linh: dev_sign_in(&http, "Linh", &unique_email("linh")).await,
        minh: dev_sign_in(&http, "Minh", &unique_email("minh")).await,
    }
}

async fn event(socket: &mut WsSocket, matches: impl Fn(&ServerEvent) -> bool) -> ServerEvent {
    timeout(Duration::from_secs(5), async {
        loop {
            let event = next_server_event(socket).await;
            if matches(&event) {
                return event;
            }
        }
    })
    .await
    .expect("expected meeting event")
}

async fn scheduled_meeting(client: &dyn V1Client, c: &Crew) -> MeetingDetail {
    client
        .create_meeting(
            &c.ha.token,
            scheduled(
                "Giao ban",
                "2030-03-05T09:00:00+07:00",
                "2030-03-05T09:30:00+07:00",
                &[&c.linh],
            ),
        )
        .await
        .unwrap()
}

async fn joined_crew(client: &dyn V1Client, c: &Crew) -> (String, String, String) {
    let code = meeting(client, c, LobbyMode::OrgBypass).await;
    admitted(client, &c.ha, &code).await;
    let minh = admitted(client, &c.minh, &code).await.participant_id;
    let linh = admitted(client, &c.linh, &code).await.participant_id;
    (code, minh, linh)
}

fn claims(join: &Joined) -> Value {
    decode::<Value>(
        &join.livekit_token,
        &DecodingKey::from_secret(secret().as_bytes()),
        &Validation::default(),
    )
    .unwrap()
    .claims
}

fn identity(join: &Joined) -> String {
    claims(join)["sub"].as_str().unwrap().to_owned()
}

async fn attendance(client: &dyn V1Client, c: &Crew, code: &str) -> String {
    String::from_utf8(client.attendance_csv(&c.ha.token, code).await.unwrap()).unwrap()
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

fn epoch() -> Duration {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap()
}

fn secret() -> String {
    std::env::var("VIETMEET_LIVEKIT_SECRET").unwrap_or_else(|_| "secret".into())
}

async fn webhook(
    room: &str,
    identity: &str,
    sid: &str,
    event: &str,
    time: u64,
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
    reqwest::Client::new()
        .post(format!("{}/livekit/webhook", api()))
        .header("Authorization", token)
        .header("Content-Type", "application/webhook+json")
        .body(payload)
        .send()
        .await
        .unwrap()
        .status()
}

mod livekit {
    use super::{Duration, Joined, SystemTime, UNIX_EPOCH, timeout};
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
    pub(super) async fn participants(room: &str) -> Vec<serde_json::Value> {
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
    pub(super) async fn connect(joined: &Joined) -> Signal {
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

    pub(super) async fn find(room: &str, participant: &str) -> Option<serde_json::Value> {
        participants(room).await.into_iter().find(|p| {
            p["identity"]
                .as_str()
                .is_some_and(|identity| identity.starts_with(participant))
        })
    }

    /// The server prints protobuf JSON with snake_case names.
    pub(super) fn sources(participant: &serde_json::Value) -> Vec<String> {
        participant["permission"]["can_publish_sources"]
            .as_array()
            .expect("can_publish_sources")
            .iter()
            .map(|s| s.as_str().unwrap().to_owned())
            .collect()
    }

    pub(super) fn can_share(participant: &serde_json::Value) -> bool {
        sources(participant).iter().any(|s| s == "SCREEN_SHARE")
    }
}

/// Scenario: Start Meet now
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn start_meet_now() {
    let client = &HttpV1Client::new(&api()).unwrap();
    let c = crew().await;
    let m = client.create_meeting(&c.ha.token, instant()).await.unwrap();
    assert_eq!(m.kind, MeetingKind::Instant);
    assert_eq!(m.organizer.id, c.ha.user.id);
    assert!(m.join_url.ends_with(&format!("/m/{}", m.code)));
    assert_eq!(m.deep_link, format!("vietmeet://join/{}", m.code));
    let joined = admitted(client, &c.ha, &m.code).await;
    assert_eq!(claims(&joined)["video"]["room"], m.code);
    assert_eq!(
        roster(client, &c.ha, &m.code).await[0].role,
        MeetingRole::Organizer
    );
}

/// Scenario: Schedule a meeting
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn schedule_a_meeting() {
    let client = &HttpV1Client::new(&api()).unwrap();
    let c = crew().await;
    let m = scheduled_meeting(client, &c).await;
    for user in [&c.ha, &c.linh] {
        let calendar = client
            .meetings(&user.token, MeetingQuery::default())
            .await
            .unwrap();
        let listed = calendar.iter().find(|entry| entry.code == m.code).unwrap();
        assert_eq!(listed.title, "Giao ban");
        assert_eq!(second(&listed.starts_at), "2030-03-05T02:00:00");
        assert_eq!(second(&listed.ends_at), "2030-03-05T02:30:00");
        assert_eq!(listed.time_zone, "Asia/Ho_Chi_Minh");
        assert_eq!(listed.join_url, m.join_url);
    }
}

/// Scenario: End before start
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn end_before_start() {
    let client = &HttpV1Client::new(&api()).unwrap();
    let c = crew().await;
    for end in ["2030-03-05T08:59:00+07:00", "2030-03-05T09:00:00+07:00"] {
        assert_eq!(
            code_of(
                client
                    .create_meeting(
                        &c.ha.token,
                        scheduled("Giao ban", "2030-03-05T09:00:00+07:00", end, &[&c.linh])
                    )
                    .await
            ),
            codes::INVALID_REQUEST
        );
    }
    assert!(
        client
            .meetings(&c.ha.token, MeetingQuery::default())
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        client
            .meetings(&c.linh.token, MeetingQuery::default())
            .await
            .unwrap()
            .is_empty()
    );
}

/// Scenario: Organizer edits or cancels
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn organizer_edits_or_cancels() {
    let client = &HttpV1Client::new(&api()).unwrap();
    let c = crew().await;
    let m = scheduled_meeting(client, &c).await;
    let mut socket = connect_ws(&c.linh.token).await;
    client
        .update_meeting(
            &c.ha.token,
            &m.code,
            UpdateMeeting {
                starts_at: Some("2030-03-05T03:00:00Z".into()),
                ends_at: Some("2030-03-05T03:30:00Z".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    for cancelled in [false, true] {
        if cancelled {
            client.cancel_meeting(&c.ha.token, &m.code).await.unwrap();
        }
        event(&mut socket, |e| matches!(e, ServerEvent::MeetingUpdated { meeting } if meeting.code == m.code && meeting.cancelled == cancelled)).await;
        let calendar = client
            .meetings(&c.linh.token, MeetingQuery::default())
            .await
            .unwrap();
        let listed = calendar.iter().find(|entry| entry.code == m.code).unwrap();
        assert_eq!(listed.cancelled, cancelled);
        assert_eq!(second(&listed.starts_at), "2030-03-05T03:00:00");
        let activity = client
            .activity(&c.linh.token, ActivityQuery::default())
            .await
            .unwrap();
        assert_eq!(
            activity
                .iter()
                .filter(|item| item.kind == ActivityKind::MeetingChanged
                    && item.meeting_code.as_deref() == Some(&m.code))
                .count(),
            if cancelled { 2 } else { 1 }
        );
    }
}

/// Scenario: Meeting across midnight
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn meeting_across_midnight() {
    let client = &HttpV1Client::new(&api()).unwrap();
    let c = crew().await;
    let m = client
        .create_meeting(
            &c.ha.token,
            scheduled(
                "Họp đêm",
                "2030-06-01T23:30:00+07:00",
                "2030-06-02T00:30:00+07:00",
                &[&c.linh],
            ),
        )
        .await
        .unwrap();
    for (from, to) in [
        ("2030-06-01T00:00:00+07:00", "2030-06-02T00:00:00+07:00"),
        ("2030-06-02T00:00:00+07:00", "2030-06-03T00:00:00+07:00"),
    ] {
        let day = client
            .meetings(
                &c.linh.token,
                MeetingQuery {
                    from: Some(from.into()),
                    to: Some(to.into()),
                },
            )
            .await
            .unwrap();
        assert!(day.iter().any(|entry| entry.code == m.code), "{from}");
    }
}

/// Scenario: Unknown or cancelled meeting
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn unknown_or_cancelled_meeting() {
    let client = &HttpV1Client::new(&api()).unwrap();
    let c = crew().await;
    assert_eq!(
        code_of(client.join_meeting(&c.linh.token, "unknown-code").await),
        codes::ROOM_NOT_FOUND
    );
    let m = scheduled_meeting(client, &c).await;
    client.cancel_meeting(&c.ha.token, &m.code).await.unwrap();
    assert!(
        client
            .meeting(&c.linh.token, &m.code)
            .await
            .unwrap()
            .cancelled
    );
    assert_eq!(
        code_of(client.join_meeting(&c.linh.token, &m.code).await),
        codes::MEETING_CANCELLED
    );
}

/// Scenario: Promote to presenter
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn promote_to_presenter() {
    let client = &HttpV1Client::new(&api()).unwrap();
    let c = crew().await;
    let code = meeting(client, &c, LobbyMode::OrgBypass).await;
    admitted(client, &c.ha, &code).await;
    let joined = admitted(client, &c.linh, &code).await;
    let mut socket = connect_ws(&c.linh.token).await;
    let _signal = livekit::connect(&joined).await;
    assert!(!livekit::can_share(
        &livekit::find(&code, &joined.participant_id).await.unwrap()
    ));
    let participant = client
        .set_participant_role(
            &c.ha.token,
            &code,
            &joined.participant_id,
            MeetingRole::Presenter,
        )
        .await
        .unwrap();
    assert_eq!(participant.role, MeetingRole::Presenter);
    event(&mut socket, |e| matches!(e, ServerEvent::ParticipantChanged { code: room, participant: p } if room == &code && p == &participant)).await;
    assert!(livekit::can_share(
        &livekit::find(&code, &joined.participant_id).await.unwrap()
    ));
}

/// Scenario: Attendee tries to change a role
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn attendee_tries_to_change_a_role() {
    let client = &HttpV1Client::new(&api()).unwrap();
    let c = crew().await;
    let code = meeting(client, &c, LobbyMode::OrgBypass).await;
    admitted(client, &c.linh, &code).await;
    let target = admitted(client, &c.minh, &code).await.participant_id;
    assert_eq!(
        code_of(
            client
                .set_participant_role(&c.linh.token, &code, &target, MeetingRole::Cohost)
                .await
        ),
        codes::FORBIDDEN
    );
    assert_eq!(
        find(&roster(client, &c.linh, &code).await, &c.minh).role,
        MeetingRole::Attendee
    );
}

/// Scenario: Remove a participant
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn remove_a_participant() {
    let client = &HttpV1Client::new(&api()).unwrap();
    let c = crew().await;
    let code = meeting(client, &c, LobbyMode::OrgBypass).await;
    admitted(client, &c.ha, &code).await;
    let cohost = admitted(client, &c.linh, &code).await.participant_id;
    let target = admitted(client, &c.minh, &code).await;
    let _signal = livekit::connect(&target).await;
    assert!(livekit::find(&code, &target.participant_id).await.is_some());
    client
        .set_participant_role(&c.ha.token, &code, &cohost, MeetingRole::Cohost)
        .await
        .unwrap();
    let mut socket = connect_ws(&c.minh.token).await;
    client
        .remove_participant(&c.linh.token, &code, &target.participant_id)
        .await
        .unwrap();
    event(&mut socket, |e| matches!(e, ServerEvent::ParticipantChanged { code: room, participant } if room == &code && participant.id == target.participant_id && participant.state == ParticipantState::Removed)).await;
    assert!(livekit::find(&code, &target.participant_id).await.is_none());
    assert_eq!(waits(client, &c.minh, &code).await, target.participant_id);
}

/// Scenario: Attendee tries to share
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn attendee_tries_to_share() {
    let client = &HttpV1Client::new(&api()).unwrap();
    let c = crew().await;
    let code = meeting(client, &c, LobbyMode::OrgBypass).await;
    let joined = admitted(client, &c.linh, &code).await;
    assert_eq!(
        claims(&joined)["video"]["canPublishSources"],
        json!(["camera", "microphone"])
    );
    let _signal = livekit::connect(&joined).await;
    let participant = livekit::find(&code, &joined.participant_id).await.unwrap();
    assert_eq!(livekit::sources(&participant), ["CAMERA", "MICROPHONE"]);
}

/// Scenario: Demoted while sharing
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn demoted_while_sharing() {
    let client = &HttpV1Client::new(&api()).unwrap();
    let c = crew().await;
    let code = meeting(client, &c, LobbyMode::OrgBypass).await;
    let attendee = admitted(client, &c.linh, &code).await;
    let id = &attendee.participant_id;
    client
        .set_participant_role(&c.ha.token, &code, id, MeetingRole::Presenter)
        .await
        .unwrap();
    let presenter = admitted(client, &c.linh, &code).await;
    let _signal = livekit::connect(&presenter).await;
    assert!(livekit::can_share(&livekit::find(&code, id).await.unwrap()));
    client
        .set_participant_role(&c.ha.token, &code, id, MeetingRole::Attendee)
        .await
        .unwrap();
    assert_eq!(
        livekit::sources(&livekit::find(&code, id).await.unwrap()),
        ["CAMERA", "MICROPHONE"]
    );
}

/// Scenario: Admit from the lobby
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn admit_from_the_lobby() {
    let client = &HttpV1Client::new(&api()).unwrap();
    let c = crew().await;
    let code = meeting(client, &c, LobbyMode::Everyone).await;
    admitted(client, &c.ha, &code).await;
    let mut organizer = connect_ws(&c.ha.token).await;
    let mut guest = connect_ws(&c.linh.token).await;
    let id = waits(client, &c.linh, &code).await;
    event(&mut organizer, |e| matches!(e, ServerEvent::LobbyChanged { code: room, waiting } if room == &code && waiting.iter().any(|p| p.id == id))).await;
    assert_eq!(
        client
            .admit_participant(&c.ha.token, &code, &id)
            .await
            .unwrap()
            .state,
        ParticipantState::Admitted
    );
    let ServerEvent::LobbyDecision { joined: Some(joined), .. } = event(&mut guest, |e| matches!(e, ServerEvent::LobbyDecision { code: room, admitted: true, .. } if room == &code)).await else { panic!("admission must contain credentials"); };
    assert_eq!(joined.participant_id, id);
    let _signal = livekit::connect(&joined).await;
    assert!(livekit::find(&code, &id).await.is_some());
}

/// Scenario: Deny
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn deny() {
    let client = &HttpV1Client::new(&api()).unwrap();
    let c = crew().await;
    let code = meeting(client, &c, LobbyMode::Everyone).await;
    admitted(client, &c.ha, &code).await;
    let mut guest = connect_ws(&c.linh.token).await;
    let id = waits(client, &c.linh, &code).await;
    assert_eq!(
        client
            .deny_participant(&c.ha.token, &code, &id)
            .await
            .unwrap()
            .state,
        ParticipantState::Denied
    );
    let decision = event(
        &mut guest,
        |e| matches!(e, ServerEvent::LobbyDecision { code: room, .. } if room == &code),
    )
    .await;
    assert_eq!(
        decision,
        ServerEvent::LobbyDecision {
            code: code.clone(),
            admitted: false,
            joined: None
        }
    );
    assert!(
        roster(client, &c.ha, &code)
            .await
            .iter()
            .all(|p| p.id != id)
    );
}

/// Scenario: Nobody to admit
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn nobody_to_admit() {
    let client = &HttpV1Client::new(&api()).unwrap();
    let c = crew().await;
    let code = meeting(client, &c, LobbyMode::Everyone).await;
    let mut organizer = connect_ws(&c.ha.token).await;
    let id = waits(client, &c.linh, &code).await;
    assert_eq!(waits(client, &c.linh, &code).await, id);
    assert_eq!(
        code_of(client.meeting_participants(&c.linh.token, &code).await),
        codes::FORBIDDEN
    );
    admitted(client, &c.ha, &code).await;
    event(&mut organizer, |e| matches!(e, ServerEvent::LobbyChanged { code: room, waiting } if room == &code && waiting.iter().any(|p| p.id == id))).await;
    client
        .admit_participant(&c.ha.token, &code, &id)
        .await
        .unwrap();
    assert_eq!(admitted(client, &c.linh, &code).await.participant_id, id);
}

/// Scenario: Invitee bypass
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn invitee_bypass() {
    let client = &HttpV1Client::new(&api()).unwrap();
    let c = crew().await;
    let code = meeting(client, &c, LobbyMode::InviteesBypass).await;
    let joined = admitted(client, &c.linh, &code).await;
    assert_eq!(claims(&joined)["video"]["room"], code);
    let id = waits(client, &c.minh, &code).await;
    assert_eq!(find(&roster(client, &c.ha, &code).await, &c.minh).id, id);
}

/// Scenario: Two hands raised
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn two_hands_raised() {
    let client = &HttpV1Client::new(&api()).unwrap();
    let c = crew().await;
    let (code, minh, linh) = joined_crew(client, &c).await;
    for user in [&c.minh, &c.linh] {
        assert!(
            client
                .set_hand(&user.token, &code, true)
                .await
                .unwrap()
                .hand_raised_at
                .is_some()
        );
    }
    for user in [&c.ha, &c.minh, &c.linh] {
        let list = roster(client, user, &code).await;
        assert_eq!((&list[0].id, &list[1].id), (&minh, &linh));
        assert!(list[0].hand_raised_at < list[1].hand_raised_at);
    }
}

/// Scenario: Organizer lowers a hand
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn organizer_lowers_a_hand() {
    let client = &HttpV1Client::new(&api()).unwrap();
    let c = crew().await;
    let (code, minh, linh) = joined_crew(client, &c).await;
    for user in [&c.minh, &c.linh] {
        client.set_hand(&user.token, &code, true).await.unwrap();
    }
    let mut socket = connect_ws(&c.minh.token).await;
    let lowered = client.lower_hand(&c.ha.token, &code, &minh).await.unwrap();
    assert!(lowered.hand_raised_at.is_none());
    event(&mut socket, |e| matches!(e, ServerEvent::ParticipantChanged { code: room, participant } if room == &code && participant == &lowered)).await;
    for user in [&c.ha, &c.minh, &c.linh] {
        let list = roster(client, user, &code).await;
        assert_eq!(list[0].id, linh);
        assert!(find(&list, &c.minh).hand_raised_at.is_none());
    }
}

/// Scenario: Send a reaction
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn send_a_reaction() {
    let client = &HttpV1Client::new(&api()).unwrap();
    let c = crew().await;
    let (code, minh, _) = joined_crew(client, &c).await;
    let mut sockets = Vec::new();
    for user in [&c.ha, &c.minh, &c.linh] {
        sockets.push(connect_ws(&user.token).await);
    }
    client
        .send_meeting_reaction(&c.minh.token, &code, "❤️")
        .await
        .unwrap();
    let expected = ServerEvent::MeetingReaction {
        code,
        participant_id: minh,
        emoji: "❤️".into(),
    };
    for socket in &mut sockets {
        event(socket, |e| e == &expected).await;
    }
    let mut reconnect = connect_ws(&c.ha.token).await;
    assert!(
        timeout(
            Duration::from_millis(250),
            next_server_event(&mut reconnect)
        )
        .await
        .is_err(),
        "the live reaction was replayed"
    );
}

/// Scenario: Reaction flood
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn reaction_flood() {
    let client = &HttpV1Client::new(&api()).unwrap();
    let c = crew().await;
    let (code, minh, _) = joined_crew(client, &c).await;
    let mut socket = connect_ws(&c.ha.token).await;
    let started = std::time::Instant::now();
    for _ in 0..5 {
        client
            .send_meeting_reaction(&c.minh.token, &code, "❤️")
            .await
            .unwrap();
    }
    let sixth = client
        .send_meeting_reaction(&c.minh.token, &code, "❤️")
        .await;
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "requests did not fit within the rate-limit window"
    );
    assert_eq!(code_of(sixth), codes::RATE_LIMITED);
    let expected = ServerEvent::MeetingReaction {
        code,
        participant_id: minh,
        emoji: "❤️".into(),
    };
    for _ in 0..5 {
        event(&mut socket, |e| e == &expected).await;
    }
    assert!(
        timeout(Duration::from_millis(250), next_server_event(&mut socket))
            .await
            .is_err(),
        "extra reaction was broadcast"
    );
}

/// Scenario: Read after the meeting
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn read_after_the_meeting() {
    let client = &HttpV1Client::new(&api()).unwrap();
    let c = crew().await;
    let m = scheduled_meeting(client, &c).await;
    admitted(client, &c.ha, &m.code).await;
    admitted(client, &c.linh, &m.code).await;
    let sent = client
        .send_message(
            &c.ha.token,
            &m.conversation_id,
            SendMessage::new("meeting-chat", "Chào cả nhà"),
        )
        .await
        .unwrap();
    for user in [&c.linh, &c.ha] {
        client.leave_meeting(&user.token, &m.code).await.unwrap();
    }
    let calendar = client
        .meetings(&c.linh.token, MeetingQuery::default())
        .await
        .unwrap();
    let entry = calendar.iter().find(|entry| entry.code == m.code).unwrap();
    let history = client
        .messages(&c.linh.token, &entry.conversation_id, None, None)
        .await
        .unwrap();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].id, sent.id);
    assert_eq!(history[0].body, "Chào cả nhà");
}

/// Scenario: Not invited
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn not_invited() {
    let client = &HttpV1Client::new(&api()).unwrap();
    let c = crew().await;
    let m = scheduled_meeting(client, &c).await;
    admitted(client, &c.ha, &m.code).await;
    client
        .send_message(
            &c.ha.token,
            &m.conversation_id,
            SendMessage::new("meeting-chat", "Chào cả nhà"),
        )
        .await
        .unwrap();
    assert_eq!(
        code_of(
            client
                .messages(&c.minh.token, &m.conversation_id, None, None)
                .await
        ),
        codes::CONVERSATION_NOT_FOUND
    );
}

/// Scenario: Rejoin counted once
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn rejoin_counted_once() {
    let client = &HttpV1Client::new(&api()).unwrap();
    let c = crew().await;
    let code = meeting(client, &c, LobbyMode::OrgBypass).await;
    let joined = admitted(client, &c.linh, &code).await;
    let identity = identity(&joined);
    let start = 1_767_258_000;
    for (sid, kind, offset) in [
        ("first", "participant_joined", 0),
        ("first", "participant_left", 600),
        ("second", "participant_joined", 900),
        ("second", "participant_left", 1800),
    ] {
        assert_eq!(
            webhook(&code, &identity, sid, kind, start + offset).await,
            StatusCode::NO_CONTENT
        );
    }
    let csv = attendance(client, &c, &code).await;
    assert_eq!(csv.lines().count(), 2);
    assert!(
        csv.ends_with("\"2026-01-01T09:00:00.000000Z\",\"2026-01-01T09:30:00.000000Z\",\"25\"\r\n"),
        "{csv}"
    );
}

/// Scenario: Attendee asks for the report
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn attendee_asks_for_the_report() {
    let client = &HttpV1Client::new(&api()).unwrap();
    let c = crew().await;
    let code = meeting(client, &c, LobbyMode::OrgBypass).await;
    admitted(client, &c.linh, &code).await;
    assert_eq!(
        code_of(client.attendance_csv(&c.linh.token, &code).await),
        codes::FORBIDDEN
    );
}

/// Scenario: Vietnamese names in Excel
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn vietnamese_names_in_excel() {
    let client = &HttpV1Client::new(&api()).unwrap();
    let c = crew().await;
    let user = dev_sign_in(
        &Client::new(),
        "Trần Thị Linh, \"Linh\"",
        &unique_email("attendance"),
    )
    .await;
    let code = meeting(client, &c, LobbyMode::OrgBypass).await;
    let joined = admitted(client, &user, &code).await;
    assert_eq!(
        webhook(
            &code,
            &identity(&joined),
            "vietnamese",
            "participant_joined",
            1_767_258_000
        )
        .await,
        StatusCode::NO_CONTENT
    );
    let csv = attendance(client, &c, &code).await;
    assert!(csv.starts_with("\u{feff}Tên,Email,Vào lúc,Rời lúc,Tổng thời gian (phút)\r\n"));
    assert!(csv.contains("\"Trần Thị Linh, \"\"Linh\"\"\""), "{csv}");
}

/// Scenario: Two participants use the same name
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn two_participants_use_the_same_name() {
    let client = &HttpV1Client::new(&api()).unwrap();
    let c = crew().await;
    let http = Client::new();
    let first = dev_sign_in(&http, "Linh", &unique_email("first-linh")).await;
    let second = dev_sign_in(&http, "Linh", &unique_email("second-linh")).await;
    let code = meeting(client, &c, LobbyMode::OrgBypass).await;
    let first = admitted(client, &first, &code).await;
    let second = admitted(client, &second, &code).await;
    assert_ne!(first.participant_id, second.participant_id);
    assert_ne!(identity(&first), identity(&second));
    for device in [&first, &second] {
        let claim = claims(device);
        assert_eq!(claim["name"], "Linh");
        assert_eq!(claim["video"]["room"], code);
        assert_eq!(claim["video"]["roomJoin"], true);
    }
}

/// Scenario: Same user joins from two devices
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn same_user_joins_from_two_devices() {
    let client = &HttpV1Client::new(&api()).unwrap();
    let c = crew().await;
    let second_session = dev_sign_in(&Client::new(), "Linh", &c.linh.user.email).await;
    let code = meeting(client, &c, LobbyMode::OrgBypass).await;
    admitted(client, &c.ha, &code).await;
    let first = admitted(client, &c.linh, &code).await;
    let second = admitted(client, &second_session, &code).await;
    assert_eq!(first.participant_id, second.participant_id);
    assert_ne!(identity(&first), identity(&second));
    let (_first_signal, _second_signal) =
        tokio::join!(livekit::connect(&first), livekit::connect(&second));
    let devices = livekit::participants(&code).await;
    for device in [&first, &second] {
        assert!(devices.iter().any(|p| p["identity"] == identity(device)));
    }
    assert_eq!(
        roster(client, &c.ha, &code)
            .await
            .iter()
            .filter(|p| p.user.id == c.linh.user.id)
            .count(),
        1
    );
}

/// Scenario: Room not found
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn room_not_found() {
    let client = &HttpV1Client::new(&api()).unwrap();
    let c = crew().await;
    assert_eq!(
        code_of(client.meeting(&c.linh.token, "unknown-code").await),
        codes::ROOM_NOT_FOUND
    );
    assert_eq!(
        code_of(client.join_meeting(&c.linh.token, "unknown-code").await),
        codes::ROOM_NOT_FOUND
    );
}

/// Scenario: Not signed in
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn not_signed_in() {
    let client = &HttpV1Client::new(&api()).unwrap();
    let c = crew().await;
    let code = meeting(client, &c, LobbyMode::OrgBypass).await;
    let route = format!("{}/api/v1/meetings/{code}/join", api());
    let response = Client::new()
        .post(route)
        .json(&json!({}))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(parse_api_error(response).await.code, codes::INVALID_TOKEN);
    assert_eq!(
        code_of(client.join_meeting("bogus", &code).await),
        codes::INVALID_TOKEN
    );
}

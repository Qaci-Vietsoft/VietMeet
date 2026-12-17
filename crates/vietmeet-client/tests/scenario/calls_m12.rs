use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use tokio::time::timeout;
use vietmeet_client::{HttpV1Client, V1Client, V1Socket};
use vietmeet_core::v1::*;

async fn person(client: &dyn V1Client, name: &str) -> Session {
    static SIGN_INS: AtomicU64 = AtomicU64::new(0);
    let sequence = SIGN_INS.fetch_add(1, Ordering::Relaxed);
    let key = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    client
        .dev_sign_in(DevSignIn {
            display_name: name.into(),
            email: format!("calls-{key}-{sequence}@example.test"),
        })
        .await
        .unwrap()
}

fn direct(user: &Session) -> PlaceCall {
    PlaceCall {
        user_ids: Some(vec![user.user.id.clone()]),
        conversation_id: None,
        video: false,
    }
}

async fn socket(client: &dyn V1Client, person: &Session) -> V1Socket {
    let mut socket = client.socket(&person.token).await.unwrap();
    assert!(matches!(
        socket.recv().await.unwrap(),
        Some(ServerEvent::Hello { .. })
    ));
    socket
}

async fn next_call(socket: &mut V1Socket, duration: Duration) -> ServerEvent {
    timeout(duration, async {
        loop {
            let event = socket.recv().await.unwrap().unwrap();
            if matches!(
                event,
                ServerEvent::CallRinging { .. } | ServerEvent::CallUpdated { .. }
            ) {
                return event;
            }
        }
    })
    .await
    .unwrap()
}

async fn latest(client: &dyn V1Client, user: &Session) -> Call {
    client
        .calls(
            &user.token,
            CallHistoryQuery {
                limit: Some(1),
                before: None,
            },
        )
        .await
        .unwrap()
        .remove(0)
}

fn http() -> HttpV1Client {
    let url = std::env::var("VIETMEET_API_URL").unwrap_or_else(|_| "http://127.0.0.1:18080".into());
    HttpV1Client::new(&url).unwrap()
}

fn timeout_wait() -> Duration {
    let ring_seconds = std::env::var("VIETMEET_CALL_RING_SECONDS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(CALL_RING_SECONDS);
    Duration::from_secs(ring_seconds + 10)
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn audio_call_from_a_one_to_one_chat() {
    let client = http();
    let ha = person(&client, "Hà").await;
    let linh = person(&client, "Linh").await;
    let mut ringing = socket(&client, &linh).await;
    let chat = client
        .create_conversation(
            &ha.token,
            CreateConversation {
                kind: ConversationKind::Direct,
                title: None,
                member_ids: vec![linh.user.id.clone()],
            },
        )
        .await
        .unwrap();
    let call = client
        .place_call(
            &ha.token,
            PlaceCall {
                user_ids: None,
                conversation_id: Some(chat.summary.id),
                video: false,
            },
        )
        .await
        .unwrap();
    assert_eq!(
        next_call(&mut ringing, Duration::from_secs(5)).await,
        ServerEvent::CallRinging { call: call.clone() }
    );
    assert!(
        !client
            .accept_call(&linh.token, &call.id)
            .await
            .unwrap()
            .livekit_token
            .is_empty()
    );
    client.end_call(&ha.token, &call.id).await.unwrap();
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn callee_offline() {
    let client = http();
    let ha = person(&client, "Hà").await;
    let linh = person(&client, "Linh").await;
    assert_eq!(
        client
            .place_call(&ha.token, direct(&linh))
            .await
            .unwrap_err()
            .code,
        codes::UNAVAILABLE
    );
    assert_eq!(
        latest(&client, &linh).await.end_reason,
        Some(CallEndReason::Unavailable)
    );
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn accept_on_one_device() {
    let client = http();
    let ha = person(&client, "Hà").await;
    let linh = person(&client, "Linh").await;
    let mut first = socket(&client, &linh).await;
    let mut second = socket(&client, &linh).await;
    let call = client.place_call(&ha.token, direct(&linh)).await.unwrap();
    for device in [&mut first, &mut second] {
        assert_eq!(
            next_call(device, Duration::from_secs(5)).await,
            ServerEvent::CallRinging { call: call.clone() }
        );
    }
    assert!(
        !client
            .accept_call(&linh.token, &call.id)
            .await
            .unwrap()
            .livekit_token
            .is_empty()
    );
    assert!(
        matches!(next_call(&mut second, Duration::from_secs(5)).await,
        ServerEvent::CallUpdated { call: active } if active.id == call.id && active.state == CallState::Active)
    );
    client.end_call(&ha.token, &call.id).await.unwrap();
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn declined() {
    let client = http();
    let ha = person(&client, "Hà").await;
    let linh = person(&client, "Linh").await;
    let mut ringing = socket(&client, &linh).await;
    let call = client.place_call(&ha.token, direct(&linh)).await.unwrap();
    assert_eq!(
        next_call(&mut ringing, Duration::from_secs(5)).await,
        ServerEvent::CallRinging { call: call.clone() }
    );
    let mut caller = socket(&client, &ha).await;
    client.decline_call(&linh.token, &call.id).await.unwrap();
    assert!(
        matches!(next_call(&mut caller, Duration::from_secs(5)).await, ServerEvent::CallUpdated { call: ended } if ended.id == call.id && ended.end_reason == Some(CallEndReason::Declined))
    );
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn no_answer() {
    let client = http();
    let ha = person(&client, "Hà").await;
    let linh = person(&client, "Linh").await;
    let mut ringing = socket(&client, &linh).await;
    let call = client.place_call(&ha.token, direct(&linh)).await.unwrap();
    assert!(matches!(
        next_call(&mut ringing, Duration::from_secs(5)).await,
        ServerEvent::CallRinging { .. }
    ));
    let ServerEvent::CallUpdated { call: ended } = next_call(&mut ringing, timeout_wait()).await
    else {
        panic!("expected timeout")
    };
    assert_eq!(ended.id, call.id);
    assert_eq!(ended.end_reason, Some(CallEndReason::Missed));
    assert_eq!(ended.parties[0].outcome, Some(CallOutcome::Missed));
    assert_eq!(
        client
            .accept_call(&linh.token, &call.id)
            .await
            .unwrap_err()
            .code,
        codes::CALL_ENDED
    );
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn missed_call_in_history() {
    let client = http();
    let ha = person(&client, "Hà").await;
    let linh = person(&client, "Linh").await;
    let mut ringing = socket(&client, &linh).await;
    let call = client.place_call(&ha.token, direct(&linh)).await.unwrap();
    assert_eq!(
        next_call(&mut ringing, Duration::from_secs(5)).await,
        ServerEvent::CallRinging { call: call.clone() }
    );
    let ServerEvent::CallUpdated { call: ended } = next_call(&mut ringing, timeout_wait()).await
    else {
        panic!("expected timeout")
    };
    assert_eq!(ended.id, call.id);
    let missed = latest(&client, &linh).await;
    assert_eq!(missed.id, call.id);
    assert_eq!(missed.caller.id, ha.user.id);
    assert_eq!(missed.caller.display_name, "Hà");
    assert_eq!(missed.parties[0].outcome, Some(CallOutcome::Missed));
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn history_on_a_second_device() {
    let client = http();
    let ha = person(&client, "Hà").await;
    let linh = person(&client, "Linh").await;
    let mut ringing = socket(&client, &linh).await;
    let call = client.place_call(&ha.token, direct(&linh)).await.unwrap();
    assert_eq!(
        next_call(&mut ringing, Duration::from_secs(5)).await,
        ServerEvent::CallRinging { call: call.clone() }
    );
    client.accept_call(&linh.token, &call.id).await.unwrap();
    client.end_call(&ha.token, &call.id).await.unwrap();
    let device = client
        .dev_sign_in(DevSignIn {
            email: linh.user.email.clone(),
            display_name: linh.user.display_name.clone(),
        })
        .await
        .unwrap();
    assert_ne!(device.token, linh.token);
    assert_eq!(latest(&client, &device).await, latest(&client, &linh).await);
    assert_eq!(latest(&client, &device).await.id, call.id);
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn add_and_call() {
    let client = http();
    let ha = person(&client, "Hà").await;
    let linh = person(&client, "Linh").await;
    client
        .add_speed_dial(&ha.token, &linh.user.id)
        .await
        .unwrap();
    let saved = client.speed_dial(&ha.token).await.unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].id, linh.user.id);
    let mut ringing = socket(&client, &linh).await;
    let call = client
        .place_call(
            &ha.token,
            PlaceCall {
                user_ids: Some(vec![saved[0].id.clone()]),
                conversation_id: None,
                video: false,
            },
        )
        .await
        .unwrap();
    assert_eq!(
        next_call(&mut ringing, Duration::from_secs(5)).await,
        ServerEvent::CallRinging { call: call.clone() }
    );
    client.end_call(&ha.token, &call.id).await.unwrap();
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn speed_dial_limit() {
    let client = http();

    let owner = person(&client, "Danh bạ").await;
    for index in 0..=SPEED_DIAL_LIMIT {
        let member = person(&client, &format!("Liên hệ {index}")).await;
        let result = client.add_speed_dial(&owner.token, &member.user.id).await;
        if index < SPEED_DIAL_LIMIT {
            result.unwrap();
        } else {
            assert_eq!(result.unwrap_err().code, codes::LIMIT_REACHED);
        }
    }
    assert_eq!(
        client.speed_dial(&owner.token).await.unwrap().len(),
        SPEED_DIAL_LIMIT
    );
}

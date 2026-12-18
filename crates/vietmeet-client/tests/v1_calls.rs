//! M12 shared call flow and persisted timeout against Compose.
use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use tokio::time::timeout;
use vietmeet_client::{FakeV1Client, HttpV1Client, V1Client, V1Socket};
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

async fn flow(client: &dyn V1Client) {
    let ha = person(client, "Hà").await;
    let linh = person(client, "Linh").await;
    let minh = person(client, "Minh").await;
    let mut first = socket(client, &linh).await;
    let mut second = socket(client, &linh).await;
    let patience = Duration::from_secs(5);

    client
        .add_speed_dial(&ha.token, &linh.user.id)
        .await
        .unwrap();
    client
        .add_speed_dial(&ha.token, &linh.user.id)
        .await
        .unwrap();
    assert_eq!(
        client.speed_dial(&ha.token).await.unwrap()[0].id,
        linh.user.id
    );
    assert_eq!(client.speed_dial(&ha.token).await.unwrap().len(), 1);
    assert!(client.speed_dial(&linh.token).await.unwrap().is_empty());
    let call = client.place_call(&ha.token, direct(&linh)).await.unwrap();
    for device in [&mut first, &mut second] {
        assert_eq!(
            next_call(device, patience).await,
            ServerEvent::CallRinging { call: call.clone() }
        );
    }
    assert_eq!(
        client
            .accept_call(&minh.token, &call.id)
            .await
            .unwrap_err()
            .code,
        codes::CALL_NOT_FOUND
    );
    assert_eq!(
        client
            .accept_call(&ha.token, &call.id)
            .await
            .unwrap_err()
            .code,
        codes::CALL_NOT_ANSWERED
    );
    assert!(
        !client
            .accept_call(&linh.token, &call.id)
            .await
            .unwrap()
            .livekit_token
            .is_empty()
    );
    let ServerEvent::CallUpdated { call: active } = next_call(&mut second, patience).await else {
        panic!("expected answer")
    };
    assert_eq!(active.state, CallState::Active);
    assert_eq!(active.parties[0].outcome, Some(CallOutcome::Answered));
    assert!(
        !client
            .accept_call(&ha.token, &call.id)
            .await
            .unwrap()
            .livekit_token
            .is_empty()
    );
    client.end_call(&linh.token, &call.id).await.unwrap();
    assert_eq!(
        latest(client, &ha).await.end_reason,
        Some(CallEndReason::Completed)
    );
    assert_eq!(latest(client, &linh).await.id, call.id);

    let decline = client.place_call(&ha.token, direct(&linh)).await.unwrap();
    client.decline_call(&linh.token, &decline.id).await.unwrap();
    client.decline_call(&linh.token, &decline.id).await.unwrap();
    assert_eq!(
        latest(client, &ha).await.end_reason,
        Some(CallEndReason::Declined)
    );
    let history = client
        .calls(
            &ha.token,
            CallHistoryQuery {
                before: Some(decline.id.clone()),
                limit: Some(1),
            },
        )
        .await
        .unwrap();
    assert_eq!(history[0].id, call.id);
    let cancel = client.place_call(&ha.token, direct(&linh)).await.unwrap();
    client.end_call(&ha.token, &cancel.id).await.unwrap();
    assert_eq!(
        latest(client, &linh).await.end_reason,
        Some(CallEndReason::Cancelled)
    );
    client
        .remove_speed_dial(&ha.token, &linh.user.id)
        .await
        .unwrap();
    assert!(client.speed_dial(&ha.token).await.unwrap().is_empty());

    assert_eq!(
        client
            .place_call(&ha.token, direct(&minh))
            .await
            .unwrap_err()
            .code,
        codes::UNAVAILABLE
    );
    let offline = latest(client, &minh).await;
    assert_eq!(offline.end_reason, Some(CallEndReason::Unavailable));
    assert_eq!(offline.parties[0].outcome, Some(CallOutcome::Missed));
    let activity = client
        .activity(
            &minh.token,
            ActivityQuery {
                filter: Some(ActivityFilter::MissedCalls),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(activity[0].call_id.as_deref(), Some(offline.id.as_str()));

    let _third = socket(client, &minh).await;
    let group = client
        .create_conversation(
            &ha.token,
            CreateConversation {
                kind: ConversationKind::Group,
                title: Some("Cuộc gọi nhóm".into()),
                member_ids: vec![linh.user.id.clone(), minh.user.id.clone()],
            },
        )
        .await
        .unwrap();
    let call = client
        .place_call(
            &ha.token,
            PlaceCall {
                user_ids: None,
                conversation_id: Some(group.summary.id),
                video: true,
            },
        )
        .await
        .unwrap();
    assert_eq!(call.parties.len(), 2);
    client.accept_call(&linh.token, &call.id).await.unwrap();
    client.accept_call(&minh.token, &call.id).await.unwrap();
    client.end_call(&linh.token, &call.id).await.unwrap();
    assert_eq!(latest(client, &minh).await.state, CallState::Active);
    client.end_call(&minh.token, &call.id).await.unwrap();
    assert_eq!(
        latest(client, &ha).await.end_reason,
        Some(CallEndReason::Completed)
    );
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
async fn call_lifecycle_fake() {
    flow(&FakeV1Client::default()).await;
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn call_lifecycle_api() {
    flow(&http()).await;
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn unanswered_call_times_out_api() {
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
    let feed = client
        .activity(
            &linh.token,
            ActivityQuery {
                filter: Some(ActivityFilter::MissedCalls),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(feed.len(), 1);
    assert_eq!(feed[0].call_id.as_deref(), Some(call.id.as_str()));
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn group_call_expires_unanswered_party_without_ending_call_api() {
    let client = http();
    let caller = person(&client, "Hà").await;
    let answering = person(&client, "Linh").await;
    let pending = person(&client, "Minh").await;
    let _answering_socket = socket(&client, &answering).await;
    let mut pending_socket = socket(&client, &pending).await;
    let call = client
        .place_call(
            &caller.token,
            PlaceCall {
                user_ids: Some(vec![answering.user.id, pending.user.id.clone()]),
                conversation_id: None,
                video: true,
            },
        )
        .await
        .unwrap();
    assert!(matches!(
        next_call(&mut pending_socket, Duration::from_secs(5)).await,
        ServerEvent::CallRinging { .. }
    ));
    client
        .accept_call(&answering.token, &call.id)
        .await
        .unwrap();
    assert!(
        matches!(next_call(&mut pending_socket, Duration::from_secs(5)).await,
        ServerEvent::CallUpdated { call } if call.state == CallState::Active)
    );
    let ServerEvent::CallUpdated { call: updated } =
        next_call(&mut pending_socket, timeout_wait()).await
    else {
        panic!("expected an update after the ring deadline");
    };
    assert_eq!(updated.id, call.id);
    assert_eq!(updated.state, CallState::Active);
    assert!(updated.parties.iter().any(
        |party| party.user.id == pending.user.id && party.outcome == Some(CallOutcome::Missed)
    ));
    client.end_call(&caller.token, &call.id).await.unwrap();
    assert_eq!(
        latest(&client, &pending).await.end_reason,
        Some(CallEndReason::Completed)
    );
}

async fn speed_limit(client: &dyn V1Client) {
    let owner = person(client, "Danh bạ").await;
    for index in 0..=SPEED_DIAL_LIMIT {
        let member = person(client, &format!("Liên hệ {index}")).await;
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

#[tokio::test]
async fn speed_dial_limit_fake() {
    speed_limit(&FakeV1Client::default()).await;
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn speed_dial_limit_api() {
    speed_limit(&http()).await;
}

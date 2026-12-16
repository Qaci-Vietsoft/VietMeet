use reqwest::{Client, StatusCode};
use vietmeet_core::v1::{
    Conversation, ConversationEvent, ConversationKind, ConversationSummary, CreateConversation,
    Event, Message, SendMessage, ServerEvent, codes,
};

use super::helpers::{
    auth_get, auth_post, connect_ws, dev_sign_in, next_server_event, parse_api_error, unique_email,
};

/// Requirement: Start a 1:1 or group chat
/// Scenario: Start a 1:1 chat
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn start_a_1_1_chat() {
    let http = Client::new();
    let alice = dev_sign_in(&http, "Alice", &unique_email("alice")).await;
    let bob = dev_sign_in(&http, "Bob", &unique_email("bob")).await;

    let resp = auth_post(
        &http,
        &alice.token,
        "/conversations",
        &CreateConversation {
            kind: ConversationKind::Direct,
            member_ids: vec![bob.user.id.clone()],
            title: None,
        },
    )
    .await;
    assert_eq!(resp.status(), StatusCode::CREATED);
    let conv: Conversation = resp.json().await.expect("parse Conversation");
    assert_eq!(conv.summary.kind, ConversationKind::Direct);
    assert_eq!(conv.members.len(), 2);

    for token in [&alice.token, &bob.token] {
        let list_resp = auth_get(&http, token, "/conversations").await;
        assert_eq!(list_resp.status(), StatusCode::OK);
        let list: Vec<ConversationSummary> = list_resp.json().await.expect("parse list");
        assert!(
            list.iter().any(|c| c.id == conv.summary.id),
            "expected conversation {} in user's chat list",
            conv.summary.id
        );
    }
}

/// Requirement: Start a 1:1 or group chat
/// Scenario: Reopen an existing 1:1 chat
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn reopen_an_existing_1_1_chat() {
    let http = Client::new();
    let alice = dev_sign_in(&http, "Alice", &unique_email("alice")).await;
    let bob = dev_sign_in(&http, "Bob", &unique_email("bob")).await;

    let first = auth_post(
        &http,
        &alice.token,
        "/conversations",
        &CreateConversation {
            kind: ConversationKind::Direct,
            member_ids: vec![bob.user.id.clone()],
            title: None,
        },
    )
    .await;
    assert_eq!(first.status(), StatusCode::CREATED);
    let first_conv: Conversation = first.json().await.expect("parse first Conversation");

    let second = auth_post(
        &http,
        &bob.token,
        "/conversations",
        &CreateConversation {
            kind: ConversationKind::Direct,
            member_ids: vec![alice.user.id.clone()],
            title: None,
        },
    )
    .await;
    assert_eq!(second.status(), StatusCode::OK);
    let second_conv: Conversation = second.json().await.expect("parse second Conversation");
    assert_eq!(second_conv.summary.id, first_conv.summary.id);
}

/// Requirement: Start a 1:1 or group chat
/// Scenario: Start a group chat with a name
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn start_a_group_chat_with_a_name() {
    let http = Client::new();
    let u1 = dev_sign_in(&http, "User 1", &unique_email("u1")).await;
    let u2 = dev_sign_in(&http, "User 2", &unique_email("u2")).await;
    let u3 = dev_sign_in(&http, "User 3", &unique_email("u3")).await;
    let u4 = dev_sign_in(&http, "User 4", &unique_email("u4")).await;

    let resp = auth_post(
        &http,
        &u1.token,
        "/conversations",
        &CreateConversation {
            kind: ConversationKind::Group,
            member_ids: vec![u2.user.id.clone(), u3.user.id.clone(), u4.user.id.clone()],
            title: Some("Dự án Sen".into()),
        },
    )
    .await;
    assert_eq!(resp.status(), StatusCode::CREATED);
    let conv: Conversation = resp.json().await.expect("parse Conversation");
    assert_eq!(conv.summary.kind, ConversationKind::Group);
    assert_eq!(conv.summary.title.as_deref(), Some("Dự án Sen"));
    assert_eq!(conv.summary.member_count, 4);

    for token in [&u1.token, &u2.token, &u3.token, &u4.token] {
        let list_resp = auth_get(&http, token, "/conversations").await;
        assert_eq!(list_resp.status(), StatusCode::OK);
        let list: Vec<ConversationSummary> = list_resp.json().await.expect("parse list");
        assert!(
            list.iter()
                .any(|c| c.id == conv.summary.id && c.title.as_deref() == Some("Dự án Sen")),
            "expected group chat in member's list"
        );
    }
}

/// Requirement: Start a 1:1 or group chat
/// Scenario: Unknown member
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn unknown_member() {
    let http = Client::new();
    let alice = dev_sign_in(&http, "Alice", &unique_email("alice")).await;

    let resp = auth_post(
        &http,
        &alice.token,
        "/conversations",
        &CreateConversation {
            kind: ConversationKind::Direct,
            member_ids: vec!["00000000-0000-0000-0000-000000000000".into()],
            title: None,
        },
    )
    .await;
    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    let err = parse_api_error(resp).await;
    assert_eq!(err.code, codes::USER_NOT_FOUND);
}

/// Requirement: Real-time message delivery
/// Scenario: Two members online
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn two_members_online() {
    let http = Client::new();
    let alice = dev_sign_in(&http, "Alice", &unique_email("alice")).await;
    let bob = dev_sign_in(&http, "Bob", &unique_email("bob")).await;

    let conv: Conversation = auth_post(
        &http,
        &alice.token,
        "/conversations",
        &CreateConversation {
            kind: ConversationKind::Direct,
            member_ids: vec![bob.user.id.clone()],
            title: None,
        },
    )
    .await
    .json()
    .await
    .expect("create conversation");

    let mut bob_ws = connect_ws(&bob.token).await;

    let send_resp = auth_post(
        &http,
        &alice.token,
        &format!("/conversations/{}/messages", conv.summary.id),
        &SendMessage::new("cid-1", "Chào buổi sáng"),
    )
    .await;
    assert_eq!(send_resp.status(), StatusCode::CREATED);

    loop {
        match next_server_event(&mut bob_ws).await {
            ServerEvent::ConversationEvent {
                conversation_id,
                event: ConversationEvent::MessageCreated { message },
                ..
            } if conversation_id == conv.summary.id => {
                assert_eq!(message.body, "Chào buổi sáng");
                break;
            }
            ServerEvent::ConversationUpserted { .. } => continue,
            other => panic!("unexpected event: {other:?}"),
        }
    }
}

/// Requirement: Real-time message delivery
/// Scenario: Same user on two devices
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn same_user_on_two_devices() {
    let http = Client::new();
    let alice = dev_sign_in(&http, "Alice", &unique_email("alice")).await;
    let bob = dev_sign_in(&http, "Bob", &unique_email("bob")).await;

    let conv: Conversation = auth_post(
        &http,
        &alice.token,
        "/conversations",
        &CreateConversation {
            kind: ConversationKind::Direct,
            member_ids: vec![bob.user.id.clone()],
            title: None,
        },
    )
    .await
    .json()
    .await
    .expect("create conversation");

    let mut alice_device_2 = connect_ws(&alice.token).await;

    let send_resp = auth_post(
        &http,
        &alice.token,
        &format!("/conversations/{}/messages", conv.summary.id),
        &SendMessage::new("cid-dev1", "Hello from device 1"),
    )
    .await;
    assert_eq!(send_resp.status(), StatusCode::CREATED);

    loop {
        match next_server_event(&mut alice_device_2).await {
            ServerEvent::ConversationEvent {
                conversation_id,
                event: ConversationEvent::MessageCreated { message },
                ..
            } if conversation_id == conv.summary.id => {
                assert_eq!(message.body, "Hello from device 1");
                break;
            }
            ServerEvent::ConversationUpserted { .. } => continue,
            other => panic!("unexpected event: {other:?}"),
        }
    }
}

/// Requirement: Real-time message delivery
/// Scenario: Non-member
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn non_member() {
    let http = Client::new();
    let alice = dev_sign_in(&http, "Alice", &unique_email("alice")).await;
    let bob = dev_sign_in(&http, "Bob", &unique_email("bob")).await;
    let eve = dev_sign_in(&http, "Eve", &unique_email("eve")).await;

    let conv: Conversation = auth_post(
        &http,
        &alice.token,
        "/conversations",
        &CreateConversation {
            kind: ConversationKind::Direct,
            member_ids: vec![bob.user.id.clone()],
            title: None,
        },
    )
    .await
    .json()
    .await
    .expect("create conversation");

    let read_resp = auth_get(
        &http,
        &eve.token,
        &format!("/conversations/{}/messages", conv.summary.id),
    )
    .await;
    assert!(
        read_resp.status() == StatusCode::FORBIDDEN || read_resp.status() == StatusCode::NOT_FOUND,
        "expected 403 or 404 for non-member read, got {}",
        read_resp.status()
    );

    let send_resp = auth_post(
        &http,
        &eve.token,
        &format!("/conversations/{}/messages", conv.summary.id),
        &SendMessage::new("cid-eve", "intrusion"),
    )
    .await;
    assert!(
        send_resp.status() == StatusCode::FORBIDDEN || send_resp.status() == StatusCode::NOT_FOUND,
        "expected 403 or 404 for non-member send, got {}",
        send_resp.status()
    );
}

/// Requirement: Real-time message delivery
/// Scenario: Empty message
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn empty_message() {
    let http = Client::new();
    let alice = dev_sign_in(&http, "Alice", &unique_email("alice")).await;
    let bob = dev_sign_in(&http, "Bob", &unique_email("bob")).await;

    let conv: Conversation = auth_post(
        &http,
        &alice.token,
        "/conversations",
        &CreateConversation {
            kind: ConversationKind::Direct,
            member_ids: vec![bob.user.id.clone()],
            title: None,
        },
    )
    .await
    .json()
    .await
    .expect("create conversation");

    for body in ["", "   \n\t  "] {
        let resp = auth_post(
            &http,
            &alice.token,
            &format!("/conversations/{}/messages", conv.summary.id),
            &SendMessage::new("cid-empty", body),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
        let err = parse_api_error(resp).await;
        assert_eq!(err.code, codes::INVALID_REQUEST);
    }
}

/// Requirement: Catch up after reconnecting
/// Scenario: Messages arrive while disconnected
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn messages_arrive_while_disconnected() {
    let http = Client::new();
    let alice = dev_sign_in(&http, "Alice", &unique_email("alice")).await;
    let bob = dev_sign_in(&http, "Bob", &unique_email("bob")).await;

    let conv: Conversation = auth_post(
        &http,
        &alice.token,
        "/conversations",
        &CreateConversation {
            kind: ConversationKind::Direct,
            member_ids: vec![bob.user.id.clone()],
            title: None,
        },
    )
    .await
    .json()
    .await
    .expect("create conversation");

    let cursor = conv.summary.last_seq;

    for (i, text) in ["one", "two", "three"].iter().enumerate() {
        let resp = auth_post(
            &http,
            &alice.token,
            &format!("/conversations/{}/messages", conv.summary.id),
            &SendMessage::new(format!("cid-{i}"), *text),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::CREATED);
    }

    let events_resp = auth_get(
        &http,
        &bob.token,
        &format!("/conversations/{}/events?after={cursor}", conv.summary.id),
    )
    .await;
    assert_eq!(events_resp.status(), StatusCode::OK);
    let events: Vec<Event> = events_resp.json().await.expect("parse events");
    let bodies: Vec<String> = events
        .into_iter()
        .filter_map(|e| match e.event {
            ConversationEvent::MessageCreated { message } => Some(message.body),
            _ => None,
        })
        .collect();
    assert_eq!(bodies, vec!["one", "two", "three"]);
}

/// Requirement: Catch up after reconnecting
/// Scenario: Unacknowledged send is retried
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn unacknowledged_send_is_retried() {
    let http = Client::new();
    let alice = dev_sign_in(&http, "Alice", &unique_email("alice")).await;
    let bob = dev_sign_in(&http, "Bob", &unique_email("bob")).await;

    let conv: Conversation = auth_post(
        &http,
        &alice.token,
        "/conversations",
        &CreateConversation {
            kind: ConversationKind::Direct,
            member_ids: vec![bob.user.id.clone()],
            title: None,
        },
    )
    .await
    .json()
    .await
    .expect("create conversation");

    let first = auth_post(
        &http,
        &alice.token,
        &format!("/conversations/{}/messages", conv.summary.id),
        &SendMessage::new("cid-retry", "Retried message"),
    )
    .await;
    assert_eq!(first.status(), StatusCode::CREATED);
    let first_msg: Message = first.json().await.expect("parse first Message");

    let retry = auth_post(
        &http,
        &alice.token,
        &format!("/conversations/{}/messages", conv.summary.id),
        &SendMessage::new("cid-retry", "Retried message"),
    )
    .await;
    assert_eq!(retry.status(), StatusCode::OK);
    let retry_msg: Message = retry.json().await.expect("parse retry Message");
    assert_eq!(retry_msg.id, first_msg.id);

    let list_resp = auth_get(
        &http,
        &alice.token,
        &format!("/conversations/{}/messages", conv.summary.id),
    )
    .await;
    assert_eq!(list_resp.status(), StatusCode::OK);
    let messages: Vec<Message> = list_resp.json().await.expect("parse messages");
    let count = messages
        .iter()
        .filter(|m| m.client_id == "cid-retry")
        .count();
    assert_eq!(count, 1);
}

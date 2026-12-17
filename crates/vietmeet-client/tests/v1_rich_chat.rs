//! M2 API tests (design.md §3.3): reactions, pins, mentions and quote replies.
//! The `*_fake` tests run the same flows against the in-memory fixture.
use std::time::{Duration, SystemTime, UNIX_EPOCH};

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

struct Chat {
    id: String,
    alice: Session,
    bob: Session,
}

async fn chat(client: &dyn V1Client) -> Chat {
    let alice = sign_in(client, "alice", "Alice").await;
    let bob = sign_in(client, "bob", "Bob").await;
    let conversation = client
        .create_conversation(
            &alice.token,
            CreateConversation {
                kind: ConversationKind::Direct,
                member_ids: vec![bob.user.id.clone()],
                title: None,
            },
        )
        .await
        .unwrap();
    Chat {
        id: conversation.summary.id,
        alice,
        bob,
    }
}

async fn say(client: &dyn V1Client, chat: &Chat, token: &str, body: &str) -> Message {
    client
        .send_message(
            token,
            &chat.id,
            SendMessage::new(format!("c-{}", run_id()), body),
        )
        .await
        .unwrap()
}

async fn message(client: &dyn V1Client, chat: &Chat, token: &str, id: &str) -> Message {
    client
        .messages(token, &chat.id, None, None)
        .await
        .unwrap()
        .into_iter()
        .find(|message| message.id == id)
        .unwrap()
}

async fn find(socket: &mut V1Socket, predicate: impl Fn(&ConversationEvent) -> bool) -> Event {
    timeout(Duration::from_secs(5), async {
        loop {
            if let ServerEvent::ConversationEvent { seq, event, .. } =
                socket.recv().await.unwrap().expect("socket closed")
                && predicate(&event)
            {
                return Event { seq, event };
            }
        }
    })
    .await
    .expect("matching event timed out")
}

async fn reactions_flow(client: &dyn V1Client) {
    let chat = chat(client).await;
    let (alice, bob) = (&chat.alice.token, &chat.bob.token);
    let sent = say(client, &chat, alice, "Đồng ý không?").await;
    let mut socket = client.socket(bob).await.unwrap();

    client.react(alice, &sent.id, "👍").await.unwrap();
    client.react(bob, &sent.id, "👍").await.unwrap();
    // Idempotent: the second PUT is a no-op and publishes nothing.
    client.react(bob, &sent.id, "👍").await.unwrap();
    client.react(bob, &sent.id, "❤️").await.unwrap();

    let seen = message(client, &chat, alice, &sent.id).await;
    assert_eq!(
        seen.reactions,
        vec![
            ReactionCount {
                emoji: "👍".into(),
                count: 2,
                mine: true
            },
            ReactionCount {
                emoji: "❤️".into(),
                count: 1,
                mine: false
            },
        ]
    );
    let seen_by_bob = message(client, &chat, bob, &sent.id).await;
    assert!(seen_by_bob.reactions.iter().all(|r| r.mine));

    client.unreact(bob, &sent.id, "❤️").await.unwrap();
    client.unreact(bob, &sent.id, "❤️").await.unwrap();
    let seen = message(client, &chat, alice, &sent.id).await;
    assert_eq!(seen.reactions.len(), 1);

    let added = find(&mut socket, |event| {
        matches!(
            event,
            ConversationEvent::ReactionChanged { added: true, .. }
        )
    })
    .await;
    assert_eq!(
        added.event,
        ConversationEvent::ReactionChanged {
            message_id: sent.id.clone(),
            emoji: "👍".into(),
            user_id: chat.alice.user.id.clone(),
            added: true,
        }
    );
    // The same events are in the catch-up log, once each.
    let events = client.events(bob, &chat.id, 0, None).await.unwrap();
    let changes = events
        .iter()
        .filter(|event| matches!(event.event, ConversationEvent::ReactionChanged { .. }))
        .count();
    assert_eq!(changes, 4, "alice 👍, bob 👍, bob ❤️, bob ❤️ removed");

    assert_eq!(
        client.react(alice, &sent.id, "💩").await.unwrap_err().code,
        codes::INVALID_REQUEST
    );
    assert_eq!(
        client.react(alice, "missing", "👍").await.unwrap_err().code,
        codes::MESSAGE_NOT_FOUND
    );
}

async fn pins_flow(client: &dyn V1Client) {
    let chat = chat(client).await;
    let (alice, bob) = (&chat.alice.token, &chat.bob.token);
    let first = say(client, &chat, alice, "Thông báo 1").await;
    let second = say(client, &chat, bob, "Thông báo 2").await;
    let mut socket = client.socket(alice).await.unwrap();

    client.pin(bob, &first.id).await.unwrap();
    client.pin(bob, &first.id).await.unwrap();
    client.pin(alice, &second.id).await.unwrap();
    let pins = client.pins(alice, &chat.id).await.unwrap();
    assert_eq!(
        pins.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
        [second.id.as_str(), first.id.as_str()],
        "most recently pinned first"
    );
    assert!(pins.iter().all(|m| m.pinned));
    assert!(message(client, &chat, alice, &first.id).await.pinned);

    let event = find(&mut socket, |event| {
        matches!(event, ConversationEvent::PinChanged { .. })
    })
    .await;
    assert_eq!(
        event.event,
        ConversationEvent::PinChanged {
            message_id: first.id.clone(),
            pinned: true,
            by: chat.bob.user.id.clone(),
        }
    );

    client.unpin(alice, &first.id).await.unwrap();
    client.unpin(alice, &first.id).await.unwrap();
    let pins = client.pins(bob, &chat.id).await.unwrap();
    assert_eq!(pins.len(), 1);
    assert!(!message(client, &chat, bob, &first.id).await.pinned);
    let changes = client
        .events(alice, &chat.id, 0, None)
        .await
        .unwrap()
        .iter()
        .filter(|event| matches!(event.event, ConversationEvent::PinChanged { .. }))
        .count();
    assert_eq!(changes, 3, "idempotent calls add no events");
}

async fn pin_limit_flow(client: &dyn V1Client) {
    let chat = chat(client).await;
    let alice = &chat.alice.token;
    let mut ids = Vec::new();
    for i in 0..MAX_PINS {
        let sent = say(client, &chat, alice, &format!("Ghim {i}")).await;
        client.pin(alice, &sent.id).await.unwrap();
        ids.push(sent.id);
    }
    let extra = say(client, &chat, alice, "Ghim thừa").await;
    assert_eq!(
        client.pin(alice, &extra.id).await.unwrap_err().code,
        codes::LIMIT_REACHED
    );
    // Re-pinning an already pinned message is still fine at the limit.
    client.pin(alice, &ids[0]).await.unwrap();
    client.unpin(alice, &ids[0]).await.unwrap();
    client.pin(alice, &extra.id).await.unwrap();
    assert_eq!(client.pins(alice, &chat.id).await.unwrap().len(), MAX_PINS);
}

async fn mentions_and_replies_flow(client: &dyn V1Client) {
    let chat = chat(client).await;
    let (alice, bob) = (&chat.alice.token, &chat.bob.token);
    let outsider = sign_in(client, "outsider", "Người ngoài").await;
    let mut request = SendMessage::new(
        format!("c-{}", run_id()),
        format!(
            "Chào @[Bob]({}) và @[Người ngoài]({})",
            chat.bob.user.id, outsider.user.id
        ),
    );
    request.mentions = vec![
        chat.bob.user.id.clone(),
        outsider.user.id.clone(),
        "not-a-uuid".into(),
        chat.bob.user.id.clone(),
    ];
    let sent = client.send_message(alice, &chat.id, request).await.unwrap();
    assert_eq!(sent.mentions, vec![chat.bob.user.id.clone()]);
    assert_eq!(
        message(client, &chat, bob, &sent.id).await.mentions,
        sent.mentions
    );
    let created = client.events(bob, &chat.id, 0, None).await.unwrap();
    assert!(created.iter().any(|event| matches!(
        &event.event,
        ConversationEvent::MessageCreated { message } if message.mentions == sent.mentions
    )));

    let mut reply = SendMessage::new(format!("c-{}", run_id()), "Đồng ý");
    reply.reply_to_id = Some(sent.id.clone());
    let reply = client.send_message(bob, &chat.id, reply).await.unwrap();
    assert_eq!(
        reply.reply_to,
        Some(MessageQuote {
            message_id: sent.id.clone(),
            author: sent.author.clone(),
            excerpt: sent.body.clone(),
            deleted: false,
        })
    );

    // A reply must quote a message of the same conversation.
    let other = {
        let other = client
            .create_conversation(
                alice,
                CreateConversation {
                    kind: ConversationKind::Direct,
                    member_ids: vec![outsider.user.id.clone()],
                    title: None,
                },
            )
            .await
            .unwrap();
        let mut elsewhere = SendMessage::new(format!("c-{}", run_id()), "ở chat khác");
        elsewhere.reply_to_id = Some(sent.id.clone());
        let error = client
            .send_message(alice, &other.summary.id, elsewhere)
            .await
            .unwrap_err();
        assert_eq!(error.code, codes::INVALID_REQUEST);
        other
    };
    let mut missing = SendMessage::new(format!("c-{}", run_id()), "không có gốc");
    missing.reply_to_id = Some("00000000-0000-4000-8000-00000000dead".into());
    assert_eq!(
        client
            .send_message(alice, &chat.id, missing)
            .await
            .unwrap_err()
            .code,
        codes::INVALID_REQUEST
    );
    let _ = other;
}

#[tokio::test]
async fn reactions_fake() {
    reactions_flow(&FakeV1Client::default()).await;
}

#[tokio::test]
async fn pins_fake() {
    pins_flow(&FakeV1Client::default()).await;
}

#[tokio::test]
async fn pin_limit_fake() {
    pin_limit_flow(&FakeV1Client::default()).await;
}

#[tokio::test]
async fn mentions_and_replies_fake() {
    mentions_and_replies_flow(&FakeV1Client::default()).await;
}

fn http() -> HttpV1Client {
    let url = std::env::var("VIETMEET_API_URL").unwrap_or_else(|_| "http://127.0.0.1:18080".into());
    HttpV1Client::new(&url).unwrap()
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn reactions() {
    reactions_flow(&http()).await;
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn pins() {
    pins_flow(&http()).await;
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn pin_limit() {
    pin_limit_flow(&http()).await;
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn mentions_and_replies() {
    mentions_and_replies_flow(&http()).await;
}

/// Non-members see messages of other chats as missing, for every M2 endpoint.
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn non_member_gets_not_found() {
    let client = http();
    let chat = chat(&client).await;
    let sent = say(&client, &chat, &chat.alice.token, "riêng tư").await;
    let outsider = sign_in(&client, "outsider", "Người ngoài").await;
    let token = &outsider.token;
    for result in [
        client.react(token, &sent.id, "👍").await,
        client.unreact(token, &sent.id, "👍").await,
        client.pin(token, &sent.id).await,
        client.unpin(token, &sent.id).await,
    ] {
        assert_eq!(result.unwrap_err().code, codes::MESSAGE_NOT_FOUND);
    }
    assert_eq!(
        client.pins(token, &chat.id).await.unwrap_err().code,
        codes::CONVERSATION_NOT_FOUND
    );
    assert!(
        message(&client, &chat, &chat.alice.token, &sent.id)
            .await
            .reactions
            .is_empty()
    );
}

/// Reaction and pin events keep the chat where it is in the chat list.
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn reactions_and_pins_do_not_reorder_chats() {
    let client = http();
    let first = chat(&client).await;
    let sent = say(&client, &first, &first.alice.token, "cũ hơn").await;
    let carol = sign_in(&client, "carol", "Carol").await;
    let second = client
        .create_conversation(
            &first.alice.token,
            CreateConversation {
                kind: ConversationKind::Direct,
                member_ids: vec![carol.user.id.clone()],
                title: None,
            },
        )
        .await
        .unwrap();
    client
        .react(&first.alice.token, &sent.id, "👍")
        .await
        .unwrap();
    client.pin(&first.alice.token, &sent.id).await.unwrap();
    let list = client
        .conversations(&first.alice.token, None)
        .await
        .unwrap();
    assert_eq!(list[0].id, second.summary.id);
}

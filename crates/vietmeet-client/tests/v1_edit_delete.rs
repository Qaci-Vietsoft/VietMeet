//! M3 API tests (design.md §3.4): edit and delete a message.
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

async fn say(client: &dyn V1Client, chat: &Chat, token: &str, request: SendMessage) -> Message {
    client.send_message(token, &chat.id, request).await.unwrap()
}

fn text(body: &str) -> SendMessage {
    SendMessage::new(format!("c-{}", run_id()), body)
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

fn edit(body: &str) -> EditMessage {
    EditMessage { body: body.into() }
}

async fn edit_flow(client: &dyn V1Client) {
    let chat = chat(client).await;
    let (alice, bob) = (&chat.alice.token, &chat.bob.token);
    let sent = say(client, &chat, alice, text("9 giờ")).await;
    let mut socket = client.socket(bob).await.unwrap();

    let edited = client
        .edit_message(alice, &sent.id, edit("10 giờ"))
        .await
        .unwrap();
    assert_eq!(edited.body, "10 giờ");
    assert!(edited.edited_at.is_some());
    assert_eq!(edited.seq, sent.seq, "seq stays that of the created event");
    assert_eq!(message(client, &chat, bob, &sent.id).await, {
        let mut seen = edited.clone();
        seen.reactions.clear();
        seen
    });
    let event = find(&mut socket, |event| {
        matches!(event, ConversationEvent::MessageEdited { .. })
    })
    .await;
    assert_eq!(
        event.event,
        ConversationEvent::MessageEdited {
            message_id: sent.id.clone(),
            body: "10 giờ".into(),
            edited_at: edited.edited_at.clone().unwrap(),
        }
    );

    // Saving the same text is not an edit: no new event, `edited_at` unchanged.
    let same = client
        .edit_message(alice, &sent.id, edit("10 giờ"))
        .await
        .unwrap();
    assert_eq!(same.edited_at, edited.edited_at);
    let edits = client
        .events(alice, &chat.id, 0, None)
        .await
        .unwrap()
        .iter()
        .filter(|event| matches!(event.event, ConversationEvent::MessageEdited { .. }))
        .count();
    assert_eq!(edits, 1);

    // Only the author may edit; the body must be valid.
    assert_eq!(
        client
            .edit_message(bob, &sent.id, edit("sửa trộm"))
            .await
            .unwrap_err()
            .code,
        codes::FORBIDDEN
    );
    for body in ["", "  \n", "a\0b"] {
        assert_eq!(
            client
                .edit_message(alice, &sent.id, edit(body))
                .await
                .unwrap_err()
                .code,
            codes::INVALID_REQUEST
        );
    }
    assert_eq!(
        client
            .edit_message(alice, "missing", edit("x"))
            .await
            .unwrap_err()
            .code,
        codes::MESSAGE_NOT_FOUND
    );
    assert_eq!(message(client, &chat, bob, &sent.id).await.body, "10 giờ");

    // A deleted message cannot be edited.
    client.delete_message(alice, &sent.id).await.unwrap();
    assert_eq!(
        client
            .edit_message(alice, &sent.id, edit("sống lại"))
            .await
            .unwrap_err()
            .code,
        codes::VERSION_CONFLICT
    );
}

async fn delete_flow(client: &dyn V1Client) {
    let chat = chat(client).await;
    let (alice, bob) = (&chat.alice.token, &chat.bob.token);
    let mut request = text("Bí mật");
    request.mentions = vec![chat.bob.user.id.clone()];
    let sent = say(client, &chat, alice, request).await;
    let mut reply = text("Trả lời");
    reply.reply_to_id = Some(sent.id.clone());
    let reply = say(client, &chat, bob, reply).await;
    client.react(bob, &sent.id, "👍").await.unwrap();
    client.pin(alice, &sent.id).await.unwrap();
    let mut socket = client.socket(bob).await.unwrap();

    // Only the author may delete, and a refused delete changes nothing.
    assert_eq!(
        client.delete_message(bob, &sent.id).await.unwrap_err().code,
        codes::FORBIDDEN
    );
    assert!(!message(client, &chat, bob, &sent.id).await.deleted);

    client.delete_message(alice, &sent.id).await.unwrap();
    client.delete_message(alice, &sent.id).await.unwrap();

    let gone = message(client, &chat, bob, &sent.id).await;
    assert!(gone.deleted);
    assert_eq!(gone.body, "");
    assert!(gone.reactions.is_empty());
    assert!(gone.mentions.is_empty());
    assert!(gone.attachments.is_empty());
    assert!(!gone.pinned);
    assert!(client.pins(bob, &chat.id).await.unwrap().is_empty());
    let quote = message(client, &chat, alice, &reply.id)
        .await
        .reply_to
        .unwrap();
    assert!(quote.deleted);
    assert_eq!(quote.excerpt, "");
    let summary = client.conversation(bob, &chat.id).await.unwrap().summary;
    assert!(
        summary
            .last_message
            .is_some_and(|last| last.message_id == reply.id)
    );

    let event = find(&mut socket, |event| {
        matches!(event, ConversationEvent::MessageDeleted { .. })
    })
    .await;
    assert_eq!(
        event.event,
        ConversationEvent::MessageDeleted {
            message_id: sent.id.clone()
        }
    );
    let deletes = client
        .events(bob, &chat.id, 0, None)
        .await
        .unwrap()
        .iter()
        .filter(|event| matches!(event.event, ConversationEvent::MessageDeleted { .. }))
        .count();
    assert_eq!(deletes, 1, "the second DELETE adds no event");

    // Reactions and pins cannot be added to it; removing them stays a no-op.
    assert_eq!(
        client.react(bob, &sent.id, "👍").await.unwrap_err().code,
        codes::MESSAGE_NOT_FOUND
    );
    assert_eq!(
        client.pin(bob, &sent.id).await.unwrap_err().code,
        codes::MESSAGE_NOT_FOUND
    );
    client.unreact(bob, &sent.id, "👍").await.unwrap();
    client.unpin(bob, &sent.id).await.unwrap();
}

#[tokio::test]
async fn edit_fake() {
    edit_flow(&FakeV1Client::default()).await;
}

#[tokio::test]
async fn delete_fake() {
    delete_flow(&FakeV1Client::default()).await;
}

fn http() -> HttpV1Client {
    let url = std::env::var("VIETMEET_API_URL").unwrap_or_else(|_| "http://127.0.0.1:18080".into());
    HttpV1Client::new(&url).unwrap()
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn author_edits() {
    edit_flow(&http()).await;
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn author_deletes() {
    delete_flow(&http()).await;
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn non_member_cannot_edit_or_delete() {
    let client = http();
    let chat = chat(&client).await;
    let sent = say(&client, &chat, &chat.alice.token, text("riêng tư")).await;
    let outsider = sign_in(&client, "outsider", "Người ngoài").await;
    assert_eq!(
        client
            .edit_message(&outsider.token, &sent.id, edit("x"))
            .await
            .unwrap_err()
            .code,
        codes::MESSAGE_NOT_FOUND
    );
    assert_eq!(
        client
            .delete_message(&outsider.token, &sent.id)
            .await
            .unwrap_err()
            .code,
        codes::MESSAGE_NOT_FOUND
    );
    let seen = message(&client, &chat, &chat.alice.token, &sent.id).await;
    assert!(!seen.deleted);
    assert_eq!(seen.body, "riêng tư");
}

/// Deleting scrubs the stored events too: catch-up must not return the text again.
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn delete_scrubs_stored_events() {
    let client = http();
    let chat = chat(&client).await;
    let (alice, bob) = (&chat.alice.token, &chat.bob.token);
    let sent = say(&client, &chat, alice, text("mật khẩu là 1234")).await;
    client
        .edit_message(alice, &sent.id, edit("mật khẩu là 5678"))
        .await
        .unwrap();
    let mut reply = text("ok");
    reply.reply_to_id = Some(sent.id.clone());
    say(&client, &chat, bob, reply).await;
    client.delete_message(alice, &sent.id).await.unwrap();
    let events = client.events(bob, &chat.id, 0, None).await.unwrap();
    let dump = serde_json::to_string(&events).unwrap();
    assert!(!dump.contains("mật khẩu"), "{dump}");
    assert!(events.iter().any(|event| matches!(
        &event.event,
        ConversationEvent::MessageCreated { message }
            if message.id == sent.id && message.deleted && message.body.is_empty()
    )));
}

/// Edits and deletes keep the chat where it is in the chat list.
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn edit_and_delete_do_not_reorder_chats() {
    let client = http();
    let first = chat(&client).await;
    let alice = &first.alice.token;
    let sent = say(&client, &first, alice, text("cũ hơn")).await;
    let carol = sign_in(&client, "carol", "Carol").await;
    let second = client
        .create_conversation(
            alice,
            CreateConversation {
                kind: ConversationKind::Direct,
                member_ids: vec![carol.user.id.clone()],
                title: None,
            },
        )
        .await
        .unwrap();
    client
        .edit_message(alice, &sent.id, edit("đã sửa"))
        .await
        .unwrap();
    client.delete_message(alice, &sent.id).await.unwrap();
    let list = client.conversations(alice, None).await.unwrap();
    assert_eq!(list[0].id, second.summary.id);
}

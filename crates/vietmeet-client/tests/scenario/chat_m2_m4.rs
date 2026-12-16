use reqwest::{Client, StatusCode};
use serde_json::{Value, json};
use vietmeet_core::v1::{
    Conversation, ConversationKind, CreateConversation, Message, SendMessage, codes,
};

use super::helpers::{
    auth_delete, auth_get, auth_patch, auth_post, auth_put, dev_sign_in, parse_api_error,
    unique_email,
};

async fn create_direct_chat(http: &Client, token_a: &str, user_b_id: &str) -> Conversation {
    let resp = auth_post(
        http,
        token_a,
        "/conversations",
        &CreateConversation {
            kind: ConversationKind::Direct,
            member_ids: vec![user_b_id.to_string()],
            title: None,
        },
    )
    .await;
    assert_eq!(resp.status(), StatusCode::CREATED);
    resp.json().await.expect("parse Conversation")
}

async fn send_text(http: &Client, token: &str, conv_id: &str, body: &str) -> Message {
    let resp = auth_post(
        http,
        token,
        &format!("/conversations/{conv_id}/messages"),
        &SendMessage {
            client_id: format!("cid-{}", unique_email("msg")),
            body: body.into(),
            reply_to_id: None,
            mentions: vec![],
            attachments: vec![],
            thread_root_id: None,
            announcement_headline: None,
        },
    )
    .await;
    assert_eq!(resp.status(), StatusCode::CREATED);
    resp.json().await.expect("parse Message")
}

/// Requirement: @mentions
/// Scenario: Mention a member
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn mention_a_member() {
    let http = Client::new();
    let alice = dev_sign_in(&http, "Alice", &unique_email("alice")).await;
    let linh = dev_sign_in(&http, "Linh Trần", &unique_email("linh")).await;
    let conv = create_direct_chat(&http, &alice.token, &linh.user.id).await;

    let resp = auth_post(
        &http,
        &alice.token,
        &format!("/conversations/{}/messages", conv.summary.id),
        &SendMessage {
            client_id: format!("cid-{}", unique_email("mention")),
            body: format!("Chào @[Linh Trần]({})", linh.user.id),
            reply_to_id: None,
            mentions: vec![linh.user.id.clone()],
            attachments: vec![],
            thread_root_id: None,
            announcement_headline: None,
        },
    )
    .await;
    assert_eq!(resp.status(), StatusCode::CREATED);
    let msg: Value = resp.json().await.expect("parse Message");
    let mentions = msg["mentions"].as_array().expect("mentions array");
    assert!(
        mentions.iter().any(|id| id.as_str() == Some(&linh.user.id)),
        "expected Linh's user_id in message mentions"
    );
}

/// Requirement: @mentions
/// Scenario: Mention a non-member
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn mention_a_non_member() {
    let http = Client::new();
    let alice = dev_sign_in(&http, "Alice", &unique_email("alice")).await;
    let bob = dev_sign_in(&http, "Bob", &unique_email("bob")).await;
    let outsider = dev_sign_in(&http, "Outsider", &unique_email("outsider")).await;
    let conv = create_direct_chat(&http, &alice.token, &bob.user.id).await;

    let resp = auth_post(
        &http,
        &alice.token,
        &format!("/conversations/{}/messages", conv.summary.id),
        &SendMessage {
            client_id: format!("cid-{}", unique_email("nonmember")),
            body: format!("Hi @[Outsider]({})", outsider.user.id),
            reply_to_id: None,
            mentions: vec![outsider.user.id.clone()],
            attachments: vec![],
            thread_root_id: None,
            announcement_headline: None,
        },
    )
    .await;
    assert_eq!(resp.status(), StatusCode::CREATED);
    let msg: Value = resp.json().await.expect("parse Message");
    let mentions = msg["mentions"].as_array().expect("mentions array");
    assert!(
        !mentions
            .iter()
            .any(|id| id.as_str() == Some(&outsider.user.id)),
        "server must drop non-member ids from mentions"
    );
}

/// Requirement: Reactions
/// Scenario: Two members react
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn two_members_react() {
    let http = Client::new();
    let alice = dev_sign_in(&http, "Alice", &unique_email("alice")).await;
    let bob = dev_sign_in(&http, "Bob", &unique_email("bob")).await;
    let conv = create_direct_chat(&http, &alice.token, &bob.user.id).await;
    let msg = send_text(&http, &alice.token, &conv.summary.id, "Đồng ý không?").await;

    let r1 = auth_put(
        &http,
        &alice.token,
        &format!("/messages/{}/reactions/%F0%9F%91%8D", msg.id),
    )
    .await;
    assert_eq!(r1.status(), StatusCode::NO_CONTENT);

    let r2 = auth_put(
        &http,
        &bob.token,
        &format!("/messages/{}/reactions/%F0%9F%91%8D", msg.id),
    )
    .await;
    assert_eq!(r2.status(), StatusCode::NO_CONTENT);

    let list_resp = auth_get(
        &http,
        &alice.token,
        &format!("/conversations/{}/messages", conv.summary.id),
    )
    .await;
    assert_eq!(list_resp.status(), StatusCode::OK);
    let msgs: Vec<Message> = list_resp.json().await.expect("parse messages");
    let updated = msgs.iter().find(|m| m.id == msg.id).expect("message");
    let thumbs = updated
        .reactions
        .iter()
        .find(|r| r.emoji == "👍")
        .expect("👍 reaction");
    assert_eq!(thumbs.count, 2);
}

/// Requirement: Reactions
/// Scenario: Remove a reaction
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn remove_a_reaction() {
    let http = Client::new();
    let alice = dev_sign_in(&http, "Alice", &unique_email("alice")).await;
    let bob = dev_sign_in(&http, "Bob", &unique_email("bob")).await;
    let conv = create_direct_chat(&http, &alice.token, &bob.user.id).await;
    let msg = send_text(&http, &alice.token, &conv.summary.id, "React test").await;

    assert_eq!(
        auth_put(
            &http,
            &alice.token,
            &format!("/messages/{}/reactions/%F0%9F%91%8D", msg.id)
        )
        .await
        .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        auth_delete(
            &http,
            &alice.token,
            &format!("/messages/{}/reactions/%F0%9F%91%8D", msg.id)
        )
        .await
        .status(),
        StatusCode::NO_CONTENT
    );

    let list_resp = auth_get(
        &http,
        &alice.token,
        &format!("/conversations/{}/messages", conv.summary.id),
    )
    .await;
    assert_eq!(list_resp.status(), StatusCode::OK);
    let msgs: Vec<Message> = list_resp.json().await.expect("parse messages");
    let updated = msgs.iter().find(|m| m.id == msg.id).expect("message");
    assert!(
        updated
            .reactions
            .iter()
            .all(|r| r.emoji != "👍" || r.count == 0),
        "reaction should be removed"
    );
}

/// Requirement: Quote reply
/// Scenario: Reply with quote
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn reply_with_quote() {
    let http = Client::new();
    let alice = dev_sign_in(&http, "Alice", &unique_email("alice")).await;
    let bob = dev_sign_in(&http, "Bob", &unique_email("bob")).await;
    let conv = create_direct_chat(&http, &alice.token, &bob.user.id).await;
    let original = send_text(&http, &alice.token, &conv.summary.id, "Họp lúc 9 giờ?").await;

    let resp = auth_post(
        &http,
        &bob.token,
        &format!("/conversations/{}/messages", conv.summary.id),
        &SendMessage {
            client_id: format!("cid-{}", unique_email("reply")),
            body: "Đồng ý".into(),
            reply_to_id: Some(original.id.clone()),
            mentions: vec![],
            attachments: vec![],
            thread_root_id: None,
            announcement_headline: None,
        },
    )
    .await;
    assert_eq!(resp.status(), StatusCode::CREATED);
    let reply: Message = resp.json().await.expect("parse reply");
    let quote = reply.reply_to.expect("expected reply_to quote");
    assert_eq!(quote.message_id, original.id);
    assert_eq!(quote.author.id, alice.user.id);
    assert!(quote.excerpt.contains("Họp lúc 9 giờ?"));
    assert!(!quote.deleted);
}

/// Requirement: Quote reply
/// Scenario: Original deleted
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn original_deleted() {
    let http = Client::new();
    let alice = dev_sign_in(&http, "Alice", &unique_email("alice")).await;
    let bob = dev_sign_in(&http, "Bob", &unique_email("bob")).await;
    let conv = create_direct_chat(&http, &alice.token, &bob.user.id).await;
    let original = send_text(&http, &alice.token, &conv.summary.id, "Tin nhắn gốc").await;

    let reply_resp = auth_post(
        &http,
        &bob.token,
        &format!("/conversations/{}/messages", conv.summary.id),
        &SendMessage {
            client_id: format!("cid-{}", unique_email("reply-del")),
            body: "Trả lời".into(),
            reply_to_id: Some(original.id.clone()),
            mentions: vec![],
            attachments: vec![],
            thread_root_id: None,
            announcement_headline: None,
        },
    )
    .await;
    assert_eq!(reply_resp.status(), StatusCode::CREATED);
    let reply: Message = reply_resp.json().await.expect("parse reply");

    assert_eq!(
        auth_delete(&http, &alice.token, &format!("/messages/{}", original.id))
            .await
            .status(),
        StatusCode::NO_CONTENT
    );

    let list_resp = auth_get(
        &http,
        &bob.token,
        &format!("/conversations/{}/messages", conv.summary.id),
    )
    .await;
    assert_eq!(list_resp.status(), StatusCode::OK);
    let msgs: Vec<Message> = list_resp.json().await.expect("parse messages");
    let updated_reply = msgs.iter().find(|m| m.id == reply.id).expect("reply");
    let quote = updated_reply.reply_to.as_ref().expect("quote");
    assert!(quote.deleted, "quote should be marked deleted");
}

/// Requirement: Pin messages
/// Scenario: Pin a message
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn pin_a_message() {
    let http = Client::new();
    let alice = dev_sign_in(&http, "Alice", &unique_email("alice")).await;
    let bob = dev_sign_in(&http, "Bob", &unique_email("bob")).await;
    let conv = create_direct_chat(&http, &alice.token, &bob.user.id).await;
    let msg = send_text(
        &http,
        &alice.token,
        &conv.summary.id,
        "Thông báo quan trọng",
    )
    .await;

    let pin_resp = auth_put(&http, &alice.token, &format!("/messages/{}/pin", msg.id)).await;
    assert_eq!(pin_resp.status(), StatusCode::NO_CONTENT);

    let pins_resp = auth_get(
        &http,
        &bob.token,
        &format!("/conversations/{}/pins", conv.summary.id),
    )
    .await;
    assert_eq!(pins_resp.status(), StatusCode::OK);
    let pins: Vec<Message> = pins_resp.json().await.expect("parse pins");
    assert!(pins.iter().any(|p| p.id == msg.id));
}

/// Requirement: Pin messages
/// Scenario: Pin limit
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn pin_limit() {
    let http = Client::new();
    let alice = dev_sign_in(&http, "Alice", &unique_email("alice")).await;
    let bob = dev_sign_in(&http, "Bob", &unique_email("bob")).await;
    let conv = create_direct_chat(&http, &alice.token, &bob.user.id).await;

    for i in 0..20 {
        let m = send_text(&http, &alice.token, &conv.summary.id, &format!("Pin {i}")).await;
        let r = auth_put(&http, &alice.token, &format!("/messages/{}/pin", m.id)).await;
        assert_eq!(r.status(), StatusCode::NO_CONTENT);
    }

    let extra = send_text(&http, &alice.token, &conv.summary.id, "Pin 21").await;
    let r21 = auth_put(&http, &alice.token, &format!("/messages/{}/pin", extra.id)).await;
    assert_eq!(r21.status(), StatusCode::UNPROCESSABLE_ENTITY);
    let err = parse_api_error(r21).await;
    assert_eq!(err.code, codes::LIMIT_REACHED);
}

/// Requirement: Edit a sent message
/// Scenario: Author edits
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn author_edits() {
    let http = Client::new();
    let alice = dev_sign_in(&http, "Alice", &unique_email("alice")).await;
    let bob = dev_sign_in(&http, "Bob", &unique_email("bob")).await;
    let conv = create_direct_chat(&http, &alice.token, &bob.user.id).await;
    let msg = send_text(&http, &alice.token, &conv.summary.id, "9 giờ").await;

    let edit_resp = auth_patch(
        &http,
        &alice.token,
        &format!("/messages/{}", msg.id),
        &json!({ "body": "10 giờ" }),
    )
    .await;
    assert_eq!(edit_resp.status(), StatusCode::OK);
    let edited: Message = edit_resp.json().await.expect("parse edited Message");
    assert_eq!(edited.body, "10 giờ");
    assert!(edited.edited_at.is_some());
}

/// Requirement: Edit a sent message
/// Scenario: Someone else tries to edit
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn someone_else_tries_to_edit() {
    let http = Client::new();
    let alice = dev_sign_in(&http, "Alice", &unique_email("alice")).await;
    let bob = dev_sign_in(&http, "Bob", &unique_email("bob")).await;
    let conv = create_direct_chat(&http, &alice.token, &bob.user.id).await;
    let msg = send_text(&http, &alice.token, &conv.summary.id, "Original").await;

    let edit_resp = auth_patch(
        &http,
        &bob.token,
        &format!("/messages/{}", msg.id),
        &json!({ "body": "Tampered" }),
    )
    .await;
    assert_eq!(edit_resp.status(), StatusCode::FORBIDDEN);
}

/// Requirement: Delete a sent message
/// Scenario: Author deletes
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn author_deletes() {
    let http = Client::new();
    let alice = dev_sign_in(&http, "Alice", &unique_email("alice")).await;
    let bob = dev_sign_in(&http, "Bob", &unique_email("bob")).await;
    let conv = create_direct_chat(&http, &alice.token, &bob.user.id).await;
    let msg = send_text(&http, &alice.token, &conv.summary.id, "Secret").await;

    assert_eq!(
        auth_put(
            &http,
            &bob.token,
            &format!("/messages/{}/reactions/%F0%9F%91%8D", msg.id)
        )
        .await
        .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        auth_put(&http, &alice.token, &format!("/messages/{}/pin", msg.id))
            .await
            .status(),
        StatusCode::NO_CONTENT
    );

    let del_resp = auth_delete(&http, &alice.token, &format!("/messages/{}", msg.id)).await;
    assert_eq!(del_resp.status(), StatusCode::NO_CONTENT);

    let list_resp = auth_get(
        &http,
        &bob.token,
        &format!("/conversations/{}/messages", conv.summary.id),
    )
    .await;
    assert_eq!(list_resp.status(), StatusCode::OK);
    let msgs: Vec<Message> = list_resp.json().await.expect("parse messages");
    let deleted = msgs.iter().find(|m| m.id == msg.id).expect("message");
    assert!(deleted.deleted);
    assert!(deleted.reactions.is_empty());

    let pins_resp = auth_get(
        &http,
        &bob.token,
        &format!("/conversations/{}/pins", conv.summary.id),
    )
    .await;
    assert_eq!(pins_resp.status(), StatusCode::OK);
    let pins: Vec<Message> = pins_resp.json().await.expect("parse pins");
    assert!(!pins.iter().any(|p| p.id == msg.id));
}

/// Requirement: Delete a sent message
/// Scenario: Delete twice
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn delete_twice() {
    let http = Client::new();
    let alice = dev_sign_in(&http, "Alice", &unique_email("alice")).await;
    let bob = dev_sign_in(&http, "Bob", &unique_email("bob")).await;
    let conv = create_direct_chat(&http, &alice.token, &bob.user.id).await;
    let msg = send_text(&http, &alice.token, &conv.summary.id, "To delete").await;

    assert_eq!(
        auth_delete(&http, &alice.token, &format!("/messages/{}", msg.id))
            .await
            .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        auth_delete(&http, &alice.token, &format!("/messages/{}", msg.id))
            .await
            .status(),
        StatusCode::NO_CONTENT
    );
}

/// Requirement: Vietnamese unaccented search
/// Scenario: Search without diacritics online
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn search_without_diacritics_online() {
    let http = Client::new();
    let alice = dev_sign_in(&http, "Alice", &unique_email("alice")).await;
    let bob = dev_sign_in(&http, "Bob", &unique_email("bob")).await;
    let conv = create_direct_chat(&http, &alice.token, &bob.user.id).await;
    let msg = send_text(&http, &alice.token, &conv.summary.id, "Biên bản họp").await;

    let resp = auth_get(
        &http,
        &bob.token,
        "/search?q=bien%20ban%20hop&kind=messages",
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = resp.json().await.expect("parse search response");
    let hits = body["messages"].as_array().expect("messages array");
    assert!(
        hits.iter()
            .any(|h| h["message"]["id"].as_str() == Some(&msg.id)),
        "expected Biên bản họp in unaccented search results"
    );
}

/// Requirement: Vietnamese unaccented search
/// Scenario: Result in a chat the user left
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn result_in_a_chat_the_user_left() {
    let http = Client::new();
    let alice = dev_sign_in(&http, "Alice", &unique_email("alice")).await;
    let bob = dev_sign_in(&http, "Bob", &unique_email("bob")).await;
    let outsider = dev_sign_in(&http, "Outsider", &unique_email("outsider")).await;
    let conv = create_direct_chat(&http, &alice.token, &bob.user.id).await;
    let msg = send_text(&http, &alice.token, &conv.summary.id, "Tài liệu nội bộ").await;

    let resp = auth_get(
        &http,
        &outsider.token,
        "/search?q=tai%20lieu%20noi%20bo&kind=messages",
    )
    .await;
    assert_eq!(resp.status(), StatusCode::OK);
    let body: Value = resp.json().await.expect("parse search response");
    let hits = body["messages"].as_array().expect("messages array");
    assert!(
        !hits
            .iter()
            .any(|h| h["message"]["id"].as_str() == Some(&msg.id)),
        "non-member must not see messages from chats they are not a member of"
    );
}

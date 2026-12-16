//! M4 API tests (design.md §3.5): unaccented search with Vietnamese fixtures.
//! The `*_fake` tests run the same flows against the in-memory fixture.
use std::time::{SystemTime, UNIX_EPOCH};

use vietmeet_client::{FakeV1Client, HttpV1Client, V1Client};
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

async fn direct(client: &dyn V1Client, from: &Session, to: &Session) -> String {
    client
        .create_conversation(
            &from.token,
            CreateConversation {
                kind: ConversationKind::Direct,
                member_ids: vec![to.user.id.clone()],
                title: None,
            },
        )
        .await
        .unwrap()
        .summary
        .id
}

async fn say(client: &dyn V1Client, token: &str, chat: &str, body: &str) -> Message {
    client
        .send_message(
            token,
            chat,
            SendMessage::new(format!("c-{}", run_id()), body),
        )
        .await
        .unwrap()
}

fn query(q: &str) -> SearchQuery {
    SearchQuery {
        q: q.into(),
        ..SearchQuery::default()
    }
}

fn ids(results: &SearchResults) -> Vec<&str> {
    results
        .messages
        .iter()
        .map(|hit| hit.message.id.as_str())
        .collect()
}

/// A word nobody else uses, so tests sharing one database do not see each other's data.
fn marker() -> String {
    format!("zq{}", run_id())
}

async fn folding_flow(client: &dyn V1Client) {
    let alice = sign_in(client, "alice", "Alice").await;
    let bob = sign_in(client, "bob", "Bob").await;
    let chat = direct(client, &alice, &bob).await;
    let m = marker();
    let minutes = say(client, &alice.token, &chat, &format!("Biên bản họp {m}")).await;
    let dong = say(
        client,
        &alice.token,
        &chat,
        &format!("Đồng ý với đề xuất {m}"),
    )
    .await;

    for q in [
        format!("bien ban hop {m}"),
        format!("BIÊN BẢN HỌP {m}"),
        format!("biên bản họp {m}"),
        format!("  ban hop {m} "),
    ] {
        let found = client.search(&bob.token, query(&q)).await.unwrap();
        assert_eq!(ids(&found), vec![minutes.id.as_str()], "query {q:?}");
        let hit = &found.messages[0];
        assert_eq!(hit.conversation.id, chat);
        assert_eq!(hit.message.body, minutes.body);
    }
    // đ folds to d in both directions.
    for q in [
        format!("dong y voi de xuat {m}"),
        format!("ĐỒNG Ý VỚI ĐỀ XUẤT {m}"),
    ] {
        let found = client.search(&alice.token, query(&q)).await.unwrap();
        assert_eq!(ids(&found), vec![dong.id.as_str()], "query {q:?}");
    }
    // Decomposed (NFD) input finds the composed text.
    let nfd = format!("bie\u{302}n ba\u{309}n ho\u{323}p {m}");
    let found = client.search(&bob.token, query(&nfd)).await.unwrap();
    assert_eq!(ids(&found), vec![minutes.id.as_str()]);
}

async fn ranking_and_paging_flow(client: &dyn V1Client) {
    let alice = sign_in(client, "alice", "Alice").await;
    let bob = sign_in(client, "bob", "Bob").await;
    let chat = direct(client, &alice, &bob).await;
    let m = marker();
    let mut sent = Vec::new();
    for n in 0..3 {
        sent.push(
            say(
                client,
                &alice.token,
                &chat,
                &format!("họp nhóm {m} lần {n}"),
            )
            .await,
        );
    }
    let found = client.search(&bob.token, query(&m)).await.unwrap();
    // Equal similarity: newest first.
    let expected: Vec<_> = sent.iter().rev().map(|msg| msg.id.as_str()).collect();
    assert_eq!(ids(&found), expected);

    let page = client
        .search(
            &bob.token,
            SearchQuery {
                limit: Some(2),
                before: Some(1),
                ..query(&m)
            },
        )
        .await
        .unwrap();
    assert_eq!(ids(&page), expected[1..].to_vec());
    // A chat filter and a kind filter narrow the groups.
    let only_people = client
        .search(
            &bob.token,
            SearchQuery {
                kind: Some(SearchKind::People),
                ..query(&m)
            },
        )
        .await
        .unwrap();
    assert!(only_people.messages.is_empty() && only_people.files.is_empty());
}

async fn membership_flow(client: &dyn V1Client) {
    let alice = sign_in(client, "alice", "Alice").await;
    let bob = sign_in(client, "bob", "Bob").await;
    let carol = sign_in(client, "carol", "Carol").await;
    let m = marker();
    let chat = client
        .create_conversation(
            &alice.token,
            CreateConversation {
                kind: ConversationKind::Group,
                member_ids: vec![bob.user.id.clone(), carol.user.id.clone()],
                title: Some("Nhóm".into()),
            },
        )
        .await
        .unwrap()
        .summary
        .id;
    let secret = say(client, &alice.token, &chat, &format!("Tài liệu nội bộ {m}")).await;
    let other = direct(client, &alice, &bob).await;
    let elsewhere = say(client, &alice.token, &other, &format!("Tài liệu khác {m}")).await;

    // Carol is in the group only.
    let found = client.search(&carol.token, query(&m)).await.unwrap();
    assert_eq!(ids(&found), vec![secret.id.as_str()]);
    // conversation_id narrows to one chat; one the caller is not in is not found.
    let scoped = client
        .search(
            &bob.token,
            SearchQuery {
                conversation_id: Some(other.clone()),
                ..query(&m)
            },
        )
        .await
        .unwrap();
    assert_eq!(ids(&scoped), vec![elsewhere.id.as_str()]);
    let err = client
        .search(
            &carol.token,
            SearchQuery {
                conversation_id: Some(other),
                ..query(&m)
            },
        )
        .await
        .unwrap_err();
    assert_eq!(err.code, codes::CONVERSATION_NOT_FOUND);

    // After leaving, the chat's messages disappear from results.
    client
        .remove_member(&carol.token, &chat, "me")
        .await
        .unwrap();
    let found = client.search(&carol.token, query(&m)).await.unwrap();
    assert!(found.messages.is_empty());
    // A deleted message is not found either.
    client
        .delete_message(&alice.token, &secret.id)
        .await
        .unwrap();
    let found = client.search(&bob.token, query(&m)).await.unwrap();
    assert_eq!(ids(&found), vec![elsewhere.id.as_str()]);
}

async fn people_flow(client: &dyn V1Client) {
    let m = marker();
    let alice = sign_in(client, "alice", "Alice").await;
    let duc = sign_in(client, "duc", &format!("Đặng Đức {m}")).await;
    let found = client
        .search(&alice.token, query(&format!("dang duc {m}")))
        .await
        .unwrap();
    assert_eq!(found.people.len(), 1);
    assert_eq!(found.people[0].id, duc.user.id);
    assert!(found.messages.is_empty() && found.files.is_empty());
    let by_email = client.search(&alice.token, query("duc-")).await.unwrap();
    assert!(by_email.people.iter().any(|u| u.id == duc.user.id));
}

async fn validation_flow(client: &dyn V1Client) {
    let alice = sign_in(client, "alice", "Alice").await;
    for q in ["", " ", "a", " a ", "\u{1}\u{0}"] {
        let err = client.search(&alice.token, query(q)).await.unwrap_err();
        assert_eq!(err.code, codes::INVALID_REQUEST, "query {q:?}");
    }
    // LIKE wildcards are plain characters.
    let found = client.search(&alice.token, query("%%")).await.unwrap();
    assert!(found.messages.is_empty());
    let err = client.search("bad-token", query("họp")).await.unwrap_err();
    assert_eq!(err.code, codes::INVALID_TOKEN);
}

fn http() -> HttpV1Client {
    let url = std::env::var("VIETMEET_API_URL").unwrap_or_else(|_| "http://127.0.0.1:18080".into());
    HttpV1Client::new(&url).unwrap()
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

both!(folding_flow, folding_fake, folding_api);
both!(ranking_and_paging_flow, ranking_fake, ranking_api);
both!(membership_flow, membership_fake, membership_api);
both!(people_flow, people_fake, people_api);
both!(validation_flow, validation_fake, validation_api);

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn like_wildcards_do_not_match_everything() {
    let client = http();
    let alice = sign_in(&client, "alice", "Alice").await;
    let bob = sign_in(&client, "bob", "Bob").await;
    let chat = direct(&client, &alice, &bob).await;
    let m = marker();
    say(
        &client,
        &alice.token,
        &chat,
        &format!("giảm 50 phần trăm {m}"),
    )
    .await;
    let found = client
        .search(&bob.token, query(&format!("50%{m}")))
        .await
        .unwrap();
    assert!(found.messages.is_empty());
    let found = client.search(&bob.token, query("_iảm 50")).await.unwrap();
    assert!(found.messages.is_empty());
}

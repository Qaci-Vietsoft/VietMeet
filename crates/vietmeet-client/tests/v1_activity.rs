//! M5 API tests (design.md §3.6): Activity feed, filters, read state and socket events.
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

struct Group {
    id: String,
    ha: Session,
    linh: Session,
    duc: Session,
}

/// Hà, Linh and Đức in one group chat.
async fn group(client: &dyn V1Client) -> Group {
    let ha = sign_in(client, "ha", "Hà").await;
    let linh = sign_in(client, "linh", "Linh").await;
    let duc = sign_in(client, "duc", "Đức").await;
    let id = client
        .create_conversation(
            &ha.token,
            CreateConversation {
                kind: ConversationKind::Group,
                member_ids: vec![linh.user.id.clone(), duc.user.id.clone()],
                title: Some("Dự án".into()),
            },
        )
        .await
        .unwrap()
        .summary
        .id;
    Group { id, ha, linh, duc }
}

fn text(body: &str) -> SendMessage {
    SendMessage::new(format!("c-{}", run_id()), body)
}

async fn say(client: &dyn V1Client, g: &Group, token: &str, request: SendMessage) -> Message {
    client.send_message(token, &g.id, request).await.unwrap()
}

async fn feed(client: &dyn V1Client, token: &str, filter: ActivityFilter) -> Vec<ActivityItem> {
    client
        .activity(
            token,
            ActivityQuery {
                filter: Some(filter),
                ..ActivityQuery::default()
            },
        )
        .await
        .unwrap()
}

async fn count(client: &dyn V1Client, token: &str) -> u64 {
    client.activity_unread_count(token).await.unwrap().count
}

async fn next_activity(socket: &mut V1Socket) -> ServerEvent {
    timeout(Duration::from_secs(5), async {
        loop {
            let event = socket.recv().await.unwrap().expect("socket closed");
            if matches!(
                event,
                ServerEvent::ActivityCreated { .. } | ServerEvent::ActivityRead { .. }
            ) {
                return event;
            }
        }
    })
    .await
    .expect("no activity event")
}

async fn mention_flow(client: &dyn V1Client) {
    let g = group(client).await;
    let mut socket = client.socket(&g.linh.token).await.unwrap();
    let mut request = text(&format!("Chào @[Linh]({}) xem giúp nhé", g.linh.user.id));
    request.mentions = vec![g.linh.user.id.clone()];
    let sent = say(client, &g, &g.ha.token, request).await;

    let items = feed(client, &g.linh.token, ActivityFilter::All).await;
    assert_eq!(items.len(), 1);
    let item = &items[0];
    assert_eq!(item.kind, ActivityKind::Mention);
    assert_eq!(item.actor.id, g.ha.user.id);
    assert_eq!(item.conversation_id.as_deref(), Some(g.id.as_str()));
    assert_eq!(item.message_id.as_deref(), Some(sent.id.as_str()));
    assert!(item.preview.starts_with("Chào @[Linh]"));
    assert!(!item.read && item.emoji.is_none());
    assert_eq!(count(client, &g.linh.token).await, 1);
    match next_activity(&mut socket).await {
        ServerEvent::ActivityCreated { item: pushed } => assert_eq!(*pushed, *item),
        other => panic!("unexpected {other:?}"),
    }
    // Nobody else gets one, and mentioning yourself creates none.
    assert!(
        feed(client, &g.duc.token, ActivityFilter::All)
            .await
            .is_empty()
    );
    assert!(
        feed(client, &g.ha.token, ActivityFilter::All)
            .await
            .is_empty()
    );
    let mut own = text("tự nhắc mình");
    own.mentions = vec![g.ha.user.id.clone()];
    say(client, &g, &g.ha.token, own).await;
    assert_eq!(count(client, &g.ha.token).await, 0);
    // A mention of someone who is not in the chat is dropped and notifies nobody.
    let outsider = sign_in(client, "out", "Ngoài").await;
    let mut stray = text("nhắc người ngoài");
    stray.mentions = vec![outsider.user.id.clone()];
    say(client, &g, &g.ha.token, stray).await;
    assert_eq!(count(client, &outsider.token).await, 0);
}

async fn reply_flow(client: &dyn V1Client) {
    let g = group(client).await;
    let original = say(client, &g, &g.linh.token, text("Báo cáo tuần này")).await;
    let mut reply = text("Đã xem, cảm ơn");
    reply.reply_to_id = Some(original.id.clone());
    let sent = say(client, &g, &g.ha.token, reply).await;
    let items = feed(client, &g.linh.token, ActivityFilter::Replies).await;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].kind, ActivityKind::Reply);
    assert_eq!(items[0].message_id.as_deref(), Some(sent.id.as_str()));
    assert_eq!(items[0].preview, "Đã xem, cảm ơn");
    // Replying to yourself creates nothing.
    let mut own = text("tự trả lời");
    own.reply_to_id = Some(original.id.clone());
    say(client, &g, &g.linh.token, own).await;
    assert_eq!(count(client, &g.linh.token).await, 1);
    // Reply plus mention of the same person is one item, a mention.
    let mut both = text("vừa trả lời vừa nhắc");
    both.reply_to_id = Some(original.id.clone());
    both.mentions = vec![g.linh.user.id.clone()];
    say(client, &g, &g.duc.token, both).await;
    assert_eq!(
        feed(client, &g.linh.token, ActivityFilter::Mentions)
            .await
            .len(),
        1
    );
    assert_eq!(
        feed(client, &g.linh.token, ActivityFilter::Replies)
            .await
            .len(),
        1
    );
    assert_eq!(count(client, &g.linh.token).await, 2);
}

async fn reaction_flow(client: &dyn V1Client) {
    let g = group(client).await;
    let original = say(client, &g, &g.linh.token, text("Họp lúc 9 giờ")).await;
    client.react(&g.ha.token, &original.id, "👍").await.unwrap();
    let items = feed(client, &g.linh.token, ActivityFilter::Reactions).await;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].kind, ActivityKind::Reaction);
    assert_eq!(items[0].emoji.as_deref(), Some("👍"));
    assert_eq!(items[0].actor.id, g.ha.user.id);
    assert_eq!(items[0].preview, "Họp lúc 9 giờ");
    // Reacting to your own message, repeating, or taking it back and reacting again adds nothing.
    client
        .react(&g.linh.token, &original.id, "❤️")
        .await
        .unwrap();
    client.react(&g.ha.token, &original.id, "👍").await.unwrap();
    client
        .unreact(&g.ha.token, &original.id, "👍")
        .await
        .unwrap();
    client.react(&g.ha.token, &original.id, "👍").await.unwrap();
    assert_eq!(count(client, &g.linh.token).await, 1);
    // A different emoji or person is a new item.
    client
        .react(&g.duc.token, &original.id, "🎉")
        .await
        .unwrap();
    assert_eq!(
        feed(client, &g.linh.token, ActivityFilter::Reactions)
            .await
            .len(),
        2
    );
    assert!(
        feed(client, &g.linh.token, ActivityFilter::MissedCalls)
            .await
            .is_empty()
    );
    assert!(
        feed(client, &g.linh.token, ActivityFilter::Mentions)
            .await
            .is_empty()
    );
}

async fn read_state_flow(client: &dyn V1Client) {
    let g = group(client).await;
    let mut socket = client.socket(&g.linh.token).await.unwrap();
    let mut mention = text("một");
    mention.mentions = vec![g.linh.user.id.clone()];
    for n in 0..3 {
        let mut m = mention.clone();
        m.client_id = format!("c-{}-{n}", run_id());
        m.body = format!("nhắc {n}");
        say(client, &g, &g.ha.token, m).await;
        next_activity(&mut socket).await;
    }
    assert_eq!(count(client, &g.linh.token).await, 3);
    let items = feed(client, &g.linh.token, ActivityFilter::All).await;
    assert_eq!(items.len(), 3);
    assert_eq!(items[0].preview, "nhắc 2", "newest first");

    client
        .mark_activity_read(&g.linh.token, &items[0].id)
        .await
        .unwrap();
    assert_eq!(count(client, &g.linh.token).await, 2);
    match next_activity(&mut socket).await {
        ServerEvent::ActivityRead { ids, all } => {
            assert_eq!(ids, vec![items[0].id.clone()]);
            assert!(!all);
        }
        other => panic!("unexpected {other:?}"),
    }
    // Idempotent, and another user's item is not found.
    client
        .mark_activity_read(&g.linh.token, &items[0].id)
        .await
        .unwrap();
    let err = client
        .mark_activity_read(&g.duc.token, &items[1].id)
        .await
        .unwrap_err();
    assert_eq!(err.code, codes::NOT_FOUND);
    let err = client
        .mark_activity_read(&g.linh.token, "not-an-id")
        .await
        .unwrap_err();
    assert_eq!(err.code, codes::NOT_FOUND);
    assert_eq!(
        feed(client, &g.linh.token, ActivityFilter::Unread)
            .await
            .len(),
        2
    );
    assert!(feed(client, &g.linh.token, ActivityFilter::All).await[0].read);

    client.mark_all_activity_read(&g.linh.token).await.unwrap();
    assert_eq!(count(client, &g.linh.token).await, 0);
    assert!(
        feed(client, &g.linh.token, ActivityFilter::Unread)
            .await
            .is_empty()
    );
    assert_eq!(
        feed(client, &g.linh.token, ActivityFilter::All).await.len(),
        3
    );
    match next_activity(&mut socket).await {
        ServerEvent::ActivityRead { ids, all } => assert!(ids.is_empty() && all),
        other => panic!("unexpected {other:?}"),
    }
}

async fn paging_flow(client: &dyn V1Client) {
    let g = group(client).await;
    let mut ids = Vec::new();
    for n in 0..5 {
        let mut m = text(&format!("nhắc {n}"));
        m.mentions = vec![g.linh.user.id.clone()];
        ids.push(say(client, &g, &g.ha.token, m).await.id);
    }
    let first = client
        .activity(
            &g.linh.token,
            ActivityQuery {
                limit: Some(2),
                ..ActivityQuery::default()
            },
        )
        .await
        .unwrap();
    let rest = client
        .activity(
            &g.linh.token,
            ActivityQuery {
                before: Some(first[1].id.clone()),
                limit: Some(10),
                ..ActivityQuery::default()
            },
        )
        .await
        .unwrap();
    let seen: Vec<_> = first
        .iter()
        .chain(&rest)
        .map(|i| i.message_id.clone().unwrap())
        .collect();
    let expected: Vec<_> = ids.iter().rev().cloned().collect();
    assert_eq!(seen, expected);
    let err = client
        .activity(
            &g.linh.token,
            ActivityQuery {
                before: Some("zzz".into()),
                ..ActivityQuery::default()
            },
        )
        .await
        .unwrap_err();
    assert_eq!(err.code, codes::INVALID_REQUEST);
    // Someone else's item id is not a valid cursor.
    let err = client
        .activity(
            &g.duc.token,
            ActivityQuery {
                before: Some(first[0].id.clone()),
                ..ActivityQuery::default()
            },
        )
        .await
        .unwrap_err();
    assert_eq!(err.code, codes::INVALID_REQUEST);
}

async fn source_changes_flow(client: &dyn V1Client) {
    let g = group(client).await;
    let mut m = text("bản nháp đầu");
    m.mentions = vec![g.linh.user.id.clone()];
    let sent = say(client, &g, &g.ha.token, m).await;
    client
        .edit_message(
            &g.ha.token,
            &sent.id,
            EditMessage {
                body: "bản sửa".into(),
            },
        )
        .await
        .unwrap();
    assert_eq!(
        feed(client, &g.linh.token, ActivityFilter::All).await[0].preview,
        "bản sửa"
    );
    // Deleting the source keeps the item but not the text.
    client.delete_message(&g.ha.token, &sent.id).await.unwrap();
    let items = feed(client, &g.linh.token, ActivityFilter::All).await;
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].preview, "");
    assert_eq!(items[0].message_id.as_deref(), Some(sent.id.as_str()));
    assert_eq!(count(client, &g.linh.token).await, 1);

    // After leaving the chat the item stays but shows no text.
    let mut m = text("tin còn lại");
    m.mentions = vec![g.linh.user.id.clone()];
    say(client, &g, &g.ha.token, m).await;
    assert_eq!(
        feed(client, &g.linh.token, ActivityFilter::All).await[0].preview,
        "tin còn lại"
    );
    client
        .remove_member(&g.linh.token, &g.id, "me")
        .await
        .unwrap();
    let items = feed(client, &g.linh.token, ActivityFilter::All).await;
    assert_eq!(items.len(), 2);
    assert!(items.iter().all(|item| item.preview.is_empty()));
}

async fn auth_flow(client: &dyn V1Client) {
    let err = client
        .activity("bad-token", ActivityQuery::default())
        .await
        .unwrap_err();
    assert_eq!(err.code, codes::INVALID_TOKEN);
    let err = client.activity_unread_count("bad-token").await.unwrap_err();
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

both!(mention_flow, mention_fake, mention_api);
both!(reply_flow, reply_fake, reply_api);
both!(reaction_flow, reaction_fake, reaction_api);
both!(read_state_flow, read_state_fake, read_state_api);
both!(paging_flow, paging_fake, paging_api);
both!(source_changes_flow, source_changes_fake, source_changes_api);
both!(auth_flow, auth_fake, auth_api);

//! Desktop M2–M4 scenarios exercised through the desktop crate's public API.

use desktop::{
    local_store::LocalStore,
    markdown::{self, Block, Span},
    sync::{ChatStore, ConversationState, SyncSession},
};
use std::path::PathBuf;
use vietmeet_client::v1::{Conversation, ConversationKind, FakeV1Client, User};

fn temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "desktop-scenario-{label}-{}-{}",
        std::process::id(),
        uuid::Uuid::new_v4()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn blocks_text(blocks: &[Block]) -> String {
    let mut text = String::new();
    for block in blocks {
        let spans = match block {
            Block::Paragraph(s) | Block::BlockQuote(s) => s,
            Block::Heading { spans, .. } => spans,
            _ => continue,
        };
        for span in spans {
            match span {
                Span::Text { text: value, .. }
                | Span::Link { label: value, .. }
                | Span::Mention { label: value, .. } => text.push_str(value),
                Span::LineBreak => text.push('\n'),
            }
        }
    }
    text
}

fn sample_user(id: &str) -> User {
    User {
        id: id.into(),
        display_name: id.into(),
        email: format!("{id}@example.test"),
        is_admin: false,
    }
}

fn sample_conversation(id: &str, me: &User, other: &User) -> Conversation {
    Conversation {
        summary: vietmeet_client::v1::ConversationSummary {
            id: id.into(),
            kind: ConversationKind::Direct,
            title: None,
            member_count: 2,
            last_seq: 0,
            read_seq: 0,
            last_message: None,
            muted: false,
        },
        members: vec![me.clone(), other.clone()],
    }
}

fn fixture_message(
    id: &str,
    conversation_id: &str,
    body: &str,
    author: &User,
) -> vietmeet_client::v1::Message {
    vietmeet_client::v1::Message {
        id: id.into(),
        conversation_id: conversation_id.into(),
        seq: 1,
        author: vietmeet_client::v1::UserRef {
            id: author.id.clone(),
            display_name: author.display_name.clone(),
        },
        client_id: format!("client-{id}"),
        body: body.into(),
        reply_to: None,
        thread_root_id: None,
        mentions: vec![],
        reactions: vec![],
        pinned: false,
        attachments: vec![],
        announcement_headline: None,
        replies_locked: false,
        edited_at: None,
        deleted: false,
        created_at: "2026-12-17T00:00:00Z".into(),
    }
}

#[test]
fn formatted_message() {
    let parsed = markdown::parse_markdown("**Hạn chót** thứ Sáu\n\n```rust\nlet x = 1;\n```", &[]);
    let bold = parsed.blocks.iter().find_map(|b| match b { Block::Paragraph(s) => Some(s.iter().any(|span| matches!(span, Span::Text { text, style } if text == "Hạn chót" && style.bold))), _ => None }).unwrap_or(false);
    assert!(bold, "Formatted message: Hạn chót must render in bold");
    assert!(
        parsed
            .blocks
            .iter()
            .any(|b| matches!(b, Block::CodeBlock { code, .. } if code.contains("let x = 1;"))),
        "Formatted message: fenced code must render as a code block"
    );
}

#[test]
fn raw_html_is_not_rendered() {
    let parsed = markdown::parse_markdown("<b>x</b> [click](javascript:alert(1))", &[]);
    let text = blocks_text(&parsed.blocks);
    assert!(
        text.contains("<b>x</b>"),
        "Raw HTML is not rendered: HTML must remain literal text; got {text:?}"
    );
    assert!(
        parsed
            .blocks
            .iter()
            .flat_map(|b| match b {
                Block::Paragraph(s) => s.as_slice(),
                _ => &[],
            })
            .all(|s| !matches!(s, Span::Link { url, .. } if url.starts_with("javascript:"))),
        "Raw HTML is not rendered: javascript: destinations must not become clickable links"
    );
    assert!(
        text.contains("click") || text.contains("javascript:"),
        "Raw HTML is not rendered: unsafe link content must remain visible as text"
    );
}

#[test]
fn view_previous_versions() {
    let dir = temp_dir("versions");
    let store = LocalStore::open(&dir, "account").unwrap();
    store.record_message_version("m1", "Bản gốc", "2026-12-17T00:00:00Z");
    store.record_message_version("m1", "Bản sửa lần một", "2026-12-17T00:01:00Z");
    let versions = store.list_message_versions("m1");
    assert_eq!(
        versions.iter().map(|v| v.body.as_str()).collect::<Vec<_>>(),
        ["Bản sửa lần một", "Bản gốc"],
        "View previous versions: versions must be newest first"
    );
    assert_eq!(
        versions[0].recorded_at, "2026-12-17T00:01:00Z",
        "View previous versions: versions must retain edit timestamps"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn version_history_after_delete() {
    let dir = temp_dir("version-delete");
    let store = LocalStore::open(&dir, "account").unwrap();
    store.record_message_version("m1", "Bản cũ", "2026-12-17T00:00:00Z");
    store.delete_message_versions("m1");
    assert!(
        store.list_message_versions("m1").is_empty(),
        "Version history after delete: deleted messages must have no stored versions"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn restart_with_a_draft() {
    let dir = temp_dir("draft-restart");
    LocalStore::open(&dir, "account")
        .unwrap()
        .save_draft("chat-1", "Nháp chưa gửi");
    let reopened = LocalStore::open(&dir, "account").unwrap();
    assert_eq!(
        reopened.load_draft("chat-1").as_deref(),
        Some("Nháp chưa gửi"),
        "Restart with a draft: unsent draft must be restored after reopening the account store"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn draft_cleared_on_send() {
    let dir = temp_dir("draft-clear");
    let store = LocalStore::open(&dir, "account").unwrap();
    store.save_draft("chat-1", "Gửi nội dung này");
    store.save_draft("chat-1", "");
    let reopened = LocalStore::open(&dir, "account").unwrap();
    assert!(
        reopened.load_draft("chat-1").is_none(),
        "Draft cleared on send: sent draft must not return after restart"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn open_the_app_without_network() {
    let dir = temp_dir("offline-cache");
    let me = sample_user("an");
    let mut snapshot = ChatStore::new(me.clone());
    let mut conv = ConversationState::from_summary(
        sample_conversation("chat-1", &me, &sample_user("linh")).summary,
    );
    conv.messages
        .push(fixture_message("m1", "chat-1", "Nội dung đã đồng bộ", &me));
    conv.cursor = 1;
    snapshot.conversations.insert("chat-1".into(), conv.clone());
    snapshot.order.push("chat-1".into());
    let store = LocalStore::open(&dir, &me.id).unwrap();
    store.upsert_conversation(&conv);
    let mut cached = ChatStore::new(me);
    store.load_into_chat_store(&mut cached);
    assert_eq!(
        cached.conversations["chat-1"].messages[0].body, "Nội dung đã đồng bộ",
        "Open the app without network: cached messages must load from local storage"
    );
    assert!(!snapshot.conversations.is_empty());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn another_account_on_the_same_machine() {
    let dir = temp_dir("account-isolation");
    let a = sample_user("account-a");
    let mut conv = ConversationState::from_summary(
        sample_conversation("chat-a", &a, &sample_user("peer")).summary,
    );
    conv.messages
        .push(fixture_message("m-a", "chat-a", "Riêng của A", &a));
    LocalStore::open(&dir, &a.id)
        .unwrap()
        .upsert_conversation(&conv);
    let mut b = ChatStore::new(sample_user("account-b"));
    LocalStore::open(&dir, &b.me.id)
        .unwrap()
        .load_into_chat_store(&mut b);
    assert!(
        b.conversations.is_empty(),
        "Another account on the same machine: account B must not load account A's cached conversations"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn two_messages_sent_offline() {
    let dir = temp_dir("outbox-order");
    let store = LocalStore::open(&dir, "account").unwrap();
    store
        .enqueue_outbox(
            "chat-1",
            &vietmeet_client::v1::SendMessage::new("one", "Một"),
        )
        .unwrap();
    store
        .enqueue_outbox(
            "chat-1",
            &vietmeet_client::v1::SendMessage::new("two", "Hai"),
        )
        .unwrap();
    let queued = store.list_pending_outbox();
    assert_eq!(
        queued
            .iter()
            .map(|m| m.request.body.as_str())
            .collect::<Vec<_>>(),
        ["Một", "Hai"],
        "Two messages sent offline: pending sends must be kept in FIFO order"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn queued_message_rejected() {
    let dir = temp_dir("outbox-rejected");
    let store = LocalStore::open(&dir, "account").unwrap();
    store
        .enqueue_outbox(
            "chat-1",
            &vietmeet_client::v1::SendMessage::new("one", "Bị từ chối"),
        )
        .unwrap();
    store
        .enqueue_outbox(
            "chat-1",
            &vietmeet_client::v1::SendMessage::new("two", "Vẫn gửi sau"),
        )
        .unwrap();
    store.mark_outbox_failed("one", "forbidden");
    let waiting = store.list_pending_outbox();
    assert_eq!(
        waiting.len(),
        1,
        "Queued message rejected: later queued messages must remain eligible after a rejection"
    );
    assert_eq!(
        waiting[0].request.body, "Vẫn gửi sau",
        "Queued message rejected: rejected message must be separated from later pending sends"
    );
    store.mark_outbox_pending("one");
    assert!(
        store
            .list_pending_outbox()
            .iter()
            .any(|row| row.client_id == "one"),
        "Queued message rejected: failed message must remain available for retry"
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn search_offline() {
    let dir = temp_dir("search-offline");
    let store = LocalStore::open(&dir, "account").unwrap();
    store.upsert_message(&fixture_message(
        "m1",
        "chat-1",
        "Lịch họp dự án Sen",
        &sample_user("an"),
    ));
    let hits = store.search_messages("hop du an", 20);
    assert_eq!(
        hits.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(),
        ["m1"],
        "Search offline: cached 'họp dự án' message must match the unaccented query"
    );
    let _ = std::fs::remove_dir_all(dir);
}

//! Desktop-only scenario tests for M2–M4.
//!
//! These tests compile against `vietmeet-desktop` and currently fail with
//! `todo!()` because the Frontend M2–M4 public API (Markdown renderer,
//! local version history, drafts store, offline cache/outbox, offline search,
//! and `FakeV1Client`) has not landed yet.

/// Requirement: Markdown formatting
/// Scenario: Formatted message
#[test]
fn formatted_message() {
    todo!(
        "requires Frontend M2 Markdown renderer: send `**Hạn chót** thứ Sáu` + code block and assert bold + monospace output"
    );
}

/// Requirement: Markdown formatting
/// Scenario: Raw HTML is not rendered
#[test]
fn raw_html_is_not_rendered() {
    todo!(
        "requires Frontend M2 Markdown renderer: render `<b>x</b>` and `javascript:` link and assert HTML is literal text and link is not clickable"
    );
}

/// Requirement: Local version history of edited messages
/// Scenario: View previous versions
#[test]
fn view_previous_versions() {
    todo!(
        "requires Frontend M3 version history store + FakeV1Client: edit message twice while syncing, open version history, assert 3 texts newest-first with timestamps"
    );
}

/// Requirement: Local version history of edited messages
/// Scenario: Version history after delete
#[test]
fn version_history_after_delete() {
    todo!(
        "requires Frontend M3 version history store + FakeV1Client: delete message with local versions, assert stored versions are removed"
    );
}

/// Requirement: Drafts
/// Scenario: Restart with a draft
#[test]
fn restart_with_a_draft() {
    todo!(
        "requires Frontend M3 drafts store: type draft without sending, recreate desktop state, open chat, assert draft text is in composer"
    );
}

/// Requirement: Drafts
/// Scenario: Draft cleared on send
#[test]
fn draft_cleared_on_send() {
    todo!(
        "requires Frontend M3 drafts store + FakeV1Client: send draft, recreate desktop state, assert composer is empty"
    );
}

/// Requirement: Read chats offline
/// Scenario: Open the app without network
#[test]
fn open_the_app_without_network() {
    todo!(
        "requires Frontend M3 offline store + FakeV1Client: sync chats, disconnect network, reopen desktop state, assert cached chats/messages and offline notice"
    );
}

/// Requirement: Read chats offline
/// Scenario: Another account on the same machine
#[test]
fn another_account_on_the_same_machine() {
    todo!(
        "requires Frontend M3 offline store + FakeV1Client: account A caches chats, account B signs in on same machine, assert B sees none of A's cached data"
    );
}

/// Requirement: Send while offline
/// Scenario: Two messages sent offline
#[test]
fn two_messages_sent_offline() {
    todo!(
        "requires Frontend M3 offline outbox + FakeV1Client: send 'Một' then 'Hai' offline, assert both pending, reconnect and assert delivered once each in order"
    );
}

/// Requirement: Send while offline
/// Scenario: Queued message rejected
#[test]
fn queued_message_rejected() {
    todo!(
        "requires Frontend M3 offline outbox + FakeV1Client: queue message offline, server rejects with 403/404 on reconnect, assert marked failed with retry/delete and later queued messages still send"
    );
}

/// Requirement: Vietnamese unaccented search
/// Scenario: Search offline
#[test]
fn search_offline() {
    todo!(
        "requires Frontend M4 offline search: go offline, search `hop du an`, assert cached 'họp dự án' messages returned with device-only note"
    );
}

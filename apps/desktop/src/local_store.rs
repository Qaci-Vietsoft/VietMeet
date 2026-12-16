//! Per-account SQLite local store (`rusqlite`, bundled) at
//! `<data dir>/<account id hash>/cache.db` (design.md §1.6, §3.4).
//!
//! Stores conversations, messages, sync cursors, drafts, the offline outbox,
//! and local message version history. Only the desktop reads it; it is never uploaded.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use chrono::Utc;
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};
use vietmeet_client::v1::{ConversationSummary, Message, SendMessage, User};

use crate::sync::{ChatStore, ConversationState, PendingMessage, PendingState, send_error_text};

/// One previous body of an edited message, stored locally on the device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageVersion {
    pub id: i64,
    pub message_id: String,
    pub body: String,
    pub recorded_at: String,
}

/// One row of the persistent `outbox` table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboxRow {
    pub local_id: i64,
    pub conversation_id: String,
    pub client_id: String,
    pub request: SendMessage,
    pub state: String,
    pub error: Option<String>,
}

/// Thread-safe handle to one account's `cache.db`.
#[derive(Clone)]
pub struct LocalStore {
    path: PathBuf,
    conn: Arc<Mutex<Connection>>,
}

impl std::fmt::Debug for LocalStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalStore")
            .field("path", &self.path)
            .finish()
    }
}

/// Lowercase SHA-256 hex digest of `account_id`, used as the per-account folder name.
pub fn account_id_hash(account_id: &str) -> String {
    let digest = Sha256::digest(account_id.as_bytes());
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

/// Compute `<data dir>/<account id hash>/cache.db` per design.md §1.6.
pub fn db_path(data_dir: &Path, account_id: &str) -> PathBuf {
    data_dir.join(account_id_hash(account_id)).join("cache.db")
}

impl LocalStore {
    /// Open (or create) the per-account SQLite database and initialize schema.
    pub fn open(data_dir: &Path, account_id: &str) -> rusqlite::Result<Self> {
        let path = db_path(data_dir, account_id);
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let conn = Connection::open(&path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS conversations (
                id TEXT PRIMARY KEY,
                summary_json TEXT NOT NULL,
                members_json TEXT NOT NULL,
                cursor INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS messages (
                id TEXT PRIMARY KEY,
                conversation_id TEXT NOT NULL,
                seq INTEGER NOT NULL,
                message_json TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_messages_conv_seq
                ON messages (conversation_id, seq);
            CREATE TABLE IF NOT EXISTS outbox (
                local_id INTEGER PRIMARY KEY AUTOINCREMENT,
                conversation_id TEXT NOT NULL,
                client_id TEXT NOT NULL UNIQUE,
                request_json TEXT NOT NULL,
                state TEXT NOT NULL DEFAULT 'pending',
                error TEXT
            );
            CREATE TABLE IF NOT EXISTS drafts (
                conversation_id TEXT PRIMARY KEY,
                body TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS message_versions (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                message_id TEXT NOT NULL,
                body TEXT NOT NULL,
                recorded_at TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS note_versions (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                channel_id TEXT NOT NULL,
                version INTEGER NOT NULL,
                body TEXT NOT NULL,
                recorded_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_note_versions_channel
                ON note_versions (channel_id, id DESC);
            CREATE INDEX IF NOT EXISTS idx_message_versions_msg
                ON message_versions (message_id, id DESC);
            CREATE VIRTUAL TABLE IF NOT EXISTS message_fts USING fts5(
                body,
                message_id UNINDEXED,
                conversation_id UNINDEXED,
                tokenize = 'unicode61 remove_diacritics 2'
            );",
        )?;
        let store = Self {
            path,
            conn: Arc::new(Mutex::new(conn)),
        };
        store.backfill_search_index();
        Ok(store)
    }

    /// Index messages cached before the FTS table existed (runs only when the index is empty).
    fn backfill_search_index(&self) {
        let conn = self.conn.lock().unwrap();
        let indexed: i64 = conn
            .query_row("SELECT count(*) FROM message_fts", [], |r| r.get(0))
            .unwrap_or(0);
        if indexed > 0 {
            return;
        }
        let rows: Vec<String> = conn
            .prepare("SELECT message_json FROM messages")
            .and_then(|mut stmt| {
                stmt.query_map([], |r| r.get::<_, String>(0))
                    .map(|rows| rows.flatten().collect())
            })
            .unwrap_or_default();
        for json in rows {
            if let Ok(msg) = serde_json::from_str::<Message>(&json) {
                index_message(&conn, &msg);
            }
        }
    }

    /// Search cached messages on this device. Every word of `query` must match, ignoring case,
    /// diacritics and `đ`; newest first.
    pub fn search_messages(&self, query: &str, limit: usize) -> Vec<Message> {
        let Some(expr) = crate::search::fts_query(query) else {
            return Vec::new();
        };
        let conn = self.conn.lock().unwrap();
        let Ok(mut stmt) = conn.prepare(
            "SELECT m.message_json FROM message_fts
             JOIN messages m ON m.id = message_fts.message_id
             WHERE message_fts MATCH ?1
             ORDER BY json_extract(m.message_json, '$.created_at') DESC, m.seq DESC
             LIMIT ?2",
        ) else {
            return Vec::new();
        };
        stmt.query_map(params![expr, limit as i64], |r| r.get::<_, String>(0))
            .map(|rows| {
                rows.flatten()
                    .filter_map(|json| serde_json::from_str(&json).ok())
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Hydrate an in-memory [`ChatStore`] with all cached conversations, messages,
    /// cursors, and outbox rows for this account.
    pub fn load_into_chat_store(&self, store: &mut ChatStore) {
        let conn = self.conn.lock().unwrap();

        // 1. Conversations + cursors + members.
        if let Ok(mut stmt) =
            conn.prepare("SELECT id, summary_json, members_json, cursor FROM conversations")
            && let Ok(rows) = stmt.query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)?,
                ))
            })
        {
            for row in rows.flatten() {
                let (id, summary_json, members_json, cursor) = row;
                let Ok(summary) = serde_json::from_str::<ConversationSummary>(&summary_json) else {
                    continue;
                };
                let members: Vec<User> = serde_json::from_str(&members_json).unwrap_or_default();
                store.conversations.insert(
                    id,
                    ConversationState {
                        summary,
                        members,
                        messages: Vec::new(),
                        cursor: cursor.max(0) as u64,
                        pending: Vec::new(),
                    },
                );
            }
        }

        // 2. Cached messages ordered by seq ASC.
        if let Ok(mut stmt) = conn.prepare(
            "SELECT conversation_id, message_json FROM messages ORDER BY conversation_id, seq ASC",
        ) && let Ok(rows) = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        }) {
            for (conv_id, msg_json) in rows.flatten() {
                if let Some(conv) = store.conversations.get_mut(&conv_id)
                    && let Ok(msg) = serde_json::from_str::<Message>(&msg_json)
                {
                    conv.messages.push(msg);
                }
            }
        }

        // 3. Outbox rows in FIFO (`local_id ASC`) order.
        if let Ok(mut stmt) = conn.prepare(
            "SELECT conversation_id, client_id, request_json, state, error
             FROM outbox ORDER BY local_id ASC",
        ) && let Ok(rows) = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, Option<String>>(4)?,
            ))
        }) {
            for (conv_id, client_id, req_json, state, error) in rows.flatten() {
                let Ok(req) = serde_json::from_str::<SendMessage>(&req_json) else {
                    continue;
                };
                if let Some(conv) = store.conversations.get_mut(&conv_id) {
                    let pending_state = if state == "failed" {
                        let code = error.unwrap_or_else(|| "internal_error".into());
                        let reason = send_error_text(&code);
                        PendingState::Failed { code, reason }
                    } else {
                        PendingState::Pending
                    };
                    conv.pending.push(PendingMessage {
                        client_id,
                        body: req.body,
                        reply_to_id: req.reply_to_id,
                        mentions: req.mentions,
                        state: pending_state,
                    });
                }
            }
        }

        store.rebuild_order();
    }

    pub fn upsert_conversation(&self, conv: &ConversationState) {
        let Ok(summary_json) = serde_json::to_string(&conv.summary) else {
            return;
        };
        let Ok(members_json) = serde_json::to_string(&conv.members) else {
            return;
        };
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute(
            "INSERT INTO conversations (id, summary_json, members_json, cursor)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET
                 summary_json = excluded.summary_json,
                 members_json = excluded.members_json,
                 cursor = MAX(conversations.cursor, excluded.cursor)",
            params![
                conv.summary.id,
                summary_json,
                members_json,
                conv.cursor as i64
            ],
        );
    }

    pub fn delete_conversation(&self, conversation_id: &str) {
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute("DELETE FROM conversations WHERE id = ?1", [conversation_id]);
        let _ = conn.execute(
            "DELETE FROM messages WHERE conversation_id = ?1",
            [conversation_id],
        );
        let _ = conn.execute(
            "DELETE FROM drafts WHERE conversation_id = ?1",
            [conversation_id],
        );
        let _ = conn.execute(
            "DELETE FROM message_fts WHERE conversation_id = ?1",
            [conversation_id],
        );
    }

    pub fn upsert_message(&self, msg: &Message) {
        let Ok(msg_json) = serde_json::to_string(msg) else {
            return;
        };
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute(
            "INSERT INTO messages (id, conversation_id, seq, message_json)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET
                 seq = excluded.seq,
                 message_json = excluded.message_json",
            params![msg.id, msg.conversation_id, msg.seq as i64, msg_json],
        );
        index_message(&conn, msg);
    }

    /// Persist a full conversation snapshot (summary, members, cursor, and all messages).
    pub fn persist_conversation_state(&self, conv: &ConversationState) {
        self.upsert_conversation(conv);
        for msg in &conv.messages {
            self.upsert_message(msg);
        }
    }

    // --- Outbox ---

    pub fn enqueue_outbox(
        &self,
        conversation_id: &str,
        request: &SendMessage,
    ) -> rusqlite::Result<i64> {
        let req_json = serde_json::to_string(request).unwrap_or_default();
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT OR IGNORE INTO outbox (conversation_id, client_id, request_json, state, error)
             VALUES (?1, ?2, ?3, 'pending', NULL)",
            params![conversation_id, request.client_id, req_json],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn mark_outbox_failed(&self, client_id: &str, error_code: &str) {
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute(
            "UPDATE outbox SET state = 'failed', error = ?2 WHERE client_id = ?1",
            params![client_id, error_code],
        );
    }

    pub fn mark_outbox_pending(&self, client_id: &str) {
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute(
            "UPDATE outbox SET state = 'pending', error = NULL WHERE client_id = ?1",
            params![client_id],
        );
    }

    pub fn delete_outbox(&self, client_id: &str) {
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute("DELETE FROM outbox WHERE client_id = ?1", [client_id]);
    }

    /// List all `pending` outbox items in strict FIFO (`local_id ASC`) order.
    pub fn list_pending_outbox(&self) -> Vec<OutboxRow> {
        let conn = self.conn.lock().unwrap();
        let Ok(mut stmt) = conn.prepare(
            "SELECT local_id, conversation_id, client_id, request_json, state, error
             FROM outbox
             WHERE state = 'pending'
             ORDER BY local_id ASC",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, Option<String>>(5)?,
            ))
        }) else {
            return Vec::new();
        };
        rows.flatten()
            .filter_map(
                |(local_id, conversation_id, client_id, req_json, state, error)| {
                    let request = serde_json::from_str::<SendMessage>(&req_json).ok()?;
                    Some(OutboxRow {
                        local_id,
                        conversation_id,
                        client_id,
                        request,
                        state,
                        error,
                    })
                },
            )
            .collect()
    }

    // --- Drafts ---

    pub fn save_draft(&self, conversation_id: &str, body: &str) {
        let conn = self.conn.lock().unwrap();
        if body.is_empty() {
            let _ = conn.execute(
                "DELETE FROM drafts WHERE conversation_id = ?1",
                [conversation_id],
            );
        } else {
            let now = Utc::now().to_rfc3339();
            let _ = conn.execute(
                "INSERT INTO drafts (conversation_id, body, updated_at)
                 VALUES (?1, ?2, ?3)
                 ON CONFLICT(conversation_id) DO UPDATE SET
                     body = excluded.body,
                     updated_at = excluded.updated_at",
                params![conversation_id, body, now],
            );
        }
    }

    pub fn load_draft(&self, conversation_id: &str) -> Option<String> {
        let conn = self.conn.lock().unwrap();
        conn.query_row(
            "SELECT body FROM drafts WHERE conversation_id = ?1",
            [conversation_id],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .ok()
        .flatten()
    }

    pub fn load_all_drafts(&self) -> HashMap<String, String> {
        let conn = self.conn.lock().unwrap();
        let mut map = HashMap::new();
        if let Ok(mut stmt) = conn.prepare("SELECT conversation_id, body FROM drafts")
            && let Ok(rows) = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })
        {
            for (k, v) in rows.flatten() {
                map.insert(k, v);
            }
        }
        map
    }

    // --- Local Message Version History ---

    /// Record a previous body of `message_id` before applying an edit.
    pub fn record_message_version(&self, message_id: &str, old_body: &str, recorded_at: &str) {
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute(
            "INSERT INTO message_versions (message_id, body, recorded_at)
             VALUES (?1, ?2, ?3)",
            params![message_id, old_body, recorded_at],
        );
    }

    /// Return stored previous versions of `message_id`, newest first.
    pub fn list_message_versions(&self, message_id: &str) -> Vec<MessageVersion> {
        let conn = self.conn.lock().unwrap();
        let Ok(mut stmt) = conn.prepare(
            "SELECT id, message_id, body, recorded_at
             FROM message_versions
             WHERE message_id = ?1
             ORDER BY id DESC",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map([message_id], |row| {
            Ok(MessageVersion {
                id: row.get(0)?,
                message_id: row.get(1)?,
                body: row.get(2)?,
                recorded_at: row.get(3)?,
            })
        }) else {
            return Vec::new();
        };
        rows.flatten().collect()
    }

    /// Keep a channel note body (the text of `version`) on this device. Saving the same
    /// version twice is a no-op.
    pub fn record_note_version(
        &self,
        channel_id: &str,
        version: u64,
        body: &str,
        recorded_at: &str,
    ) {
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute(
            "INSERT INTO note_versions (channel_id, version, body, recorded_at)
             SELECT ?1, ?2, ?3, ?4
             WHERE NOT EXISTS (
                 SELECT 1 FROM note_versions WHERE channel_id = ?1 AND version = ?2)",
            params![channel_id, version as i64, body, recorded_at],
        );
    }

    /// The note versions this device kept for `channel_id`, newest first:
    /// `(version, body, recorded_at)`.
    pub fn list_note_versions(&self, channel_id: &str) -> Vec<(u64, String, String)> {
        let conn = self.conn.lock().unwrap();
        let Ok(mut stmt) = conn.prepare(
            "SELECT version, body, recorded_at FROM note_versions
             WHERE channel_id = ?1 ORDER BY version DESC",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map([channel_id], |row| {
            Ok((row.get::<_, i64>(0)? as u64, row.get(1)?, row.get(2)?))
        }) else {
            return Vec::new();
        };
        rows.flatten().collect()
    }

    /// Delete all stored local versions of `message_id` (called on `message_deleted`).
    pub fn delete_message_versions(&self, message_id: &str) {
        let conn = self.conn.lock().unwrap();
        let _ = conn.execute(
            "DELETE FROM message_versions WHERE message_id = ?1",
            [message_id],
        );
    }
}

/// Replace the FTS row of `msg`: deleted messages and empty bodies are not indexed.
fn index_message(conn: &Connection, msg: &Message) {
    let _ = conn.execute("DELETE FROM message_fts WHERE message_id = ?1", [&msg.id]);
    if msg.deleted || msg.body.trim().is_empty() {
        return;
    }
    let _ = conn.execute(
        "INSERT INTO message_fts (body, message_id, conversation_id) VALUES (?1, ?2, ?3)",
        params![crate::search::fold(&msg.body), msg.id, msg.conversation_id],
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use vietmeet_client::v1::{ConversationKind, UserRef};

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "vietmeet-store-{name}-{}-{}",
            std::process::id(),
            uuid::Uuid::new_v4()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn note_versions_are_kept_once_per_version() {
        let dir = temp_dir("note-versions");
        let store = LocalStore::open(&dir, "acct").unwrap();
        store.record_note_version("c1", 1, "một", "2026-12-17T01:00:00Z");
        store.record_note_version("c1", 1, "một (lặp)", "2026-12-17T01:00:01Z");
        store.record_note_version("c1", 2, "hai", "2026-12-17T02:00:00Z");
        store.record_note_version("c2", 1, "khác", "2026-12-17T02:00:00Z");
        let versions = store.list_note_versions("c1");
        assert_eq!(versions.len(), 2);
        assert_eq!((versions[0].0, versions[0].1.as_str()), (2, "hai"));
        assert_eq!((versions[1].0, versions[1].1.as_str()), (1, "một"));
        let _ = std::fs::remove_dir_all(dir);
    }

    fn sample_user(id: &str, name: &str) -> User {
        User {
            id: id.into(),
            display_name: name.into(),
            email: format!("{id}@example.test"),
            is_admin: false,
        }
    }

    fn sample_message(id: &str, conv_id: &str, seq: u64, body: &str) -> Message {
        Message {
            id: id.into(),
            conversation_id: conv_id.into(),
            seq,
            client_id: format!("cid-{seq}"),
            author: UserRef {
                id: "u1".into(),
                display_name: "An".into(),
            },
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
            created_at: format!("2026-12-16T09:0{seq}:00Z"),
        }
    }

    #[test]
    fn per_account_isolation_keeps_cached_chats_separate() {
        let dir = temp_dir("isolation");
        let store_a = LocalStore::open(&dir, "account-A").unwrap();
        let conv_a = ConversationState {
            summary: ConversationSummary {
                id: "conv-a".into(),
                kind: ConversationKind::Group,
                title: Some("Bí mật của A".into()),
                member_count: 2,
                last_seq: 1,
                read_seq: 1,
                last_message: None,
                muted: false,
            },
            members: vec![sample_user("account-A", "An")],
            messages: vec![sample_message("m1", "conv-a", 1, "Nội dung riêng của A")],
            cursor: 1,
            pending: vec![],
        };
        store_a.persist_conversation_state(&conv_a);
        store_a.save_draft("conv-a", "Nháp của A");

        // Account B opens its own store in the same data_dir and sees none of A's data.
        let store_b = LocalStore::open(&dir, "account-B").unwrap();
        assert_ne!(store_a.path(), store_b.path());
        let mut chat_b = ChatStore::new(sample_user("account-B", "Bình"));
        store_b.load_into_chat_store(&mut chat_b);
        assert!(chat_b.conversations.is_empty());
        assert!(store_b.load_draft("conv-a").is_none());

        // Reopening account A restores its cached chat, messages, cursor, and draft.
        let store_a2 = LocalStore::open(&dir, "account-A").unwrap();
        let mut chat_a = ChatStore::new(sample_user("account-A", "An"));
        store_a2.load_into_chat_store(&mut chat_a);
        assert_eq!(chat_a.conversations.len(), 1);
        assert_eq!(chat_a.conversations["conv-a"].cursor, 1);
        assert_eq!(
            chat_a.conversations["conv-a"].messages[0].body,
            "Nội dung riêng của A"
        );
        assert_eq!(store_a2.load_draft("conv-a").as_deref(), Some("Nháp của A"));

        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn drafts_persist_and_clear_on_empty() {
        let dir = temp_dir("drafts");
        let store = LocalStore::open(&dir, "u1").unwrap();
        store.save_draft("c1", "Nháp chưa gửi");
        assert_eq!(store.load_draft("c1").as_deref(), Some("Nháp chưa gửi"));
        store.save_draft("c1", "");
        assert_eq!(store.load_draft("c1"), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn outbox_preserves_fifo_order_and_failure_states() {
        let dir = temp_dir("outbox");
        let store = LocalStore::open(&dir, "u1").unwrap();
        store
            .enqueue_outbox("c1", &SendMessage::new("cid-1", "Một"))
            .unwrap();
        store
            .enqueue_outbox("c1", &SendMessage::new("cid-2", "Hai"))
            .unwrap();
        let pending = store.list_pending_outbox();
        assert_eq!(pending.len(), 2);
        assert_eq!(pending[0].request.body, "Một");
        assert_eq!(pending[1].request.body, "Hai");

        store.mark_outbox_failed("cid-1", "forbidden");
        let pending_after = store.list_pending_outbox();
        assert_eq!(pending_after.len(), 1);
        assert_eq!(pending_after[0].request.body, "Hai");

        store.mark_outbox_pending("cid-1");
        assert_eq!(store.list_pending_outbox().len(), 2);

        store.delete_outbox("cid-1");
        store.delete_outbox("cid-2");
        assert!(store.list_pending_outbox().is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn message_versions_list_newest_first_and_delete_on_remove() {
        let dir = temp_dir("versions");
        let store = LocalStore::open(&dir, "u1").unwrap();
        store.record_message_version("m1", "Bản 1", "2026-12-16T09:00:00Z");
        store.record_message_version("m1", "Bản 2", "2026-12-16T09:05:00Z");
        let versions = store.list_message_versions("m1");
        assert_eq!(versions.len(), 2);
        assert_eq!(versions[0].body, "Bản 2");
        assert_eq!(versions[1].body, "Bản 1");

        store.delete_message_versions("m1");
        assert!(store.list_message_versions("m1").is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    fn store_with(bodies: &[(&str, &str, &str)]) -> (PathBuf, LocalStore) {
        let dir = temp_dir("fts");
        let store = LocalStore::open(&dir, "account-A").unwrap();
        for (i, (id, conv, body)) in bodies.iter().enumerate() {
            store.upsert_message(&sample_message(id, conv, i as u64 + 1, body));
        }
        (dir, store)
    }

    fn ids(hits: Vec<Message>) -> Vec<String> {
        hits.into_iter().map(|m| m.id).collect()
    }

    #[test]
    fn fts_finds_messages_without_diacritics_and_case() {
        let (_dir, store) = store_with(&[
            ("m1", "c1", "Biên bản họp tuần này"),
            ("m2", "c1", "Lịch họp dự án Sen"),
            ("m3", "c2", "Đã đến đúng giờ"),
        ]);
        assert_eq!(ids(store.search_messages("bien ban hop", 20)), ["m1"]);
        assert_eq!(ids(store.search_messages("BIÊN BẢN", 20)), ["m1"]);
        assert_eq!(ids(store.search_messages("hop du an", 20)), ["m2"]);
        // Newest first, prefix match.
        assert_eq!(ids(store.search_messages("hop", 20)), ["m2", "m1"]);
        assert!(store.search_messages("xyz", 20).is_empty());
        assert!(store.search_messages("  ", 20).is_empty());
    }

    #[test]
    fn fts_folds_d_stroke_both_ways() {
        let (_dir, store) = store_with(&[("m1", "c1", "Đã duyệt"), ("m2", "c1", "da gui")]);
        assert_eq!(ids(store.search_messages("da", 20)), ["m2", "m1"]);
        assert_eq!(ids(store.search_messages("đã duyệt", 20)), ["m1"]);
        assert_eq!(ids(store.search_messages("DA DUYET", 20)), ["m1"]);
    }

    #[test]
    fn fts_follows_edit_delete_and_chat_removal() {
        let (_dir, store) = store_with(&[("m1", "c1", "họp sáng"), ("m2", "c2", "họp chiều")]);
        // Edit: old text no longer matches, new text does.
        let mut edited = sample_message("m1", "c1", 1, "đi cafe");
        edited.edited_at = Some("2026-12-16T10:00:00Z".into());
        store.upsert_message(&edited);
        assert_eq!(ids(store.search_messages("hop", 20)), ["m2"]);
        assert_eq!(ids(store.search_messages("cafe", 20)), ["m1"]);
        // Delete.
        let mut gone = sample_message("m1", "c1", 1, "");
        gone.deleted = true;
        store.upsert_message(&gone);
        assert!(store.search_messages("cafe", 20).is_empty());
        // Chat removed from the device.
        store.delete_conversation("c2");
        assert!(store.search_messages("hop", 20).is_empty());
    }

    #[test]
    fn fts_index_is_per_account_and_rebuilt_for_old_caches() {
        let dir = temp_dir("fts-account");
        let a = LocalStore::open(&dir, "account-A").unwrap();
        a.upsert_message(&sample_message("m1", "c1", 1, "Biên bản họp"));
        let b = LocalStore::open(&dir, "account-B").unwrap();
        assert!(b.search_messages("bien ban", 20).is_empty());
        // Simulate a cache written before the index existed.
        a.conn
            .lock()
            .unwrap()
            .execute("DELETE FROM message_fts", [])
            .unwrap();
        assert!(a.search_messages("bien ban", 20).is_empty());
        let a2 = LocalStore::open(&dir, "account-A").unwrap();
        assert_eq!(ids(a2.search_messages("bien ban", 20)), ["m1"]);
    }
}

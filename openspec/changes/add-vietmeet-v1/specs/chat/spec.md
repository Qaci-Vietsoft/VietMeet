## ADDED Requirements

### Requirement: 1:1 and group real-time messaging with rich formatting [Wave: MVP]

The system SHALL provide persistent 1:1 and group chats delivered in real time over WebSocket (`GET /ws`) and REST (`GET/POST /chats/{id}/messages`), supporting Markdown/rich formatting (bold, italic, lists, code blocks, links), @mentions, emoji reactions (`POST /messages/{id}/reactions`), inline quote-replies, and pinned messages.

#### Scenario: Sending a formatted message with reaction

- **WHEN** a user sends a Markdown-formatted message mentioning `@linh` in a group chat and another member adds an emoji reaction
- **THEN** the message is persisted in PostgreSQL, delivered to all online participants in real time, and displays the aggregated reaction count.

### Requirement: Message edit, delete, drafts, and local version history [Wave: MVP]

The system SHALL allow authors to edit or soft-delete their own messages (`PATCH/DELETE /messages/{id}`) with an visible `Đã chỉnh sửa` indicator, SHALL persist unsent message drafts locally in `FECO_APP_DATA_DIR`, and SHALL record local version history snapshots for edited messages so users can inspect prior revisions offline.

#### Scenario: Editing a sent message records local version history

- **WHEN** a user edits a previously sent message
- **THEN** the server updates the message body and marks it edited for all participants, and the desktop client stores the previous revision snapshot in its local SQLite version history table.

### Requirement: Offline message queue and idempotent replay [Wave: MVP]

The desktop client SHALL allow users to compose and queue chat messages while offline with an idempotency key and SHALL replay queued messages in FIFO order when reconnected without creating duplicates.

#### Scenario: Sending a message while offline

- **WHEN** a user sends a chat message while offline and later reconnects
- **THEN** the UI shows the message as pending locally and delivers it exactly once upon reconnect using its client-generated idempotency key.

### Requirement: Vietnamese-aware full-text chat and channel search [Wave: MVP]

The system SHALL provide full-text search (`GET /search`) across chats, channel posts, people, and file names that supports Vietnamese unaccented matching (e.g., querying `hop du an` matches `họp dự án`) both online via PostgreSQL and offline via local SQLite FTS5.

#### Scenario: Unaccented Vietnamese search query

- **WHEN** a user searches for `bien ban hop` in the global search bar
- **THEN** results include messages and files containing `Biên bản họp` ranked by relevance and recency, with filters for sender, chat/channel, and date range.

### Requirement: Threaded side-replies and scheduled send [Wave: Beta]

The system SHALL support collapsing replies in busy group chats into a side thread panel and SHALL allow users to schedule a message for delivery at a future local timestamp (`Asia/Ho_Chi_Minh` default).

#### Scenario: Scheduling a chat message for later

- **WHEN** a user schedules a chat message for `09:00` the next morning
- **THEN** the server holds the message in `scheduled` state (editable or cancellable by the author) and delivers it automatically at `09:00` local time.

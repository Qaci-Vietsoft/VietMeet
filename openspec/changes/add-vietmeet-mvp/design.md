# Design: VietMeet MVP

Read with [proposal.md](proposal.md), the delta specs and [ADR 0001](../../../docs/adr/0001-vietmeet-architecture.md). This file holds how; the specs hold what.

## 1. Architecture

### What the PoC keeps

| Part | Kept as is | Changes in the MVP |
|---|---|---|
| Cargo workspace (`apps/desktop`, `apps/api-rs`, `crates/vietmeet-core`, `crates/vietmeet-client`) | Layout, edition, crate names | New modules only |
| `apps/api-rs` (Axum 0.8, sqlx 0.8, PostgreSQL 17, `sqlx::migrate!`) | Error shape `{"code": "..."}`, token hashing (`sha256` in SQL), "subscribe, replay, drop overlap" socket pattern, per-scope `seq` allocated under row lock | Signed-in users and sessions, one user socket, many modules |
| LiveKit server v1.14.0 + `livekit` 0.13.0 SDK, `eframe` 0.37 (wgpu) | Media session, video textures, window/screen capture, `probe_sfu` example | Grants by role, simulcast and adaptive stream on, LiveKit webhooks |
| Desktop VietSoft theme (`theme.rs` tokens, Be Vietnam Pro, 44 px targets, light/dark) | All tokens; meeting, pre-join and chat panel views | Wrapped in the Teams shell (below) |
| `FakeClient` pattern | Screens are developed against a fake | `FakeV1Client` with fixtures next to the real `V1Client` |
| Compose stack (`infra/docker-compose.yml`) | PostgreSQL, LiveKit, Redis, MinIO, api-rs | API gets `VIETMEET_DEV_AUTH`; MinIO bucket init in M13 |
| PoC endpoints `/api/v1/meetings/...` | Unchanged until M8 | M8 adds a session requirement (`poc-meeting` MODIFIED) |

### What changes

1. **Identity.** Every `/api/v1` route except `auth/*`, `healthz` and the LiveKit/F-Eco webhooks needs `Authorization: Bearer <session token>`. Until F-SDK lands (M16), `POST /api/v1/auth/dev` creates sessions when the server runs with `VIETMEET_DEV_AUTH=1` (Compose and CI set it; release config must not). Cloud test deployments may keep it on behind a shared invite code: when `VIETMEET_DEV_INVITE_CODE` is set, `POST /auth/dev` needs the header `X-VietMeet-Invite-Code` with that value (constant-time compare, `403 forbidden` otherwise) and allows 10 attempts per minute per client IP and per email (`429 rate_limited`). `VIETMEET_TRUSTED_PROXY_HOPS=n` takes the client IP from the n-th last `X-Forwarded-For` entry (0, the default, uses the socket peer). With the variable unset nothing is gated or limited. Sessions are random 32-byte tokens stored as `sha256` like the PoC chat token.
2. **Conversations.** Chats (1:1, group), channels and meeting chats are all rows of `conversations` with a `kind`. Every change inside a conversation (message created, edited, deleted, reaction, pin, member change, file comment) is appended to `conversation_events` with the next `seq` of that conversation. The event log is the single sync mechanism: live push and catch-up use the same events.
3. **Writes over REST, pushes over one socket.** Clients mutate with REST calls (idempotent where it matters, so the offline queue just replays REST calls). `GET /api/v1/ws` is one WebSocket per device that pushes events for everything the user can see. The client sends nothing on it except WebSocket pings. This keeps one code path for online and offline sends.
4. **Fan-out.** One API process for the MVP. Fan-out uses an in-process `tokio::sync::broadcast` per user, fed after commit. The `Hub` trait hides it so Redis pub/sub can replace it when the API runs on more than one node (not MVP).
5. **Desktop shell.** Teams layout: a 68 px app bar on the left (Hoạt động, Trò chuyện, Nhóm, Lịch, Cuộc gọi, Tệp, then Cài đặt at the bottom), a list pane (320 px, collapsible under 900 px window width) and a content pane with a header and tabs. A top bar holds search and the user's avatar with presence. Meetings open in the content pane and pop out to their own window when the user navigates elsewhere. All colours, spacing, radii and type sizes come from `theme.rs` (`ds::*` and `Tokens`); no new colour literals.
6. **Local store.** SQLite (`rusqlite` with bundled SQLite and FTS5) at `<data dir>/<account id hash>/cache.db`; `<data dir>` is `FECO_APP_DATA_DIR`, else the PoC `VIETMEET_DATA_DIR` default. It holds conversations, messages, cursors, drafts, the outbox, message versions and the FTS index. Only the desktop reads it; it is never uploaded.

### Ownership (same split as the PoC)

- **Backend worker:** `apps/api-rs`, migrations, `crates/vietmeet-core`, `crates/vietmeet-client` (HTTP + socket transport), `infra`, API integration tests.
- **Frontend worker:** `apps/desktop` (views, local store, LiveKit, OS integration), desktop unit tests.
- **Contract changes** go in the same PR as a `vietmeet-core` type change and an update of §3 of this file. Either worker may propose one; the other must agree before merging. The JSON fixtures in `crates/vietmeet-core/tests/v1_contract.rs` are the tie-breaker.

## 2. Data model (PostgreSQL)

Migrations live in `apps/api-rs/migrations/`, numbered from `0003_` on, one file per milestone or less, never edited after merge. All ids are `uuid` (serialised as strings), times are `timestamptz` (serialised RFC 3339 UTC).

| Table | Columns (key ones) | Milestone |
|---|---|---|
| `orgs` | `id`, `name`, `policies jsonb` | M1 (dev org), M17 (policies) |
| `users` | `id`, `org_id`, `display_name`, `email` (unique per org), `feco_sub` (nullable, pairwise), `is_admin`, `deleted_at` | M1 |
| `sessions` | `token_hash bytea pk`, `user_id`, `device_label`, `created_at`, `last_seen_at`, `revoked_at` | M1 |
| `conversations` | `id`, `org_id`, `kind` (`direct`,`group`,`channel`,`meeting`), `title`, `direct_key` (unique, sorted user pair, direct only), `last_seq`, `created_at` | M1 |
| `conversation_members` | `conversation_id`, `user_id`, `role` (`member`,`owner`), `read_seq`, `muted`, `joined_at`, `left_at` | M1 (+`muted` M15) |
| `messages` | `id`, `conversation_id`, `seq` (seq of its `created` event), `author_id`, `client_id`, `body` (Markdown), `reply_to_id`, `thread_root_id` (channel replies), `announcement_headline`, `replies_locked`, `edited_at`, `deleted_at`, `created_at`; unique `(conversation_id, author_id, client_id)` | M1 (+thread/announcement M7) |
| `message_mentions` | `message_id`, `user_id` | M2 |
| `message_reactions` | `message_id`, `user_id`, `emoji`; pk all three | M2 |
| `message_pins` | `conversation_id`, `message_id`, `pinned_by`, `pinned_at` | M2 |
| `conversation_events` | `conversation_id`, `seq`, `kind`, `payload jsonb`, `created_at`; pk `(conversation_id, seq)` | M1 |
| `activity` | `id`, `user_id`, `kind`, `actor_id`, `conversation_id`, `message_id`, `file_id`, `call_id`, `preview`, `read_at`, `created_at` | M5 |
| `teams` | `id`, `org_id`, `name`, `description`, `created_at` | M6 |
| `team_members` | `team_id`, `user_id`, `role` (`owner`,`member`) | M6 |
| `channels` | `conversation_id pk`, `team_id`, `name`, `name_key` (lowercase, unique per team), `private`, `is_general` | M6 |
| `channel_notes` | `channel_id`, `body`, `version`, `updated_by`, `updated_at` | M7 |
| `channel_links` | `id`, `channel_id`, `title`, `url` (https only), `created_by` | M7 |
| `meetings` (PoC table, extended) | `code pk`, `last_seq` (PoC), + `id`, `org_id`, `kind` (`instant`,`scheduled`,`call`), `title`, `organizer_id`, `starts_at`, `ends_at`, `time_zone`, `lobby` (`everyone`,`invitees_bypass`,`org_bypass`), `conversation_id`, `cancelled_at`, `recording_by` | M8 |
| `meeting_invitees` | `meeting_id`, `user_id` | M8 |
| `participants` (PoC table, extended) | + `user_id`, `role` (`organizer`,`cohost`,`presenter`,`attendee`), `state` (`lobby`,`admitted`,`denied`,`removed`,`left`), `hand_raised_at` | M8, M9, M10 |
| `attendance` | `meeting_id`, `user_id`, `participant_id`, `joined_at`, `left_at` | M10 |
| `calls` | `id`, `meeting_code`, `caller_id`, `conversation_id`, `video`, `state` (`ringing`,`active`,`ended`), `end_reason`, `started_at`, `answered_at`, `ended_at` | M12 |
| `call_parties` | `call_id`, `user_id`, `outcome` (`answered`,`declined`,`missed`) | M12 |
| `speed_dial` | `user_id`, `target_id`, `position` | M12 |
| `files` | `id`, `conversation_id`, `name`, `name_key` | M13 |
| `file_versions` | `file_id`, `version`, `object_key`, `size`, `mime`, `sha256`, `uploaded_by`, `state`, `expires_at`, `ready_at`, `cleanup_at` | M13 |
| `message_attachments` | `message_id`, `file_id`, `version` | M13 |
| `file_comments` | `id`, `file_id`, `author_id`, `body`, `created_at`, `deleted_at` | M14 |
| `presence` | `user_id pk`, `manual_status`, `message`, `message_expires_at`, `idle`, `updated_at` | M15 |
| `notification_outbox` | `id`, `user_id`, `kind`, `payload`, `attempts`, `next_attempt_at`, `sent_at` | M15 |
| `webhook_events` | `event_id pk`, `type`, `received_at` | M17 |

Search (M4): `CREATE EXTENSION unaccent` plus `pg_trgm`; an immutable wrapper `vm_unaccent(text)` and GIN trigram indexes on `lower(vm_unaccent(messages.body))`, `users.display_name` and `files.name`. Vietnamese `đ/Đ` is mapped to `d` explicitly because `unaccent` rules differ between builds. The desktop FTS5 table uses the `unicode61 remove_diacritics 2` tokenizer plus the same `đ → d` fold before indexing and querying.

## 3. API and realtime contract

Base path `/api/v1`. JSON, UTF-8. Errors: HTTP status + `{"code": "..."}`. Common codes: `invalid_request` (400), `invalid_token` (401), `forbidden` (403), `not_found` and specific `*_not_found` (404), `version_conflict`/`already_exists` (409), `payload_too_large` (413), `limit_reached`/`quota_exceeded` (422), `rate_limited` (429), `internal_error` (500). Lists use `?limit=` (default 50, max 200) and a cursor (`before`/`after`). Times in requests and responses are RFC 3339; clients display them in the user's zone (default `Asia/Ho_Chi_Minh`).

### 3.1 Socket (all milestones)

`GET /api/v1/ws` with the session bearer token. The server sends text frames with JSON `ServerEvent` objects tagged by `type`; it closes with code 4401 when the session is revoked. Clients answer pings; the server drops a socket after 30 s without a pong.

| `type` | Payload | From |
|---|---|---|
| `hello` | `{ "user": User }` | M1 |
| `conversation_event` | `{ "conversation_id", "seq", "event": ConversationEvent }` | M1 |
| `conversation_upserted` | `{ "conversation": ConversationSummary }` (new conversation or changed title/membership) | M1 |
| `conversation_removed` | `{ "conversation_id" }` (user left or was removed) | M1 |
| `read_updated` | `{ "conversation_id", "read_seq" }` (from another device of the same user) | M1 |
| `activity_created` / `activity_read` | `{ "item": ActivityItem }` / `{ "ids": [...] }` or `{ "all": true }` | M5 |
| `team_upserted` / `team_removed` | `{ "team": Team }` / `{ "team_id" }` | M6 |
| `meeting_updated` | `{ "meeting": MeetingDetail }` | M8 |
| `lobby_changed` | `{ "code", "waiting": [Participant] }` to organizer/co-hosts | M9 |
| `lobby_decision` | `{ "code", "admitted": bool, "joined": Joined? }` to the waiting device | M9 |
| `participant_changed` | `{ "code", "participant": Participant }` (role, hand, state) | M9, M10 |
| `meeting_reaction` | `{ "code", "participant_id", "emoji" }` (not stored) | M10 |
| `recording_changed` | `{ "code", "by": UserRef? }` | M11 |
| `call_ringing` / `call_updated` | `{ "call": Call }` | M12 |
| `presence_changed` | `{ "user_id", "presence": Presence }` | M15 |
| `error` | `{ "code" }` | M1 |

`ConversationEvent` is tagged by `kind`: `message_created { message }`, `message_edited { message_id, body, edited_at }`, `message_deleted { message_id }` (M1); `reaction_changed { message_id, emoji, user_id, added }`, `pin_changed { message_id, pinned, by }` (M2); `member_added { user }`, `member_removed { user_id }`, `title_updated { title }` (M1); `post_updated { message_id, replies_locked }` (M7); `note_updated { version, updated_by }`, `links_changed` (M7); `file_comment { file_id, comment: FileComment }` (M14). The socket only carries events for conversations where the user is a current member.

**Sync algorithm (desktop).** On connect: wait for `hello`; buffer socket events; `GET /conversations`; for each conversation whose `last_seq` is greater than the local cursor, page `GET /conversations/{id}/events?after=<cursor>` until empty; apply; then apply the buffer, dropping events with `seq <= cursor`. A gap (`seq > cursor + 1`) in live events triggers the same catch-up for that conversation. Then flush the outbox in FIFO order. Reconnect uses backoff 1, 2, 4 … 30 s with jitter.

**Unread count (desktop).** The number of messages from other people with `seq > read_seq` that are not deleted, counted from the synced messages. Membership, edit, delete, reaction and pin events take a `seq` but are not counted, so `last_seq - read_seq` is not the unread count. The contract is unchanged.

### 3.2 M1: sign-in, directory, chats, messages

| Method and path | Request | Response |
|---|---|---|
| `POST /auth/dev` | `DevSignIn { display_name, email }` | `200 Session { token, user }`; `404 not_found` when dev auth is off; `400` on empty name or bad email; `403 forbidden` / `429 rate_limited` only with the invite code gate |
| `POST /auth/logout` | — | `204`; the session is revoked and its sockets close with 4401 |
| `GET /me` | — | `User` |
| `GET /users?q=&limit=` | — | `[User]` of the caller's org, `q` matched unaccented on name and email |
| `GET /users/{id}` | — | `User`; `404 user_not_found` |
| `GET /conversations` | Optional `?limit=` | `[ConversationSummary]` for kinds `direct`, `group` (channels from M6, meetings from M8), most recent activity first. Omit `limit` to fetch all memberships for reconnect. |
| `POST /conversations` | `CreateConversation { kind: "direct" or "group", member_ids, title? }` | `201 Conversation`, or `200` with the existing one for a repeated `direct`; `404 user_not_found`; `422 limit_reached` over 250 others |
| `GET /conversations/{id}` | — | `Conversation` (summary + `members: [User]`); `404 conversation_not_found` for non-members too |
| `PATCH /conversations/{id}` | `{ title }` | `Conversation` (group only) |
| `POST /conversations/{id}/members` | `{ user_ids }` | `204` (group only) |
| `DELETE /conversations/{id}/members/{user_id}` | — | `204`; `me` means the caller (leave) |
| `GET /conversations/{id}/events?after=&limit=` | — | `[Event { seq, event: ConversationEvent }]` ascending |
| `GET /conversations/{id}/messages?before=&limit=` | — | `[Message]` current state, descending by `seq` (scrollback) |
| `POST /conversations/{id}/messages` | `SendMessage { client_id, body, reply_to_id?, thread_root_id?, mentions?, attachments?, announcement_headline? }` (M1 uses `client_id`, `body`) | `201 Message`; `200` with the stored message for a repeated `client_id`; `400 invalid_request` for empty body without attachments, body > 16 KiB, `client_id` empty or > 128 bytes or containing NUL |
| `PUT /conversations/{id}/read` | `{ seq }` | `204`; never moves `read_seq` backwards |

`User { id, display_name, email, is_admin }`. `ConversationSummary { id, kind, title?, member_count, last_seq, read_seq, last_message?: MessagePreview, muted }` where `title` is null for `direct` (the client shows the other member). `Message { id, conversation_id, seq, client_id, author: UserRef, body, reply_to?: MessageQuote, thread_root_id?, mentions: [Uuid], reactions: [ReactionCount], pinned, attachments: [Attachment], announcement_headline?, replies_locked, edited_at?, deleted, created_at }`; when `deleted` is true `body` is empty and `reactions`, `attachments` and `mentions` are empty. M1 fills `reactions`, `mentions`, `attachments` with `[]` and `pinned` with `false`.

The M1 types are in `crates/vietmeet-core/src/v1.rs` (scaffolded with this change). Later milestones add their types there in the same style.

### 3.3 M2: rich chat

`PUT /messages/{id}/reactions/{emoji}` and `DELETE …` (emoji URL-encoded, one grapheme from the allowed set in `vietmeet-core`), both `204`, idempotent. `PUT /messages/{id}/pin` and `DELETE …`, `422 limit_reached` at 20 pins. `GET /conversations/{id}/pins` → `[Message]`. Mentions: the client sends `mentions: [user_id]` and writes `@[Tên](user_id)` in `body`; the server drops ids that are not members (they render as text). `reply_to_id` must be in the same conversation; `MessageQuote { message_id, author: UserRef, excerpt, deleted }`. Details fixed in M2: the allowed reactions are `REACTION_EMOJI` in `vietmeet-core` (👍 ❤️ 😂 😮 😢 😡 🎉 🙏), any other emoji is `400 invalid_request`; a `reply_to_id` that is malformed or belongs to another conversation is `400 invalid_request`; every M2 message endpoint answers `404 message_not_found` for a message in a chat the caller is not in, and for adding a reaction or pin to a deleted message (removing is `204`). Any member can pin; `limit_reached` counts pins of the conversation and does not apply to re-pinning a pinned message. `reaction_changed` and `pin_changed` take a `seq` like every event but do not move the chat up in the chat list. `ReactionCount.mine` is per viewer; the `message_created` event carries `mine: false`, so clients derive `mine` from `reaction_changed` events (`user_id` equal to the signed-in user). Markdown is rendered by the desktop with `pulldown-cmark` (CommonMark, no raw HTML, links only `https:`, `http:` and `mailto:`; `http:` shows the URL).

### 3.4 M3: edit, delete, offline

`PATCH /messages/{id}` `{ body }` → `Message` (author only, `403` otherwise; deleted messages `409 version_conflict`). `DELETE /messages/{id}` → `204`, idempotent, author only. Details fixed in M3: a message of a chat the caller is not in is `404 message_not_found` for both endpoints; the author check comes before the deleted check; `body` follows the send rules (`400 invalid_request` when empty, over 16 KiB or containing NUL); saving the same text again returns the message without an event and without changing `edited_at`; edit keeps the mentions of the original message. Delete sets `deleted`, empties the body and removes the message's reactions, mentions and pin without separate `reaction_changed` or `pin_changed` events, and also rewrites the stored events so catch-up never returns the text again (`message_created` of that message is scrubbed and marked `deleted`, its `message_edited` bodies are emptied, and quotes of it inside other `message_created` events become `deleted` with an empty excerpt). `message_edited` and `message_deleted` take a `seq` but do not move the chat up in the chat list. Offline: the outbox table holds `(local_id, conversation_id, client_id, request json, state, error)`; `client_id` is a UUID v4 generated when the user presses send, so replays are idempotent. A `403`/`404` on replay marks that item failed and continues with the next. Message versions: the desktop stores the old body on every `message_edited` it applies; `message_deleted` deletes the versions. Drafts are saved 500 ms after the last keystroke and on conversation switch.

### 3.5 M4: search

`GET /search?q=&kind=messages|people|files&conversation_id=&limit=&before=` → `{ messages: [SearchHit { message: Message, conversation: ConversationSummary }], people: [User], files: [FileSummary] }`. Only current memberships are searched. Minimum query 2 characters after trimming. Ranking: trigram similarity then recency.

Details fixed in M4: a hit is a substring match on the folded text (`lower(vm_unaccent(x))`, the same fold as the index; `vm_unaccent` also composes NFC first so decomposed input matches), ranked by `word_similarity` then `created_at` (newest first); deleted messages are never returned. `q` is trimmed and must be 2 to 200 characters without NUL, otherwise `400 invalid_request`; `%` and `_` are plain characters. `limit` defaults to 20 (max 200). `before` is the number of hits of each group to skip (hits are ranked, so there is no stable key to page by). `kind` limits the response to one group; the other groups are `[]`. `conversation_id` limits messages to that chat and people to its current members, and is `404 conversation_not_found` when the caller is not a member. `people` are users of the caller's org matched on name or email, ranked by name similarity then name. M13 fills `files` from the conversation member's shared files, using folded name search and the same paging. Migration `0006_search.sql` adds `unaccent`, `pg_trgm`, `vm_unaccent(text)` and GIN trigram indexes on `chat.messages` and `users.display_name` (no files table yet, so no files index).

### 3.6 M5: activity

`GET /activity?filter=all|unread|mentions|replies|reactions|missed_calls&before=&limit=` → `[ActivityItem { id, kind: mention|reply|reaction|missed_call|file_comment|meeting_invite|meeting_changed, actor: UserRef, conversation_id?, message_id?, file_id?, call_id?, meeting_code?, preview, read, created_at }]`. `GET /activity/unread-count` → `{ count }`. `POST /activity/{id}/read`, `POST /activity/read-all` → `204`. Items are created in the same transaction as their source event; sources that land later (calls M12, file comments M14, meeting invites M8) add their own kinds.

Details fixed in M5: `ActivityItem` also carries `emoji` (set for `reaction`, otherwise `null`; the item has no other place for it). Items are created in the transaction of the source: a mention of each current member other than the author; a reply (quote) to the quoted message's author when they are still a member, not the author and not already mentioned in the same message (a mention wins, one item per person and message); a reaction when it is added (not on repeat, not on one's own message, and not again after taking it back and re-adding the same emoji). `preview` is the first 160 characters of the source message (for a reaction, of the reacted message); it follows edits of that message, is emptied when the message is deleted, and is returned empty to a user who has left the chat. The item itself stays. `filter=replies` is `reply`, `mentions` is `mention`, `reactions` is `reaction`, `missed_calls` is `missed_call`; `unread` is any kind. `before` is the id of the last item of the previous page (`400 invalid_request` if it is not an item of the caller); `limit` defaults to 50 (max 200). `POST /activity/{id}/read` is idempotent and `404 not_found` for an unknown item or one of another user. Socket: `activity_created { item }` and `activity_read { ids }` / `{ all: true }` go to every device of the recipient, `activity_read` only when something changed. Core: `ServerEvent::ActivityCreated { item: Box<ActivityItem> }` and `ActivityRead { ids, all }`.

### 3.7 M6–M7: teams and channels

M6: `GET /teams`, `POST /teams { name, description? }` (creates a `Chung` general channel), `GET/PATCH /teams/{id}`, `POST /teams/{id}/members { user_id, role }`, `PATCH /teams/{id}/members/{user_id} { role }`, `DELETE /teams/{id}/members/{user_id}` (`409 last_owner`). `GET /teams/{id}/channels` → `[Channel { id (= conversation id), team_id, name, private, is_general }]`, `POST /teams/{id}/channels { name, private, member_ids? }` (`409 already_exists`), `PATCH/DELETE /channels/{id}`, `POST/DELETE /channels/{id}/members…` (private only). Channel conversations appear in `GET /conversations` and use the M1 message endpoints.

Details fixed in M6: `Team { id, name, description?, role, member_count, created_at }` where `role` is the viewer's; `GET /teams/{id}` returns `TeamDetail` (`Team` plus `members: [TeamMember { user, role }]`, owners first). Create/update bodies: `CreateTeam { name, description? }`, `UpdateTeam { name?, description? }` (at least one; empty `description` clears), `AddTeamMember { user_id, role }` (`201 TeamMember`, `409 already_exists` for a current member, `404 user_not_found`), `UpdateTeamMember { role }`. Names are trimmed, 1 to 100 characters, no NUL; a description is at most 500 characters. Errors: `404 team_not_found` for a team the caller is not in (also for another org), `403 forbidden` when a member does what only owners may (update team, add members, change roles, remove someone else), `409 last_owner` when the change would leave no owner (demote, remove, or leave; `me` in the path means the caller). Channels: a channel is a conversation of kind `channel` whose `title` is its name, so `GET /conversations`, `/events`, `/search`, the socket and the M1 message endpoints apply unchanged; visibility is conversation membership. A standard channel has every team member as conversation member (added when they join the team, removed when they leave); a private channel has the creator (its owner) plus the team members named in `member_ids` (`400 invalid_request` for anyone not in the team). Channel names are unique per team ignoring case, a deleted channel frees its name, `409 already_exists` otherwise. `GET /teams/{id}/channels` lists only the channels the caller is a member of, general first then by name. `PATCH /channels/{id} { name }` and `DELETE /channels/{id}` (`204`): the channel owner (its creator, or the next-oldest member once they leave), or a team owner for a standard channel; the general channel `Chung` cannot be renamed or deleted (`403`); a team owner who is not in a private channel gets `404 channel_not_found` like any non-member. Delete keeps the conversation rows but removes every member. `POST /channels/{id}/members { user_ids }` (`204`, team members only) and `DELETE /channels/{id}/members/{user_id}` (`204`, `me` leaves) work on private channels only (`403` on standard); only the channel owner adds or removes others. A private channel whose last member leaves is deleted. Rename records `title_updated`; joining and leaving record `member_added` / `member_removed`. Removing a user from a team removes them from all its channels, private ones included. Socket: `team_upserted { team }` (personalized `role`) goes to the team members who are affected whenever the team, its membership or the channels they can see change, so clients refetch `GET /teams/{id}/channels` on it; `team_removed { team_id }` goes to the removed user; channel membership changes also send the usual `conversation_upserted` / `conversation_removed`. Core: `ServerEvent::TeamUpserted { team: Box<Team> }` and `TeamRemoved { team_id }`; new error codes `team_not_found`, `channel_not_found`, `last_owner`. Migration `0008_teams.sql` (tables `teams`, `team_members`, `channels` with `deleted_at`).

M7: posts are messages with `thread_root_id = null`; replies set `thread_root_id`. `GET /conversations/{id}/posts?before=` → `[Post { root: Message, reply_count, last_replies: [Message] (up to 2), last_activity_at }]` ordered by last activity. `GET /conversations/{id}/posts/{message_id}/replies`. `PATCH /messages/{id} { replies_locked }` (author or team owner). Replies to a locked post from non-owners → `403 replies_locked`. Notes: `GET /channels/{id}/note` → `{ body, version, updated_by, updated_at }`, `PUT /channels/{id}/note { body, base_version }` → `409 version_conflict`. Links: `GET /channels/{id}/links`, `POST { title, url }` (`400` unless `https://`), `DELETE /channels/{id}/links/{link_id}`.

Details fixed in M7: migration `0009_posts_notes_links.sql` adds `thread_root_id`, `announcement_headline`, `replies_locked` to `chat.messages` and the tables `channel_notes`, `channel_links`; `Message` now carries the real values. Threads exist in channels only: `thread_root_id`, `announcement_headline` and these endpoints are `400 invalid_request` (send) or `403 forbidden` (`/posts`, `/replies`) in other chats. A reply names its thread with `thread_root_id`, or with `reply_to_id` alone; a quoted message that is itself a reply resolves to its root, so a reply to a reply lands in the same thread and quotes it (`reply_to` set when `reply_to_id` is sent). `thread_root_id` and `reply_to_id` that point to different threads, a root of another conversation, or a deleted post are `400 invalid_request`. An announcement is a post (not a reply) with `announcement_headline` of 1 to 200 characters after trimming (`400` when empty, too long or with NUL; the same check is `SendMessage::is_valid`); the stored headline is trimmed and removed again when the post is deleted. `Post { root, reply_count, last_replies, last_activity_seq, last_activity_at }`: `reply_count` and `last_replies` leave out deleted replies, `last_replies` has the latest two oldest first, a post is as recent as its newest reply that is not deleted, a deleted post stays in the list only while it has replies. `GET /conversations/{id}/posts?before=&limit=` is newest activity first and `before` is the `last_activity_seq` of the last post of the previous page (this is the one field added to the shape above). `GET /conversations/{id}/posts/{message_id}/replies?after=&limit=` is oldest first, `after` is a `seq`, deleted replies are included as scrubbed messages, `404 message_not_found` when `message_id` is not a post of the conversation. Lock: `PATCH /messages/{id}` takes either `{ body }` (M3) or `{ replies_locked }` (client `lock_replies`), both is `400`; only a post of a channel can be locked (`400` otherwise), by its author or a team owner (`403`), a deleted post is `409 version_conflict`; setting the current value changes nothing and sends no event. A locked post refuses replies from everyone who is not a team owner of the channel's team, the post's author included (`403 replies_locked`, quoting a reply of the thread counts as replying). Events `post_updated`, `note_updated`, `links_changed` take a `seq` and do not move the chat up in the list. Notes: any channel member reads and saves; `version` is 0 with an empty body and null `updated_by`/`updated_at` until the first save; `PUT` needs `base_version` equal to the current version, else `409 version_conflict` with the standard `{ code }` body only (the client reloads with `GET`; this replaces "with the current note" above); saving the text that is already stored returns the note unchanged (no new version, no event); body at most 64 KiB without NUL, empty allowed (`400` otherwise). Links: any channel member adds (`201 ChannelLink { id, title, url, created_by, created_at }`) or removes (`204`, `404 not_found` for an unknown id or one of another channel) and lists oldest first; the URL is trimmed, at most 2048 bytes, scheme `https` (any case) with a non-empty host, no whitespace or control characters (`is_https_url` in `vietmeet-core`), title 1 to 100 characters. Non-members, and chats that are not channels, get `404 channel_not_found` on `/channels/{id}/note` and `/links`.

### 3.8 M8–M10: meetings

M8 changes the PoC routes to require a session (`poc-meeting` MODIFIED) and extends them:
`POST /meetings { kind: instant|scheduled, title?, starts_at?, ends_at?, time_zone?, invitee_ids? }` → `201 MeetingDetail { code, kind, title, organizer: UserRef, starts_at?, ends_at?, time_zone, lobby, conversation_id, join_url, deep_link, cancelled, recording_by? }`; `GET /meetings?from=&to=` (calendar); `GET/PATCH/DELETE /meetings/{code}` (organizer; DELETE cancels). `join_url` is `{VIETMEET_PUBLIC_URL}/m/{code}`, `deep_link` is `vietmeet://join/{code}`. `POST /meetings/{code}/join {}` → `JoinResult { admitted: Joined } | { lobby: { participant_id } }`; `Joined` keeps the PoC fields; `chat_token` is dropped and meeting chat uses the conversation endpoints. Display name comes from the user. `GET /meetings/{code}/messages` and `/meetings/{code}/ws` are removed in M8 after the desktop switches.

Details fixed in M8: migration `0010_meetings.sql` extends `meetings` and `participants` and adds `meeting_invitees` and `participant_devices` (PoC rows stay, unreachable: every query filters by the caller's org). `MeetingDetail` also carries `invitees: [UserRef]` (organizer excluded; empty for people who are neither organizer nor invitee, who can still `GET /meetings/{code}` for the pre-join screen). Create: `kind` instant (no times; `starts_at` is now) or scheduled (`starts_at` and `ends_at` required, RFC 3339, end after start, offsets are converted to UTC; `400 invalid_request` otherwise, also for an unknown IANA `time_zone`, a title over 200 characters, or an invitee outside the org); `title` defaults to `Họp ngay` / `Cuộc họp`, `time_zone` to `Asia/Ho_Chi_Minh`, `lobby` to `invitees_bypass`; the organizer in `invitee_ids` is ignored. Codes are 8 hex characters. `GET /meetings?from=&to=` lists meetings the caller organizes or is invited to that overlap `[from, to)` (an instant meeting counts as a point), cancelled ones included, oldest start first, at most 500. `PATCH` (organizer, `403 forbidden` otherwise; `409 meeting_cancelled`) takes any of title, `starts_at`, `ends_at`, `time_zone`, `lobby`, `invitee_ids` (replaces the list); `DELETE` cancels (`204`, idempotent). Join: any signed-in member of the org (`404 room_not_found` for an unknown code or another org, `409 meeting_cancelled`). One `participants` row per user and meeting; each join adds a LiveKit identity `{participant_id}:{device}`, so a second device gets its own token and the same `participant_id`. Entry rule: the organizer enters; someone who was admitted or left enters again; someone who was removed (M9) or is waiting waits; everyone else follows `lobby` (`org_bypass` enters, `invitees_bypass` enters when invited, `everyone` waits). A waiting user gets `{ lobby: { participant_id } }` and no token. `POST /meetings/{code}/leave` (added, `204`, idempotent) marks an admitted participant `left` and drops a waiting one. Media tokens last two minutes and carry `canPublishSources`: `camera`, `microphone` for attendees, plus `screen_share`, `screen_share_audio` for organizer, co-host and presenter (`MeetingRole::can_share`). Meeting chat: `conversations` row of kind `meeting` titled like the meeting; the organizer (owner) and invitees are members from creation, anyone else when they enter; members and title follow the meeting (`403` on the group endpoints), the chat stays readable after the meeting. Dropping an invitee takes them out of the chat unless they entered the meeting. Activity: `meeting_invite` for new invitees, `meeting_changed` for invitees when the title, time or time zone changes or the meeting is cancelled (never for the actor). Socket: `meeting_updated { meeting }` goes to the organizer and the invitees (also those just removed) on create, change and cancel; clients refetch `GET /meetings`. Join no longer returns `chat_token`; the PoC `GET /meetings/{code}/messages` and `/ws` are gone (the desktop PoC chat client stops working until Frontend switches to the conversation endpoints). Config: `LIVEKIT_PUBLIC_URL`, `LIVEKIT_API_KEY`, `LIVEKIT_API_SECRET` (LiveKit Cloud values come from the environment), `VIETMEET_PUBLIC_URL` for `join_url` (default `http://127.0.0.1:{port}`). `VIETMEET_DISABLE_POC_MEETINGS` is not read any more: the meeting routes need a session.

M9: `GET /meetings/{code}/participants` → `[Participant { id, user: UserRef, role, state, hand_raised_at? }]`; `POST /meetings/{code}/participants/{pid}/admit` and `/deny`; `PATCH /meetings/{code}/participants/{pid} { role }`; `DELETE /meetings/{code}/participants/{pid}` (remove). LiveKit grants: `canPublishSources` excludes `screen_share` for attendees; role changes call LiveKit `RoomService.UpdateParticipant`, removal calls `RemoveParticipant` (Twirp over HTTP with an API JWT). Media tokens are minted only for `admitted` participants.

Details fixed in M9: `Participant { id, user, role, state, hand_raised_at }` (`hand_raised_at` stays null until M10). `GET /meetings/{code}/participants` is for the organizer and admitted participants (`403 forbidden` otherwise, a waiting user included): everyone admitted, organizer first, plus the people waiting when the caller is the organizer or a co-host. `POST …/participants/{id}/admit` and `/deny` (organizer or co-host; `200 Participant`; `404 participant_not_found`; `409 not_in_lobby` unless the person is waiting; repeating the same decision returns the participant unchanged; `409 meeting_cancelled`). A denied user may join again and wait again. `PATCH …/participants/{id} { role }` (`200 Participant`): organizer and co-hosts, but only the organizer makes or unmakes a co-host, nobody changes the organizer and `organizer` cannot be assigned (`403` / `400`); the change is sent to the participant's devices through `RoomService.UpdateParticipant` (`canPublishSources` follows the role, so a demoted sharer's screen share is stopped by LiveKit) and to later tokens. `DELETE …/participants/{id}` (`204`): admitted becomes `removed` and every device is disconnected with `RemoveParticipant`; someone who waits becomes `denied`; the organizer cannot be removed, a co-host only by the organizer, nobody removes themself (`400`, use leave). A removed user needs the lobby again, whatever the lobby setting, and keeps their role if admitted again. Cancelling a meeting disconnects everyone and turns the waiting away. Socket: `lobby_changed { code, waiting }` (full list) goes to the organizer and admitted co-hosts when someone starts or stops waiting or is decided, and to a manager who joins while people wait; `lobby_decision { code, admitted, joined? }` goes to the user (`joined` has the token of the device that was waiting); `participant_changed { code, participant }` goes to the organizer and everyone admitted on admission, role change, leave and removal (also to the removed user). A client that missed `lobby_decision` calls `join` again and gets credentials once admitted. LiveKit calls run after the commit with two retries; a failure is logged and the call still succeeds, the removed user's next token needs the lobby and tokens last two minutes. Config: `LIVEKIT_URL` is the server address for these calls (falls back to `LIVEKIT_PUBLIC_URL`; `ws`/`wss` map to `http`/`https`).

M10: `PUT /meetings/{code}/hand { raised }`, `DELETE /meetings/{code}/participants/{pid}/hand` (organizer, co-host), `POST /meetings/{code}/reactions { emoji }` (5 per second per participant, `429` beyond), `GET /meetings/{code}/attendance.csv` (organizer, co-host; UTF-8 with BOM, columns `Tên, Email, Vào lúc, Rời lúc, Tổng thời gian (phút)`). `POST /livekit/webhook` (verified with the LiveKit API secret) records `participant_joined/left` into `attendance`. Desktop: room options `adaptive_stream: true, dynacast: true`, camera published with simulcast (three layers); layouts are client-only, using the SDK's active-speaker events.

Details fixed in M10: hand endpoints return `200 Participant`, and redundant changes preserve the timestamp and emit no event. The participant list starts with raised hands (oldest first), followed by the usual M9 order. Leaving, removal and cancellation clear the hand. Reactions accept the five meeting picker emoji (👍, ❤️, 😂, 😮, 😢) and return `204` on delivery. The rolling one-second limit is shared by all sessions of the participant on the API instance. Hand changes and reactions use the M9 participant audience. Only admitted participants can raise their own hand or react.

LiveKit posts to the root route `/livekit/webhook` with a signed JWT from the configured issuer and its SHA-256 claim covering the raw body. Attendance intervals are keyed by device identity and LiveKit participant SID. Retries and out-of-order delivery preserve the first join and last leave for that connection. CSV has one row per user, with UTC timestamps and total minutes (up to two decimal places) from the union of the user's connection intervals. If a connection is still open, the leave cell is blank and the duration includes time up to export. The organizer and admitted or voluntarily departed co-hosts can export. Simulcast and adaptive stream remain SDK settings.

The same webhooks keep the participant list current when an app is closed or loses its network without calling `leave`: once a participant has no open connection they change from `admitted` to `left` (hand lowered); a new open connection changes `left` back to `admitted`. Both send `participant_changed`. Waiting, denied and removed participants are not touched, and LiveKit's own disconnect timeout sets the delay. A LiveKit Cloud deployment must have this webhook configured.

### 3.9 M11: recording

`PUT /meetings/{code}/recording { active }` → `204`, `403 recording_disabled` by policy. `recording_by` is in `MeetingDetail`, so pre-join shows it. The API clears it on the recorder's `participant_left` webhook. The desktop records locally: the composed meeting view frames (wgpu readback at ≤ 15 fps) and the mixed remote + local audio, encoded VP8/Opus into WebM. The encoder choice (libvpx through `vpx-encode` or a bundled FFmpeg build) is the M11 spike; it needs a licence check before release.

Details fixed in M11: one recorder per meeting. Only admitted organizers and presenters may start. A second recorder gets `409 recording_active` and only the current recorder can stop through the endpoint. A missing `orgs.policies.recording_allowed` defaults to true. Start and stop are idempotent, audited, and broadcast to admitted participants. Explicit leave, removal, loss of recording role, cancellation, and the recorder's signed LiveKit leave clear the notice. The API does not receive the recording file.

### 3.10 M12: calls and devices

`POST /calls { user_ids | conversation_id, video }` → `201 Call { id, meeting_code, caller: UserRef, parties: [CallParty { user, outcome? }], video, state, end_reason?, started_at, answered_at?, ended_at? }`; `404/409 unavailable` when no callee has a connected socket. `POST /calls/{id}/accept` → `Joined`, `POST /calls/{id}/decline`, `POST /calls/{id}/end`. The server ends unanswered calls after 45 s (`missed`). `GET /calls?before=` history. `GET /speed-dial`, `PUT /speed-dial/{user_id}`, `DELETE /speed-dial/{user_id}` (`422 limit_reached` at 50). A call is a meeting of kind `call` without lobby. Devices (9.8) are client-only: device list refresh on OS change events, `LocalAudioTrack` options for AEC/NS, connection quality from the SDK, settings stored in the desktop config file.

Details fixed in M12: provide exactly one of `user_ids` or `conversation_id` (a direct or group chat the caller belongs to). At most 200 distinct callees are supported. A user without a connected socket is marked missed and gets a missed-call Activity item. When all callees are offline, the server returns `409 unavailable` after saving the missed call in history. `call_ringing` goes to every signed-in socket of each online callee. `call_updated` goes to the caller and all callees, including the devices that should stop ringing. After the first answer, the caller obtains media credentials via `POST /calls/{id}/accept`; callers cannot answer their own ringing call before a callee answers. Answered callees may retry to get fresh credentials. Other callees in a group can still answer before the original deadline.

Decline and end return `204`. The caller ends the call for everyone; an answered callee who hangs up sets their `left_at` and disconnects their devices. The call remains active while another callee is connected or can still answer. End reasons are `completed`, `cancelled`, `declined`, `missed` and `unavailable`. Pending callees time out after 45 seconds, including during an active group call. The API persists deadlines and closes expired ringing calls after restart. `VIETMEET_CALL_RING_SECONDS` can shorten the deadline in an isolated test stack.

History uses the last call ID as the optional `before` cursor and accepts an optional `limit` (default 50, maximum 200). Its call records include caller, parties, and timestamps for deriving direction and duration. Speed dial returns `UserRef[]` in insertion order, and add/remove are idempotent. Call rooms have no lobby and are reached through call accept, outside the calendar routes.

### 3.11 M13–M14: files

M13 endpoints (paths relative to `/api/v1`):

| Request | Result |
| --- | --- |
| `POST /files` with `BeginFileUpload { conversation_id, name, size, mime, sha256 }` | `201 FileUpload { file_id, version, upload_url, expires_at }`. SHA-256 is hexadecimal and size is in bytes. |
| `PUT <upload_url>` with the raw bytes | `204` after upload. The server checks the body against the declared size and SHA-256 before sending it to storage. Repeating a successful PUT is safe. |
| `POST /files/{id}/versions/{v}/complete` | `200 FileSummary` after a successful object HEAD with the declared size. Completion is idempotent. A missing upload returns `409 upload_incomplete`. A size mismatch marks the object for deletion. |
| `DELETE /files/{id}/versions/{v}` | `204` cancels an unfinished upload owned by the caller. |
| `POST /conversations/{id}/messages` with `attachments: [{ file_id, version }]` | Ready versions from that conversation become message attachments. A message with attachments can have an empty body. The response and message events include name, size and MIME. |
| `GET /files/{id}/download?version=` | `FileDownload { url, expires_at }`. Omit the version for the newest ready one. |
| `GET <url>` | File bytes as `application/octet-stream`. |
| `GET /conversations/{id}/files` | `[FileSummary { id, name, current_version, size, mime, uploaded_by, updated_at }]` sorted by newest shared version. Deleting the last message sharing a version removes it from the Files tab and file search. |

The server returns API-relative URLs signed for the method-specific route, file version, requesting user and expiry. Send the session bearer token on both transfer requests. The API rechecks current membership on each access and only the uploader can PUT, complete or abort an upload. A missing or inaccessible file and an expired or invalid transfer signature return `404 file_not_found`. Upload and download URLs expire after at most five minutes. The API signs each upstream S3 request so it can account for every use of a URL. Compose uses the private MinIO bucket `vietmeet-files`. R2 requires an existing private Standard bucket with public access disabled and an HTTPS S3 endpoint. Object keys are `org/<org>/file/<file>/v<n>`.

The per-file limit is 25,000,000 bytes before signing and after upload. Oversize uploads return `413 payload_too_large`; a rejected object is deleted before releasing its reservation. A DB transaction serializes reservations against 200,000,000 bytes per user and 5,000,000,000 bytes globally. The API reserves storage before returning an upload URL and only releases it after storage confirms deletion. The sweeper deletes unfinished objects after their URL expires, with a 60-second grace period for any PUT whose outcome is uncertain. Ready objects are swept after 30 days. The rate limit is six upload reservations per user in a rolling minute (`429 rate_limited`).

Per UTC calendar month, the API charges an atomic DB counter before each object operation. The byte reservation transaction also reserves the first PUT against Class A (300,000). A retry or a first PUT in a new month must claim another slot. Cleanup refunds unused PUT slots. HEADs and GETs count against Class B (3,000,000). Single-object DELETEs are recorded separately as free operations so cleanup can continue after reaching either cap. Files tab and search read PostgreSQL. Crossing a byte or monthly operation cap returns `422 quota_exceeded`. The limits can be lowered via the `VIETMEET_R2_*` variables in the cloud test handoff or their `VIETMEET_FILES_*` equivalents in Compose.

In a channel, names matched case-insensitively use the same file ID and monotonically increasing versions. Earlier ready versions can still be downloaded by version number. Chats create a new file ID on each upload.

M14 endpoints (relative to `/api/v1`, bearer token, caller must be a current member of the file's conversation):

| Request | Result |
| --- | --- |
| `GET /files/{id}/versions` | `[FileVersionInfo { version, size, mime, uploaded_by: UserRef, created_at }]`, newest first. Only ready versions still attached to an undeleted message are listed; each one downloads with `GET /files/{id}/download?version=`. |
| `GET /files/{id}/comments` | `[FileComment { id, file_id, author: UserRef, body, created_at }]`, oldest first. |
| `POST /files/{id}/comments { body }` | `201 FileComment`. The body is trimmed; empty, containing NUL or over 16 KiB (`MAX_BODY_BYTES`) returns `400 invalid_request`. |

All three return `404 file_not_found` to non-members, for unknown ids and for a file that no message ever shared. When every shared version is gone (all their messages deleted) they return `410 file_deleted`. A new comment emits `ConversationEvent::FileComment { file_id, comment }` to the conversation's members (it does not move the conversation in the chat list) and creates one `file_comment` Activity item for the uploader of the newest shared version, unless that user is the commenter or has left the conversation. The Activity item carries `file_id`, `conversation_id` and the first 160 characters of the comment as `preview`. Comments are kept when versions are added; there is no edit or delete in the MVP. Same-name channel uploads already create versions in M13. Preview is client-side: PNG/JPEG with `image`, Markdown with the M2 renderer, PDF with `hayro`, a pure-Rust CPU rasteriser (MIT or Apache-2.0), so no native binary is bundled and the same code builds on Windows, macOS and Linux; the first 20 pages are shown, and a PDF over 25 MB (the upload cap) or one that fails to parse falls back to download. Unsupported or failed preview falls back to download.

### 3.12 M15: presence and notifications

Endpoints (relative to `/api/v1`, bearer token):

| Request | Result |
| --- | --- |
| `PUT /me/presence { status, message?, message_expires_at? }` | `200 Presence` (the caller's own, effective). It replaces the whole manual setting. `status` is `available`, `busy`, `dnd`, `away` or `null` (automatic); `offline` is not settable. `message` is trimmed; empty means none; over 280 characters (`MAX_STATUS_MESSAGE_CHARS`) or containing NUL returns `400 invalid_request`. `message_expires_at` is RFC 3339, must be in the future and needs a message (`400` otherwise). |
| `PUT /me/idle { idle }` | `204`. The desktop sends `true` after 10 minutes without input and `false` on the next input. |
| `GET /presence?user_ids=a,b` | `{ "<user id>": Presence }` for people of the caller's organisation. Unknown ids and other organisations are left out. More than 200 ids (`MAX_PRESENCE_IDS`) or a malformed id returns `400`. |
| `PUT /conversations/{id}/mute { muted }` | `200 ConversationSummary` with the caller's `muted` flag. It is idempotent, per member, and the caller's other devices receive `conversation_upserted`. Non-members get `404 conversation_not_found`. |

`Presence { status: available|busy|dnd|away|offline, message?, message_expires_at? }`; the expiry is shown only while the message is. Effective status, in this order: `offline` when the user has no open socket for longer than `VIETMEET_PRESENCE_OFFLINE_SECONDS` (default 60); the manual status if set (it also wins over a meeting, so a Do-not-disturb user stays Do not disturb); `busy` while admitted in a meeting or call; `away` while idle; else `available`. A message past its expiry disappears without a write.

Socket event `presence_changed { user_id, presence }` goes to every connected user of the same organisation who opened the socket with `GET /ws?presence=1` (a plain `/ws` never receives it, so existing clients and tests see no new events) when someone's effective presence changes (a user seen for the first time, and the change to offline, count). It is sent at once after the user's own `PUT`, and otherwise by a background pass every two seconds, so joining or leaving a meeting, opening or closing the last socket and message expiry show within a few seconds. A client reads `GET /presence` for the people on screen after (re)connecting. Presence is kept in memory and rebuilt from the database and the open sockets, so a single API instance is assumed, as for the socket hub.

OS notifications are desktop-only (`notify-rust` on Linux/macOS, WinRT toasts on Windows); click opens `vietmeet://chat/{id}`, `vietmeet://channel/{team}/{channel}/{message}`, `vietmeet://call/{id}` or `vietmeet://join/{code}`. The desktop decides locally from data it already has: no toast when the window has focus, none while the user's own status is `dnd`, none for a conversation with `muted` unless the message mentions the user; every item still appears in Activity.

F-Eco forwarding. When `VIETMEET_FORWARD_NOTIFICATIONS=1`, a background pass every second reads Activity items created since its last position (`notification_cursor`) and queues a `notification_outbox` row for each `mention`, `missed_call` or `meeting_invite` item that is unread, under five minutes old, and whose user has no open socket at that moment. There is at most one row per Activity item. The payload has the kind, the actor's display name and the conversation, call or meeting reference, never message text. A worker sends due rows through the F-Eco client. The F-Eco notification API is an open item (§6), so the client is a stub that accepts everything. A failed send is retried after `VIETMEET_NOTIFY_RETRY_SECONDS` (default 60) doubling each time up to an hour, at most 10 attempts, and never touches the Activity item. For tests only: `VIETMEET_FECO_NOTIFY_FAIL_FIRST=1` rejects each row's first attempt, and `GET /dev/notifications` (`404` unless dev sign-in is on) lists the caller's rows as `[{ kind, attempts, sent }]`.

### 3.13 M16–M17: account, packaging, admin

M16 endpoints (relative to `/api/v1`, no token):

| Request | Result |
| --- | --- |
| `GET /auth/config` | `AuthConfig { dev_sign_in: bool, feco?: { authorize_url?, client_id? } }`. `feco` is present when F-Eco sign-in works on this server; the launch-code flow needs nothing from it, the browser flow needs both fields (`VIETMEET_FECO_AUTHORIZE_URL`, `VIETMEET_FECO_CLIENT_ID`). A release build shows only the methods listed here. |
| `POST /auth/feco/exchange { launch_code }` or `{ code, code_verifier, redirect_uri }` | `200 Session`. `launch_code` is what F-Launcher passes to the app; the other form is the browser PKCE flow. An empty or oversized field returns `400 invalid_request`; a code the issuer refuses (unknown, expired, already used) or an identity it cannot vouch for returns `400 invalid_grant`, after which the client offers browser sign-in; an issuer that cannot be reached returns `503 unavailable`; a deleted user returns `403 forbidden`; the same email under another sub of the organisation returns `409 already_exists`. `404 not_found` when F-Eco sign-in is not configured. |

The API sends the code to the issuer and gets back `FecoIdentity { org_id, org_name?, sub, name, email, admin }`. `sub` is pairwise (stable per user for VietMeet). `(org_id, sub)` maps to one user (`orgs.feco_org_id`, `users.feco_sub`); both are created on first sign-in, and the name, email and `admin` (stored as `users.is_admin`) are refreshed on every sign-in. Organisations never see each other's users. Every exchange creates a new session; the response is otherwise like dev sign-in.

The real issuer is `POST {VIETMEET_FECO_URL}/v1/exchange` with `Authorization: Bearer ${VIETMEET_FECO_CLIENT_SECRET}` and the request body above; a `2xx` answer carries the `FecoIdentity` as JSON, a `4xx` means the code is refused, anything else is `unavailable`. This wire format is our assumption because the F-Eco and F-SDK specifications are not in this repo (§6 item 4); changing it only touches `Issuer::Http`. For development and CI `VIETMEET_FECO_STUB=1` accepts codes of the form `stub:<FecoIdentity as JSON>` (`FecoIdentity::stub_code`), each usable once; it only takes effect together with `VIETMEET_DEV_AUTH=1`, so a release configuration cannot honour stub codes. Dev sign-in stays available for review and CI and answers `404` unless `VIETMEET_DEV_AUTH=1`.

Desktop (frontend task 16.3): stores the session token with `keyring` (Windows Credential Manager, macOS Keychain, Secret Service), keeps per-account data under `FECO_APP_DATA_DIR`, ships `integrations/f-eco/f-app.toml`, registers the `vietmeet://` scheme, has no updater, and hides dev sign-in when `auth/config` says `dev_sign_in: false`.

M17 endpoints (relative to `/api/v1`):

| Request | Result |
| --- | --- |
| `GET /admin/policies` | `200 Policies { lobby_default: everyone|invitees_bypass|org_bypass, recording_allowed: bool, max_file_mb: u32, quota_gb: f64 }`. Settings never saved come back as the defaults `invitees_bypass`, `true`, 25 and 5. Users who are not administrators (`User.is_admin`) get `403 forbidden`. |
| `PUT /admin/policies Policies` | `200 Policies`. It replaces all four values. `max_file_mb` must be 1 to 25 and `quota_gb` 0 to 5 and finite, so an organisation can only be stricter than the M13 hard caps; otherwise `400 invalid_request` and nothing is saved. Non-administrators get `403`. |
| `POST /webhooks/feco` | `200 WebhookAck { duplicate }`. No bearer token. |

Enforcement: a meeting created without a `lobby` takes `lobby_default` (M8); existing meetings and explicit choices are unchanged. `recording_allowed = false` makes `PUT /meetings/{code}/recording` return `403 recording_disabled` (M11). `max_file_mb` (1 MB = 1,000,000 bytes) is checked with the 25,000,000-byte hard cap when an upload starts and `quota_gb` (1 GB = 10^9 bytes) is the total of every unexpired file version uploaded by the organisation, including reservations; either returns `413 payload_too_large` or `422 quota_exceeded` (M13). Lowering a limit never touches files already stored.

The webhook is signed with a shared secret (`VIETMEET_FECO_WEBHOOK_SECRET`; without it the endpoint answers `404`). The header `X-FEco-Signature: sha256=<hex>` carries the HMAC-SHA256 of the raw body; a missing or wrong signature returns `401 invalid_token` and nothing is read or stored. The body is `{ "event_id", "type", "org_id", "sub" }` (`org_id` and `sub` as in `FecoIdentity`); a malformed body returns `400`. The signature scheme and body are our assumption, because the F-Eco specification is not in this repo (§6 item 4); only `admin::signed` and the `Event` struct depend on it. The event id is inserted into `webhook_events` in the same transaction as the effects (`ON CONFLICT DO NOTHING`); an id seen before returns `200 { duplicate: true }` with no side effects. `consent.revoked` revokes every session of the user and closes their sockets. `user.deleted` does the same, sets `deleted_at`, renames the user to "Người dùng đã bị xóa" (`DELETED_USER_NAME`) and replaces the email, so messages keep a placeholder author, the directory no longer lists them and the same F-Eco account gets `403` at sign-in. Events for unknown users and other types are recorded and ignored.

## 4. Milestone plan (WBS order)

Each milestone is sized for one Backend and one Frontend worker in about one day. Frontend starts against `FakeV1Client` fixtures from the contract types, then switches to the real API when Backend merges. Dates are targets; 9.3 was planned 10–17/12 and is already late (see §6).

| M | WBS | Target | Scope (VS-FEAT-01 rows) |
|---|---|---|---|
| M1 | 9.3 | 16–17/12 | Dev sign-in, directory, 1:1 and group chat, real-time delivery, catch-up, Teams shell (row 6) |
| M2 | 9.3 | 18/12 | Markdown, @mentions, reactions, quote reply, pins (rows 7, 8) |
| M3 | 9.3 | 19/12 | Edit, delete, drafts, local versions, offline read and send queue (rows 9, 10) |
| M4 | 9.3 | 20/12 | Unaccented search online and offline (row 11) |
| M5 | 9.2 | 21/12 | Activity feed, filters, read state (rows 4, 5) |
| M6 | 9.4 | 22/12 | Teams, roles, standard and private channels (row 13) |
| M7 | 9.4 | 23/12 | Posts, replies, announcements, reply lock, Notes, links (rows 14, 15) |
| M8 | 9.5 | 24/12 | Signed-in meetings, Meet now, scheduling, Lịch tab, deep link, meeting chat (row 17) |
| M9 | 9.5 | 26/12 | Lobby and roles, presenter-only share (rows 19, 24) |
| M10 | 9.5 | 28–29/12 | Layouts, simulcast, hand raise, reactions, attendance CSV (rows 20, 21, 22, 23) |
| M11 | 9.6 | 30/12 | Local recording and notice (row 33) |
| M12 | 9.7, 9.8 | 31/12 | Calls, history, speed dial; device check and switching, noise suppression, network indicator (rows 36, 39) |
| M13 | 9.9 | 02/01 | Upload, send, download, Files tab, limits, quota (row 41) |
| M14 | 9.9 | 05/01 | Comments, preview, channel versions (rows 41, 42) |
| M15 | 9.10 | 06/01 | Presence, status message, OS notifications, mute, F-Eco forwarding (rows 44, 45) |
| M16 | 9.11 | 07/01 | F-Eco sign-in, keychain, per-account data, f-app.toml (row 48) |
| M17 | 9.12 | 07/01 | Policies, lifecycle webhooks (row 49) |
| — | 9.13 | 08–13/01 | Scenario test runs on Windows and macOS builds, bug fixing |
| — | 9.14 | 13–15/01 | Signed packages, release notes, M3 hand-over |

### M1 — Chat core (9.3)

- **Scope:** row 6; spec `chat`: Start a 1:1 or group chat; Real-time message delivery; Catch up after reconnecting. `account-packaging`: Development sign-in.
- **Backend:** migration `0003_identity_chat.sql` (orgs, users, sessions, conversations, members, messages, conversation_events); session extractor; `/auth/dev`, `/auth/logout`, `/me`, `/users`; conversations and messages endpoints of §3.2; `Hub` with per-user broadcast; `/ws` with hello, events and 4401 on revoke; `V1Client` HTTP + socket in `vietmeet-client` (with `FakeV1Client`); integration tests against Compose.
- **Frontend:** Teams shell (app bar, list pane, content pane, top bar) using `theme.rs`; dev sign-in screen (name + email; remembered in config); chat list with unread badge; new chat dialog with people picker; conversation view with the PoC IME-safe composer; pending/sent/failed states; the sync algorithm of §3.1 (in memory, SQLite comes in M3); the PoC "Họp" start/pre-join/meeting views reachable from the Lịch app-bar button unchanged.
- **Done means:** two desktops signed in as different users exchange messages in 1:1 and group chats live; killing and restoring the API shows missed messages once; scenario tests for the M1 requirements pass in CI; PoC meeting still works.
- **Tests:** API integration tests (`crates/vietmeet-client/tests/v1_chat.rs`, Compose, run by the new `stack` CI job); `vietmeet-core` contract fixtures; desktop unit tests for sync buffering and gap detection with `FakeV1Client`.

### M2 — Rich chat (9.3)

- **Scope:** rows 7, 8; Markdown formatting; @mentions; Reactions; Quote reply; Pin messages.
- **Backend:** migration for mentions, reactions, pins; §3.3 endpoints and events; mention filtering to members.
- **Frontend:** Markdown renderer (`pulldown-cmark` → egui layout, code blocks monospace); `@` suggestion popup; reaction bar and picker; reply-with-quote; pinned list header.
- **Done means:** scenarios for those requirements pass; raw HTML and `javascript:` links shown as text.
- **Tests:** API integration tests per endpoint; renderer unit tests with hostile input.

### M3 — Edit, delete, offline (9.3)

- **Scope:** rows 9, 10; Edit; Delete; Local version history; Drafts; Read chats offline; Send while offline.
- **Backend:** §3.4 endpoints and events; `Message.deleted` scrubbing.
- **Frontend:** SQLite store (`rusqlite`, bundled) per account; persist conversations, messages, cursors; outbox replay; drafts; version history panel; offline banner.
- **Done means:** sending two messages offline then reconnecting delivers each once in order; restart restores drafts and cached chats; account switch shows no other account's data.
- **Tests:** desktop unit tests for store and outbox (temp dirs); API integration tests for edit/delete authorisation and idempotent delete.

### M4 — Search (9.3)

- **Scope:** row 11; Vietnamese unaccented search.
- **Backend:** `unaccent`, `pg_trgm`, `vm_unaccent`, indexes; `/search`.
- **Frontend:** top-bar search with result groups; FTS5 index fed by the store; offline label.
- **Done means:** `bien ban hop` finds "Biên bản họp" online and offline; `đ` folding covered.
- **Tests:** API tests with Vietnamese fixtures incl. `đ`; FTS5 unit tests.

### M5 — Activity (9.2)

- **Scope:** rows 4, 5; Activity feed; Open the source; Filters; Read state.
- **Backend:** `activity` table; creation inside mention, reply, reaction transactions; §3.6 endpoints and events.
- **Frontend:** Activity list with filter chips, unread badge on the app bar, open-to-source navigation with highlight.
- **Done means:** a mention shows on the other user's Activity live and navigates to the message; counts agree across two devices.
- **Tests:** API integration tests per kind and filter; navigation unit tests with fakes.

### M6 — Teams and channels (9.4)

- **Scope:** row 13; Create a team; Membership and roles; Standard channels; Private channels.
- **Backend:** migration; §3.7 M6 endpoints; visibility rules applied in `GET /conversations`, `/events`, `/search` and socket fan-out.
- **Frontend:** Teams list with expandable channels; team and channel creation dialogs; member management; channel view reusing the conversation view.
- **Done means:** a non-member of a private channel cannot see it in list, socket or search.
- **Tests:** API integration tests for each permission rule, including last owner.

### M7 — Posts, Notes, links (9.4)

- **Scope:** rows 14, 15; Threaded posts; Announcements; Lock replies; Notes tab; Pinned links (Files tab arrives in M13).
- **Backend:** thread columns; `/posts`; lock; notes with optimistic version; links.
- **Frontend:** channel Posts tab (post cards with collapsed replies), announcement composer, Notes editor with preview and local versions, link tabs that open the system browser.
- **Done means:** two members editing a note concurrently get a conflict, not a silent overwrite.
- **Tests:** API integration tests; note-conflict and URL validation unit tests.

### M8 — Meetings and calendar (9.5)

- **Scope:** row 17; Meet now; Schedule; Calendar tab; Join by link or code; `poc-meeting` MODIFIED entry; Meeting chat history.
- **Backend:** migration extending `meetings` and `participants`; session-authenticated PoC routes; §3.8 M8 endpoints; meeting conversation; drop PoC chat routes after the desktop switch in the same milestone.
- **Frontend:** Lịch tab (day/week, Join button rule), schedule dialog with people picker and time zone, Meet now, copy link, `vietmeet://` handler (single-instance forwarding), meeting chat panel using the conversation view.
- **Done means:** a scheduled meeting appears for the invitee and both join from Lịch; the deep link opens pre-join; anonymous join is refused.
- **Tests:** API integration tests (PoC compose tests updated to sign in first; that is an implementer integration test, not a scenario test); deep-link parsing unit tests.

### M9 — Lobby and roles (9.5)

- **Scope:** rows 19, 24; Meeting roles; Presenter-only sharing; Lobby.
- **Backend:** participant states; admit/deny/remove/role endpoints; grants by role; LiveKit RoomService client.
- **Frontend:** lobby waiting screen, lobby list for organizers with Cho vào/Từ chối, participant panel with role menu, share button disabled with reason.
- **Done means:** a denied user never receives a LiveKit token; demoting a sharer stops the share.
- **Tests:** API integration tests incl. token absence; LiveKit permission update checked against the Compose LiveKit.

### M10 — In-meeting features (9.5)

- **Scope:** rows 20, 21, 22, 23; Audio and video quality on weak networks; Video layouts; Raise hand; Live reactions; Attendance report.
- **Backend:** hand and reaction endpoints with rate limit; LiveKit webhook receiver and attendance; CSV export.
- **Frontend:** layout switcher (Gallery, Speaker, Pin), simulcast/adaptive stream options, raised-hand queue, floating reactions, network-quality-driven video pause notice.
- **Done means:** rejoin merges into one attendance row; four synthetic clients with a 500 kbit/s limit keep audio.
- **Tests:** API integration tests for attendance math and CSV encoding; bandwidth test via `tc` in a Linux container is done by the test agent on the build.

### M11 — Recording (9.6)

- **Scope:** row 33; Local meeting recording; Recording notice.
- **Backend:** recording flag endpoint, policy check, clear on leave webhook.
- **Frontend:** encoder spike first (half day), then recorder, red banner, pre-join notice, folder choice, disk-full handling.
- **Done means:** a two-minute recording plays in a common player; every participant saw the banner.
- **Tests:** API tests for policy and clearing; desktop test that writes a short synthetic recording and probes it.

### M12 — Calls and devices (9.7, 9.8)

- **Scope:** rows 36, 39; Place, answer or decline a call; Call history; Speed dial; Device check; Switch devices; Noise suppression; Network indicator.
- **Backend:** calls and speed dial endpoints, 45 s timer, missed-call Activity items.
- **Frontend:** call buttons in chat header, ringing window, Calls tab with history and speed dial; pre-join mic level and speaker test; in-meeting device menu; NS toggle; network indicator.
- **Done means:** accept on one device stops the other ringing; unplugging the camera keeps the call.
- **Tests:** API integration tests for call states and timeout (timer injectable); device code unit-tested with the synthetic media path.

### M13 — Files: send (9.9)

- **Scope:** row 41 (S0 part); Send a file; Files tab.
- **Backend:** MinIO bucket init in Compose; presigned upload and download; limits and quota; attachments on messages; Files list.
- **Frontend:** attach button and drag-and-drop, progress and retry, file cards, Files tab for chats and channels.
- **Done means:** a file round-trips byte-identical between two users; a non-member gets `404`.
- **Tests:** API integration tests against Compose MinIO; size and quota edge tests.

### M14 — Files: comments, preview, versions (9.9)

- **Scope:** rows 41 (S1), 42; Comments on a file; File preview; Channel file versions.
- **Backend:** versions on same-name channel uploads, comments endpoints and events, activity.
- **Frontend:** preview pane (image, PDF, Markdown), comments thread, versions list.
- **Done means:** second same-name upload shows v2 with v1 downloadable.
- **Tests:** API integration tests; preview unit tests with a damaged PDF fixture.

### M15 — Presence and notifications (9.10)

- **Scope:** rows 44, 45; Set presence; Automatic presence; Status message; OS notifications; Mute; F-Eco forwarding.
- **Backend:** presence table and effective-status computation; idle; expiry job; mute; outbox worker (F-Eco client stubbed until the API is known).
- **Frontend:** presence menu and dot everywhere a user appears; status message dialog; OS notifications with click-to-open; mute toggles; idle detection.
- **Done means:** joining a meeting turns the user Busy for others and back to Rảnh after.
- **Tests:** API integration tests incl. expiry with an injectable clock; notification routing unit tests.

### M16 — Sign-in and packaging (9.11)

- **Scope:** row 48; F-Eco sign-in; Session in OS credential store; Per-account local data; Updates only through F-Launcher.
- **Backend:** `/auth/feco/exchange`; user mapping by pairwise sub.
- **Frontend:** F-SDK launch-code and browser PKCE flows; `keyring`; per-account data folders; `f-app.toml`; dev sign-in hidden in release builds.
- **Done means:** started from F-Launcher with a test launch code, the user lands signed in; dev sign-in returns `404` with dev auth off.
- **Tests:** API tests with a stubbed F-Eco issuer; desktop unit tests for account folder isolation.

### M17 — Admin (9.12)

- **Scope:** row 49; Organisation policies; F-Eco lifecycle webhooks.
- **Backend:** policies endpoints and enforcement points (lobby default M8, recording M11, file size and quota M13); webhook receiver with signature and idempotency.
- **Frontend:** Cài đặt > Quản trị page for admins.
- **Done means:** replaying the same webhook twice changes nothing the second time; a bad signature is rejected.
- **Tests:** API integration tests for each policy and webhook case.

### 9.13 and 9.14

9.13 runs the scenario suites on Windows and macOS builds (CI matrix plus the test agent per `docs/quy-trinh/11-kiem-thu-va-xac-minh.md`) and fixes bugs through `fix-…` changes or in this change while open. 9.14 produces signed packages via `f-dev`, the release notes and the M3 hand-over.

## 5. Testing approach

- Scenario tests are written by the test agent from the approved delta specs (folder `tests/scenario/` per crate, test names quoting the scenario), not by the implementers.
- Implementers write unit tests and API integration tests. API integration tests run against the Compose stack (`crates/vietmeet-client/tests/*.rs`, `#[ignore = "requires the VietMeet Compose stack"]`) and run in the new `stack` CI job on `ubuntu-latest` with `scripts/dev.sh test`.
- Desktop screens are developed and unit-tested against `FakeV1Client`; real-device and IME checks stay with the test agent and the reviewer.
- Every bug fix starts with a failing test that reproduces it.

## 6. Risks and open decisions (owner)

1. **9.3 is late (decided 16/12).** Accept the slip (M1–M4 end about 20/12) and keep the milestone order.
2. **One large change (decided 16/12).** Keep ONE change `add-vietmeet-mvp` and apply it milestone by milestone with one PR per milestone.
3. **`add-vietmeet-v1` (decided 16/12).** Remove its MVP part (now covered by `add-vietmeet-mvp`) and keep only its Beta/GA parts as the post-MVP backlog.
4. **F-SDK and F-Eco APIs.** WBS 9.11 has 0.25 person-days. The F-SDK crate, test issuer and F-Eco notification and webhook signature formats are not in this repo. Until they arrive, dev sign-in carries all milestones and M15/M16/M17 use stubs.
5. **Organisation and admin source.** The MVP needs an org per user and an admin flag. Assumed: org from the F-Eco token claim, admin from F-Eco role or a server config list. Needs confirmation.
6. **Recording encoder and PDF renderer licences** (M11, M14) need a check before 9.14.
7. **Hosting.** Production API, LiveKit with TURN/TLS and MinIO are not part of this change; M3 delivery needs a hosting decision.

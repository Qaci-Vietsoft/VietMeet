# Handoff: Frontend (M2 rich chat, M3 edit/delete/offline, M4 search, M5 activity, M6 teams)

## Branches and PRs (each stacked on the previous; merge, never force-push)
- M2 `XyzHuy/add-rich-chat-frontend`, PR #9 → `add-vietmeet-mvp`.
- M3 `XyzHuy/add-offline-edit-delete-frontend`, PR #12 → M2 branch.
- M4 `XyzHuy/add-search-frontend` → M3 branch (also merges `XyzHuy/add-search-api`, PR #15), PR #17.
- M5 `XyzHuy/add-activity-frontend` → M4 branch, PR #18 (also merges `XyzHuy/add-activity-api`, the Backend M5 API).
- M6 `XyzHuy/add-teams-frontend` → M5 branch (PR `feat: add teams and channels UI`).

## Done
- M2: Markdown renderer (`markdown.rs`), mentions, reactions, reply-with-quote, pins.
- M3: per-account SQLite store (`local_store.rs`, `<data dir>/<sha256(account id)>/cache.db`), outbox replay in FIFO order with UUID v4 `client_id` (403/404 marks failed and continues), drafts (500 ms after last keystroke and on switch), version history panel, offline banner, edit and delete in the message menu.
  The temporary `RichChatClient` adapter is gone: the app uses `V1Client` (`react`, `pin`, `edit_message`, `delete_message`, `search`). Fixed: the server echo of my own reaction was counted twice.
- M4: top-bar search (`views/search.rs`, `search.rs`, `App::search_tick`). Debounce 250 ms, min 2 characters. Groups "Tin nhắn" and "Mọi người". Online: `V1Client::search`; offline or server error: FTS5 index in `cache.db` (`message_fts`, `unicode61 remove_diacritics 2` plus a Rust fold of `đ`→`d`, kept in step on every `upsert_message`, rebuilt for old caches) with the note "Kết quả chỉ từ thiết bị này." Click a message hit → opens the chat and scrolls to it; click a person → opens or creates the 1:1 chat.

- M5: `activity.rs` (feed state, filters, headline text), `views/activity.rs`. The feed lives in `ChatStore.activity`; the first 50 items and the unread count load after every (re)connect (`load_activity` in `sync.rs`); `activity_created` / `activity_read` update it live; read and read-all are optimistic and the echo is idempotent. Filters are applied on the client to the loaded items; "Tải thêm" pages with `before`. Click → marks read, opens the chat, scrolls to and highlights the message. App-bar badge = unread count.
- M6: **API adapter in `teams.rs`** because `vietmeet-core` / `vietmeet-client` have no M6 types and the server has no M6 routes yet: `Team`, `TeamMember`, `TeamRole`, `Channel`, trait `TeamsApi` (the §3.7 endpoints the UI uses) and `FakeTeams` (in memory, backed by the V1 fake for identity). `App.teams_api` is always `FakeTeams` for now, so teams do not persist across restarts and are not shared between users on a real server. UI: `views/teams.rs` (list pane with expandable channels, create team / create channel dialogs, members panel with roles, add, remove, leave; `last_owner` refused; `already_exists` shown in the dialog), the channel view = strip + `conversation_pane` on the channel's conversation. `FakeTeams` backs a channel with a group chat only when it has at least 3 people (the V1 fake's group minimum); smaller channels show a notice instead of a chat.

## Next / known gaps
- M6 swap-over: when the Backend M6 API lands, move the adapter types to `vietmeet-core`, add an HTTP `TeamsApi` in `vietmeet-client`, pass it into `App` instead of `FakeTeams`, delete `FakeTeams`/`take_conversation` and the "kênh chưa có hội thoại" notice (real channels arrive in `GET /conversations`). Team and channel socket events (`team_upserted`, `team_removed`) are not handled yet; the list reloads after the user's own changes only.
- Activity: kinds `file_comment`, `meeting_invite`, `meeting_changed` render a headline but have no open target; `missed_call` has no call UI yet.
- A message hit older than the loaded window does not scroll (the conversation pane has no "load around message" yet).
- "Tệp" (files) group is not shown; arrives with M13.
- `apps/desktop/tests/scenario/chat_m2_m4.rs` (test agent) are `todo!()` stubs and fail until the test agent fills them in.
- Real offline search through `App` is covered by FTS unit tests and a headless test of the device note; there is no headless test that flips the sync status to offline.

## Test commands
```sh
cargo fmt --all --check
# Desktop needs system libs; use the CI image:
sg docker -c "docker run --rm -v \"$PWD:/work\" -v \"$HOME/.cargo:/root/.cargo\" -w /work -e CARGO_HOME=/root/.cargo -e CC=clang-21 -e CXX=clang++-21 -e CARGO_TARGET_DIR=/work/target-docker vietmeet-desktop-ci:local cargo test --locked -p desktop --lib"
```
Same with `cargo test --locked --workspace` for everything.

## Gotchas
- `Id::new` is deprecated in egui 0.37; use `Id::unique` for fixed ids.
- Headless tests share one `FakeV1Client`; to inject server-side data send through it (see `send_via_fake` in `shell_tests.rs`).

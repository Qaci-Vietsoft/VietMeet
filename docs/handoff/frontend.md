# Handoff: Frontend (M2 rich chat, M3 edit/delete/offline, M4 search, M5 activity, M6 teams, M7 posts/notes/links, M8 meetings/calendar)

## Branches and PRs (each stacked on the previous; merge, never force-push)
- M2 `XyzHuy/add-rich-chat-frontend`, PR #9 → `add-vietmeet-mvp`.
- M3 `XyzHuy/add-offline-edit-delete-frontend`, PR #12 → M2 branch.
- M4 `XyzHuy/add-search-frontend` → M3 branch (also merges `XyzHuy/add-search-api`, PR #15), PR #17.
- M5 `XyzHuy/add-activity-frontend` → M4 branch, PR #18 (also merges `XyzHuy/add-activity-api`, the Backend M5 API).
- M6 `XyzHuy/add-teams-frontend` → M5 branch, PR #20.
- M7 `XyzHuy/add-posts-notes-links-frontend` → M6 branch, PR #23 (also merges `XyzHuy/add-posts-notes-links-api`, PR #22, which includes the M6 API, PR #21).
- M8 `XyzHuy/add-meetings-frontend` → M7 branch (PR `feat: add meetings and calendar UI`).

## Done
- M2: Markdown renderer (`markdown.rs`), mentions, reactions, reply-with-quote, pins.
- M3: per-account SQLite store (`local_store.rs`, `<data dir>/<sha256(account id)>/cache.db`), outbox replay in FIFO order with UUID v4 `client_id` (403/404 marks failed and continues), drafts (500 ms after last keystroke and on switch), version history panel, offline banner, edit and delete in the message menu.
  The temporary `RichChatClient` adapter is gone: the app uses `V1Client` (`react`, `pin`, `edit_message`, `delete_message`, `search`). Fixed: the server echo of my own reaction was counted twice.
- M4: top-bar search (`views/search.rs`, `search.rs`, `App::search_tick`). Debounce 250 ms, min 2 characters. Groups "Tin nhắn" and "Mọi người". Online: `V1Client::search`; offline or server error: FTS5 index in `cache.db` (`message_fts`, `unicode61 remove_diacritics 2` plus a Rust fold of `đ`→`d`, kept in step on every `upsert_message`, rebuilt for old caches) with the note "Kết quả chỉ từ thiết bị này." Click a message hit → opens the chat and scrolls to it; click a person → opens or creates the 1:1 chat.

- M5: `activity.rs` (feed state, filters, headline text), `views/activity.rs`. The feed lives in `ChatStore.activity`; the first 50 items and the unread count load after every (re)connect (`load_activity` in `sync.rs`); `activity_created` / `activity_read` update it live; read and read-all are optimistic and the echo is idempotent. Filters are applied on the client to the loaded items; "Tải thêm" pages with `before`. Click → marks read, opens the chat, scrolls to and highlights the message. App-bar badge = unread count.
- M6: `teams.rs` has the UI types, `TeamsApi` and `V1Teams` (maps the real `V1Client` M6 routes: `teams` + `team` detail, channels, members, roles); `views/teams.rs` (list pane with expandable channels, create team / channel dialogs, members panel with roles, add, remove, leave; `last_owner`, `already_exists` shown). The old in-memory `FakeTeams` is gone (the V1 fake has the routes now). `team_upserted` / `team_removed` set `ChatStore.teams_dirty`; `App::poll_sync_events` reloads the list.
- M7: `posts.rs` (UI types, `PostsApi`, `V1Posts` over the M7 routes, `PostsState`) and `views/posts.rs`. The channel view = strip + tabs: **Bài đăng** (post cards, last 2 replies collapsed, "Xem thêm n trả lời", full thread on expand, reply with quote, announcement composer with headline, lock/unlock replies; locked posts: only team owners reply), **Ghi chú** (Markdown note, Soạn/Xem trước, save with `base_version`; on `version_conflict` the note that won is fetched, the draft is kept and the user can "Tải lại bản mới" or "Sao chép nội dung của tôi"; versions seen on this device are kept in `cache.db` table `note_versions` and listed under "Phiên bản trước trên máy này"), and one tab per pinned link ("Mở trong trình duyệt" uses `egui` `open_url`, only `https://`). Any event of the open conversation (`message_created`, `post_updated`, `note_updated`, `links_changed`) goes into `ChatStore.dirty_conversations`, which marks `PostsState` for a reload; a 30 s reload is the safety net. The channel view no longer embeds the flat chat.
- M8: `meetings.rs` (types of design.md §3.8, `MeetingsApi`, `FakeMeetings`, `PocMeetings`, calendar rules, time parsing, deep-link parsing) and `views/calendar.rs` (Lịch tab: Họp ngay, Lên lịch họp dialog with title/date/start/end/time zone/invitee picker and time errors, week view Monday to Sunday with day sections, Join button from 10 min before until the end, meetings across midnight on both days, copy link, edit, cancel with confirmation, "Vào bằng mã" accepting a code, `https://…/m/{code}` or `vietmeet://join/{code}`). Joining goes to the PoC pre-join and meeting views (`App::join_meeting`; `App.meeting` keeps the link for "Sao chép liên kết" in pre-join and the meeting header). Deep link: command-line `vietmeet://join/{code}` opens pre-join after sign-in (`App.pending_join`); `single_instance.rs` forwards a link from a second process to the running one over a loopback port recorded in `<data dir>/instance.port`. In-meeting chat uses the meeting's conversation (`chat_panel.rs`) when `MeetingDetail.conversation_id` is set and in the sync store, else the PoC chat; meeting conversations also show in the Chat tab as "Cuộc họp" (history).

## Next / known gaps
- **M8 API swap-over** (no Backend M8 branch existed when this was written): move `MeetingDetail`/`NewMeeting`/kind types to `vietmeet-core`, add an HTTP `MeetingsApi` in `vietmeet-client`, pass it into `App::with_v1_client` instead of `FakeMeetings`/`PocMeetings`, delete both. Until then: with `VIETMEET_FAKE=1` meetings are in memory (not shared between users, `Họp ngay` always gives `demo-room`, the only room of the media fixture); against a real server only "Họp ngay" works (PoC create route) and the week list shows "Máy chủ chưa hỗ trợ lịch họp.". Join still uses the PoC `MeetingClient` (`Joined.chat_token` is unused by the new chat once the API drops it); the join by code checks the room with `MeetingClient::get`. `meeting_updated` socket events are not handled (no core variant yet): the week reloads every 30 s. Display name comes from the account (settings name set at sign-in).
- Time zones: only whole-hour zones without daylight saving (`meetings::ZONES`); the calendar always shows `Asia/Ho_Chi_Minh`.
- The `vietmeet://` protocol itself is registered by the installer (M16); `single_instance` only forwards links given as a command-line argument.
- Posts: only the first 50 posts (newest activity) load; no "load older" paging yet. Threads load up to 200 replies.
- Activity: kinds `file_comment`, `meeting_invite`, `meeting_changed` render a headline but have no open target (an invite could now open Lịch); `missed_call` has no call UI yet.
- A message hit older than the loaded window does not scroll (the conversation pane has no "load around message" yet).
- "Tệp" (files) group is not shown; arrives with M13.
- `apps/desktop/tests/scenario/chat_m2_m4.rs` (test agent) are `todo!()` stubs and fail until PR #19 lands.
- Real offline search through `App` is covered by FTS unit tests and a headless test of the device note; there is no headless test that flips the sync status to offline.
- Flaky once under full-suite load: `shell_tests::edit_version_history_delete_and_draft_switch` (timing; passes alone 3 of 3, passes in the next full run).

## Test commands
```sh
cargo fmt --all --check
# Desktop needs system libs; use the CI image:
sg docker -c "docker run --rm -v \"$PWD:/work\" -v \"$HOME/.cargo:/root/.cargo\" -w /work -e CARGO_HOME=/root/.cargo -e CC=clang-21 -e CXX=clang++-21 -e CARGO_TARGET_DIR=/work/target-docker vietmeet-desktop-ci:local cargo test --locked -p desktop --lib"
```
Same with `cargo test --locked --workspace` for everything.

## Gotchas
- `Id::new` is deprecated in egui 0.37; use `Id::unique` for fixed ids.
- Clippy is not in the CI image toolchain: run `rustup component add clippy` inside the container, then `cargo clippy --locked --workspace --all-targets -- -D warnings` (CI runs it).
- The shell test harness draws `shell_screen` regardless of `App.screen` (pre-join and meeting screens are not rendered there); `ShellHarness.meeting_panel` draws only the in-meeting chat panel.
- Headless tests share one `FakeV1Client`; to inject server-side data send through it (see `send_via_fake` in `shell_tests.rs`).

# Handoff: Frontend (M12 calls and devices, M11 recording, M2 rich chat, M3 edit/delete/offline, M4 search, M5 activity, M6 teams, M7 posts/notes/links, M8 meetings/calendar, M9 lobby and roles, M10 in-meeting features)

## Branches and PRs (each stacked on the previous; merge, never force-push)
- M2 `XyzHuy/add-rich-chat-frontend`, PR #9 → `add-vietmeet-mvp`.
- M3 `XyzHuy/add-offline-edit-delete-frontend`, PR #12 → M2 branch.
- M4 `XyzHuy/add-search-frontend` → M3 branch (also merges `XyzHuy/add-search-api`, PR #15), PR #17.
- M5 `XyzHuy/add-activity-frontend` → M4 branch, PR #18 (also merges `XyzHuy/add-activity-api`, the Backend M5 API).
- M6 `XyzHuy/add-teams-frontend` → M5 branch, PR #20.
- M7 `XyzHuy/add-posts-notes-links-frontend` → M6 branch, PR #23 (also merges `XyzHuy/add-posts-notes-links-api`, PR #22, which includes the M6 API, PR #21).
- M8 `XyzHuy/add-meetings-frontend` → M7 branch, PR #25.
- M9 `XyzHuy/add-lobby-roles-frontend` → M8 branch, PR #28 (`feat: add lobby and meeting roles UI`).
- M10 `XyzHuy/add-in-meeting-features-frontend` → M9 branch (`feat: add in-meeting features UI`).

- M11 `XyzHuy/add-recording-ui` → `XyzHuy/integrate-mvp`, PR #34 (it merges that branch and the Backend `XyzHuy/add-recording-notice-api`, PR #31).
- M12 `XyzHuy/add-calls-ui` → M11 branch (it merges `XyzHuy/add-calls-api`, PR #33, which contains #31, and `XyzHuy/integrate-mvp`).

## Device settings panel (2026-12-18)
`views/devices.rs::device_window` (toolbar "Thiết bị", meetings and 1:1 calls, spec "Device settings panel in a meeting or call"): speaker (picker, volume, mute, "Thử loa"), microphone (picker, live level, volume, mute state and "Tắt/Bật tiếng mic", "Thử mic" records 4 s and plays them back), camera, "Khử tiếng ồn". Volume and mute are the sound card's, via `media/volume.rs` (`pactl` on Linux; WebRTC has no volume control). Windows and macOS have no backend yet: the sliders give way to a note pointing to the system settings.

## Blocked (2026-12-17)
- PR #34 (M11) cannot go green yet: `integrate-mvp` (since `e9d54b7`) conflicts with the M11 API (#31) in `apps/api-rs/src/v1/meetings/attendance.rs` and `crates/vietmeet-client/tests/v1_in_meeting.rs`. A backend worker merges `integrate-mvp` into the M11/M12 API branches after #32 lands. Then: merge those into `XyzHuy/add-recording-ui`, merge that into `XyzHuy/add-calls-ui` (no force-push), run the workspace tests, mark #34 ready.
- PR #35 (M12) was green on `d7c705d`; M11 and M12 are not part of the first integration merge.
- M11 and M12 have no scenario tests yet (tasks 11.1, 12.1).

## Done
- M12: `views/calls.rs` (ringing and "Đang gọi" windows, call buttons in 1:1 and group chat headers, "Cuộc gọi" tab with speed dial, people/group search and history; `App::apply_call` is the one place a socket event or a poll changes call state). A connected call reuses the meeting screen (`calls.current`): no participant list, chat, hand, reactions or recording; leaving calls `end_call`. A missed-call Activity item opens the tab. `views/devices.rs` (speaker picker, "Thử loa", mic level meter, blocked-mic explanation, "Khử tiếng ồn", in-meeting "Thiết bị" window, list refresh every 3 s); `media/session.rs` switches devices and, with noise suppression off, captures the mic itself and runs `AudioProcessingModule` without NS. Header shows "Kết nối tốt" / "Mạng yếu" / "Mất kết nối" (a dot in very narrow windows). Uses the real `V1Client`.
  Not checked: a call or device switch against a real server and LiveKit (test runs stop at the media connection), real devices (switching, unplug, meter, ring tone, echo quality with NS off), permission denial on a real OS (macOS may give silence instead of an error), Windows and macOS at run time. No OS notification for a ringing call (M15).
- M11: `recording.rs` (mixer, `AudioBus`, VP8 + Opus + WebM writer on its own thread, disk-full), `media/audio_io.rs` (microphone and speaker outside WebRTC), `views/record.rs` (button "Ghi hình" for organizer and presenter, folder dialog, red banner in the meeting and on pre-join, saved-file window, stage capture through `Context::request_screenshot`). The notice goes up (`set_recording(true)`) before the file is written; the recording stops if the notice disappears, the role is lost or the meeting drops. Policy refusal is learned from the start call (`recording_disabled`).
  Not checked: a real window recording (stage capture runs only in a real `eframe` window), a real microphone, Windows and macOS at run time, a two-minute file in a desktop player. Known limits: the recorder's own microphone copy has no echo cancellation; if the mic choice id is not a PulseAudio name the default source is recorded.
- M2: Markdown renderer (`markdown.rs`), mentions, reactions, reply-with-quote, pins.
- M3: per-account SQLite store (`local_store.rs`, `<data dir>/<sha256(account id)>/cache.db`), outbox replay in FIFO order with UUID v4 `client_id` (403/404 marks failed and continues), drafts (500 ms after last keystroke and on switch), version history panel, offline banner, edit and delete in the message menu.
  The temporary `RichChatClient` adapter is gone: the app uses `V1Client` (`react`, `pin`, `edit_message`, `delete_message`, `search`). Fixed: the server echo of my own reaction was counted twice.
- M4: top-bar search (`views/search.rs`, `search.rs`, `App::search_tick`). Debounce 250 ms, min 2 characters. Groups "Tin nhắn" and "Mọi người". Online: `V1Client::search`; offline or server error: FTS5 index in `cache.db` (`message_fts`, `unicode61 remove_diacritics 2` plus a Rust fold of `đ`→`d`, kept in step on every `upsert_message`, rebuilt for old caches) with the note "Kết quả chỉ từ thiết bị này." Click a message hit → opens the chat and scrolls to it; click a person → opens or creates the 1:1 chat.

- M5: `activity.rs` (feed state, filters, headline text), `views/activity.rs`. The feed lives in `ChatStore.activity`; the first 50 items and the unread count load after every (re)connect (`load_activity` in `sync.rs`); `activity_created` / `activity_read` update it live; read and read-all are optimistic and the echo is idempotent. Filters are applied on the client to the loaded items; "Tải thêm" pages with `before`. Click → marks read, opens the chat, scrolls to and highlights the message. App-bar badge = unread count.
- M6: `teams.rs` has the UI types, `TeamsApi` and `V1Teams` (maps the real `V1Client` M6 routes: `teams` + `team` detail, channels, members, roles); `views/teams.rs` (list pane with expandable channels, create team / channel dialogs, members panel with roles, add, remove, leave; `last_owner`, `already_exists` shown). The old in-memory `FakeTeams` is gone (the V1 fake has the routes now). `team_upserted` / `team_removed` set `ChatStore.teams_dirty`; `App::poll_sync_events` reloads the list.
- M7: `posts.rs` (UI types, `PostsApi`, `V1Posts` over the M7 routes, `PostsState`) and `views/posts.rs`. The channel view = strip + tabs: **Bài đăng** (post cards, last 2 replies collapsed, "Xem thêm n trả lời", full thread on expand, reply with quote, announcement composer with headline, lock/unlock replies; locked posts: only team owners reply), **Ghi chú** (Markdown note, Soạn/Xem trước, save with `base_version`; on `version_conflict` the note that won is fetched, the draft is kept and the user can "Tải lại bản mới" or "Sao chép nội dung của tôi"; versions seen on this device are kept in `cache.db` table `note_versions` and listed under "Phiên bản trước trên máy này"), and one tab per pinned link ("Mở trong trình duyệt" uses `egui` `open_url`, only `https://`). Any event of the open conversation (`message_created`, `post_updated`, `note_updated`, `links_changed`) goes into `ChatStore.dirty_conversations`, which marks `PostsState` for a reload; a 30 s reload is the safety net. The channel view no longer embeds the flat chat.
- M8: `meetings.rs` (types of design.md §3.8, `MeetingsApi`, `FakeMeetings`, `PocMeetings`, calendar rules, time parsing, deep-link parsing) and `views/calendar.rs` (Lịch tab: Họp ngay, Lên lịch họp dialog with title/date/start/end/time zone/invitee picker and time errors, week view Monday to Sunday with day sections, Join button from 10 min before until the end, meetings across midnight on both days, copy link, edit, cancel with confirmation, "Vào bằng mã" accepting a code, `https://…/m/{code}` or `vietmeet://join/{code}`). Joining goes to the PoC pre-join and meeting views (`App::join_meeting`; `App.meeting` keeps the link for "Sao chép liên kết" in pre-join and the meeting header). Deep link: command-line `vietmeet://join/{code}` opens pre-join after sign-in (`App.pending_join`); `single_instance.rs` forwards a link from a second process to the running one over a loopback port recorded in `<data dir>/instance.port`. In-meeting chat uses the meeting's conversation (`chat_panel.rs`) when `MeetingDetail.conversation_id` is set and in the sync store, else the PoC chat; meeting conversations also show in the Chat tab as "Cuộc họp" (history).

- M9: `room.rs` has the §3.8 types (`Role`, `RoomParticipant`, `JoinOutcome`, `LobbyStatus`, `RoomSnapshot`), the rules (`Role::can_share/can_manage/assignable/can_remove`, `share_block`) and the `RoomApi` adapter (`FakeRoom` in memory, shared by every `App` that is given the same `room_api`; `PocRoom` = PoC join only, everything else `unsupported` and the UI then hides roles, hand, reactions and the people button). `App::join` goes through `RoomApi::join`: `Admitted` connects, `Lobby` sets `room.waiting` and `lobby_wait_screen` (in `views/people.rs`) is drawn instead of pre-join; `room_tick` (called from `logic`) checks the lobby or polls the room every 2 s. Organizer and co-host: `lobby_requests` over the stage, badge on "Mọi người", participant panel (`people_panel`) with role menu and "Mời ra". Share button: disabled with the reason for attendees (`share_block`), a role change to attendee while sharing sends `StopShare`, and a LiveKit `ParticipantPermissionChanged` without `screen_share` stops the share (`session.rs`, `View.share_denied`). `MeetingDetail.lobby` was added (fake: scheduled meetings have a lobby, "Họp ngay" has none) and `MeetingsApi::get`. Removed or denied people cannot join again (`lobby_denied`, `participant_removed`).
- M10: toolbar has Giơ tay, Cảm xúc (5 emoji, 5 per second), Bố cục (Lưới, Người nói, Ghim), Mọi người (9 buttons; captions only from 980 px wide). Layouts are client only (`room::main_tile`, `views/meeting.rs::split_stage`): speaker = last remote person with `speaking`, pin = click a tile (click again to unpin). Raised hands: badge with the queue place on the tile, "Giơ tay (n)" section in the panel, "Hạ tay" for organizer/co-host. Reactions float for 3.2 s (`paint_reactions`); my own is shown at once and the echo is skipped. Attendance: "Xuất điểm danh (CSV)" saves `<data dir>/exports/diem-danh-<code>.csv` as the server sends it (UTF-8 BOM). LiveKit: `adaptive_stream` and `dynacast` on, camera published with `simulcast: true`, local connection quality `Poor` shows "Mạng yếu: …" on the stage. The in-meeting chat panel is the M8 one (meeting conversation). No "together" layout: it is not in the spec.

## Integration (branch `XyzHuy/integrate-mvp`, PR #32 -> `add-vietmeet-mvp`)
- Carries M1-M10 (API and UI) in one branch. The notes above about `FakeMeetings`, `PocMeetings`, `FakeRoom`, `PocRoom`, `RoomApi` and the PoC chat are history: meetings, lobby, roles, hand, reactions, attendance and meeting chat call `V1Client` directly (`meetings.rs` `V1Meetings`, `room.rs` `join`/`snapshot`), and lobby/participant/reaction changes arrive as socket events (`app.rs` `apply_meeting_events`; 5 s poll as safety net).
- The PoC start screen, `VIETMEET_ROOM`, `VIETMEET_AUTOJOIN` and `scripts/poc-demo.sh` are removed. Two-window review: `docs/moi-truong-review.md`.
- Driven by hand on Linux (isolated X display, no camera/mic): sign-in, 1:1 and group chat, reaction, quote, edit, delete, search with and without diacritics, activity, team and channel post, Meet now, join by copied link, lobby admit, hand, reaction, attendance CSV, meeting chat.

## Next / known gaps
- Fixed and rechecked with two real windows: unread badges count only other people's messages (`ConversationState::unread_count`), floating meeting reactions are drawn on a card, and a participant whose LiveKit connection ends leaves the list (`attendance.rs` webhook -> `follow_connections`).
- A guest who closes the app while waiting in the lobby stays in the lobby list (no LiveKit connection yet, so no webhook).
- A cloud deployment must point the LiveKit webhook at `/livekit/webhook`, or closed apps stay listed.
- Not checked: real camera/mic/speaker, a real Vietnamese IME, screen share between two apps, Windows and macOS by hand.
- `vietmeet_client::MeetingClient` (PoC) has no user left in the app.
- Reactions use the first 5 of `REACTION_EMOJI` (`room::MEETING_EMOJI`); egui renders them monochrome.
- Time zones: only whole-hour zones without daylight saving (`meetings::ZONES`); the calendar always shows `Asia/Ho_Chi_Minh`.
- The `vietmeet://` protocol itself is registered by the installer (M16); `single_instance` only forwards links given as a command-line argument.
- Posts: only the first 50 posts (newest activity) load; no "load older" paging yet. Threads load up to 200 replies.
- Activity: kinds `file_comment`, `meeting_invite`, `meeting_changed` render a headline but have no open target (an invite could now open Lịch); `missed_call` opens the Calls tab.
- A message hit older than the loaded window does not scroll (the conversation pane has no "load around message" yet).
- "Tệp" (files) group is not shown; arrives with M13.
- Real offline search through `App` is covered by FTS unit tests and a headless test of the device note; there is no headless test that flips the sync status to offline.
- A headless test that waits for an async change must call `run_steps` again before its next click: the layout may have moved.
- A picked mention stays as `@[Tên](user_id)` in the composer and the edit box; previews show `@Tên` (`markdown::plain_mentions`).
- Channel conversations are also listed under Trò chuyện (they come from `GET /conversations`); whether they should be is a product question.

## Test commands
```sh
cargo fmt --all --check
# Desktop needs system libs; use the CI image:
sg docker -c "docker run --rm -v \"$PWD:/work\" -v \"$HOME/.cargo:/root/.cargo\" -w /work -e CARGO_HOME=/root/.cargo -e CC=clang-21 -e CXX=clang++-21 -e CARGO_TARGET_DIR=/work/target-docker vietmeet-desktop-ci:local cargo test --locked -p desktop --lib"
```
Call tests: `views/calls_tests.rs` (several `App`s on one `FakeV1Client`, synthetic media).
Same with `cargo test --locked --workspace` for everything.

## Gotchas
- `Id::new` is deprecated in egui 0.37; use `Id::unique` for fixed ids.
- Clippy is not in the CI image toolchain: run `rustup component add clippy` inside the container, then `cargo clippy --locked --workspace --all-targets -- -D warnings` (CI runs it).
- The shell test harness draws `shell_screen` regardless of `App.screen` (pre-join and meeting screens are not rendered there); `ShellHarness.meeting_panel` draws only the in-meeting chat panel.
- Two-app tests (`views/meeting/room_tests.rs`) give both `App`s the same `meetings_api` and `room_api` and drive them with `drive_for_test` + `room_tick`.
- Headless tests share one `FakeV1Client`; to inject server-side data send through it (see `send_via_fake` in `shell_tests.rs`).

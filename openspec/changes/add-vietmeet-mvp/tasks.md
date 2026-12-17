# Tasks: VietMeet MVP

Owners: **B** = Backend worker, **F** = Frontend worker, **T** = test agent (separate session, reads only the specs and the build). Scenario tests (T tasks) are written from the approved specs before implementation and are not edited by B or F. Each milestone's B and F tasks are at most one day each. Details per milestone: `design.md` §4.

## 0. Scaffold (this PR)

- [x] 0.1 Add M1 wire types in `crates/vietmeet-core/src/v1.rs` with JSON contract fixtures in `crates/vietmeet-core/tests/v1_contract.rs`
- [x] 0.2 Add `scripts/dev.sh` (up, test, down) and enable dev sign-in in the Compose API service
- [x] 0.3 Add the `stack` CI job running the Compose integration tests on `ubuntu-latest`

## 1. M1 — Chat core (9.3)

- [ ] 1.1 T: scenario tests for Start a 1:1 or group chat, Real-time message delivery, Catch up after reconnecting, Development sign-in
- [ ] 1.2 B: migration `0003`, session extractor, `/auth/dev`, `/auth/logout`, `/me`, `/users`
- [ ] 1.3 B: conversations, members, messages, events endpoints; `Hub`; `/ws`; integration tests
- [ ] 1.4 B: `V1Client` HTTP and socket transport, `FakeV1Client`
- [ ] 1.5 F: Teams shell (app bar, list pane, content pane, top bar) and dev sign-in screen
- [ ] 1.6 F: chat list, new chat dialog, conversation view, sync algorithm, unit tests

## 2. M2 — Rich chat (9.3)

- [ ] 2.1 T: scenario tests for Markdown formatting, @mentions, Reactions, Quote reply, Pin messages
- [x] 2.2 B: mentions, reactions, pins, replies; events; integration tests
- [ ] 2.3 F: Markdown renderer, mention picker, reactions, quote reply, pinned list; unit tests

## 3. M3 — Edit, delete, offline (9.3)

- [ ] 3.1 T: scenario tests for Edit, Delete, Local version history, Drafts, Read chats offline, Send while offline
- [x] 3.2 B: edit and delete endpoints and events; integration tests
- [x] 3.3 F: per-account SQLite store, outbox, drafts, version history, offline banner; unit tests

## 4. M4 — Search (9.3)

- [ ] 4.1 T: scenario tests for Vietnamese unaccented search
- [x] 4.2 B: `unaccent`/`pg_trgm` indexes and `/search`; integration tests
- [x] 4.3 F: search UI and FTS5 index; unit tests

## 5. M5 — Activity (9.2)

- [ ] 5.1 T: scenario tests for Activity feed, Open the source, Activity filters, Activity read state
- [x] 5.2 B: activity table, creation in source transactions, endpoints, events; integration tests
- [x] 5.3 F: Activity tab, filters, badge, navigation; unit tests

## 6. M6 — Teams and channels (9.4)

- [ ] 6.1 T: scenario tests for Create a team, Team membership and roles, Standard channels, Private channels
- [x] 6.2 B: teams, members, channels, visibility rules; integration tests
- [x] 6.3 F: Teams list, dialogs, member management, channel view; unit tests

## 7. M7 — Posts, Notes, links (9.4)

- [ ] 7.1 T: scenario tests for Threaded channel posts, Announcements, Lock replies, Channel Notes tab, Pinned links
- [x] 7.2 B: posts, replies, lock, notes, links; integration tests
- [x] 7.3 F: Posts tab, announcement composer, Notes editor, link tabs; unit tests

## 8. M8 — Meetings and calendar (9.5)

- [x] 8.1 T: scenario tests for Meet now, Schedule a meeting, Meetings calendar tab, Join by link or code, Meeting chat history, modified Display-name meeting entry
- [x] 8.2 B: meetings migration, signed-in join, scheduling endpoints, meeting conversation, PoC chat routes removed; integration tests
- [x] 8.3 F: Lịch tab, schedule dialog, Meet now, deep-link handler, meeting chat panel; unit tests

## 9. M9 — Lobby and roles (9.5)

- [x] 9.1 T: scenario tests for Meeting roles, Presenter-only sharing, Lobby
- [x] 9.2 B: participant states, admit/deny/remove/role, grants, LiveKit RoomService; integration tests
- [x] 9.3 F: lobby screens, participant panel, role menu, share rules; unit tests

## 10. M10 — In-meeting features (9.5)

- [x] 10.1 T: scenario tests for Audio and video quality on weak networks, Video layouts, Raise hand, Live reactions, Attendance report
- [x] 10.2 B: hand, reactions, LiveKit webhook, attendance CSV; integration tests
- [x] 10.3 F: layouts, simulcast and adaptive stream, hand queue, floating reactions, network notice; unit tests

## 11. M11 — Recording (9.6)

- [x] 11.1 T: server-testable scenarios for Local meeting recording, Recording notice
- [x] 11.2 B: recording flag, policy check, clear on leave; integration tests
- [x] 11.3 F: encoder spike and choice recorded in `design.md`
- [x] 11.4 F: recorder, banner, pre-join notice, disk-full handling; unit tests

## 12. M12 — Calls and devices (9.7, 9.8)

- [x] 12.1 T: server-testable scenarios for Place a call, Answer or decline a call, Call history, Speed dial, Device check before joining, Switch devices during a meeting, Noise suppression, Network indicator
- [x] 12.2 B: calls, timeout, history, speed dial, missed-call activity; integration tests
- [x] 12.3 F: call buttons, ringing, Calls tab, speed dial; unit tests
- [x] 12.4 F: device check, device switching, noise suppression, network indicator; unit tests
- [x] 12.5 F: device settings panel in meetings and calls (volume, mute state, mic level and test); unit tests

## 13. M13 — Files: send (9.9)

- [x] 13.1 T: server-testable scenarios for Send a file, Files tab
- [x] 13.2 B: MinIO bucket init, presigned upload and download, limits, quota, attachments, Files list; integration tests
- [x] 13.3 F: attach, progress, retry, file cards, Files tab; unit tests

## 14. M14 — Files: comments, preview, versions (9.9)

- [x] 14.1 T: server-testable scenarios for Comments on a file, File preview, Channel file versions
- [x] 14.2 B: versions, comments, activity; integration tests
- [x] 14.3 F: preview pane, comments thread, versions list; unit tests

## 15. M15 — Presence and notifications (9.10)

- [x] 15.1 T: server-testable scenarios for Set presence, Automatic presence, Status message, OS notifications, Mute a chat or channel, F-Eco notification forwarding
- [x] 15.2 B: presence, idle, expiry, mute, notification outbox; integration tests
- [x] 15.3 F: presence UI, status message, OS notifications, mute, idle detection; unit tests

## 16. M16 — Sign-in and packaging (9.11)

- [x] 16.1 T: server-testable scenarios for F-Eco sign-in, Session kept in the OS credential store, Per-account local data, Updates only through F-Launcher
- [x] 16.2 B: `/auth/feco/exchange` and user mapping; integration tests with a stub issuer
- [x] 16.3 F: F-SDK flows, keychain, account folders, `f-app.toml`, dev sign-in hidden in release; unit tests

## 17. M17 — Admin (9.12)

- [x] 17.1 T: server-testable scenarios for Organisation policies, F-Eco lifecycle webhooks
- [x] 17.2 B: policies and enforcement, webhook receiver; integration tests
- [x] 17.3 F: admin policies page; unit tests

## 18. Testing, fixes and release (9.13, 9.14)

- [ ] 18.1 Run the full test suite (regression) and `openspec validate --all --strict` on the release candidate
- [ ] 18.2 T: independent test agent run on Windows and macOS builds, `test-report.md` in this change
- [ ] 18.3 Fix bugs found, each with a reproducing test first
- [ ] 18.4 Signed packages via `f-dev`, release notes, hand-over for M3

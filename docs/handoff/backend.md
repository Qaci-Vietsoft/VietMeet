# Handoff: Backend (test wiring, M2–M16)

## Done
- Step 0 (PR #8): PR #4 scenario tests merged; compose `api-rs-prod` (dev auth off, port 18081); `scripts/dev.sh test` runs `development_mode_off` against it; `scripts/review-env.sh` + `docs/moi-truong-review.md`.
- M2 (branch XyzHuy/add-rich-chat-api): migration 0004, reactions, pins, mentions, quote replies, events, core types, V1Client/Http/Fake, integration tests `crates/vietmeet-client/tests/v1_rich_chat.rs`.

- M3 (branch XyzHuy/add-message-edit-delete-api): PATCH/DELETE /messages/{id}, events, event scrubbing, client + fake, tests `v1_edit_delete.rs`.
- M4 (branch XyzHuy/add-search-api): migration 0006, `GET /search`, `SearchQuery/SearchHit/SearchResults/FileSummary` core types, client + fake, tests `v1_search.rs`. `files` stays `[]` until M13. `before` = hits to skip.
- M5 (branch XyzHuy/add-activity-api): migration 0007, `/activity` (+ `unread-count`, `{id}/read`, `read-all`), items created in send/react transactions, `activity_created`/`activity_read` socket events, core + client + fake, tests `v1_activity.rs`. `ActivityItem.emoji` added. Desktop `sync.rs` got a no-op arm for the two new events (Frontend 5.3 replaces it).
- M6 (branch XyzHuy/add-teams-channels-api, PR #21): migration 0008, `/teams`, `/teams/{id}/members`, `/teams/{id}/channels`, `/channels/{id}` (+ `/members` for private channels), `team_upserted`/`team_removed`, core + client + fake (`fake/teams.rs`), tests `v1_teams.rs`. Channels are conversations of kind `channel`; visibility is conversation membership (standard channel: every team member; private: chosen members). Deleting a channel keeps rows, removes all members. Desktop `sync.rs` got no-op arms for the team events.
- M7 (branch XyzHuy/add-posts-notes-links-api, PR #22, stacked on #21): migration 0009, thread/announcement/lock on messages, `/posts`, `/replies`, `PATCH /messages/{id} { replies_locked }` (`lock_replies`), `/channels/{id}/note` (optimistic `base_version`), `/channels/{id}/links`, core + client + fake (`fake/posts.rs`), tests `v1_posts.rs`. design.md §3.7 has "Details fixed in M6/M7" (incl. `Post.last_activity_seq`, plain `409 version_conflict` for notes). Desktop `sync.rs` applies `post_updated`, ignores note/link events.

- Cloud sign-in gate (PR #26): `VIETMEET_DEV_INVITE_CODE` gates `POST /auth/dev` (header `X-VietMeet-Invite-Code`, constant-time compare, 10/min per IP and per email, `429 rate_limited`); `VIETMEET_TRUSTED_PROXY_HOPS` for the client IP behind Render. Compose `api-rs-gated` (port 18082, code `compose-test-invite`), tests `v1_auth_gate.rs` (`gated_` prefix, run by `scripts/dev.sh test` against that instance).
- M8 (branch XyzHuy/add-meetings-api, PR #26, stacked on #22): migration 0010, `/meetings` (create, list, get, patch, cancel, join, leave), `src/livekit.rs` (tokens by role), `src/v1/meetings.rs`, meeting chat = conversation kind `meeting`, `meeting_updated`, Activity `meeting_invite`/`meeting_changed`; PoC chat routes and `tests/compose.rs` removed; core + client + fake (`fake/meetings.rs`), tests `v1_meetings.rs`.
- M9 (branch XyzHuy/add-lobby-roles-api, stacked on M8): participants list, admit/deny, role change, remove, `lobby_changed`/`lobby_decision`/`participant_changed`, LiveKit `UpdateParticipant`/`RemoveParticipant` (Twirp, `LIVEKIT_URL`), tests `v1_lobby.rs` incl. `livekit::roles_reach_livekit_api` (needs the Compose LiveKit; `VIETMEET_LIVEKIT_URL`/`_KEY`/`_SECRET` override the defaults). design.md §3.8 has "Details fixed in M8/M9".

- M10 (branch XyzHuy/add-in-meeting-features-api, stacked on #27) adds migration 0011, hand order and `participant_changed`, ephemeral `meeting_reaction` with a per-participant rate limit, and attendance CSV for the organizer and co-hosts. See design.md §3.8 and `v1_in_meeting.rs`. The only desktop edit is the exhaustive event match arm.

- M11 adds migration 0012 and `set_recording` / `RecordingChanged` with policy, role, audit and signed disconnect handling. Recording files are local to the desktop. See design.md §3.9 and the recording tests in `v1_in_meeting.rs`.

- M12 adds migration 0013, call placement and decisions, persistent ring deadlines, missed-call Activity, history and speed dial. Frontend wires `V1Client::{place_call, accept_call, decline_call, end_call, calls, speed_dial, add_speed_dial, remove_speed_dial}` and `ServerEvent::{CallRinging, CallUpdated}`. The caller requests media from `accept_call` after seeing an active call. Device selection and audio processing live on the desktop. See design.md §3.10 and `v1_calls.rs`.

- M13 implements storage reservations, UTC Class A/B operation limits, private MinIO and opt-in R2, signed transfer URLs, attachments, listing, and file search. Migration `0014_files.sql` and design.md §3.11 describe the contract. The client uses `begin_file_upload → put_file → complete_file_upload`, then sends the returned file/version in `SendMessage.attachments`. `file_download → get_file` handles raw bytes. `files` returns the newest shared version of each file.

## Next
- Frontend M13 wires attach, progress, retry, file cards and Files tabs. M14 adds comments and preview. M10 uses the root `POST /livekit/webhook` with the LiveKit signing key and the raw-body hash. Compose configures that URL automatically. Attendance reflects LiveKit media connections, and CSV totals count overlapping devices once. The desktop SDK owns adaptive stream, dynacast and simulcast configuration.
- Frontend can wire `V1Client::{set_hand, lower_hand, send_meeting_reaction, attendance_csv}` and `ServerEvent::{ParticipantChanged, MeetingReaction}` to the in-meeting UI. Both hand methods return the updated `Participant`.
- (older) Backend M8 (meetings, design.md §3.8). Frontend 6.3 (Teams UI) and 7.3 (Posts, Notes, links) use the M6/M7 endpoints; `sync.rs` arms for the team and note/link events are placeholders. Missed-call, file-comment and meeting items are added by M8, M12, M14 through `activity::create`. Nothing open in M2-M5; Frontend tasks 2.3 and 3.3 use these endpoints.

## Test commands
- `scripts/dev.sh up && scripts/dev.sh test` (stack + integration + scenario tests)
- `cargo test -p vietmeet-client --test v1_in_meeting -- --ignored` (M10 against Compose, including signed webhook delivery and double-device/rejoin totals)
- `cargo test -p vietmeet-client -p vietmeet-core` (fixtures, fake client)
- Local API without Compose for the API: dev Postgres (port 15432) + Compose LiveKit; set also `LIVEKIT_URL=http://127.0.0.1:17880` (M9 calls the RoomService). Meeting tests: `cargo test -p vietmeet-client --test v1_meetings --test v1_lobby -- --ignored`
- Outside Compose: create a database in the dev Postgres, run `target/debug/api-rs` with `DATABASE_URL`, `LIVEKIT_*`, `VIETMEET_DEV_AUTH=1`, `VIETMEET_PORT=3072`, then `VIETMEET_API_URL=http://127.0.0.1:3072 cargo test -p vietmeet-client --tests -- --ignored --skip development_mode_off`
- `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check`

- M14 adds migration `0015_file_comments.sql`, `GET /files/{id}/versions`, `GET/POST /files/{id}/comments`, `ConversationEvent::FileComment` and the `file_comment` Activity item for the uploader. Client: `V1Client::{file_versions, file_comments, add_file_comment}`; errors `file_not_found` (404) and `file_deleted` (410). Frontend 14.3 renders preview, comments and versions; `sync.rs` ignores the new event until then. Tests: `v1_file_comments.rs`. See design.md §3.11.

- M15 adds migration `0016_presence.sql`, `PUT /me/presence`, `PUT /me/idle`, `GET /presence`, `PUT /conversations/{id}/mute`, `ServerEvent::PresenceChanged` and an F-Eco forwarder (stub client). Client: `V1Client::{set_presence, set_idle, presence, set_muted}` (`muted` was already in `ConversationSummary`) and `HttpV1Client::dev_notifications`. The desktop decides OS notifications locally (focus, own `dnd`, `muted`, mentions). `sync.rs` ignores `presence_changed` until task 15.3. Compose `api-rs` runs with a 2 s offline grace, forwarding on and the first forward failing, for `v1_presence.rs`. See design.md §3.12.

- M16 adds migration `0017_feco_orgs.sql`, `GET /auth/config` and `POST /auth/feco/exchange` (launch code or PKCE code → `Session`; `(org, pairwise sub)` → user). Client: `V1Client::{feco_exchange, auth_config}`. Compose `api-rs` accepts stub codes (`FecoIdentity::stub_code`, single use, dev mode only), which is how the tests and the desktop fixture sign in without F-Eco; the real issuer wire format (`VIETMEET_FECO_URL`) is an assumption, see design.md §3.13 and §6. The keychain, account folders, `f-app.toml`, URL scheme and hiding dev sign-in are frontend task 16.3.

## M13 verification and configuration
- PR #36 stacks on PR #33. The fake-client, MinIO round-trip, HEAD validation, and isolated caps tests pass. Independent M13 scenario tests are pending. The full Linux workspace run encounters the 11 M2–M4 desktop scenario stubs inherited from the base branch.
- `scripts/dev.sh up && scripts/dev.sh test` runs the main MinIO flow, the HEAD/oversize check on a local MinIO object, and the caps flow against an isolated API on `API_FILES_CAPS_PORT` (18083 by default). The caps API has disposable PostgreSQL and MinIO state so counters start at zero on each run. When working beside another Compose stack, set a separate project name, port set, and `VIETMEET_API_IMAGE` tag.
- On the cloud test stack, R2 is disabled until `VIETMEET_R2_ENABLED=1`. It needs `VIETMEET_R2_ENDPOINT` (HTTPS S3 root), `VIETMEET_R2_BUCKET`, `VIETMEET_R2_ACCESS_KEY_ID` and `VIETMEET_R2_SECRET_ACCESS_KEY`. Use the dedicated private Standard bucket and one shared accounting database for its API instances. The account-wide R2 allowance includes any other workloads on the account. Keep the bucket private and the supplied credential restricted to that bucket. Local Compose supplies the equivalents under `VIETMEET_FILES_*`.
- For either prefix, the limit suffixes are `MAX_FILE_BYTES`, `USER_MAX_BYTES`, `GLOBAL_MAX_BYTES`, `MONTHLY_MAX_CLASS_A`, `MONTHLY_MAX_CLASS_B`, `PRESIGN_TTL_SECONDS` and `UPLOADS_PER_USER_PER_MINUTE`. The values in design.md §3.11 are the defaults and upper bounds.
- Reservations count toward all storage quotas until the API confirms deletion, including when storage is unreachable. The sweep retries cleanup. Files remain attached to historical messages if their storage retention expires.

## Gotchas
- The M9 base's Ubuntu/Windows CI fails on the 11 unfinished desktop M2–M4 scenarios. The M10 test agent owns meeting layout and bandwidth scenario verification.
- A removed user can still use a token minted before removal until it expires (two minutes); `RemoveParticipant` disconnects them but LiveKit has no ban. Their next token needs the lobby.
- `v1_teams::create_api` can fail when run in parallel with the other flows (same-nanosecond email); rerun it alone. It passed on rerun.
- The per-email sign-in limit shares the code path of the per-IP limit; only the latter is covered by an integration test (the unit test covers the window).
- A channel member who is a team owner but not in a private channel gets `404`, by design; only the channel owner manages a private channel's members.
- `v1_chat::socket_refuses_app_frames_and_expires_without_pongs` fails against an API run directly on the host (connection reset instead of the close frame) but passes against Compose; not caused by M6/M7.
- The desktop crate does not build without GTK/glib dev packages locally; CI builds it.

# Handoff: Backend (test wiring, M2-M7)

## Done
- Step 0 (PR #8): PR #4 scenario tests merged; compose `api-rs-prod` (dev auth off, port 18081); `scripts/dev.sh test` runs `development_mode_off` against it; `scripts/review-env.sh` + `docs/moi-truong-review.md`.
- M2 (branch XyzHuy/add-rich-chat-api): migration 0004, reactions, pins, mentions, quote replies, events, core types, V1Client/Http/Fake, integration tests `crates/vietmeet-client/tests/v1_rich_chat.rs`.

- M3 (branch XyzHuy/add-message-edit-delete-api): PATCH/DELETE /messages/{id}, events, event scrubbing, client + fake, tests `v1_edit_delete.rs`.
- M4 (branch XyzHuy/add-search-api): migration 0006, `GET /search`, `SearchQuery/SearchHit/SearchResults/FileSummary` core types, client + fake, tests `v1_search.rs`. `files` stays `[]` until M13. `before` = hits to skip.
- M5 (branch XyzHuy/add-activity-api): migration 0007, `/activity` (+ `unread-count`, `{id}/read`, `read-all`), items created in send/react transactions, `activity_created`/`activity_read` socket events, core + client + fake, tests `v1_activity.rs`. `ActivityItem.emoji` added. Desktop `sync.rs` got a no-op arm for the two new events (Frontend 5.3 replaces it).
- M6 (branch XyzHuy/add-teams-channels-api, PR #21): migration 0008, `/teams`, `/teams/{id}/members`, `/teams/{id}/channels`, `/channels/{id}` (+ `/members` for private channels), `team_upserted`/`team_removed`, core + client + fake (`fake/teams.rs`), tests `v1_teams.rs`. Channels are conversations of kind `channel`; visibility is conversation membership (standard channel: every team member; private: chosen members). Deleting a channel keeps rows, removes all members. Desktop `sync.rs` got no-op arms for the team events.
- M7 (branch XyzHuy/add-posts-notes-links-api, PR #22, stacked on #21): migration 0009, thread/announcement/lock on messages, `/posts`, `/replies`, `PATCH /messages/{id} { replies_locked }` (`lock_replies`), `/channels/{id}/note` (optimistic `base_version`), `/channels/{id}/links`, core + client + fake (`fake/posts.rs`), tests `v1_posts.rs`. design.md §3.7 has "Details fixed in M6/M7" (incl. `Post.last_activity_seq`, plain `409 version_conflict` for notes). Desktop `sync.rs` applies `post_updated`, ignores note/link events.

## Next
- Backend M8 next (meetings, design.md §3.8). Frontend 6.3 (Teams UI) and 7.3 (Posts, Notes, links) use the M6/M7 endpoints; `sync.rs` arms for the team and note/link events are placeholders. Missed-call, file-comment and meeting items are added by M8, M12, M14 through `activity::create`. Nothing open in M2-M5; Frontend tasks 2.3 and 3.3 use these endpoints.

## Test commands
- `scripts/dev.sh up && scripts/dev.sh test` (stack + integration + scenario tests)
- `cargo test -p vietmeet-client -p vietmeet-core` (fixtures, fake client)
- Outside Compose: create a database in the dev Postgres, run `target/debug/api-rs` with `DATABASE_URL`, `LIVEKIT_*`, `VIETMEET_DEV_AUTH=1`, `VIETMEET_PORT=3072`, then `VIETMEET_API_URL=http://127.0.0.1:3072 cargo test -p vietmeet-client --tests -- --ignored --skip development_mode_off`
- `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check`

## Gotchas
- A channel member who is a team owner but not in a private channel gets `404`, by design; only the channel owner manages a private channel's members.
- `v1_chat::socket_refuses_app_frames_and_expires_without_pongs` fails against an API run directly on the host (connection reset instead of the close frame) but passes against Compose; not caused by M6/M7.
- The desktop crate does not build without GTK/glib dev packages locally; CI builds it.

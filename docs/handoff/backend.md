# Handoff: Backend (test wiring, M2, M3, M4)

## Done
- Step 0 (PR #8): PR #4 scenario tests merged; compose `api-rs-prod` (dev auth off, port 18081); `scripts/dev.sh test` runs `development_mode_off` against it; `scripts/review-env.sh` + `docs/moi-truong-review.md`.
- M2 (branch XyzHuy/add-rich-chat-api): migration 0004, reactions, pins, mentions, quote replies, events, core types, V1Client/Http/Fake, integration tests `crates/vietmeet-client/tests/v1_rich_chat.rs`.

- M3 (branch XyzHuy/add-message-edit-delete-api): PATCH/DELETE /messages/{id}, events, event scrubbing, client + fake, tests `v1_edit_delete.rs`.
- M4 (branch XyzHuy/add-search-api): migration 0006, `GET /search`, `SearchQuery/SearchHit/SearchResults/FileSummary` core types, client + fake, tests `v1_search.rs`. `files` stays `[]` until M13. `before` = hits to skip.

## Next
- Nothing for Backend in M2/M3; Frontend tasks 2.3 and 3.3 use these endpoints.

## Test commands
- `scripts/dev.sh up && scripts/dev.sh test` (stack + integration + scenario tests)
- `cargo test -p vietmeet-client -p vietmeet-core` (fixtures, fake client)
- `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check`

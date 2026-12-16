# Handoff: Backend (test wiring, M2, M3)

## Done
- Step 0 (PR #8): PR #4 scenario tests merged; compose `api-rs-prod` (dev auth off, port 18081); `scripts/dev.sh test` runs `development_mode_off` against it; `scripts/review-env.sh` + `docs/moi-truong-review.md`.
- M2 (branch XyzHuy/add-rich-chat-api): migration 0004, reactions, pins, mentions, quote replies, events, core types, V1Client/Http/Fake, integration tests `crates/vietmeet-client/tests/v1_rich_chat.rs`.

## Next
- M3 edit/delete API (tasks 3.2), stacked on the M2 branch.

## Test commands
- `scripts/dev.sh up && scripts/dev.sh test` (stack + integration + scenario tests)
- `cargo test -p vietmeet-client -p vietmeet-core` (fixtures, fake client)
- `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check`

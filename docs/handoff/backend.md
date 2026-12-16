# Handoff: Backend (M2, M3, test wiring)

## Done
- Step 0: PR #4 scenario tests merged in; compose has `api-rs-prod` (dev auth off, port 18081); `scripts/dev.sh test` runs `development_mode_off` against it; `scripts/review-env.sh` + `docs/moi-truong-review.md`.

## Next
- M2 rich chat (reactions, pins, mentions, reply quote), then M3 edit/delete.

## Test commands
- `scripts/dev.sh up && scripts/dev.sh test`
- `cargo test --workspace` (unit), `cargo clippy --workspace --all-targets -- -D warnings`, `cargo fmt --all --check`

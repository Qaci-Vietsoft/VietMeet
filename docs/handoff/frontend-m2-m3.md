# Handoff: Frontend M2 ("Rich chat") & M3 ("Edit, delete, offline")

## Done
- **M2 (`XyzHuy/add-rich-chat-frontend`, PR #9 targeting `add-vietmeet-mvp`, draft):**
  - Merged `origin/add-vietmeet-mvp` (containing M1 PR #5 & #6).
  - CommonMark Markdown renderer (`apps/desktop/src/markdown.rs`) using `pulldown-cmark` → egui layout: bold, italic, inline code, monospace code blocks, bulleted/numbered lists, blockquotes, safe links (`https:`, `http:` showing URL, `mailto:`), raw HTML and `javascript:`/`data:`/`file:` links shown verbatim as non-clickable plain text, `@[Tên](user_id)` highlighted for allowed members and plain text for non-members.
  - `@` mention suggestion popup (Vietnamese unaccented matching) inserting `@[Tên](user_id)` and populating `SendMessage.mentions`.
  - Reaction bar and inline emoji picker, reply-with-quote (with jump-to-original and deleted-original placeholder), pinned messages header drawer and 20-pin limit notice.
  - `RichChatClient` adapter (`apps/desktop/src/rich_client.rs`, `HttpRichClient` + `FakeRichClient`) until Backend M2 methods merge into `V1Client`/`FakeV1Client`.
  - Set `MissingGlyphPolicy::Tofu` in `apps/desktop/src/fonts.rs` so emojis never panic in debug builds.
  - Local checks: `cargo fmt --all --check`, `cargo check --locked -p desktop --all-targets` (`-D warnings`), `cargo test --locked -p desktop` (38 passed, 0 failed, 1 ignored Compose test).
  - CI on PR #9: `desktop (ubuntu-latest)` and `stack` passed; `macos-latest` and `windows-latest` were still pending at handoff time.
- **M3 (`XyzHuy/add-offline-edit-delete-frontend`, stacked on `XyzHuy/add-rich-chat-frontend`, draft PR):**
  - Per-account SQLite store (`apps/desktop/src/local_store.rs`, `rusqlite` bundled) at `<data_dir>/<sha256(account_id)>/cache.db` storing conversations, messages, cursors, outbox, drafts, and message versions.
  - `FECO_APP_DATA_DIR` prioritized over `VIETMEET_DATA_DIR` in `apps/desktop/src/config.rs` per `design.md` §1.6.
  - Outbox replay in strict FIFO (`local_id ASC`) order with UUID v4 `client_id`; transport errors stay pending for reconnect; server rejections (`403`/`404`) mark failed and continue to next item.
  - Drafts saved 500 ms after last keystroke and immediately on conversation switch/sign-out; cleared on send.
  - Message edit (`Sửa` inline editor) and delete (`Xóa`) actions in `apps/desktop/src/views/conversation.rs`, `RichChatClient` `edit_message`/`delete_message` (`PATCH`/`DELETE /api/v1/messages/{id}`), local version history recorded on `message_edited` and deleted on `message_deleted`, version history panel opened from `Đã chỉnh sửa`, and offline banner when reconnecting.
  - Unit tests in `local_store.rs` (temp dirs: isolation, drafts, outbox, versions), `sync.rs` (offline outbox replay in order + continue after 403), and `shell_tests.rs` (headless egui edit/version history/delete/draft switch).

## Next
1. Verify `cargo test --locked --workspace` passes on `XyzHuy/add-offline-edit-delete-frontend` (43/44 passed before fixing 3rd member in `offline_outbox_replays_in_order_and_continues_after_403`; re-run in progress at stop time).
2. Check CI green on PR #9 (`XyzHuy/add-rich-chat-frontend`) and the stacked M3 PR, then mark both PRs ready for review (`gh pr ready`).
3. Once Backend M2/M3 branch lands on `origin`, merge it in (no force-push) and replace `RichChatClient` adapter calls with the shared `V1Client`/`FakeV1Client` methods.
4. Run M2–M3 scenario tests from `origin/XyzHuy/test-m2-m4-scenario-tests` (currently `todo!()` stubs in `apps/desktop/tests/scenario/chat_m2_m4.rs`).

## Test commands
```sh
cargo fmt --all --check
sg docker -c "docker run --rm -v \"$PWD:/work\" -v \"$HOME/.cargo:/root/.cargo\" -w /work -e CARGO_HOME=/root/.cargo -e CC=clang-21 -e CXX=clang++-21 -e CARGO_TARGET_DIR=/work/target-docker vietmeet-desktop-ci:local cargo test --locked -p desktop"
sg docker -c "docker run --rm -v \"$PWD:/work\" -v \"$HOME/.cargo:/root/.cargo\" -w /work -e CARGO_HOME=/root/.cargo -e CC=clang-21 -e CXX=clang++-21 -e CARGO_TARGET_DIR=/work/target-docker vietmeet-desktop-ci:local cargo test --locked --workspace"
```

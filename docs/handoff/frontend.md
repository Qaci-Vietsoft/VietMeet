# Handoff: Frontend (M2 rich chat, M3 edit/delete/offline, M4 search)

## Branches and PRs (each stacked on the previous; merge, never force-push)
- M2 `XyzHuy/add-rich-chat-frontend`, PR #9 → `add-vietmeet-mvp`.
- M3 `XyzHuy/add-offline-edit-delete-frontend`, PR #12 → M2 branch.
- M4 `XyzHuy/add-search-frontend` → M3 branch (also merges `XyzHuy/add-search-api`, PR #15).

## Done
- M2: Markdown renderer (`markdown.rs`), mentions, reactions, reply-with-quote, pins.
- M3: per-account SQLite store (`local_store.rs`, `<data dir>/<sha256(account id)>/cache.db`), outbox replay in FIFO order with UUID v4 `client_id` (403/404 marks failed and continues), drafts (500 ms after last keystroke and on switch), version history panel, offline banner, edit and delete in the message menu.
  The temporary `RichChatClient` adapter is gone: the app uses `V1Client` (`react`, `pin`, `edit_message`, `delete_message`, `search`). Fixed: the server echo of my own reaction was counted twice.
- M4: top-bar search (`views/search.rs`, `search.rs`, `App::search_tick`). Debounce 250 ms, min 2 characters. Groups "Tin nhắn" and "Mọi người". Online: `V1Client::search`; offline or server error: FTS5 index in `cache.db` (`message_fts`, `unicode61 remove_diacritics 2` plus a Rust fold of `đ`→`d`, kept in step on every `upsert_message`, rebuilt for old caches) with the note "Kết quả chỉ từ thiết bị này." Click a message hit → opens the chat and scrolls to it; click a person → opens or creates the 1:1 chat.

## Next / known gaps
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

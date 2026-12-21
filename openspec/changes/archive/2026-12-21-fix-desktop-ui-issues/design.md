# Design: Fix desktop UI issues

- **Call note** (`views/calls.rs`): `CallsState.note_seen` is set when the Calls tab draws the note. The pop-up logic clears a seen note once the tab is left, so only notes the user has not seen pop up.
- **Profile menu** (`views/shell.rs`): the status form sits in a `ScrollArea` capped to the window height; the sign-out and close buttons are pinned under it. Close on Escape, or on a press outside the window that is not on the avatar and not while a drop-down is open (`Popup::is_any_open` before the window is drawn).
- **Action row** (`views/conversation.rs`): `MenuButton` with a small "…" button.
- **Lobby** (`views/prejoin.rs`): the panel takes the full height; settings scroll in a `ScrollArea` of the remaining height, actions are drawn below it.
- **Chat list** (`sync.rs`, `views/shell.rs`): `ConversationState::in_chat_list`, `ChatStore::chat_list_ids`, `chat_unread`, `channel_unread`; `hold_order` keeps drawn rows in place while `rect_contains_pointer` is true.
- **Activity badge** (`views/shell.rs`): `App.shown_tab` detects the frame in which Hoạt động is left; the loaded feed is then marked read (`mark_all_activity_read`, same path as the button).
- **Emoji** (`fonts.rs`, `Cargo.toml`): egui does not forward epaint's `color_fonts`, so `epaint` is a direct dependency with that feature. The first existing system colour emoji font is added to the font stacks ahead of the bundled monochrome font.

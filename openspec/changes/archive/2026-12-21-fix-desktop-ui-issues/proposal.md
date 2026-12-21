# Change: Fix desktop UI issues found in the v0.1.0 user test

## Process metadata

- **App:** VietMeet (VietSoft / V-Eco).
- **VS-FEAT-01:** `01-doi-chieu-menu-microsoft-google.xlsx`, sheet `VietMeet`, tabs Trò chuyện, Nhóm, Cuộc gọi, Hoạt động, Lịch (behaviour of existing rows; no new row).
- **WBS:** to be set by the PIC (follow-up of the v0.1.0 test release).
- **Branch:** `fix-desktop-ui-issues`.
- **Found by:** a hands-on test of the v0.1.0 desktop build at 1100x720.

## Why

A tester used v0.1.0 for a day and hit nine problems in the desktop UI: a stale pop-up, a profile menu that cannot be dismissed and runs off the window, a message action row that wraps badly, a wrong placeholder, offers of actions that cannot succeed, a lobby that overflows 720 px, a chat list cluttered with meeting and channel chats that reorders under the mouse, badges and fields that keep old state, and emoji drawn as dots.

## What Changes

- "Cuộc gọi đã kết thúc" is shown once: if the Calls tab already showed it, leaving the tab dismisses it instead of popping it up on the next screen.
- The profile menu opens below the top bar, scrolls when the window is short, keeps "Đăng xuất" in view, and closes on Escape or a click outside it.
- Message actions: "Cảm xúc" and "Trả lời" stay in the row; "Ghim", "Sửa" and "Xóa" move into a "…" menu.
- The channel dialog's placeholder is a channel example ("Ví dụ: Báo cáo tuần").
- The only owner of a team is not offered "Đặt làm thành viên" for themself.
- The meeting lobby fits a 720 px window: the device settings scroll, "Tham gia" and "Quay lại" stay in view.
- The Trò chuyện list shows direct and group chats only, plus meeting chats that have messages; channels are under Nhóm only (their unread count moves to the Nhóm button). The list keeps its order while the pointer is over it.
- Leaving the Hoạt động tab marks the loaded feed read; the Quay số nhanh list can be filled from the call history with "+"; the join-by-code field is cleared after a meeting.
- Emoji are drawn in colour when the system has a colour emoji font (Linux Noto Color Emoji, Windows Segoe UI Emoji, macOS Apple Color Emoji); otherwise the bundled monochrome font is used as before.

## Out of Scope

- Channel creation by members stays allowed: the spec says any team member may create a channel, no policy limits it, and the server (`POST /teams/{id}/channels`) already only checks membership. Nothing is hidden.
- No change to the API, the wire format or the server.
- Release workflows, packaging, `--version`, recording and camera.
- Bundling a colour emoji font (about 10 MB): left to a later decision.

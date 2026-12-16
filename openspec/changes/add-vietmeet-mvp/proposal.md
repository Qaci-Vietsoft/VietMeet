# Change: Add the VietMeet MVP (Wave 1)

## Process metadata

- **App:** VietMeet (VietSoft / F-Eco).
- **VS-FEAT-01:** `01-doi-chieu-menu-microsoft-google.xlsx`, sheet `VietMeet` (columns Tab/khu vực, Tính năng ở Microsoft Teams, VietMeet, Mã, Đợt). This change covers every row whose `Đợt` is `MVP`:

  | Tab | Rows | WBS |
  |---|---|---|
  | Hoạt động (Activity) | 4, 5 | 9.2 |
  | Trò chuyện (Chat) | 6, 7, 8, 9, 10, 11 | 9.3 |
  | Nhóm & Kênh (Teams) | 13, 14, 15 | 9.4 |
  | Lịch & Cuộc họp | 17, 19, 20, 21, 22, 23, 24 | 9.5 |
  | Ghi hình & Chép lời | 33 | 9.6 |
  | Cuộc gọi (Calls) | 36 | 9.7 |
  | Thiết bị & Âm thanh | 39 | 9.8 |
  | Tệp (Files) | 41, 42 | 9.9 |
  | Trạng thái & Thông báo | 44, 45 | 9.10 |
  | Cài đặt & Đóng gói | 48 | 9.11 |
  | Quản trị & Bảo mật | 49 | 9.12 |

- **WBS:** work package 9, rows 9.2–9.14 (sheet `WBS & Gantt`), milestone **M3 = 2027-01-15**. 9.13 (Kiểm thử & sửa lỗi) and 9.14 (Đóng gói & phát hành) are delivery steps for the rows above and add no rows of their own.
- **ADR:** [docs/adr/0001-vietmeet-architecture.md](../../../docs/adr/0001-vietmeet-architecture.md).
- **Builds on:** the archived PoC change `add-vietmeet-poc` and the `poc-meeting` spec.

## Why

The PoC proved native media, window sharing and Vietnamese room chat for anonymous display-name rooms. Users need the Teams-shaped product around it: signed-in people, persistent chats, teams and channels, scheduled meetings with a lobby, calls, files, presence and notifications. The MVP rows of VS-FEAT-01 define that product for milestone M3.

## What changes

- Sign-in with an F-Eco account and a per-account local data folder; a development sign-in for local work and tests only.
- Activity feed with filters and read state.
- 1:1 and group chat in real time, Markdown and @mentions, reactions, quote replies, pins, edit and delete, drafts, local version history, offline reading and an offline send queue, and Vietnamese unaccented search.
- Teams with owners and members, standard and private channels, threaded posts, announcements, reply locks, and Posts, Files and Notes tabs with pinned HTTPS links.
- Meetings: Meet now and scheduled meetings with join links, a meetings calendar tab, lobby and roles, layouts, raise hand, live reactions, meeting chat history, attendance CSV, and window/screen sharing kept from the PoC.
- Local recording with a mandatory notice to every participant.
- 1:1 and group calls from chat or the Calls tab, call history and speed dial.
- Device check before joining, device switching during a meeting, noise suppression and a network indicator.
- Files: send in chats and channels, comments on a file, a Files tab, preview of images, PDF and Markdown, and version history for same-name uploads in a channel.
- Presence with automatic Busy in meetings and calls, a status message with expiry, OS notifications that open the right place, and muting a chat or channel.
- Organisation policies (lobby default, recording permission, storage quota) and idempotent F-Eco lifecycle webhooks.
- The `poc-meeting` entry requirement changes from anonymous display-name entry to signed-in entry.

## Not in this change

- Rows with `Đợt` Beta or GA: side threads and scheduled send (row 12), shared channels (16), VietCalendar event integration (18), system audio and presenter modes (25), annotation and remote control (26), polls and Q&A (27), breakout rooms (28), whiteboard (29), E2EE (30), Together mode (31), webinars (32), hold/transfer/voicemail (37), background blur (40), share links (43), webhooks and connectors (47), guests (50), audit logs and retention (51).
- AI features: live captions, transcription and recap (rows 34, 35) and any AI call. VietMeet has no AI features.
- Rows marked `Không`: PSTN/SIP (row 38) and third-party apps or bots (row 46).
- Server-side recording (Egress), mobile apps, Vietnamese spell-check (listed in `docs/teams-parity.md` but not in the VS-FEAT-01 MVP rows).
- Running a production server, public TURN/TLS deployment and the Viet Dragon AI listing: 9.14 prepares the package; hosting is an owner decision.

## Capabilities

- **New:** `activity`, `chat`, `teams-channels`, `meetings`, `recording`, `calls`, `media-devices`, `files`, `presence-notifications`, `account-packaging`, `admin-policies`.
- **Modified:** `poc-meeting` (signed-in entry).

## Impact

- `apps/api-rs`: new modules, migrations `0003`+ in `apps/api-rs/migrations/`, MinIO use.
- `crates/vietmeet-core`: new `v1` wire module shared by API and desktop; the contract is §3 of `design.md`.
- `crates/vietmeet-client`: new `V1Client` transport next to the PoC `MeetingClient`.
- `apps/desktop`: Teams-style shell (app bar, list pane, content pane) using the existing VietSoft tokens in `theme.rs`; the PoC meeting views move under the Calendar/meeting flow.
- `infra/docker-compose.yml`, `scripts/dev.sh`, CI: a stack integration job on GitHub-hosted runners.
- `openspec/changes/add-vietmeet-v1` still lists the MVP as milestone 1. Owner decision: narrow that change to Beta/GA or close it once this change is approved.

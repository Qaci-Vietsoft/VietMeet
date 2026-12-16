# Change: Add VietMeet v1 product specification (Microsoft Teams desktop counterpart)

## Process Metadata

- **App:** VietMeet (VietSoft / F-Eco ecosystem)
- **VS-FEAT-01:** Tab `VietMeet` in `01-doi-chieu-menu-microsoft-google.xlsx` currently has 0 rows; full feature list is tracked in `Vietsoft_WBS_Timeline.xlsx`, sheet `Chi tiết tính năng`, rows 310–355 (`MET-01.1`–`MET-12.3`) and [docs/teams-parity.md](../../../docs/teams-parity.md). Reverses the online-meeting exclusion on tab `Ý xuyên suốt`, row 13 (owner decision 2026-12-09).
- **WBS:** Work package `9` (`9.1`–`9.14`, sheet `WBS & Gantt`, rows 133–147; target milestone **M3 — 2027-01-15**).
- **Related ADR:** [docs/adr/0001-vietmeet-architecture.md](../../../docs/adr/0001-vietmeet-architecture.md)

## Why

The VietSoft productivity suite (F-Eco ecosystem) needs a native desktop online meeting and team collaboration application (**VietMeet**) that serves as a 1:1 desktop counterpart to **Microsoft Teams**. On 2026-12-09, the owner explicitly reversed an earlier cross-suite scoping sheet that excluded online meetings and video infrastructure, commissioning VietMeet so users can communicate via chat, teams/channels, audio/video meetings, calls, and shared files—and later attach VietMeet meeting rooms directly to **VietCalendar** events.

## What Changes

> **Note (2026-12-16):** The MVP (Wave 1) scope has moved to [`add-vietmeet-mvp`](../add-vietmeet-mvp/proposal.md). This change now holds the **Beta and GA** post-MVP backlog only.

This specification defines the Beta and GA post-MVP backlog across 11 capabilities:

- **Native desktop & F-Eco integration:** Rust + `egui`/`eframe` (`wgpu`) desktop app for Windows and macOS (Linux nice-to-have), F-SDK SSO (launch code + PKCE), OS keychain token storage, `FECO_APP_DATA_DIR` offline cache and local version history, TUF-only updates via F-Launcher.
- **Messaging & structured collaboration:** 1:1/group Chat with rich formatting, reactions, replies/threads, Vietnamese full-text search, and offline send queue; Teams & Channels with threaded posts, announcements, tabs, files, and channel notes.
- **Real-time audio/video meetings & calls:** Self-hosted LiveKit SFU with TURN/TLS, instant/scheduled meetings, `vietmeet://join/{code}` deep links, lobby/waiting room, host/presenter/attendee roles, gallery/speaker/Together layouts, screen/window sharing, hand raise, live reactions, meeting chat, polls, Q&A, breakout rooms, whiteboard, attendance reports, optional E2EE, and 1:1/group VoIP calls (excluding PSTN telephony).
- **Recording & accessibility:** Local-first recording with mandatory consent banner (optional server-side Egress in GA); OS voice dictation/read-aloud at Beta.
- **Files, notifications, VietCalendar & admin:** File sharing tiers S0/S1 at MVP and S3 shareable links at Beta; Activity feed, OS notifications, and F-Eco forwarding; VietCalendar Room Provisioning API (respecting F-Eco pairwise `sub`); workspace admin policies, guest access controls, audit logging, F-Eco lifecycle webhooks (`consent.revoked`, `user.deleted`), and no third-party code execution in MVP.

## Out of Scope

- **AI features:** No live captions, transcription, meeting summaries, translation, Copilot, AI plugins, `vs-ai-client`, or AI MCP server (owner decision 2026-12-09).
- **PSTN / SIP telephony:** No phone dial-in, outbound PSTN calling, or SIP trunking in v1.
- **Third-party code in desktop app:** No third-party app store, bots, or third-party code execution in MVP.
- **Native mobile app:** Out of scope for MVP–GA (to be evaluated post-GA).
- **Implementation code:** Spec-only change; no source code or infrastructure yet.

## Capabilities

- **Added:**
  - `identity-presence`
  - `chat`
  - `teams-channels`
  - `meetings`
  - `calls`
  - `media-devices`
  - `screen-share`
  - `recording-transcripts`
  - `files`
  - `calendar-integration`
  - `admin-policies`

## Impact

- `docs/adr/0001-vietmeet-architecture.md`: Architecture Decision Record documenting desktop stack, LiveKit SFU, Rust Axum backend, VietCalendar room API, F-Eco packaging, infra sizing, and PoC exit criteria.
- `docs/teams-parity.md`: Vietnamese Microsoft Teams ↔ VietMeet parity comparison table (`9. VietMeet ↔ Microsoft Teams`).
- Future implementation workspace (not yet created in this spec-only change): `Cargo.toml`, `apps/desktop`, `apps/api-rs`, `crates/vietmeet-core`, `crates/vietmeet-client`, `integrations/f-eco/f-app.toml`, `infra/docker-compose.yml`.

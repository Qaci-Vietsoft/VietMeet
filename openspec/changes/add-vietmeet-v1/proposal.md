# Change: Add VietMeet v1 product specification (Microsoft Teams desktop counterpart)

## Why

The VietSoft productivity suite (F-Eco ecosystem) needs a native desktop online meeting and team collaboration application (**VietMeet**) that serves as a 1:1 desktop counterpart to **Microsoft Teams**. On 2026-12-09, the owner explicitly reversed an earlier cross-suite scoping sheet that excluded online meetings and video infrastructure, commissioning VietMeet so users can communicate via chat, teams/channels, audio/video meetings, calls, and shared files—and later attach VietMeet meeting rooms directly to **VietCalendar** events.

## What Changes

This specification defines the complete v1 target product across 13 capabilities, phased across **PoC → MVP (Wave 1) → Beta → GA**, adhering to VietSoft and F-Eco rules:

- **Native desktop & F-Eco integration:** Rust + `egui`/`eframe` (`wgpu`) desktop app for Windows and macOS (Linux nice-to-have), F-SDK SSO (launch code + PKCE), OS keychain token storage, `FECO_APP_DATA_DIR` offline cache and local version history, TUF-only updates via F-Launcher.
- **Messaging & structured collaboration:** 1:1/group Chat with rich formatting, reactions, replies/threads, Vietnamese full-text search, and offline send queue; Teams & Channels with threaded posts, announcements, tabs, files, and channel notes.
- **Real-time audio/video meetings & calls:** Self-hosted LiveKit SFU with TURN/TLS, instant/scheduled meetings, `vietmeet://join/{code}` deep links, lobby/waiting room, host/presenter/attendee roles, gallery/speaker/Together layouts, screen/window sharing, hand raise, live reactions, meeting chat, polls, Q&A, breakout rooms, whiteboard, attendance reports, optional E2EE, and 1:1/group VoIP calls (excluding PSTN telephony).
- **Recording, captions & AI plug-in:** Local-first recording with mandatory consent banner (optional server-side Egress in GA); live captions, post-meeting transcription, meeting recap, and translation strictly via user-configured AI plug-ins (local models, user's own API key, or MCP); OS voice dictation/read-aloud at Beta; suite Vietnamese spell-check.
- **Files, notifications, VietCalendar & admin:** File sharing tiers S0/S1 at MVP and S3 shareable links at Beta; Activity feed, OS notifications, and F-Eco forwarding; VietCalendar Room Provisioning API (respecting F-Eco pairwise `sub`); workspace admin policies, guest access controls, audit logging, F-Eco lifecycle webhooks (`consent.revoked`, `user.deleted`), and no third-party code execution in MVP.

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
  - `notifications`
  - `calendar-integration`
  - `admin-policies`
  - `ai-plugin`

## Impact

- `docs/adr/0001-vietmeet-architecture.md`: Architecture Decision Record documenting desktop stack, LiveKit SFU, Rust Axum backend, VietCalendar room API, F-Eco packaging, infra sizing, and PoC exit criteria.
- `docs/teams-parity.md`: Vietnamese Microsoft Teams ↔ VietMeet parity comparison table (`9. VietMeet ↔ Microsoft Teams`).
- Future implementation workspace (not yet created in this spec-only change): `Cargo.toml`, `apps/desktop`, `apps/api-rs`, `crates/vietmeet-core`, `crates/vietmeet-client`, `crates/vietmeet-ai-plugin`, `integrations/f-eco/f-app.toml`, `infra/docker-compose.yml`.

# Tasks: VietMeet v1 Delivery Plan (PoC → MVP → Beta → GA)

## Milestone 0: PoC (Architecture & Risk Validation)
Implementation, contracts and verification for 0.1–0.5 are tracked in [add-vietmeet-poc](../add-vietmeet-poc/tasks.md).

- [ ] 0.1 Bootstrap Cargo workspace (`Cargo.toml`, `crates/vietmeet-core`, `crates/vietmeet-client`, `apps/desktop`, `apps/api-rs`) and `infra/docker-compose.yml` (PostgreSQL, Redis, MinIO, LiveKit Server).
- [ ] 0.2 Verify cross-platform CI matrix (`ubuntu-latest`, `windows-latest`, `macos-latest`) building `apps/desktop` with `eframe` (`wgpu`) and `livekit` Rust SDK prebuilt binaries.
- [ ] 0.3 Implement minimal room join (`POST /api/v1/meetings/{code}/join` minting LiveKit JWT) and `wgpu` remote video tile rendering in `apps/desktop` (2–4 clients with camera + mic).
- [ ] 0.4 Implement desktop/window screen capture via `livekit::webrtc::desktop_capturer` and verify macOS ScreenCaptureKit / Windows DXGI capture.
- [ ] 0.5 Implement basic PostgreSQL + WebSocket meeting chat and run Vietnamese IME QA (Windows Unikey/Telex, macOS Telex/VNI) on `egui` composer.

## Milestone 2: Beta (Wave 2 — Collaboration Depth & VietCalendar)

- [ ] 2.1 **VietCalendar Integration:** Implement `POST/PATCH/DELETE /api/v1/integrations/calendar/rooms` (correlated by `external_event_id` + verified email), in-app Calendar view synced with VietCalendar, and one-click `vietmeet://join/{code}` launch.
- [ ] 2.3 **OS Accessibility:** OS voice dictation & read-aloud.
- [ ] 2.4 **Advanced Meetings:** Polls, moderated Q&A, Breakout rooms, collaborative Whiteboard canvas, virtual background/blur, system audio screen share, and Presenter overlay modes.
- [ ] 2.5 **E2EE & Guests:** Optional E2EE for 1:1 calls and private meetings via LiveKit Frame Cryptor; external guest join with lobby enforcement and lightweight web join fallback.
- [ ] 2.6 **Files (S3) & Calls Polish:** Shareable links with expiry/permissions (S3), call hold/transfer, and voicemail recording.
- [ ] 2.7 **Webhooks & Safe Connectors:** Outgoing/incoming webhooks and read-only link cards (still no arbitrary third-party executable code inside desktop client).

## Milestone 3: GA (Wave 3 — Enterprise Scale & Ecosystem Polish)

- [ ] 3.1 **Large Events & Layouts:** Together Mode / custom scenes, Webinar mode (registration + moderated Q&A/presenter stage), and multi-node LiveKit SFU horizontal scaling via Redis.
- [ ] 3.2 **Server-Side Recording & Retention:** Optional LiveKit Egress cloud recording (auto-disabled for E2EE rooms), org retention policies, eDiscovery/audit export, and shared cross-org channels.
- [ ] 3.3 **Screen Annotation & Remote Control:** Live annotation overlay on shared screens and opt-in view/control requests with instant revoke.
- [ ] 3.4 **Companion Mobile & Accessibility Audit:** Evaluate/ship companion mobile client (Flutter, matching F-Launcher mobile) and full AccessKit screen-reader + high-DPI accessibility certification.

# Tasks: VietMeet v1 Delivery Plan (PoC → MVP → Beta → GA)

## Milestone 0: PoC (Architecture & Risk Validation)

- [ ] 0.1 Bootstrap Cargo workspace (`Cargo.toml`, `crates/vietmeet-core`, `crates/vietmeet-client`, `apps/desktop`, `apps/api-rs`) and `infra/docker-compose.yml` (PostgreSQL, Redis, MinIO, LiveKit Server).
- [ ] 0.2 Verify cross-platform CI matrix (`ubuntu-latest`, `windows-latest`, `macos-latest`) building `apps/desktop` with `eframe` (`wgpu`) and `livekit` Rust SDK prebuilt binaries.
- [ ] 0.3 Implement minimal room join (`POST /api/v1/meetings/{code}/join` minting LiveKit JWT) and `wgpu` remote video tile rendering in `apps/desktop` (2–4 clients with camera + mic).
- [ ] 0.4 Implement desktop/window screen capture via `livekit::webrtc::desktop_capturer` and verify macOS ScreenCaptureKit / Windows DXGI capture.
- [ ] 0.5 Implement basic PostgreSQL + WebSocket meeting chat and run Vietnamese IME QA (Windows Unikey/Telex, macOS Telex/VNI) on `egui` composer.

## Milestone 1: MVP (Wave 1 — Core Desktop Teams Counterpart)

- [ ] 1.1 **Identity & F-Eco SSO:** Integrate Rust F-SDK (`FECO_LAUNCH_CODE` + PKCE fallback), OS keychain token storage, `FECO_APP_DATA_DIR` per-account isolation, and F-Eco webhooks (`consent.revoked`, `user.deleted`).
- [ ] 1.2 **Presence & Activity:** Implement status states (Available, Busy, Do Not Disturb, Away, Offline), custom status message, and Activity feed with unread counters and @mention filtering.
- [ ] 1.3 **Chat (1:1 & Group):** Rich Markdown formatting, emoji reactions, threaded replies, message edit/delete with local version history, pinned messages, drafts, Vietnamese unaccented search, and offline SQLite cache + FIFO send queue.
- [ ] 1.4 **Teams & Channels:** Team creation/membership, standard & private channels, threaded channel posts, announcements, channel Files tab, and basic channel Wiki/Notes with local version history.
- [ ] 1.5 **Meetings Core:** Instant & scheduled meetings, `https://<host>/m/{code}` and `vietmeet://join/{code}` links, pre-join device check, Lobby (waiting room) with Host/Co-host/Presenter/Attendee roles, Gallery & Active Speaker layouts, hand raise, live reactions, meeting chat, and attendance CSV export.
- [ ] 1.6 **Calls & Media Devices:** 1:1 & group VoIP calls, call history, speed dial, camera/mic/speaker hot-swap, AEC/NS audio controls, and network quality indicator.
- [ ] 1.7 **Screen Share & Local Recording:** Full screen/window share, local WebM/MP4 recording with mandatory visible consent banner for all participants.
- [ ] 1.8 **Files (S0 & S1):** Upload/send files in chat and channels (S0), inline file comments (S1), unified Files view, image/PDF preview, and size/type guardrails.
- [ ] 1.9 **Notifications & Spell-Check:** Native OS notifications with deep-link click focus, per-channel mute, Do Not Disturb, F-Eco notification forwarding, and suite Vietnamese spell-check integration.
- [ ] 1.10 **Admin & F-Launcher Packaging:** Basic org policies (lobby defaults, recording permission, no third-party code execution), `integrations/f-eco/f-app.toml`, Authenticode/Developer ID signing, `f-dev validate`/`pack` (zero built-in updater).

## Milestone 2: Beta (Wave 2 — Collaboration Depth, VietCalendar & AI Plug-in)

- [ ] 2.1 **VietCalendar Integration:** Implement `POST/PATCH/DELETE /api/v1/integrations/calendar/rooms` (correlated by `external_event_id` + verified email), in-app Calendar view synced with VietCalendar, and one-click `vietmeet://join/{code}` launch.
- [ ] 2.2 **AI Plug-in Framework (`crates/vietmeet-ai-plugin`):** Implement provider adapters for local models (`whisper.cpp`, Ollama), user-supplied API keys, and MCP servers (no vendor-locked login).
- [ ] 2.3 **Captions, Transcripts & Translation:** Live speaker-attributed captions, searchable post-meeting transcripts, meeting recap, and on-demand chat message translation via AI plug-in; OS voice dictation & read-aloud.
- [ ] 2.4 **Advanced Meetings:** Polls, moderated Q&A, Breakout rooms, collaborative Whiteboard canvas, virtual background/blur, system audio screen share, and Presenter overlay modes.
- [ ] 2.5 **E2EE & Guests:** Optional E2EE for 1:1 calls and private meetings via LiveKit Frame Cryptor; external guest join with lobby enforcement and lightweight web join fallback.
- [ ] 2.6 **Files (S3) & Calls Polish:** Shareable links with expiry/permissions (S3), call hold/transfer, and voicemail recording.
- [ ] 2.7 **Webhooks & Safe Connectors:** Outgoing/incoming webhooks and read-only link cards (still no arbitrary third-party executable code inside desktop client).

## Milestone 3: GA (Wave 3 — Enterprise Scale & Ecosystem Polish)

- [ ] 3.1 **Large Events & Layouts:** Together Mode / custom scenes, Webinar mode (registration + moderated Q&A/presenter stage), and multi-node LiveKit SFU horizontal scaling via Redis.
- [ ] 3.2 **Server-Side Recording & Retention:** Optional LiveKit Egress cloud recording (auto-disabled for E2EE rooms), org retention policies, eDiscovery/audit export, and shared cross-org channels.
- [ ] 3.3 **Screen Annotation & Remote Control:** Live annotation overlay on shared screens and opt-in view/control requests with instant revoke.
- [ ] 3.4 **Companion Mobile & Accessibility Audit:** Evaluate/ship companion mobile client (Flutter, matching F-Launcher mobile) and full AccessKit screen-reader + high-DPI accessibility certification.

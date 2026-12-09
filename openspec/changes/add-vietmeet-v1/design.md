# Design: VietMeet v1 Architecture & Technical Specification

> Full architectural rationale, alternatives considered, and cost sizing live in [`docs/adr/0001-vietmeet-architecture.md`](../../../docs/adr/0001-vietmeet-architecture.md). This design document summarizes the concrete system design for `add-vietmeet-v1`.

## System Topology

```text
+-------------------------------------------------------------------+
|  User Machine (Windows / macOS / Linux)                           |
|                                                                   |
|  F-Launcher (TUF install/update, FECO_LAUNCH_CODE)                |
|       |                                                           |
|       v                                                           |
|  VietMeet Desktop (apps/desktop: Rust + egui/eframe + wgpu)       |
|   - F-SDK auth + OS Keychain                                      |
|   - SQLite offline cache + local version history (FECO_APP_DATA)  |
|   - LiveKit Rust SDK (WebRTC audio/video + desktop_capturer)      |
|   - Local recorder (WebM/MP4) + AI Plug-in runtime (local/API/MCP)|
|   - OS notifications + vietmeet:// deep link handler              |
+-------------------+---------------------------+-------------------+
                    | HTTPS / WSS               | WebRTC (UDP/TURN-TLS)
                    v                           v
+-------------------------------+   +-------------------------------+
|  VietMeet API (apps/api-rs)   |   |  LiveKit SFU (Self-Hosted)    |
|  Rust Axum + sqlx + WebSocket |<->|  Go SFU + Built-in TURN/TLS   |
|  - Auth/SSO & F-Eco Webhooks  |   |  - Simulcast / Dynacast       |
|  - Chat, Teams, Channels, ACL |   |  - E2EE Frame Pass-through    |
|  - Room & Lobby Signaling     |   |  - Optional Egress (GA)       |
|  - VietCalendar Room API      |   +---------------+---------------+
+-------+---------------+-------+                   |
        |               |                           |
        v               v                           v
  PostgreSQL      S3 / MinIO                      Redis
  (state + FTS)   (files, S0/S1/S3)      (pub-sub + SFU state)
```

## Key Technical Decisions

1. **Desktop Stack (`apps/desktop`):** Native Rust + `egui`/`eframe` (`wgpu`), aligned with VietCalendar (`ADR 0002`) and F-Launcher. Remote video frames upload to `wgpu::Texture` registered via `egui_wgpu::Renderer::register_native_texture` (following LiveKit's official `wgpu_room` pattern). Screen/window sharing uses `livekit::webrtc::desktop_capturer`.
2. **Real-Time Media:** Self-hosted LiveKit SFU (Apache-2.0) with DTLS-SRTP in MVP and optional per-room/1:1 E2EE via LiveKit Frame Cryptor in Beta/GA. LiveKit room JWTs are minted exclusively by `apps/api-rs` after lobby/ACL approval.
3. **Backend (`apps/api-rs`):** Rust Axum + PostgreSQL (`sqlx`) + WebSocket fan-out. Vietnamese unaccented full-text search via PostgreSQL `unaccent` + `pg_trgm` / `tsvector` and matching SQLite FTS5 index offline.
4. **Offline & Local Version History:** SQLite database under `FECO_APP_DATA_DIR/<account_hash>/cache.db` stores synced chats, channel posts, drafts, pending outbound message queue (FIFO with idempotency key), and local edit history snapshots for messages and channel notes.
5. **VietCalendar Integration (Pairwise `sub` Safe):** Because F-Eco issues pairwise `sub` per app, `POST /api/v1/integrations/calendar/rooms` correlates events by `(external_event_id, organizer_email)` rather than F-Eco `sub`, returning `{ room_id, code, join_url, deep_link }`. Clicking a meeting link in VietCalendar opens `vietmeet://join/{code}`.
6. **File Sharing Tiers:**
   - **S0 (MVP):** Upload and send files in 1:1 chat, group chat, or channel posts (stored in S3/MinIO, downloaded via short-lived signed URLs).
   - **S1 (MVP):** Threaded comments attached to a shared file inside chat/channel context.
   - **S3 (Beta):** Shareable links with configurable scope (organization members, specific people, or optional external guest link with expiry/passcode).
7. **AI Plug-in Boundary (`crates/vietmeet-ai-plugin`):** Strictly opt-in plug-in architecture supporting three provider adapters:
   - Local model runtime (e.g., `whisper.cpp` / `faster-whisper` for STT, Ollama / `llama.cpp` for summarization & translation).
   - User's own API key (OpenAI-compatible / Anthropic / Gemini endpoints configured by the user).
   - MCP (Model Context Protocol) servers configured by the user.
   - Zero vendor-locked OAuth ("sign in with Claude", etc.) and zero third-party executable code in MVP.

## API & Deep-Link Surface (Relative to `/api/v1`)

- **Auth & Presence:** `POST /auth/feco/exchange`, `POST /auth/refresh`, `GET /me`, `PUT /me/presence`, `POST /webhooks/feco`
- **Real-time Events:** `GET /ws` (WebSocket: messages, typing, presence, lobby updates, reactions, notifications, call signaling)
- **Chat:** `GET/POST /chats`, `GET/POST /chats/{id}/messages`, `PATCH/DELETE /messages/{id}`, `POST /messages/{id}/reactions`, `GET /search`
- **Teams & Channels:** `GET/POST /teams`, `GET/POST /teams/{id}/channels`, `GET/POST /channels/{id}/posts`, `GET/PUT /channels/{id}/notes`
- **Meetings & Calls:** `POST /meetings`, `GET /meetings/{code}`, `POST /meetings/{code}/join` (lobby/LiveKit JWT), `POST /meetings/{code}/lobby/{user_id}/admit`, `POST /meetings/{code}/polls`, `POST /meetings/{code}/qa`, `POST /meetings/{code}/breakouts`, `GET /meetings/{code}/attendance`, `POST /calls`
- **Files:** `POST /files/upload-url`, `GET /files/{id}/download-url`, `GET/POST /files/{id}/comments`, `POST /files/{id}/share-links` (Beta)
- **Calendar Integration:** `POST /integrations/calendar/rooms`, `PATCH/DELETE /integrations/calendar/rooms/{external_event_id}`
- **Admin:** `GET/PUT /admin/policies`, `GET /admin/audit-logs`
- **Deep Links:** `vietmeet://join/{code}`, `vietmeet://chat/{chat_id}`, `vietmeet://channel/{team_id}/{channel_id}`, `vietmeet://call/{call_id}`

## Trade-Offs & Open Decisions

- **No PSTN/Telephony:** Dial-in phone numbers and SIP trunks require telecom carrier contracts and regulatory licensing; marked out-of-scope (`Không / —`) for v1.
- **No Native Mobile in MVP/Beta:** Desktop-first per VietSoft policy; companion mobile (Flutter, matching F-Launcher mobile) is deferred until after GA (owner decision 2026-12-09).
- **Web Guest Join:** External guests without F-Launcher installed will need a lightweight browser join client in Beta; MVP targets authenticated desktop users.

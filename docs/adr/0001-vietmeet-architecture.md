# ADR 0001: VietMeet Desktop & Real-Time Collaboration Architecture

- **Status:** Proposed (Spec Phase — awaiting owner sign-off)
- **Date:** 2026-12-09
- **Decision Makers:** VietMeet Owner, VietSoft / F-Eco Architecture
- **Related Docs:**
  - [Teams ↔ VietMeet Parity Table](../teams-parity.md)
  - [OpenSpec Proposal (`add-vietmeet-v1`)](../../openspec/changes/add-vietmeet-v1/proposal.md)
  - Sister reference: VietCalendar `docs/adr/0002-egui-desktop-client.md`
  - Platform reference: F-Eco `docs/integration-guide.md`

---

## 1. Context & Strategic Reversal

**VietMeet** is the desktop online meeting and team collaboration application in the **VietSoft** productivity suite (F-Eco ecosystem), designed as a 1:1 desktop counterpart to **Microsoft Teams** (Activity, Chat, Teams & Channels, Meetings & Calls, Files, Notifications, Calendar integration).

### Explicit Reversal of Earlier Cross-Suite Decision

> **Decision Reversal:** An earlier VietSoft cross-suite scoping sheet listed *"Present online, Q&A, Teams/Meet: not doing (needs servers and video infrastructure)"*. On **2026-12-09**, the owner explicitly **reversed** that exclusion by commissioning VietMeet as a dedicated desktop app in the suite.

Accepting this scope introduces **stateful real-time infrastructure** that purely local VietSoft apps do not need:
1. **Real-time WebRTC media routing (SFU)** with open UDP media ports and TURN/TLS relay for users behind restrictive corporate NATs/firewalls.
2. **Always-on signaling, chat, and presence servers** (HTTP + WebSocket + PostgreSQL + Redis).
3. **Object storage** (S3-compatible, e.g., MinIO) for chat/channel files, shared links (S3 tier at Beta), and optional server-side recordings (GA).
4. **Public HTTPS/WSS edge** for short meeting join links and external guest access (Beta+).

### Cross-Cutting VietSoft & F-Eco Constraints
- **Desktop-first:** Windows (`x64`) and macOS (`arm64` / `x64`), with Linux (`x64`) as a nice-to-have. Distributed exclusively through **F-Launcher** via `f-app.toml` + `f-dev` + **TUF** (zero built-in self-updater).
- **Offline where sensible:** Cached chats, channel history, files, drafts, and local version history stored per account inside `FECO_APP_DATA_DIR`, with queued message sends on reconnect.
- **AI only as a plug-in:** Transcription, live captions, meeting recap, and translation run through user-configured plug-ins (user's own API key, local models such as `whisper.cpp` / Ollama, or MCP). No vendor-locked OAuth ("sign in with Claude", etc.).
- **No third-party code execution in MVP:** No untrusted add-ins/bots executing code inside VietMeet in MVP; safe webhook/link cards and MCP integrations arrive in Beta/GA.
- **Sharing tiers:** S0 (send file in chat/channel) and S1 (comments on file) at **MVP**; S3 (shareable links with permissions) at **Beta**.
- **Suite capabilities:** Vietnamese spell-check integrates with suite-wide tooling; OS voice dictation/read-aloud at **Beta**; translation via AI plug-in.
- **Sister app alignment:** Reuse **VietCalendar**'s Rust + `egui`/`eframe` desktop stack, Rust Axum + PostgreSQL backend pattern, shared crates, F-Eco SSO flow, and OpenSpec workflow.

---

## 2. Architectural Decisions

### 2.1 Desktop Client Stack: Native Rust + `egui`/`eframe` (`wgpu`)

**Decision:** Build `apps/desktop` as a native Rust desktop application using **`egui`/`eframe` (`wgpu` backend)**, sharing domain models and protocol types via `crates/vietmeet-core` and `crates/vietmeet-client`.

**Options Considered:**
| Option | Pros | Cons | Verdict |
| --- | --- | --- | --- |
| **A. Rust + `egui`/`eframe` (`wgpu`)** *(Recommended)* | Matches VietCalendar (ADR 0002) and F-Launcher; direct Rust integration with `livekit` Rust SDK (official `examples/wgpu_room` renders remote video frames directly to `wgpu` textures in `egui`); built-in `desktop_capturer`; low idle RAM (~60–120 MB vs Electron's 400+ MB); direct `fsdk` + OS keychain + SQLite. | Custom UI widgets for rich chat composer, video grid layouts, and whiteboard; Vietnamese IME (Telex/VNI) in `egui`/`winit` needs early QA (same risk tracked in VietCalendar). | **Adopt** |
| **B. Tauri 2 + React/WebRTC (browser engine)** | Mature WebRTC in WebView2/WKWebView; rich HTML/CSS chat & whiteboard widgets. | Re-introduces WebView2/WKWebView discrepancies (video codec, screen-capture permissions, memory overhead) that the owner rejected in VietCalendar ADR 0002; splits logic across TypeScript and Rust. | Reject (revisit only if PoC reveals blocking `winit` IME or WebRTC issues) |
| **C. Electron** | Proven by Slack/Discord/older Teams. | Heavy binary (~150+ MB) and RAM footprint; poor fit with F-Launcher's native Rust philosophy. | Reject |

**Video & Audio Pipeline in `apps/desktop`:**
- Remote video tracks from `livekit` Rust SDK decode frames (I420/RGBA) and upload to `wgpu::Texture` registered via `egui_wgpu::Renderer::register_native_texture`, rendered natively in `egui` video tiles (Gallery, Speaker, Together/Pinned views).
- Screen/window capture uses `livekit::webrtc::desktop_capturer` (Windows DXGI/WGC, macOS ScreenCaptureKit, Linux PipeWire/X11).
- Local audio I/O uses WebRTC's built-in AEC/AGC/NS pipeline plus selectable device enumeration.

---

### 2.2 Real-Time Media Infrastructure: Self-Hosted LiveKit SFU

**Decision:** Deploy **LiveKit Server** (Apache-2.0, Go) as the self-hosted WebRTC SFU, paired with the official **`livekit` Rust SDK** on the desktop client, LiveKit's built-in **TURN/TLS** (plus optional `coturn` for strict UDP-blocked networks), and **Redis** for multi-node coordination.

**Options Considered:**
| Option | Pros | Cons | Verdict |
| --- | --- | --- | --- |
| **A. LiveKit SFU (self-hosted)** *(Recommended)* | Apache-2.0, single Go binary; official Rust client SDK with `wgpu_room` + `desktop_capturer` + E2EE Frame Cryptor; built-in simulcast, dynacast, TURN/TLS, and optional Egress for GA server recording; proven scaling. | Introduces a Go service binary alongside Rust backend (managed via Docker/systemd). | **Adopt** |
| **B. mediasoup (Node.js/C++)** | Battle-tested SFU; flexible routing. | No official native Rust desktop client SDK with integrated libwebrtc + desktop capture; requires building/maintaining custom signaling, simulcast policy, and TURN separately. | Reject |
| **C. Pure-Rust SFU (`str0m` / `webrtc-rs`)** | 100% Rust stack. | Significant engineering effort to reach production parity on simulcast, bandwidth estimation, SVC, TURN, and multi-node scaling; high schedule risk for MVP. | Reject |

**Encryption (Transport & E2EE):**
- **MVP:** Mandatory **DTLS-SRTP** media encryption and **TLS 1.3** signaling/WebSocket. Short-lived signed LiveKit room JWTs minted by `apps/api-rs` only after lobby/ACL verification.
- **Beta/GA:** Optional **End-to-End Encryption (E2EE)** for 1:1 calls and sensitive meetings using LiveKit's built-in Frame Cryptor (AES-128-GCM per frame) with key exchange over VietMeet's authenticated channel. Because the SFU routes opaque encrypted frames, CPU overhead is negligible; **trade-off:** E2EE rooms disable server-side recording/transcription (client-side local recording and local AI plug-in transcription remain fully functional).

---

### 2.3 Chat, Teams/Channels, Presence & Signaling Backend: Rust Axum + PostgreSQL + WebSocket

**Decision:** Build `apps/api-rs` in **Rust (Axum + `sqlx` + PostgreSQL)** with **WebSocket** real-time fan-out (backed by **Redis Pub/Sub** when scaling beyond 1 API instance) and **S3-compatible object storage** (MinIO in dev/on-prem, S3/R2 in cloud) for files.

**Options Considered:**
| Option | Pros | Cons | Verdict |
| --- | --- | --- | --- |
| **A. Rust Axum + PostgreSQL + WebSocket** *(Recommended)* | Identical backend stack to VietCalendar (`apps/api-rs`); shares Rust types via `crates/vietmeet-core`; native PostgreSQL full-text search with Vietnamese unaccented normalization; tight control over F-Eco SSO, lobby ACLs, VietCalendar room API, and S0/S1/S3 file tiers; low RAM. | Must implement chat/channel data model and WebSocket sync protocol ourselves. | **Adopt** |
| **B. Matrix (Synapse / Conduit)** | Existing federation & E2EE spec. | Synapse is heavy (Python, high RAM); federation is not required for F-Eco orgs; awkward mapping to Teams-style Teams/Channels, Lobby, VietCalendar provisioning, and F-Eco pairwise `sub` + `user.deleted` compliance. | Reject |

---

### 2.4 Recording, Captions & Transcription (Local-First + AI Plug-in)

- **MVP (Local Recording):** Client-side recording captures mixed meeting audio + active video/screen stream into a local `.webm`/`.mp4` file under `FECO_APP_DATA_DIR/recordings` (or user-chosen folder), after displaying a mandatory visible recording consent banner to all participants.
- **Beta (Live Captions & Transcripts via AI Plug-in):** Desktop client streams local/remote audio chunks to the user's configured **AI plug-in** (local `whisper.cpp` / `faster-whisper`, user's own OpenAI-compatible/cloud API key, or MCP tool) to produce speaker-attributed live captions and searchable post-meeting transcripts stored locally (and optionally uploaded as a meeting artifact).
- **Beta (OS Voice Dictation / Read-Aloud):** Uses native OS accessibility/speech APIs (Windows SAPI/Dictation, macOS NSSpeechSynthesizer/Dictation).
- **GA (Optional Server-Side Recording):** Optional LiveKit Egress worker for organization-managed cloud recordings (disabled automatically in E2EE rooms).

---

### 2.5 Meeting Links & VietCalendar Integration

Because F-Eco issues **pairwise `sub` identifiers** per application (`sub` in VietCalendar ≠ `sub` in VietMeet), the two apps **cannot** correlate users by F-Eco `sub`. Integration therefore uses **room links + authenticated provisioning API**:

1. **Meeting Link Format:**
   - Shareable HTTPS link: `https://<meet-host>/m/{code}` (e.g., `abc-defg-hij`), which serves a lightweight web landing page that immediately triggers the desktop deep link (or prompts F-Launcher install; web join fallback planned for Beta).
   - Desktop deep link: `vietmeet://join/{code}` (registered by OS installer/F-Launcher), plus `vietmeet://chat/{id}` and `vietmeet://channel/{team_id}/{channel_id}`.
2. **VietCalendar Room Provisioning (Later / Wave Beta integration):**
   - VietCalendar's backend calls VietMeet's API: `POST /api/v1/integrations/calendar/rooms` (authenticated via signed service-to-service credential or delegated F-Eco token + organizer verified email).
   - Request includes `{ external_event_id, title, starts_at, ends_at, organizer_email, lobby_policy }`.
   - VietMeet returns `{ room_id, code, join_url, deep_link, host_pin_or_claim_token }` and idempotently maps `external_event_id` so edits/cancellations in VietCalendar sync cleanly.
   - VietCalendar stores `join_url` / `deep_link` in its event's online meeting field; clicking "Tham gia VietMeet" in VietCalendar invokes `vietmeet://join/{code}` and brings VietMeet to the foreground directly on the pre-join screen.
3. **In-App Schedule View:** VietMeet displays its own scheduled meetings in MVP and reads/syncs VietCalendar events in Beta so users have a single Teams-like Calendar tab without duplicating VietCalendar's lunar/holiday/resource engine.

---

### 2.6 F-Eco SSO, Packaging & Security

- **Authentication:** Rust F-SDK (`fsdk`) reads `FECO_LAUNCH_CODE`, `FECO_CLIENT_ID`, `FECO_ISSUER_URL`, `FECO_SERVER_URL`, and `FECO_APP_DATA_DIR`. Fallback to browser OIDC PKCE loopback when launched directly. Refresh tokens stored exclusively in OS keychain (`keyring-core`). Local dev auth allowed only behind `AUTH_LOCAL_ENABLED=true`.
- **Manifest (`integrations/f-eco/f-app.toml`):**
  - `id = "vietmeet"`, `category = "productivity"` (or `"business"`), minimal `[scopes]` (`profile` required, `email` required, `locale` optional).
  - `[permissions]`: `network = true`, `camera = true`, `microphone = true`.
  - Signed binaries (Windows Authenticode; macOS Developer ID + notarization + `NSCameraUsageDescription` / `NSMicrophoneUsageDescription` / Screen Recording entitlements).
- **Updates:** **TUF-only via F-Launcher.** Zero built-in updater in `apps/desktop`.
- **Webhooks:** `apps/api-rs` verifies F-Eco HMAC webhook signatures and handles `consent.revoked` (revoke sessions/tokens) and `user.deleted` (anonymize/purge personal data idempotently).

---

## 3. Repository & Crate Layout (Target)

```text
Cargo.toml                    # Root Cargo workspace
crates/
  vietmeet-core/              # Pure domain types: messages, channels, rooms, lobby ACL, search normalization
  vietmeet-client/            # Typed HTTP + WebSocket client + LiveKit signaling adapter
  vietmeet-ai-plugin/         # AI plug-in trait & adapters (local Whisper/Ollama, OpenAI-compat API key, MCP)
apps/
  desktop/                    # Native Rust + egui/eframe (wgpu) client, livekit SDK, SQLite offline cache
  api-rs/                     # Rust Axum + PostgreSQL + WebSocket + LiveKit token/webhook service
integrations/
  f-eco/f-app.toml            # F-Eco manifest for f-dev validate / pack / publish
infra/
  docker-compose.yml          # Local/PoC stack: PostgreSQL, Redis, MinIO, LiveKit SFU, api-rs
docs/
  adr/                        # Architecture Decision Records
  teams-parity.md             # Teams ↔ VietMeet parity spreadsheet
openspec/                     # OpenSpec specifications and active changes
```

---

## 4. Infrastructure Sizing, Rough Cost & PoC Scope

### Rough Infrastructure & Monthly Cost Estimates (Self-Hosted)

| Tier | Workload | Components | Rough Monthly Cost (VPS / On-Prem Cloud) |
| --- | --- | --- | --- |
| **PoC / Dev** | 1–10 users, 1–2 test rooms | Single Docker host (2 vCPU, 4 GB RAM): Postgres + Redis + MinIO + LiveKit + `api-rs` | **$0** (local dev machine) or **~$15–$25/mo** (1 VPS) |
| **MVP / Small Org** | ~50–100 concurrent participants (e.g., 10–20 rooms of 5, or 1 room of 50–100 with active-speaker subscription) | 1× SFU node (4–8 vCPU, 8 GB RAM, 1 Gbps unmetered/high-cap) + 1× App/DB node (4 vCPU, 8 GB RAM, 200 GB SSD) + TURN/TLS | **~$80–$180/mo** on flat-rate VPS (Hetzner/OVH/VN datacenter); add **$100–$400/mo** if on metered AWS egress (~$0.09/GB) |
| **Beta–GA / Medium Org** | ~300–500 concurrent participants, S3 file links, optional Egress recording | 2–3× LiveKit SFU nodes + Redis + Managed PostgreSQL + Object Storage (1–5 TB) + dedicated TURN + optional Egress node | **~$400–$900/mo** (flat-rate/VN IDC) |

> **Key Cost Driver:** Bandwidth egress on the SFU (~1–4 Mbps outbound per active video subscriber). Hosting in a Vietnamese datacenter or unmetered/flat-rate provider avoids unpredictable cloud egress bills and keeps latency <30 ms for domestic users.

### What the PoC Needs (Exit Criteria before MVP)
1. `infra/docker-compose.yml` bringing up PostgreSQL, Redis, LiveKit Server (dev keys), and `apps/api-rs` with one command.
2. `apps/desktop` (`egui`/`eframe` + `wgpu` + `livekit` Rust SDK) compiling and running on Windows and macOS (plus Linux dev).
3. **2–4 desktop clients** joining the same room via `vietmeet://join/{code}`, exchanging live camera video (rendered to `wgpu` textures in `egui`), microphone audio, and 1 screen share (`desktop_capturer`).
4. Basic real-time **meeting chat** persisted in PostgreSQL and delivered over WebSocket.
5. **Vietnamese IME check** (Unikey/Telex/VNI on Windows & macOS) in the chat composer to validate `egui`/`winit` text input early before full MVP UI investment.

---

## 5. Key Risks & Mitigations

| Risk | Severity | Mitigation |
| --- | --- | --- |
| **Vietnamese IME (Telex/VNI) in `egui`/`winit`** | High | Test in PoC Milestone P1 on Windows (Unikey + Windows Telex) and macOS (native Telex/VNI) before scaling MVP UI; share fixes with VietCalendar. |
| **LiveKit Rust SDK (`libwebrtc`) cross-platform build complexity** | High | Pin prebuilt `livekit-webrtc` binaries in CI matrix (`windows-latest`, `macos-latest`, `ubuntu-latest`) in PoC P1; validate macOS ScreenCaptureKit & camera entitlements early. |
| **Corporate firewall blocking UDP media** | Medium | Enable LiveKit built-in TURN/TLS on port 443 from MVP; document required UDP `50000-60000` + TCP `443` firewall rules. |
| **E2EE vs server-side recording conflict** | Low | Make local recording + local AI plug-in transcription the default (works seamlessly with E2EE); clearly disable server-side Egress when E2EE is toggled on. |
| **Pairwise `sub` mismatch with VietCalendar** | Medium | Never share F-Eco `sub` across apps; bind VietCalendar events to VietMeet rooms via `external_event_id` + verified organizer email + room provisioning API. |

---

## 6. Consequences

- **Positive:** Native performance and low RAM across Windows/macOS/Linux; full stack alignment with VietCalendar and F-Launcher; verified `livekit` + `egui` + `wgpu` video rendering path; privacy-respecting local recording and AI plug-in architecture.
- **Trade-offs:** Operating stateful SFU/TURN/DB/object-storage infrastructure incurs ongoing hosting and ops responsibility (accepted by owner's 2026-12-09 reversal); building rich chat/whiteboard/meeting layouts in `egui` requires disciplined milestone delivery (PoC → MVP → Beta → GA).


## Owner decisions (2026-12-09)

- SFU/TURN and the VietMeet server are hosted in Vietnam, on F-Eco / institute infrastructure.
- External guests join through a lightweight browser client in the Beta wave.
- Mobile apps come after GA.

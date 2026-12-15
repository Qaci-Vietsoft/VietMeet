## Ownership and dependencies

Backend owns apps/api-rs, crates/vietmeet-core (Serde wire types), crates/vietmeet-client (async MeetingClient transport) and infra. Frontend owns apps/desktop, including LiveKit media, device state and texture lifetime. Both consume docs/api-contract.yaml. Inject FakeClient for screen development. Its demo-room fixture replays one sample and echoes sends for a single connection. Use synthetic tiles with the fake. Network and SDK tasks run outside the egui update thread.

## Desktop flow

1. Start with “Tên hiển thị”, “Tạo phòng” and “Vào phòng bằng mã”. Create or resolve the room before navigating. On an unknown code show “Không tìm thấy phòng” beside the editable code.
2. Pre-join shows the code, local preview, microphone and camera selectors and independent mute switches. A missing camera shows initials and “Không tìm thấy camera”. “Tham gia” obtains credentials then connects media. Offer “Thử lại” on connection failure.
3. The room shows the code, remote video in a responsive grid, and a toolbar with “Mic”, “Camera”, “Chia sẻ”, “Trò chuyện”, “Rời phòng”. Select a screen or window before publishing. Open chat in a side panel. Leaving stops capture, drops media and closes the socket before returning to start.

The window is at least 640x480 (logical points). Small windows drop header items from the least important (app name, test badge, “Mã phòng” label, people count), shorten the reconnecting notice, show the toolbar as icons with tooltips, narrow the chat panel and move the people strip under a shared screen; room code and “Rời phòng” always stay. The app paints only when something on screen changed, at most about 30 frames per second, and skips converting video frames that would not be painted.

Use VietCalendar’s VietSoft theme spacing (32/16 px, compact 20/10), 12 px corners, 44 px targets and Be Vietnam Pro with its license. Use original VietMeet assets. Keep composer preedit separate from committed text so IME confirmation cannot send prematurely.

## Connection lifecycle

Create/get require no identity. Join trims display name and generates a unique participant identity per join. Issue separate room-scoped chat and short-lived media credentials. Never log either token. Room lookup and token minting can succeed while the SFU is unavailable. Desktop reports media connection failure separately.

Use Bearer chat_token for history and socket upgrades. The server derives sender from the token. Store per-room sequence and message atomically before publishing. Serialize room sequence allocation with commit to preserve cursor order. Subscribe before replay, buffer live events, then discard overlapping sequence numbers. Reconnect with last applied seq and the same chat token. The sender retries pending sends with the original client_id, unique per participant and room. Treat a closed incoming channel as disconnected. Failed chat authentication requires joining again.

## Local stack and build

Run `docker compose -f infra/docker-compose.yml up -d --build`. This host-only stack uses LiveKit's public development key pair. RTC mapped and advertised ports must match. Set RTC_TCP_PORT and RTC_UDP_PORT to override both sides together. LIVEKIT_NODE_IP defaults to loopback for host desktop clients. See the compose file for other port overrides. Redis and MinIO are provisioned for workspace parity.

Desktop pins eframe 0.37.0 (wgpu) and livekit 0.13.0 against server v1.14.0. The lockfile selects the SDK's prebuilt WebRTC archive. Linux requires Clang 21+ for Chromium libc++, pkg-config and GLib/GObject/GIO development files. Verify the native link with `cargo build --locked -j 8 -p desktop`. Hardware capture permissions, RTC negotiation and IME require interactive QA.

The SDK/server handshake can be checked independently of the meeting API. Provide LIVEKIT_PUBLIC_URL and a short-lived LIVEKIT_TOKEN, then run `cargo run --locked -p desktop --example probe_sfu`. The probe connects, closes the room and exits. MinIO uses ephemeral local storage in this milestone. Chat history belongs in the PostgreSQL volume.

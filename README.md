# VietMeet

Ứng dụng họp trực tuyến và cộng tác nhóm trên máy tính (**desktop**) cho hệ sinh thái **VietSoft / F-Eco** — bản tương đương 1:1 với **Microsoft Teams** (Hoạt động, Trò chuyện, Nhóm & Kênh, Cuộc họp & Cuộc gọi, Tệp, Thông báo và tích hợp **VietCalendar**).

> **Trạng thái hiện tại:** **Chỉ đặc tả (Spec only)** — chưa có mã nguồn triển khai.

_VietMeet is the desktop online meeting and team collaboration application for the VietSoft / F-Eco ecosystem, designed as a 1:1 desktop counterpart to Microsoft Teams. **Current status: specification only (no implementation code yet).**_

## Kiến trúc đề xuất (tóm tắt)

- **Ứng dụng desktop (`apps/desktop`):** Rust + `egui`/`eframe` (`wgpu`) cho Windows và macOS (Linux hỗ trợ bổ sung), đồng bộ kiến trúc với **VietCalendar** và **F-Launcher**; tích hợp **F-SDK** (SSO), OS keychain, SQLite ngoại tuyến + lịch sử phiên bản cục bộ trong `FECO_APP_DATA_DIR`, cập nhật duy nhất qua **F-Launcher TUF**.
- **Hạ tầng truyền thông thời gian thực:** **LiveKit SFU** tự vận hành (Apache-2.0) + TURN/TLS, kết nối từ desktop bằng `livekit` Rust SDK (`wgpu` video textures, `desktop_capturer`, tùy chọn E2EE Frame Cryptor ở Beta/GA).
- **Máy chủ nghiệp vụ (`apps/api-rs`):** Rust Axum + PostgreSQL + WebSocket, Redis và kho đối tượng S3/MinIO (tệp S0/S1 ở MVP, liên kết S3 ở Beta).
- **AI & Tích hợp:** AI chỉ hoạt động dưới dạng **plug-in** (mô hình cục bộ như Whisper/Ollama, API key riêng của người dùng, hoặc MCP); không chạy mã bên thứ ba trong MVP; tích hợp gắn phòng họp cho **VietCalendar** qua API + liên kết sâu `vietmeet://join/{code}`.

## Tài liệu đặc tả

- **Quyết định kiến trúc (ADR):** [docs/adr/0001-vietmeet-architecture.md](docs/adr/0001-vietmeet-architecture.md)
- **Bảng đối chiếu Microsoft Teams ↔ VietMeet:** [docs/teams-parity.md](docs/teams-parity.md)
- **Đặc tả OpenSpec (`add-vietmeet-v1`):**
  - Đề xuất thay đổi: [openspec/changes/add-vietmeet-v1/proposal.md](openspec/changes/add-vietmeet-v1/proposal.md)
  - Thiết kế kỹ thuật: [openspec/changes/add-vietmeet-v1/design.md](openspec/changes/add-vietmeet-v1/design.md)
  - Kế hoạch triển khai (PoC → MVP → Beta → GA): [openspec/changes/add-vietmeet-v1/tasks.md](openspec/changes/add-vietmeet-v1/tasks.md)
  - Các đặc tả capability (13 nhóm): [openspec/changes/add-vietmeet-v1/specs/](openspec/changes/add-vietmeet-v1/specs/)

## Kiểm tra đặc tả

```sh
openspec validate --all --strict
```

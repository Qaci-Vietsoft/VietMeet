# VietMeet

Ứng dụng họp trực tuyến và cộng tác nhóm trên máy tính (**desktop**) cho hệ sinh thái **VietSoft / F-Eco** — bản tương đương 1:1 với **Microsoft Teams** (Hoạt động, Trò chuyện, Nhóm & Kênh, Cuộc họp & Cuộc gọi, Tệp, Thông báo và tích hợp **VietCalendar**).

Repo này tuân theo quy trình phát triển phần mềm VietSoft (SDD với OpenSpec) tại [docs/quy-trinh/](docs/quy-trinh/).

_VietMeet is the desktop online meeting and team collaboration application for the VietSoft / F-Eco ecosystem, designed as a 1:1 desktop counterpart to Microsoft Teams. **Current status: Milestone 0 PoC scaffold.**_

## Trạng thái dự án

- **Đặc tả:** Đã soạn change OpenSpec đang mở [`add-vietmeet-v1`](openspec/changes/add-vietmeet-v1/proposal.md) (12 nhóm capability), quyết định kiến trúc [ADR 0001](docs/adr/0001-vietmeet-architecture.md) và bảng đối chiếu [Microsoft Teams ↔ VietMeet](docs/teams-parity.md).
- **Phát triển:** Đã có workspace và hợp đồng API cho [PoC](openspec/changes/add-vietmeet-poc/design.md).
- **Tiếp theo:** Thực hiện các nhóm việc WBS `9.x` (`9.1` Review Spec → `9.2`–`9.12` các phân hệ chức năng → `9.13` Kiểm thử & sửa lỗi → `9.14` Đóng gói & phát hành), hướng tới mốc **M3 (15/01/2027)**.

## Kiến trúc đề xuất (tóm tắt)

- **Ứng dụng desktop (`apps/desktop`):** Rust + `egui`/`eframe` (`wgpu`) cho Windows và macOS (Linux hỗ trợ bổ sung), đồng bộ kiến trúc với **VietCalendar** và **F-Launcher**; tích hợp **F-SDK** (SSO), OS keychain, SQLite ngoại tuyến + lịch sử phiên bản cục bộ trong `FECO_APP_DATA_DIR`, cập nhật duy nhất qua **F-Launcher TUF**.
- **Hạ tầng truyền thông thời gian thực:** **LiveKit SFU** tự vận hành đặt trong nước (Apache-2.0) + TURN/TLS, kết nối từ desktop bằng `livekit` Rust SDK (`wgpu` video textures, `desktop_capturer`, tùy chọn E2EE Frame Cryptor ở Beta/GA).
- **Máy chủ nghiệp vụ (`apps/api-rs`):** Rust Axum + PostgreSQL + WebSocket, Redis và kho đối tượng S3/MinIO (tệp S0/S1 ở MVP, liên kết S3 ở Beta).
- **Tích hợp:** VietMeet không có tính năng AI; không chạy mã bên thứ ba trong MVP; tích hợp gắn phòng họp cho **VietCalendar** qua API + liên kết sâu `vietmeet://join/{code}`.

## Tài liệu đặc tả & Quy trình

- **Quy trình phát triển VietSoft (ECO-QT-01 v1.3):** [docs/quy-trinh/README.md](docs/quy-trinh/README.md)
- **Quyết định kiến trúc (ADR):** [docs/adr/0001-vietmeet-architecture.md](docs/adr/0001-vietmeet-architecture.md)
- **Bảng đối chiếu Microsoft Teams ↔ VietMeet:** [docs/teams-parity.md](docs/teams-parity.md)
- **Đặc tả OpenSpec (`add-vietmeet-v1`):**
  - Đề xuất thay đổi: [openspec/changes/add-vietmeet-v1/proposal.md](openspec/changes/add-vietmeet-v1/proposal.md)
  - Thiết kế kỹ thuật: [openspec/changes/add-vietmeet-v1/design.md](openspec/changes/add-vietmeet-v1/design.md)
  - Kế hoạch triển khai (PoC → MVP → Beta → GA): [openspec/changes/add-vietmeet-v1/tasks.md](openspec/changes/add-vietmeet-v1/tasks.md)
  - Các đặc tả capability (12 nhóm): [openspec/changes/add-vietmeet-v1/specs/](openspec/changes/add-vietmeet-v1/specs/)

## Chạy PoC trên máy phát triển

```sh
docker compose -f infra/docker-compose.yml up -d --build
```

Compose dùng project `vietmeet-poc`. API mặc định ở `http://127.0.0.1:18080`
và LiveKit ở `ws://127.0.0.1:17880`. Tin nhắn được lưu trong volume PostgreSQL.

Sau khi stack chạy, kiểm tra lịch sử, gửi đồng thời và kết nối lại:

```sh
cargo test --locked -p vietmeet-client --test compose -- --ignored
```

## Kiểm tra đặc tả

Repo sử dụng **OpenSpec `2.4.1`** (`@fission-ai/openspec@2.4.1`, yêu cầu Node.js `>= 22.20.0`).

```sh
openspec validate --all --strict
```

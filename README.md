# VietMeet

Ứng dụng họp trực tuyến và cộng tác nhóm trên máy tính (**desktop**) cho hệ sinh thái **VietSoft / V-Eco**. Mục tiêu dài hạn là tương đương **Microsoft Teams** (Hoạt động, Trò chuyện, Nhóm & Kênh, Cuộc họp & Cuộc gọi, Tệp, Thông báo, tích hợp **VietCalendar**).

Hiện repo có **bản thử nghiệm kỹ thuật (PoC, Milestone 0)**: tạo hoặc vào phòng bằng mã với tên hiển thị, họp 2–4 người có hình, tiếng, chia sẻ màn hình/cửa sổ và trò chuyện tiếng Việt, chạy với máy chủ cục bộ. PoC **chưa** được kiểm chứng với camera/mic thật, bộ gõ tiếng Việt (IME) thật, và chưa được chạy thử trên Windows hay macOS. Đây chưa phải sản phẩm để sử dụng: chưa có đăng nhập, gói cài đặt hay máy chủ triển khai.

Repo này tuân theo quy trình phát triển phần mềm VietSoft (SDD với OpenSpec) tại [docs/quy-trinh/](docs/quy-trinh/).

_VietMeet is the desktop meeting and team collaboration app for the VietSoft / V-Eco ecosystem, aiming at parity with Microsoft Teams. **Status: Milestone 0 proof of concept** — not yet verified with real cameras/microphones, a real Vietnamese IME, or running on Windows/macOS._

| Phòng họp | Chia sẻ cửa sổ và trò chuyện | Trò chuyện tiếng Việt trong phòng |
|---|---|---|
| ![Lưới ba người trong phòng họp](docs/images/poc-meeting.png) | ![Một người chia sẻ cửa sổ, khung trò chuyện bên phải](docs/images/poc-sharing-chat.png) | ![Trò chuyện tiếng Việt có dấu trong phòng họp](docs/images/poc-chat-vi.png) |

![Màn hình bắt đầu: tên hiển thị, tạo phòng, vào phòng bằng mã](docs/images/poc-start.png)

<sub>Ảnh chụp trên Linux (màn hình ảo) với hình giả lập và tên hư cấu.</sub>

## Trạng thái dự án

- **Đặc tả:** đặc tả PoC đã hoàn tất và lưu trữ tại [`openspec/specs/`](openspec/specs/poc-meeting/spec.md) (1 nhóm capability, 4 requirement, 8 scenario); kế hoạch MVP [`add-vietmeet-v1`](openspec/changes/add-vietmeet-v1/proposal.md) hiện vẫn ở trạng thái đề xuất.
- **Phát triển:** PoC đã hoàn thành — tạo/vào phòng bằng mã, họp 2–4 người có hình và tiếng (tắt/bật mic, camera), chia sẻ màn hình/cửa sổ, trò chuyện tiếng Việt trong phòng; có test tích hợp backend trên PostgreSQL thật; CI build trên Linux, Windows và macOS. Đã kiểm thử trên Linux với camera/mic giả lập; thiết bị thật, bộ gõ tiếng Việt (IME) thật và việc chạy thực tế trên Windows/macOS chưa được kiểm chứng.
- **Tiếp theo:** MVP theo change [`add-vietmeet-mvp`](openspec/changes/add-vietmeet-mvp/proposal.md) (đang chờ duyệt spec): [thiết kế và các mốc](openspec/changes/add-vietmeet-mvp/design.md), [việc](openspec/changes/add-vietmeet-mvp/tasks.md). Stack phát triển: `scripts/dev.sh up`, test tích hợp: `scripts/dev.sh test`.

## Chạy thử

Cần Docker, Rust stable và `curl` (Linux cần thêm Clang 21+ và GLib). Script bật stack và mở 2 cửa sổ ứng dụng cho hai người dùng thử (đăng nhập phát triển, không dùng dữ liệu thật):

```sh
scripts/review-env.sh        # tắt: scripts/review-env.sh down
```

Cách làm và biến môi trường: [docs/moi-truong-review.md](docs/moi-truong-review.md). Tài liệu PoC cũ: [docs/poc.md](docs/poc.md).

Compose dùng project `vietmeet-poc`; API ở `http://127.0.0.1:18080`, LiveKit ở `ws://127.0.0.1:17880`. Khi stack đang chạy, chạy test tích hợp:

```sh
scripts/dev.sh test
```

## Kiến trúc đề xuất (tóm tắt)

Đây là kiến trúc đích. PoC mới có: ứng dụng egui/wgpu, LiveKit, API Axum + PostgreSQL + WebSocket (Redis và MinIO được bật trong Compose nhưng API chưa dùng). SSO, keychain, SQLite ngoại tuyến, TURN/TLS, cập nhật qua V-Launcher và liên kết sâu **chưa làm**.

- **Ứng dụng desktop (`apps/desktop`):** Rust + `egui`/`eframe` (`wgpu`) cho Windows và macOS (Linux hỗ trợ bổ sung), đồng bộ kiến trúc với **VietCalendar** và **V-Launcher**; tích hợp **F-SDK** (SSO), OS keychain, SQLite ngoại tuyến + lịch sử phiên bản cục bộ trong `FECO_APP_DATA_DIR`, cập nhật duy nhất qua **V-Launcher TUF**.
- **Hạ tầng truyền thông thời gian thực:** **LiveKit SFU** tự vận hành đặt trong nước (Apache-2.0) + TURN/TLS, kết nối từ desktop bằng `livekit` Rust SDK (`wgpu` video textures, `desktop_capturer`, tùy chọn E2EE Frame Cryptor ở Beta/GA).
- **Máy chủ nghiệp vụ (`apps/api-rs`):** Rust Axum + PostgreSQL + WebSocket, Redis và kho đối tượng S3/MinIO (tệp S0/S1 ở MVP, liên kết S3 ở Beta).
- **Tích hợp:** VietMeet không có tính năng AI; không chạy mã bên thứ ba trong MVP; tích hợp gắn phòng họp cho **VietCalendar** qua API + liên kết sâu `vietmeet://join/{code}`.

## Tài liệu đặc tả & Quy trình

- **Quy trình phát triển VietSoft (ECO-QT-01 v1.3):** [docs/quy-trinh/README.md](docs/quy-trinh/README.md)
- **Quyết định kiến trúc (ADR):** [docs/adr/0001-vietmeet-architecture.md](docs/adr/0001-vietmeet-architecture.md)
- **Bảng đối chiếu Microsoft Teams ↔ VietMeet:** [docs/teams-parity.md](docs/teams-parity.md)
- **Hợp đồng API của PoC:** [docs/api-contract.yaml](docs/api-contract.yaml)
- **Change PoC (`add-vietmeet-poc`, đã lưu trữ):** [đề xuất](openspec/changes/archive/2026-12-15-add-vietmeet-poc/proposal.md), [thiết kế](openspec/changes/archive/2026-12-15-add-vietmeet-poc/design.md), [việc](openspec/changes/archive/2026-12-15-add-vietmeet-poc/tasks.md), [đặc tả](openspec/specs/poc-meeting/spec.md)
- **Đặc tả OpenSpec (`add-vietmeet-v1`):**
  - Đề xuất thay đổi: [openspec/changes/add-vietmeet-v1/proposal.md](openspec/changes/add-vietmeet-v1/proposal.md)
  - Thiết kế kỹ thuật: [openspec/changes/add-vietmeet-v1/design.md](openspec/changes/add-vietmeet-v1/design.md)
  - Kế hoạch triển khai (PoC → MVP → Beta → GA): [openspec/changes/add-vietmeet-v1/tasks.md](openspec/changes/add-vietmeet-v1/tasks.md)
  - Các đặc tả capability (12 nhóm): [openspec/changes/add-vietmeet-v1/specs/](openspec/changes/add-vietmeet-v1/specs/)

## Kiểm tra đặc tả

Repo sử dụng **OpenSpec `2.4.1`** (`@fission-ai/openspec@2.4.1`, yêu cầu Node.js `>= 22.20.0`).

```sh
npx --yes @fission-ai/openspec@2.4.1 validate --all --strict
```

# VietMeet

Ứng dụng họp trực tuyến và cộng tác nhóm trên máy tính (**desktop**) cho hệ sinh thái **VietSoft / V-Eco**. Mục tiêu dài hạn là tương đương **Microsoft Teams** (Hoạt động, Trò chuyện, Nhóm & Kênh, Cuộc họp & Cuộc gọi, Tệp, Thông báo, tích hợp **VietCalendar**).

Hiện repo có **MVP đang phát triển**: đã xây các mốc M1–M10 (trò chuyện, tìm kiếm, mục Hoạt động, nhóm và kênh, cuộc họp và lịch); các mốc M11–M17 chưa hoàn thành. Ứng dụng chạy với máy chủ cục bộ và **chưa** được kiểm chứng với camera/mic thật, bộ gõ tiếng Việt (IME) thật, hay chạy tay trên Windows và macOS. Đây chưa phải sản phẩm để sử dụng: mới chỉ có đăng nhập phát triển (không mật khẩu), chưa có đăng nhập một lần (SSO), gói cài đặt hay máy chủ cho người dùng thật (repo có [cấu hình cho một máy chủ kiểm thử](deploy/test/README.md)).

Repo này tuân theo quy trình phát triển phần mềm VietSoft (SDD với OpenSpec) tại [docs/quy-trinh/](docs/quy-trinh/).

_VietMeet is the desktop meeting and team collaboration app for the VietSoft / V-Eco ecosystem, aiming at parity with Microsoft Teams. **Status: MVP in progress** — milestones M1–M10 are built and run against a local server with development sign-in; not yet verified with real cameras/microphones, a real Vietnamese IME, or by hand on Windows/macOS._

| Trò chuyện nhóm | Hoạt động |
|---|---|
| ![Cuộc trò chuyện nhóm có chữ đậm, danh sách và cảm xúc](docs/images/mvp-chat.png) | ![Mục Hoạt động: cảm xúc, trả lời và nhắc tên](docs/images/mvp-activity.png) |
| **Bài đăng trong kênh** | **Cuộc họp: phòng chờ và giơ tay** |
| ![Kênh Chung của một nhóm với bài đăng và các trả lời](docs/images/mvp-channel.png) | ![Người tổ chức thấy người đang chờ vào và danh sách giơ tay](docs/images/mvp-meeting.png) |

<sub>Ảnh chụp trên Linux (màn hình ảo, không có camera/mic) với tên và nội dung hư cấu.</sub>

## Trạng thái dự án

- **Đặc tả:** đặc tả PoC đã lưu trữ tại [`openspec/specs/`](openspec/specs/poc-meeting/spec.md). MVP được đặc tả trong change [`add-vietmeet-mvp`](openspec/changes/add-vietmeet-mvp/proposal.md) ([thiết kế và các mốc](openspec/changes/add-vietmeet-mvp/design.md), [việc](openspec/changes/add-vietmeet-mvp/tasks.md)); change chưa lưu trữ vì còn các mốc sau.
- **Phát triển:** đã xây M1–M10: đăng nhập phát triển, trò chuyện 1:1 và nhóm theo thời gian thực; Markdown, @nhắc tên, cảm xúc, trả lời trích dẫn, ghim; sửa/xóa, bản nháp, đọc và gửi khi mất mạng; tìm kiếm không dấu; mục Hoạt động; nhóm và kênh, bài đăng theo luồng, ghi chú, liên kết ghim; họp ngay, lên lịch, vào bằng mã hoặc liên kết; phòng chờ và vai trò; giơ tay, cảm xúc trong họp, bố cục video, xuất điểm danh. Bộ test đang đạt: 64 test theo scenario (53 qua API, 11 trên giao diện) cho M1–M7; M8–M10 có unit test và test tích hợp trên PostgreSQL + LiveKit, chưa có test theo scenario. CI đạt: định dạng, clippy, build và test trên Linux; build và test trên Windows; test tích hợp trên Compose stack; `openspec validate`. Chưa kiểm chứng: camera/mic thật, bộ gõ tiếng Việt (IME) thật, chạy tay trên Windows/macOS.
- **Tiếp theo:** M11–M17: ghi cuộc họp; cuộc gọi và thiết bị; tệp (gửi, bình luận, xem trước, phiên bản); trạng thái hiện diện và thông báo; đăng nhập F-Eco và đóng gói; quản trị. Sau đó là kiểm thử, sửa lỗi và phát hành. Stack phát triển: `scripts/dev.sh up`, test tích hợp: `scripts/dev.sh test`.

## Chạy thử

Cần Docker (kèm Compose), Rust stable và `curl` (Linux cần thêm Clang 21+, `pkg-config` và gói phát triển GLib). Script bật stack và mở 2 cửa sổ ứng dụng cho hai người dùng thử "An" và "Bình" (đăng nhập phát triển, không dùng dữ liệu thật):

```sh
scripts/review-env.sh        # tắt: scripts/review-env.sh down
```

Cách làm và biến môi trường: [docs/moi-truong-review.md](docs/moi-truong-review.md). Tài liệu PoC cũ: [docs/poc.md](docs/poc.md).

Compose dùng project `vietmeet-poc`; API ở `http://127.0.0.1:18080`, LiveKit ở `ws://127.0.0.1:17880` (đổi bằng `COMPOSE_PROJECT_NAME` và các biến cổng trong [infra/docker-compose.yml](infra/docker-compose.yml)). Stack còn mở hai API phụ cho test ở cổng 18081 và 18082. Chỉ bật stack: `scripts/dev.sh up`. Khi stack đang chạy, chạy test tích hợp:

```sh
scripts/dev.sh test
```

## Kiến trúc đề xuất (tóm tắt)

Đây là kiến trúc đích. Hiện đã có: ứng dụng `egui`/`wgpu`, LiveKit, API Axum + PostgreSQL + WebSocket, và SQLite cục bộ cho đọc ngoại tuyến, hàng đợi gửi, bản nháp và lịch sử sửa tin (Redis và MinIO được bật trong Compose nhưng API chưa dùng). **Chưa làm:** SSO, keychain, TURN/TLS, cập nhật qua V-Launcher, đăng ký liên kết `vietmeet://` với hệ điều hành (ứng dụng mới nhận liên kết qua tham số dòng lệnh), ghi cuộc họp, cuộc gọi, tệp và thông báo hệ điều hành.

- **Ứng dụng desktop (`apps/desktop`):** Rust + `egui`/`eframe` (`wgpu`) cho Windows và macOS (Linux hỗ trợ bổ sung), đồng bộ kiến trúc với **VietCalendar** và **V-Launcher**; tích hợp **F-SDK** (SSO), OS keychain, SQLite ngoại tuyến + lịch sử phiên bản cục bộ trong `FECO_APP_DATA_DIR`, cập nhật duy nhất qua **V-Launcher TUF**.
- **Hạ tầng truyền thông thời gian thực:** **LiveKit SFU** tự vận hành đặt trong nước (Apache-2.0) + TURN/TLS, kết nối từ desktop bằng `livekit` Rust SDK (`wgpu` video textures, `desktop_capturer`, tùy chọn E2EE Frame Cryptor ở Beta/GA).
- **Máy chủ nghiệp vụ (`apps/api-rs`):** Rust Axum + PostgreSQL + WebSocket, Redis và kho đối tượng S3/MinIO (tệp S0/S1 ở MVP, liên kết S3 ở Beta).
- **Tích hợp:** VietMeet không có tính năng AI; không chạy mã bên thứ ba trong MVP; tích hợp gắn phòng họp cho **VietCalendar** qua API + liên kết sâu `vietmeet://join/{code}`.

## Tài liệu đặc tả & Quy trình

- **Quy trình phát triển VietSoft (ECO-QT-01 v1.3):** [docs/quy-trinh/README.md](docs/quy-trinh/README.md)
- **Quyết định kiến trúc (ADR):** [docs/adr/0001-vietmeet-architecture.md](docs/adr/0001-vietmeet-architecture.md)
- **Bảng đối chiếu Microsoft Teams ↔ VietMeet:** [docs/teams-parity.md](docs/teams-parity.md)
- **Hợp đồng API hiện tại:** mục 3 của [thiết kế MVP](openspec/changes/add-vietmeet-mvp/design.md); bản của PoC (lịch sử): [docs/api-contract.yaml](docs/api-contract.yaml)
- **Change MVP (`add-vietmeet-mvp`):** [đề xuất](openspec/changes/add-vietmeet-mvp/proposal.md), [thiết kế](openspec/changes/add-vietmeet-mvp/design.md), [việc](openspec/changes/add-vietmeet-mvp/tasks.md), [đặc tả](openspec/changes/add-vietmeet-mvp/specs/)
- **Change PoC (`add-vietmeet-poc`, đã lưu trữ):** [đề xuất](openspec/changes/archive/2026-12-15-add-vietmeet-poc/proposal.md), [thiết kế](openspec/changes/archive/2026-12-15-add-vietmeet-poc/design.md), [việc](openspec/changes/archive/2026-12-15-add-vietmeet-poc/tasks.md), [đặc tả](openspec/specs/poc-meeting/spec.md)
- **Phần sau MVP, Beta và GA (`add-vietmeet-v1`):**
  - Đề xuất thay đổi: [openspec/changes/add-vietmeet-v1/proposal.md](openspec/changes/add-vietmeet-v1/proposal.md)
  - Thiết kế kỹ thuật: [openspec/changes/add-vietmeet-v1/design.md](openspec/changes/add-vietmeet-v1/design.md)
  - Kế hoạch triển khai: [openspec/changes/add-vietmeet-v1/tasks.md](openspec/changes/add-vietmeet-v1/tasks.md)
  - Các đặc tả capability (11 nhóm): [openspec/changes/add-vietmeet-v1/specs/](openspec/changes/add-vietmeet-v1/specs/)

## Kiểm tra đặc tả

Repo sử dụng **OpenSpec `2.4.1`** (`@fission-ai/openspec@2.4.1`, yêu cầu Node.js `>= 22.20.0`).

```sh
npx --yes @fission-ai/openspec@2.4.1 validate --all --strict
```

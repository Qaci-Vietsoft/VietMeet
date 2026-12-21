# VietMeet

Ứng dụng họp trực tuyến và cộng tác nhóm trên máy tính (**desktop**) cho hệ sinh thái **VietSoft / V-Eco**. Mục tiêu dài hạn là tương đương **Microsoft Teams** (Hoạt động, Trò chuyện, Nhóm & Kênh, Cuộc họp & Cuộc gọi, Tệp, Thông báo, tích hợp **VietCalendar**).

Hiện repo có **MVP đang phát triển**: đã xây các mốc M1–M17 (trò chuyện, tìm kiếm, mục Hoạt động, nhóm và kênh, cuộc họp và lịch, ghi cuộc họp, cuộc gọi, tệp, trạng thái hiện diện và thông báo, đăng nhập F-Eco, trang quản trị chính sách). Ứng dụng chạy với máy chủ cục bộ và **chưa** được kiểm chứng với camera/mic thật, bộ gõ tiếng Việt (IME) thật, kho khóa của hệ điều hành thật, hay chạy tay trên Windows và macOS. Đây chưa phải sản phẩm để sử dụng: đăng nhập F-Eco mới được thử với máy chủ giả lập, chưa có gói cài đặt hay máy chủ cho người dùng thật (repo có [cấu hình cho một máy chủ kiểm thử](deploy/test/README.md)).

Repo này tuân theo quy trình phát triển phần mềm VietSoft (SDD với OpenSpec) tại [docs/quy-trinh/](docs/quy-trinh/).

_VietMeet is the desktop meeting and team collaboration app for the VietSoft / V-Eco ecosystem, aiming at parity with Microsoft Teams. **Status: MVP in progress** — milestones M1–M17 are built and run against a local server; F-Eco sign-in was only tried against a stub; not yet verified with real cameras/microphones, a real Vietnamese IME, the real OS credential store, or by hand on Windows/macOS._

| Trò chuyện nhóm | Hoạt động |
|---|---|
| ![Cuộc trò chuyện nhóm có chữ đậm, danh sách và cảm xúc](docs/images/mvp-chat.png) | ![Mục Hoạt động: cảm xúc, trả lời và nhắc tên](docs/images/mvp-activity.png) |
| **Bài đăng trong kênh** | **Cuộc họp: phòng chờ và giơ tay** |
| ![Kênh Chung của một nhóm với bài đăng và các trả lời](docs/images/mvp-channel.png) | ![Người tổ chức thấy người đang chờ vào và danh sách giơ tay](docs/images/mvp-meeting.png) |

<sub>Ảnh chụp trên Linux (màn hình ảo, không có camera/mic) với tên và nội dung hư cấu; chụp ở giai đoạn M1–M10, chưa có ảnh cho M11–M17.</sub>

## Trạng thái dự án

- **Đặc tả:** đặc tả OpenSpec đã lưu trữ tại [`openspec/specs/`](openspec/specs/) gồm 12 nhóm năng lực, 75 yêu cầu và 184 kịch bản (bao gồm PoC và MVP [`add-vietmeet-mvp`](openspec/changes/archive/2026-12-21-add-vietmeet-mvp/proposal.md)).
- **Phát triển:** đã hoàn thành MVP (M1–M17): đăng nhập phát triển và F-Eco qua OIDC chuẩn của V-Eco (PKCE, lưu phiên trong kho khóa hệ điều hành, hồ sơ `f-app.toml`); trò chuyện 1:1 và nhóm theo thời gian thực (Markdown, @nhắc tên, cảm xúc, trích dẫn, ghim, sửa/xóa, bản nháp, ngoại tuyến, tìm kiếm không dấu); mục Hoạt động; nhóm và kênh (bài đăng theo luồng, thông báo, ghi chú, liên kết ghim); họp trực tuyến (họp ngay, lên lịch, mã/liên kết, phòng chờ, vai trò, chia sẻ màn hình, giơ tay, cảm xúc, bố cục video, xuất điểm danh, thông báo và ghi cục bộ); cuộc gọi 1:1 (gọi, trả lời, lịch sử, quay số nhanh, kiểm tra/chuyển thiết bị, lọc ồn); gửi, xem trước, bình luận và phiên bản tệp; trạng thái hiện diện và thông báo; trang quản trị chính sách tổ chức. Kiểm thử tự động đạt: 137 test theo scenario (126 qua API trong `crates/vietmeet-client/tests/scenario`, 11 trên giao diện trong `apps/desktop/tests/scenario`) và 199 unit test của ứng dụng desktop, cùng unit test và test tích hợp của API trên PostgreSQL + LiveKit + MinIO. CI chạy trên Linux, Windows và macOS.
- **Tiếp theo:** phát hành thử và triển khai môi trường test, sau đó kiểm thử độc lập trên bản build Windows/macOS và phát hành chính thức.

## Chạy thử

Cần Docker (kèm Compose), Rust stable và `curl` (Linux cần thêm Clang 21+, `pkg-config` và gói phát triển GLib). Script bật stack và mở 2 cửa sổ ứng dụng cho hai người dùng thử "An" và "Bình" (đăng nhập phát triển, không dùng dữ liệu thật):

```sh
scripts/review-env.sh        # tắt: scripts/review-env.sh down
```

Cách làm và biến môi trường: [docs/moi-truong-review.md](docs/moi-truong-review.md). Tài liệu PoC cũ: [docs/poc.md](docs/poc.md).

Compose dùng project `vietmeet-poc`; API ở `http://127.0.0.1:18080`, LiveKit ở `ws://127.0.0.1:17880` (đổi bằng `COMPOSE_PROJECT_NAME` và các biến cổng trong [infra/docker-compose.yml](infra/docker-compose.yml)). Stack còn mở các API phụ cho test ở cổng 18081, 18082 và 18083. Chỉ bật stack: `scripts/dev.sh up`. Khi stack đang chạy, chạy test tích hợp:

```sh
scripts/dev.sh test
```

## Kiến trúc đề xuất (tóm tắt)

Đây là kiến trúc đích. Hiện đã có: ứng dụng `egui`/`wgpu`, LiveKit, API Axum + PostgreSQL + WebSocket, và SQLite cục bộ cho đọc ngoại tuyến, hàng đợi gửi, bản nháp và lịch sử sửa tin (MinIO lưu tệp; Redis được bật trong Compose). **Chưa làm:** SSO thật với F-Eco (mới thử với máy chủ giả lập), TURN/TLS, cập nhật qua V-Launcher, đăng ký liên kết `vietmeet://` với hệ điều hành (ứng dụng mới nhận liên kết qua tham số dòng lệnh), gói cài đặt.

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

# VietMeet PoC: cách chạy và giới hạn đã biết

PoC (Milestone 0) gồm ứng dụng desktop (`apps/desktop`), API (`apps/api-rs`) và stack cục bộ
(PostgreSQL, LiveKit, Redis, MinIO). Thiết kế: [design.md](../openspec/changes/add-vietmeet-poc/design.md).

## Chạy thử nhanh

Cần Docker, Rust stable và `curl`.

```sh
scripts/poc-demo.sh          # bật stack, mở 3 ứng dụng vào cùng một phòng mới
scripts/poc-demo.sh 4        # 1–9 ứng dụng (phạm vi PoC là 2–4 người)
scripts/poc-demo.sh 3 --real # ứng dụng đầu tiên dùng camera và micrô thật
```

Mặc định script dùng **hình và tiếng giả lập**, không mở camera hay micrô. Ctrl+C đóng các ứng
dụng; tắt stack bằng `docker compose -f infra/docker-compose.yml down`.

Chạy riêng một ứng dụng:

```sh
docker compose -f infra/docker-compose.yml up -d --build
cargo run --release -p desktop
```

## Phụ thuộc khi build trên Linux

Clang 21+, `pkg-config`, gói phát triển GLib (`libglib2.0-dev`). Đặt `CC=clang-21 CXX=clang++-21`.
Nếu không có quyền cài toàn hệ thống, có thể giải nén LLVM và các gói `.deb` vào `.toolchain/`
(đã gitignore) và viết `.toolchain/env.sh` đặt `PATH`, `CC`, `CXX`, `LIBCLANG_PATH`,
`PKG_CONFIG_PATH`; `poc-demo.sh` tự nạp file này. Windows và macOS không cần bước này.

## Biến môi trường của ứng dụng

| Biến | Ý nghĩa |
|---|---|
| `VIETMEET_API_URL` | Địa chỉ API, mặc định `http://127.0.0.1:18080` |
| `VIETMEET_DATA_DIR` | Thư mục cài đặt; đặt khác nhau cho mỗi ứng dụng chạy cùng máy |
| `VIETMEET_SYNTHETIC_MEDIA=1` | **Chỉ để thử**: hình chuyển động và âm thử, không mở thiết bị; tiếng nhận được không phát ra loa |
| `VIETMEET_NAME`, `VIETMEET_ROOM`, `VIETMEET_AUTOJOIN=1` | Điền sẵn và tự tham gia (dùng cho thử nghiệm) |
| `VIETMEET_THEME=light\|dark` | Giao diện sáng hoặc tối |
| `VIETMEET_FAKE=1` | Chỉ để dựng giao diện khi không có máy chủ (không kết nối media) |

Chỉ tên hiển thị, giao diện và lựa chọn thiết bị được lưu; không lưu token hay tin nhắn.

## Đã thử đến đâu

Đã chạy thật trên Linux (X11, màn hình ảo Xvfb, dựng hình bằng phần mềm) với stack Compose và
media giả lập: 2–4 ứng dụng cùng phòng thấy hình và nhận tiếng của nhau; tắt mic/camera; chia
sẻ một cửa sổ X11; chat tiếng Việt đúng thứ tự; rời phòng và đóng cửa sổ; khởi động lại API và
LiveKit để thấy trạng thái kết nối lại; không kết nối được SFU; mã phòng sai; không mở được
máy ảnh và không có micrô.

## Giới hạn đã biết

- **Chưa thử với camera, micrô và loa thật.** Chọn thiết bị mới chỉ được thử ở trạng thái
  không có thiết bị.
- **Chưa chạy trên Windows và macOS** ngoài việc CI biên dịch: ghi màn hình, quyền truy cập
  camera/micrô/ghi màn hình và bộ chọn của macOS chưa được kiểm tra. Bản chạy trực tiếp bằng
  `cargo run` trên macOS xin quyền dưới tên Terminal.
- **Chưa thử bộ gõ tiếng Việt (IME) thật.** Logic chặn Enter khi đang ghép chữ chỉ có unit
  test; việc gõ trong thử nghiệm là chèn ký tự bằng công cụ tự động.
- Wayland: có dùng hộp chọn của hệ thống (portal) nhưng chưa thử.
- Khi tắt micrô, ứng dụng ngừng gửi tiếng nhưng thiết bị vẫn mở đến khi rời phòng. Tắt camera
  thì camera được nhả.
- Chỉ đổi thiết bị ở màn hình trước khi tham gia; chưa chọn được loa (dùng loa mặc định).
- Chat không hiển thị giờ gửi (hợp đồng API chưa có), tối đa 4000 ký tự mỗi tin.
- Khi chỉ máy chủ chat mất kết nối, ứng dụng phát hiện bằng cách hỏi API mỗi 3 giây.
- Dựng hình bằng phần mềm (không có GPU) tốn CPU: khoảng 2 nhân mỗi ứng dụng khi 4 người.
- Chưa có gói cài đặt, SSO, phòng chờ, ghi hình, gửi tệp.

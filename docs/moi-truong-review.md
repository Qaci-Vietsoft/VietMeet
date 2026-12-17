# Môi trường review (hai cửa sổ, hai người dùng)

Một lệnh dựng Compose stack và mở hai cửa sổ desktop đã điền sẵn "An" và "Bình", mỗi cửa sổ có thư mục dữ liệu riêng. Cửa sổ chạy tách khỏi terminal (Linux có `systemd-run --user`, nơi khác dùng `nohup`), đóng terminal không tắt chúng. Chỉ dùng đăng nhập phát triển, không dùng dữ liệu thật.

Cần: Docker + Compose, Rust, thư viện build của desktop (trên Linux: `libglib2.0-dev`, `pkg-config`, clang).

## Bật

Terminal 1:

```bash
cd <thư mục repo VietMeet>
scripts/review-env.sh
```

Trong mỗi cửa sổ bấm đăng nhập (tên và email đã điền sẵn): An `an@vietmeet.local`, Bình `binh@vietmeet.local`. Dữ liệu nằm ở `~/.cache/vietmeet-review/` (đổi bằng `REVIEW_DIR`). Có sẵn bản build thì đặt `VIETMEET_DESKTOP_BIN=<đường dẫn>` để bỏ qua bước build.

## Tắt

Terminal 1 (hoặc terminal khác):

```bash
cd <thư mục repo VietMeet>
scripts/review-env.sh down
```

Lệnh đóng hai cửa sổ và dừng stack (giữ dữ liệu PostgreSQL; xóa hẳn bằng `scripts/dev.sh reset`).

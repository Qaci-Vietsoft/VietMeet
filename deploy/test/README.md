# Môi trường kiểm thử VietMeet

Render Free tại Singapore dùng `infra/Dockerfile`, cổng 10000 và `/healthz`. Cấu hình mẫu là `deploy/test/render.yaml`. Đặt `DATABASE_URL` từ Session pooler của dự án Supabase Free riêng `vietmeet-test` với `sslmode=verify-full`. Đặt nội dung PEM của CA tải từ [Supabase Database Settings](https://supabase.com/docs/guides/platform/ssl-enforcement) vào `PGSSLROOTCERT`. API tự chạy migration khi khởi động. Đặt `LIVEKIT_PUBLIC_URL` (WSS), `LIVEKIT_API_KEY` và `LIVEKIT_API_SECRET` trong Render.

Tắt tự động triển khai trong Render. Đặt khóa Render trong Actions secret `VIETMEET_TEST_RENDER_API_KEY`, ID dịch vụ trong variable `VIETMEET_TEST_RENDER_SERVICE_ID` và URL HTTPS trong `VIETMEET_TEST_API_URL`. Workflow gửi SHA của tag `v*` đến Render Deploy API. Chỉ đặt `VIETMEET_TEST_KEEP_ALIVE=1` khi VietMeet có workspace Render riêng. Render chia sẻ 750 giờ miễn phí/tháng giữa các dịch vụ trong cùng workspace. Lịch ping mỗi 10 phút cần workflow trên nhánh mặc định. Render có thể ngủ nếu Actions chạy trễ.

## Terminal — phát hành bản đã duyệt

```sh
git switch add-vietmeet-mvp
git pull --ff-only
git tag v0.1.0-test.1
git push origin refs/tags/v0.1.0-test.1
```

## Terminal — kiểm tra HTTPS

```sh
api_url="$(gh api repos/{owner}/{repo}/actions/variables/VIETMEET_TEST_API_URL --jq .value)"
curl --fail --silent --show-error "$api_url/healthz"
curl --silent --output /dev/null --write-out '%{http_code}\n' \
  --json '{}' "$api_url/api/v1/auth/dev" # 404
```

Cloud tắt dev sign-in và các đường dẫn họp PoC cấp token LiveKit. Backend cần kiểm tra mã mời dùng chung từ biến môi trường và giới hạn lượt thử `POST /api/v1/auth/dev` trước khi bật dev sign-in. Kiểm tra đăng nhập và WebSocket `/api/v1/ws` với session thật sau khi có cơ chế này. Backend phải kiểm tra phiên và quyền tham gia trước khi cấp token LiveKit.

## R2 cho M13

Bucket Standard `vietmeet-test` riêng tư, tắt r2.dev, không có domain công khai hay CORS. Vòng đời xóa tệp sau 30 ngày và hủy multipart dở sau 1 ngày. Desktop tải tệp qua HTTPS. Compose và CI dùng MinIO.

Backend cần thực thi các biến `VIETMEET_R2_*` trong cấu hình Render trước khi đặt `VIETMEET_R2_ENABLED=1` và cấp khóa S3 đọc/ghi giới hạn đúng bucket. Chỉ thành viên đang đăng nhập được tải lên, tối đa 6 lần/phút/người. Trong một giao dịch DB, giữ trước dung lượng và lượt gọi để chặn truy cập đồng thời vượt hạn mức. Tối đa 25 MB/tệp, 200 MB/người, 5 GB tổng, 300.000 lượt Class A và 3.000.000 lượt Class B/tháng. Đếm cả thử lại và thao tác nền. Trả `quota_exceeded` khi chạm hạn mức. Chỉ giải phóng dung lượng sau khi xác nhận xóa.

URL ký sẵn hết hạn tối đa 5 phút. URL R2 ký sẵn có thể bị tái sử dụng trong thời hạn đó, nên luồng cloud cần qua API có xác thực và tính hạn mức từng lượt gọi R2. Áp dụng giới hạn kích thước khi đọc luồng tải lên và giới hạn tải xuống để bảo vệ hạn mức Class B. Theo dõi tổng mức sử dụng R2 trên tài khoản vì hạn mức miễn phí áp dụng chung.

Backend cần đọc các biến sau khi chạy trên cloud.

| Biến | Giá trị |
| --- | ---: |
| `VIETMEET_R2_ENABLED` | `0` tới khi có đủ kiểm soát |
| `VIETMEET_R2_BUCKET` | `vietmeet-test` |
| `VIETMEET_R2_MAX_FILE_BYTES` | 25000000 |
| `VIETMEET_R2_USER_MAX_BYTES` | 200000000 |
| `VIETMEET_R2_GLOBAL_MAX_BYTES` | 5000000000 |
| `VIETMEET_R2_MONTHLY_MAX_CLASS_A` | 300000 |
| `VIETMEET_R2_MONTHLY_MAX_CLASS_B` | 3000000 |
| `VIETMEET_R2_PRESIGN_TTL_SECONDS` | 300 |
| `VIETMEET_R2_UPLOADS_PER_USER_PER_MINUTE` | 6 |

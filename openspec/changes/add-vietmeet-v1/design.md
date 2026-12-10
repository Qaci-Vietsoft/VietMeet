# Design: Kiến trúc & Đặc tả Kỹ thuật VietMeet v1

> Lập luận kiến trúc đầy đủ, các phương án đã cân nhắc và ước tính quy mô hạ tầng nằm tại [`docs/adr/0001-vietmeet-architecture.md`](../../../docs/adr/0001-vietmeet-architecture.md). Tài liệu thiết kế này tóm tắt kiến trúc hệ thống cụ thể cho `add-vietmeet-v1`.

## Sơ đồ tổng thể hệ thống

```text
+-------------------------------------------------------------------+
|  Máy người dùng (Windows / macOS / Linux)                         |
|                                                                   |
|  F-Launcher (cài đặt/cập nhật TUF, FECO_LAUNCH_CODE)              |
|       |                                                           |
|       v                                                           |
|  VietMeet Desktop (apps/desktop: Rust + egui/eframe + wgpu)       |
|   - Xác thực F-SDK + OS Keychain                                  |
|   - Bộ nhớ đệm SQLite + lịch sử phiên bản cục bộ (FECO_APP_DATA)  |
|   - LiveKit Rust SDK (WebRTC âm thanh/video + desktop_capturer)   |
|   - Trình ghi hình cục bộ (WebM/MP4)                              |
|   - Thông báo hệ điều hành + xử lý liên kết sâu vietmeet://       |
+-------------------+---------------------------+-------------------+
                    | HTTPS / WSS               | WebRTC (UDP/TURN-TLS)
                    v                           v
+-------------------------------+   +-------------------------------+
|  VietMeet API (apps/api-rs)   |   |  LiveKit SFU (Tự vận hành)    |
|  Rust Axum + sqlx + WebSocket |<->|  Go SFU + TURN/TLS tích hợp   |
|  - Auth/SSO & F-Eco Webhooks  |   |  - Simulcast / Dynacast       |
|  - Chat, Teams, Channels, ACL |   |  - Chuyển tiếp khung E2EE     |
|  - Tín hiệu Phòng & Phòng chờ |   |  - Tùy chọn Egress (GA)       |
|  - API Phòng họp VietCalendar |   +---------------+---------------+
+-------+---------------+-------+                   |
        |               |                           |
        v               v                           v
  PostgreSQL      S3 / MinIO                      Redis
  (trạng thái+FTS)(tệp S0/S1/S3)          (pub-sub + trạng thái SFU)
```

## Các quyết định kỹ thuật chính

1. **Ứng dụng desktop (`apps/desktop`):** Rust gốc + `egui`/`eframe` (`wgpu`), đồng bộ với VietCalendar (`ADR 0002`) và F-Launcher. Khung hình video từ xa được tải lên `wgpu::Texture` đăng ký qua `egui_wgpu::Renderer::register_native_texture` (theo mẫu `wgpu_room` chính thức của LiveKit). Chia sẻ màn hình/cửa sổ dùng `livekit::webrtc::desktop_capturer`.
2. **Truyền thông thời gian thực:** LiveKit SFU tự vận hành đặt trong nước (Apache-2.0) với DTLS-SRTP ở MVP và tùy chọn E2EE theo phòng/cuộc gọi 1:1 qua LiveKit Frame Cryptor ở Beta/GA. JWT phòng LiveKit chỉ do `apps/api-rs` cấp sau khi đã xác minh phòng chờ và phân quyền (ACL).
3. **Backend (`apps/api-rs`):** Rust Axum + PostgreSQL (`sqlx`) + phân phối sự kiện WebSocket. Tìm kiếm toàn văn tiếng Việt không dấu bằng `unaccent` + `pg_trgm` / `tsvector` trên PostgreSQL và chỉ mục SQLite FTS5 tương ứng khi ngoại tuyến.
4. **Ngoại tuyến & lịch sử phiên bản cục bộ:** Cơ sở dữ liệu SQLite tại `FECO_APP_DATA_DIR/<account_hash>/cache.db` lưu tin nhắn đã đồng bộ, bài đăng kênh, bản nháp, hàng đợi tin gửi đi (FIFO kèm khóa chống trùng — idempotency key) và các bản chụp lịch sử chỉnh sửa cục bộ cho tin nhắn và ghi chú kênh.
5. **Tích hợp VietCalendar (an toàn với pairwise `sub`):** Vì F-Eco cấp `sub` riêng theo từng ứng dụng (pairwise `sub`), `POST /api/v1/integrations/calendar/rooms` đối chiếu sự kiện theo `(external_event_id, organizer_email)` thay vì `sub` của F-Eco, trả về `{ room_id, code, join_url, deep_link }`. Khi người dùng bấm liên kết họp trong VietCalendar, hệ điều hành mở `vietmeet://join/{code}`.
6. **Các mức chia sẻ tệp:**
   - **S0 (MVP):** Tải lên và gửi tệp trong trò chuyện 1:1, nhóm hoặc bài đăng kênh (lưu trên S3/MinIO, tải xuống qua URL ký tạm thời ngắn hạn).
   - **S1 (MVP):** Bình luận theo luồng gắn trực tiếp vào tệp chia sẻ trong ngữ cảnh trò chuyện/kênh.
   - **S3 (Beta):** Liên kết chia sẻ có phạm vi cấu hình được (thành viên tổ chức, người nhận cụ thể hoặc khách ngoài kèm hạn dùng/mật khẩu).

## Bề mặt API & Liên kết sâu (tương đối theo `/api/v1`)

- **Xác thực & Trạng thái:** `POST /auth/feco/exchange`, `POST /auth/refresh`, `GET /me`, `PUT /me/presence`, `POST /webhooks/feco`
- **Sự kiện thời gian thực:** `GET /ws` (WebSocket: tin nhắn, đang nhập, trạng thái, cập nhật phòng chờ, biểu cảm, thông báo, tín hiệu cuộc gọi)
- **Trò chuyện:** `GET/POST /chats`, `GET/POST /chats/{id}/messages`, `PATCH/DELETE /messages/{id}`, `POST /messages/{id}/reactions`, `GET /search`
- **Nhóm & Kênh:** `GET/POST /teams`, `GET/POST /teams/{id}/channels`, `GET/POST /channels/{id}/posts`, `GET/PUT /channels/{id}/notes`
- **Cuộc họp & Cuộc gọi:** `POST /meetings`, `GET /meetings/{code}`, `POST /meetings/{code}/join` (phòng chờ / JWT LiveKit), `POST /meetings/{code}/lobby/{user_id}/admit`, `POST /meetings/{code}/polls`, `POST /meetings/{code}/qa`, `POST /meetings/{code}/breakouts`, `GET /meetings/{code}/attendance`, `POST /calls`
- **Tệp:** `POST /files/upload-url`, `GET /files/{id}/download-url`, `GET/POST /files/{id}/comments`, `POST /files/{id}/share-links` (Beta)
- **Tích hợp Lịch:** `POST /integrations/calendar/rooms`, `PATCH/DELETE /integrations/calendar/rooms/{external_event_id}`
- **Quản trị:** `GET/PUT /admin/policies`, `GET /admin/audit-logs`
- **Liên kết sâu (Deep Links):** `vietmeet://join/{code}`, `vietmeet://chat/{chat_id}`, `vietmeet://channel/{team_id}/{channel_id}`, `vietmeet://call/{call_id}`

## Đánh đổi & Quyết định mở

- **Không làm PSTN/điện thoại viễn thông:** Số điện thoại gọi vào và SIP trunk đòi hỏi hợp đồng nhà mạng và giấy phép viễn thông; đánh dấu ngoài phạm vi (`Không / —`) cho v1.
- **Không làm ứng dụng di động gốc ở MVP/Beta:** Ưu tiên desktop theo chính sách VietSoft; ứng dụng di động đồng hành (Flutter, đồng bộ với F-Launcher mobile) lùi sang sau GA (quyết định chủ dự án ngày 09/12/2026).
- **Khách ngoài qua trình duyệt (Web Guest Join):** Khách ngoài chưa cài F-Launcher sẽ cần bản web nhẹ để vào họp ở Beta; MVP tập trung vào người dùng desktop đã xác thực.

# Tasks: Kế hoạch triển khai VietMeet v1 (PoC → MVP → Beta → GA)

## Mốc 0: PoC (Kiểm chứng kiến trúc & rủi ro)

- [ ] 0.1 Khởi tạo Cargo workspace (`Cargo.toml`, `crates/vietmeet-core`, `crates/vietmeet-client`, `apps/desktop`, `apps/api-rs`) và `infra/docker-compose.yml` (PostgreSQL, Redis, MinIO, LiveKit Server).
- [ ] 0.2 Kiểm chứng ma trận CI đa nền tảng (`ubuntu-latest`, `windows-latest`, `macos-latest`) biên dịch `apps/desktop` với `eframe` (`wgpu`) và bản dựng sẵn của `livekit` Rust SDK.
- [ ] 0.3 Cài đặt luồng vào phòng tối thiểu (`POST /api/v1/meetings/{code}/join` cấp LiveKit JWT) và hiển thị ô video từ xa bằng `wgpu` trong `apps/desktop` (2–4 máy khách có camera + micro).
- [ ] 0.4 Cài đặt chụp màn hình/cửa sổ qua `livekit::webrtc::desktop_capturer` và kiểm chứng macOS ScreenCaptureKit / Windows DXGI.
- [ ] 0.5 Cài đặt trò chuyện trong cuộc họp cơ bản (PostgreSQL + WebSocket) và kiểm thử bộ gõ tiếng Việt IME (Windows Unikey/Telex, macOS Telex/VNI) trên ô soạn thảo `egui`.

## Mốc 1: MVP (Đợt 1 — Ứng dụng desktop cốt lõi tương đương Teams)

- [ ] 1.1 **Định danh & F-Eco SSO:** Tích hợp Rust F-SDK (`FECO_LAUNCH_CODE` + PKCE dự phòng), lưu token trong OS keychain, cô lập dữ liệu theo tài khoản trong `FECO_APP_DATA_DIR`, và webhook F-Eco (`consent.revoked`, `user.deleted`).
- [ ] 1.2 **Trạng thái & Hoạt động:** Cài đặt các trạng thái hoạt động (Rảnh, Bận, Không làm phiền, Vắng mặt, Ngoại tuyến), dòng trạng thái tùy chỉnh, và nguồn cấp Hoạt động kèm bộ đếm chưa đọc và lọc `@mention`.
- [ ] 1.3 **Trò chuyện (1:1 & Nhóm):** Định dạng Markdown phong phú, biểu cảm emoji, trả lời theo luồng, sửa/xóa tin kèm lịch sử phiên bản cục bộ, ghim tin, bản nháp, tìm kiếm tiếng Việt không dấu, và bộ nhớ đệm SQLite ngoại tuyến + hàng đợi gửi FIFO.
- [ ] 1.4 **Nhóm & Kênh:** Tạo/quản lý Nhóm, kênh tiêu chuẩn và kênh riêng tư, bài đăng kênh theo luồng, thông báo nổi bật, tab Tệp của kênh, và Wiki/Ghi chú kênh cơ bản kèm lịch sử phiên bản cục bộ.
- [ ] 1.5 **Cuộc họp cốt lõi:** Họp ngay và họp đặt lịch, liên kết `https://<host>/m/{code}` và `vietmeet://join/{code}`, màn hình kiểm tra thiết bị trước khi vào, phòng chờ (Lobby) với vai trò Host/Co-host/Presenter/Attendee, bố cục Lưới (Gallery) & Người đang nói (Active Speaker), giơ tay, biểu cảm trực tiếp, trò chuyện trong cuộc họp và xuất CSV điểm danh.
- [ ] 1.6 **Cuộc gọi & Thiết bị truyền thông:** Cuộc gọi VoIP 1:1 và nhóm, lịch sử cuộc gọi, gọi nhanh (Speed Dial), đổi nóng camera/micro/loa, bộ lọc âm thanh AEC/NS và chỉ báo chất lượng mạng.
- [ ] 1.7 **Chia sẻ màn hình & Ghi hình cục bộ:** Chia sẻ toàn màn hình/cửa sổ, ghi hình cục bộ WebM/MP4 kèm biểu ngữ thông báo bắt buộc hiển thị cho mọi người tham gia.
- [ ] 1.8 **Tệp (S0 & S1):** Tải lên/gửi tệp trong trò chuyện và kênh (S0), bình luận trực tiếp trên tệp (S1), mục Tệp tổng hợp, xem trước ảnh/PDF và kiểm soát kích thước/định dạng.
- [ ] 1.9 **Thông báo & Kiểm tra chính tả:** Thông báo gốc hệ điều hành bấm mở đúng ngữ cảnh qua liên kết sâu, tắt tiếng theo kênh, Không làm phiền, chuyển tiếp thông báo F-Eco và tích hợp kiểm tra chính tả tiếng Việt dùng chung VietSoft.
- [ ] 1.10 **Quản trị & Đóng gói F-Launcher:** Chính sách tổ chức cơ bản (mặc định phòng chờ, quyền ghi hình, cấm chạy mã bên thứ ba), `integrations/f-eco/f-app.toml`, ký số Authenticode/Developer ID, `f-dev validate`/`pack` (không có trình tự cập nhật tích hợp).

## Mốc 2: Beta (Đợt 2 — Cộng tác chuyên sâu & VietCalendar)

- [ ] 2.1 **Tích hợp VietCalendar:** Cài đặt `POST/PATCH/DELETE /api/v1/integrations/calendar/rooms` (đối chiếu bằng `external_event_id` + email đã xác minh), mục Lịch họp trong ứng dụng đồng bộ với VietCalendar và vào họp một chạm qua `vietmeet://join/{code}`.
- [ ] 2.3 **Trợ năng hệ điều hành:** Đọc chính tả và đọc to bằng giọng nói hệ điều hành.
- [ ] 2.4 **Cuộc họp nâng cao:** Bình chọn (Polls), Hỏi đáp kiểm duyệt (Q&A), Phòng thảo luận nhóm (Breakout rooms), Bảng trắng cộng tác (Whiteboard), làm mờ nền/phông nền ảo, chia sẻ kèm âm thanh hệ thống và chế độ lớp phủ Người trình bày.
- [ ] 2.5 **E2EE & Khách ngoài:** Tùy chọn E2EE cho cuộc gọi 1:1 và cuộc họp riêng tư qua LiveKit Frame Cryptor; khách ngoài tham gia qua phòng chờ bắt buộc và bản web nhẹ dự phòng.
- [ ] 2.6 **Tệp (S3) & Cuộc gọi nâng cao:** Liên kết chia sẻ có hạn dùng/phân quyền (S3), giữ máy/chuyển cuộc gọi và ghi âm thư thoại (Voicemail).
- [ ] 2.7 **Webhook & Trình kết nối an toàn:** Webhook đến/đi và thẻ liên kết chỉ đọc (vẫn không thực thi mã bên thứ ba trong ứng dụng desktop).

## Mốc 3: GA (Đợt 3 — Quy mô doanh nghiệp & Hoàn thiện hệ sinh thái)

- [ ] 3.1 **Sự kiện lớn & Bố cục:** Together Mode / khung cảnh tùy chỉnh, chế độ Webinar (đăng ký + Q&A kiểm duyệt/sân khấu người trình bày), và mở rộng ngang nhiều nút LiveKit SFU qua Redis.
- [ ] 3.2 **Ghi hình máy chủ & Lưu trữ:** Tùy chọn ghi hình máy chủ qua LiveKit Egress (tự động tắt với phòng E2EE), chính sách lưu trữ dữ liệu tổ chức, xuất eDiscovery/kiểm toán, và kênh dùng chung liên tổ chức.
- [ ] 3.3 **Chú thích màn hình & Điều khiển từ xa:** Lớp phủ vẽ chú thích trực tiếp trên màn hình chia sẻ và yêu cầu xem/điều khiển có xác nhận kèm thu hồi tức thì.
- [ ] 3.4 **Ứng dụng di động đồng hành & Kiểm định trợ năng:** Đánh giá/phát hành ứng dụng di động đồng hành (Flutter, đồng bộ với F-Launcher mobile) và chứng nhận đầy đủ trợ năng AccessKit + màn hình DPI cao.

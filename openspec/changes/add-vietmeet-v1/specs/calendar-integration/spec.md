## ADDED Requirements

### Requirement: Mục Lịch họp trong ứng dụng [Wave: MVP]

Ứng dụng desktop SHALL cung cấp tab điều hướng `Lịch họp` liệt kê các cuộc họp VietMeet sắp tới và đã qua theo múi giờ địa phương (mặc định `Asia/Ho_Chi_Minh`), hỗ trợ bấm một chạm "Tham gia" (`vietmeet://join/{code}`), sao chép liên kết tham gia và tạo nhanh cuộc họp.

#### Scenario: Tham gia cuộc họp đã lên lịch từ tab Lịch họp

- **WHEN** người dùng bấm "Tham gia" trên một thẻ cuộc họp sắp tới trong tab `Lịch họp`
- **THEN** VietMeet mở màn hình kiểm tra trước khi vào cho mã cuộc họp đó với tiêu đề cuộc họp và danh sách người tham gia đã được tải sẵn.

### Requirement: API tạo phòng họp cho VietCalendar (an toàn với pairwise sub) [Wave: Beta]

Backend SHALL cung cấp API tạo phòng họp có xác thực (`POST /integrations/calendar/rooms`, `PATCH/DELETE /integrations/calendar/rooms/{external_event_id}`) cho phép VietCalendar gắn, cập nhật và hủy phòng họp trực tuyến VietMeet trên các sự kiện lịch. Việc đối chiếu SHALL sử dụng `external_event_id` và email người tổ chức đã xác minh — không bao giờ dùng pairwise `sub` của F-Eco.

#### Scenario: VietCalendar gắn phòng VietMeet vào một sự kiện mới

- **WHEN** VietCalendar gọi `POST /integrations/calendar/rooms` với `{ external_event_id, title, starts_at, ends_at, organizer_email, lobby_policy }`
- **THEN** VietMeet tạo phòng theo cách lũy đẳng (idempotent) và trả về `{ room_id, code, join_url, deep_link }` với `deep_link` là `vietmeet://join/{code}` để VietCalendar lưu và hiển thị nút "Tham gia VietMeet".

#### Scenario: Người dùng bấm liên kết VietMeet bên trong VietCalendar

- **WHEN** người dùng bấm liên kết cuộc họp VietMeet được gắn trên một sự kiện trong VietCalendar
- **THEN** hệ điều hành kích hoạt `vietmeet://join/{code}`, mở hoặc đưa VietMeet lên tiền cảnh trực tiếp tại màn hình kiểm tra trước khi vào của phòng đó.

### Requirement: Hiển thị lịch họp hai chiều với VietCalendar [Wave: Beta]

Khi kết nối với VietCalendar, tab `Lịch họp` của VietMeet SHALL hiển thị các cuộc họp đồng bộ từ VietCalendar bên cạnh các cuộc họp gốc của VietMeet và tôn trọng trạng thái RSVP mà không nhân bản các công cụ lịch âm, ngày lễ hay đặt phòng họp vật lý của VietCalendar.

#### Scenario: Sự kiện đồng bộ từ VietCalendar xuất hiện trong VietMeet

- **WHEN** người dùng lên lịch một sự kiện có gắn phòng VietMeet trong VietCalendar
- **THEN** sự kiện đó xuất hiện trong tab `Lịch họp` của VietMeet kèm nút "Tham gia" một chạm và tự động cập nhật nếu được đổi lịch trong VietCalendar.

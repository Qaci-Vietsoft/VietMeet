## ADDED Requirements

### Requirement: Chính sách tổ chức và không chạy mã bên thứ ba trong MVP [Wave: MVP]

Hệ thống SHALL cung cấp các chính sách quản trị tổ chức (`GET/PUT /admin/policies`) quy định mặc định phòng chờ, quyền tạo nhóm, quyền ghi hình cuộc họp và giới hạn dung lượng tệp tải lên, đồng thời SHALL cấm nạp hoặc thực thi mã tiện ích mở rộng bên thứ ba bên trong VietMeet trong đợt MVP.

#### Scenario: Áp dụng chính sách phòng chờ của tổ chức

- **WHEN** quản trị viên đặt chính sách phòng chờ mặc định của tổ chức là `Org members bypass` (thành viên tổ chức vào thẳng)
- **THEN** mọi cuộc họp mới tạo đều mặc định giữ người tham gia ngoài tổ chức ở phòng chờ cho tới khi Host hoặc Co-host cho phép vào.

### Requirement: Webhook vòng đời F-Eco và tuân thủ quyền riêng tư [Wave: MVP]

Backend SHALL cung cấp điểm cuối webhook có chữ ký (`POST /webhooks/feco`) xác minh chữ ký HMAC của F-Eco, xử lý `consent.revoked` bằng cách thu hồi ngay lập tức các phiên và token đang hoạt động của người dùng, và xử lý `user.deleted` theo cách lũy đẳng (idempotent) bằng cách ẩn danh hoặc xóa dữ liệu hồ sơ cá nhân trong khi vẫn giữ toàn vẹn tham chiếu của các cuộc hội thoại nhóm theo quy định lưu trữ của tổ chức.

#### Scenario: Xử lý lũy đẳng webhook user.deleted từ F-Eco

- **WHEN** F-Eco gửi webhook `user.deleted` có chữ ký hợp lệ (bao gồm cả các lần gửi lại trùng lặp)
- **THEN** VietMeet thu hồi các phiên của người dùng, ẩn danh các định danh cá nhân, ghi nhật ký hành động tuân thủ và trả về `200 OK` ở cả lần gửi đầu tiên lẫn các lần gửi lại.

### Requirement: Trình kết nối webhook an toàn và thẻ liên kết chỉ đọc [Wave: Beta]

Hệ thống SHALL cho phép chủ sở hữu nhóm cấu hình webhook HTTPS đến/đi phía máy chủ với tải trọng có chữ ký và thẻ xem trước liên kết chỉ đọc mà không thực thi mã bên thứ ba tùy ý bên trong ứng dụng desktop.

#### Scenario: Đăng thông báo CI tự động qua webhook đến

- **WHEN** một hệ thống bên ngoài gửi tải trọng JSON có chữ ký tới URL webhook đến của một kênh
- **THEN** VietMeet xác thực token và hiển thị một thẻ có cấu trúc chỉ đọc trong kênh đích.

### Requirement: Nhật ký kiểm toán, chính sách lưu trữ và xuất dữ liệu tuân thủ [Wave: GA]

Hệ thống SHALL duy trì nhật ký kiểm toán quản trị chỉ ghi thêm (`GET /admin/audit-logs`) bao phủ các thay đổi chính sách, sự kiện vòng đời nhóm/kênh, ghi hình cuộc họp và việc duyệt khách ngoài, đồng thời SHALL hỗ trợ cấu hình thời hạn lưu trữ tin nhắn/tệp kèm xuất dữ liệu tuân thủ.

#### Scenario: Quản trị viên xuất nhật ký kiểm toán theo khoảng thời gian

- **WHEN** quản trị viên tổ chức truy vấn `GET /admin/audit-logs` với mốc thời gian bắt đầu và kết thúc
- **THEN** API trả về danh sách phân trang chống sửa đổi các sự kiện quản trị và bảo mật có thể xuất ra JSON/CSV.

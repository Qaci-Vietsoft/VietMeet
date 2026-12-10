## ADDED Requirements

### Requirement: Nhóm và kênh tiêu chuẩn hoặc kênh riêng tư [Wave: MVP]

Hệ thống SHALL cho phép người dùng có quyền tạo và quản lý Nhóm (`GET/POST /teams`) với vai trò `Owner` (Chủ sở hữu) và `Member` (Thành viên), và tổ chức công việc thành Kênh tiêu chuẩn (hiển thị với mọi thành viên nhóm) và Kênh riêng tư (giới hạn cho một tập con thành viên được chỉ định) (`GET/POST /teams/{id}/channels`).

#### Scenario: Thực thi quyền thành viên của kênh riêng tư

- **WHEN** một thành viên nhóm không thuộc Kênh riêng tư gửi yêu cầu `GET /channels/{id}/posts`
- **THEN** API phản hồi `403 Forbidden` và kênh đó bị ẩn khỏi thanh bên của người dùng đó.

### Requirement: Bài đăng kênh theo luồng và thông báo nổi bật [Wave: MVP]

Hệ thống SHALL tổ chức hội thoại trong kênh thành các bài đăng cấp cao nhất kèm luồng trả lời lồng nhau (`GET/POST /channels/{id}/posts`), hỗ trợ biểu ngữ Thông báo nổi bật (Announcement) có tiêu đề nổi bật và tùy chọn giới hạn quyền trả lời (chỉ người kiểm duyệt).

#### Scenario: Trả lời một thông báo trong kênh

- **WHEN** một thành viên nhóm trả lời một bài đăng trong kênh
- **THEN** câu trả lời được lồng bên dưới luồng của bài đăng gốc và thông báo cho những người tham gia luồng mà không tạo một bài đăng cấp cao mới.

### Requirement: Tab kênh, tệp và ghi chú cộng tác [Wave: MVP]

Mỗi kênh SHALL cung cấp sẵn các tab `Bài viết`, `Tệp` và `Ghi chú` (`GET/PUT /channels/{id}/notes`), kèm lịch sử phiên bản cục bộ cho ghi chú kênh và khả năng ghim các tab liên kết HTTPS bên ngoài an toàn mà không thực thi mã bên thứ ba.

#### Scenario: Chỉnh sửa ghi chú kênh kèm lịch sử phiên bản

- **WHEN** một thành viên kênh cập nhật tab `Ghi chú` của kênh
- **THEN** nội dung Markdown cập nhật được lưu lên máy chủ, đồng bộ tới các thành viên và một bản chụp phiên bản được giữ lại trong lịch sử phiên bản.

### Requirement: Kênh dùng chung liên nhóm hoặc liên tổ chức [Wave: GA]

Hệ thống SHALL hỗ trợ Kênh dùng chung (Shared channels) cho phép các thành viên được chọn từ nhóm khác hoặc tổ chức đối tác đã phê duyệt cộng tác trong một kênh duy nhất mà không cấp quyền truy cập vào toàn bộ nhóm gốc.

#### Scenario: Mời đối tác bên ngoài vào kênh dùng chung

- **WHEN** chủ sở hữu nhóm thêm một người dùng đối tác đã phê duyệt vào Kênh dùng chung
- **THEN** đối tác đó chỉ thấy Kênh dùng chung trong thanh bên Nhóm của mình và không thể truy cập các kênh anh em khác trong nhóm gốc.

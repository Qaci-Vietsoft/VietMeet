## ADDED Requirements

### Requirement: Chia sẻ tệp mức S0 (gửi tệp) và S1 (bình luận trên tệp) [Wave: MVP]

Hệ thống SHALL hỗ trợ mức chia sẻ **S0** (tải lên và gửi tệp trong trò chuyện 1:1, trò chuyện nhóm và bài đăng kênh thông qua URL ký sẵn S3/MinIO `POST /files/upload-url` và `GET /files/{id}/download-url` kèm giới hạn dung lượng/MIME cấu hình được) và mức chia sẻ **S1** (bình luận theo luồng gắn trực tiếp vào tệp chia sẻ qua `GET/POST /files/{id}/comments`).

#### Scenario: Tải tệp lên và bình luận trực tiếp trên tệp trong kênh

- **WHEN** người dùng tải một báo cáo PDF lên bài đăng kênh và một thành viên khác thêm bình luận trên tệp đó
- **THEN** tệp được lưu trong kho đối tượng, các thành viên có quyền trong kênh có thể xem trước/tải xuống, và luồng bình luận được lưu bền vững, đồng bộ trong bảng bình luận S1 của tệp đó.

### Requirement: Mục Tệp tổng hợp, xem trước và lịch sử phiên bản cục bộ [Wave: MVP]

Ứng dụng desktop SHALL cung cấp mục điều hướng `Tệp` tổng hợp các tệp chia sẻ gần đây trên khắp các hội thoại và kênh kèm tìm kiếm và lọc, xem trước trực tiếp các định dạng phổ biến (ảnh, PDF, văn bản thuần/Markdown), và lưu lịch sử phiên bản cục bộ khi một tệp cùng tên được cập nhật trong kênh.

#### Scenario: Thay thế tệp trong kênh vẫn giữ phiên bản trước

- **WHEN** một thành viên tải lên phiên bản mới của một tệp đã tồn tại trong tab `Tệp` của kênh
- **THEN** hệ thống giữ lại phiên bản trước trong lịch sử phiên bản để các thành viên có quyền có thể xem hoặc khôi phục các bản cũ hơn.

### Requirement: Chia sẻ tệp mức S3 (liên kết chia sẻ có phân quyền) [Wave: Beta]

Hệ thống SHALL hỗ trợ mức chia sẻ **S3** (`POST /files/{id}/share-links`), cho phép người dùng có quyền tạo liên kết HTTPS chia sẻ theo phạm vi thành viên tổ chức, người nhận cụ thể hoặc khách ngoài tùy chọn kèm ngày hết hạn cấu hình được, mật khẩu tùy chọn và khả năng thu hồi liên kết tức thì.

#### Scenario: Tạo liên kết chia sẻ có thời hạn

- **WHEN** người dùng tạo một liên kết S3 cho tệp trong kênh với thời hạn 7 ngày và phạm vi chỉ trong tổ chức
- **THEN** các thành viên tổ chức đã xác thực có thể truy cập tệp qua liên kết cho đến khi hết hạn, trong khi các yêu cầu chưa xác thực hoặc yêu cầu sau khi thu hồi nhận mã lỗi `403 Forbidden` hoặc `410 Gone`.

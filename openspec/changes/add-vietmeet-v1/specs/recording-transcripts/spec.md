## ADDED Requirements

### Requirement: Ghi hình cuộc họp ưu tiên cục bộ kèm biểu ngữ thông báo bắt buộc [Wave: MVP]

Ứng dụng desktop SHALL cho phép các vai trò có quyền (Host, Co-host, hoặc Presenter khi chính sách cho phép) ghi hình cuộc họp cục bộ dưới dạng tệp `.webm` hoặc `.mp4` lưu trong `FECO_APP_DATA_DIR/recordings` (hoặc thư mục người dùng chọn), và SHALL phát tín hiệu bắt đầu ghi hình để mọi người tham gia đều thấy biểu ngữ ghi hình bền vững, không thể nhầm lẫn trước khi việc ghi bắt đầu.

#### Scenario: Bắt đầu ghi hình cục bộ thông báo cho tất cả người tham gia

- **WHEN** chủ trì cuộc họp bấm "Bắt đầu ghi hình"
- **THEN** API phát sự kiện trạng thái ghi hình tới phòng, mọi người tham gia thấy biểu ngữ màu đỏ "Cuộc họp đang được ghi hình" kèm tùy chọn Rời khỏi, và ứng dụng của chủ trì ghi tệp bản ghi cục bộ cho đến khi dừng.

### Requirement: Trợ năng đọc chính tả và đọc to của hệ điều hành [Wave: Beta]

Ứng dụng desktop SHALL tích hợp với các API đọc chính tả bằng giọng nói và chuyển văn bản thành giọng nói gốc của hệ điều hành để người dùng có thể đọc nhập tin nhắn trò chuyện hoặc nghe đọc to các tin nhắn được chọn.

#### Scenario: Nghe đọc to tin nhắn trò chuyện qua TTS của hệ điều hành

- **WHEN** người dùng chọn "Đọc to" trên một tin nhắn trò chuyện
- **THEN** ứng dụng desktop gọi bộ tổng hợp giọng nói gốc của hệ điều hành để đọc nội dung tin nhắn.

### Requirement: Tùy chọn ghi hình máy chủ qua Egress cho tổ chức [Wave: GA]

Hệ thống SHALL hỗ trợ tùy chọn ghi hình phía máy chủ do quản trị viên bật qua LiveKit Egress lưu trong kho đối tượng S3/MinIO của tổ chức với quyền truy cập giới hạn cho người tham gia cuộc họp, và SHALL tự động vô hiệu hóa ghi hình phía máy chủ trong các cuộc họp E2EE.

#### Scenario: Ghi hình phía máy chủ bị chặn trong phòng E2EE

- **WHEN** chủ trì cố gắng bắt đầu ghi hình đám mây phía máy chủ trong một cuộc họp đã bật E2EE
- **THEN** hệ thống từ chối yêu cầu và hướng dẫn chủ trì sử dụng ghi hình cục bộ thay thế.

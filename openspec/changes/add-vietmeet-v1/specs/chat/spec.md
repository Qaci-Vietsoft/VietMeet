## ADDED Requirements

### Requirement: Nhắn tin 1:1 và nhóm thời gian thực có định dạng phong phú [Wave: MVP]

Hệ thống SHALL cung cấp trò chuyện 1:1 và nhóm bền vững, truyền tải theo thời gian thực qua WebSocket (`GET /ws`) và REST (`GET/POST /chats/{id}/messages`), hỗ trợ định dạng Markdown/văn bản phong phú (in đậm, in nghiêng, danh sách, đoạn mã, liên kết), `@mention`, biểu cảm emoji (`POST /messages/{id}/reactions`), trả lời trích dẫn nội tuyến và ghim tin nhắn.

#### Scenario: Gửi tin nhắn có định dạng và thả biểu cảm

- **WHEN** người dùng gửi một tin nhắn định dạng Markdown có nhắc tên `@linh` trong nhóm trò chuyện và một thành viên khác thả biểu cảm emoji
- **THEN** tin nhắn được lưu bền vững trong PostgreSQL, gửi tới tất cả người tham gia đang trực tuyến theo thời gian thực và hiển thị số lượng biểu cảm đã tổng hợp.

### Requirement: Sửa, xóa tin nhắn, bản nháp và lịch sử phiên bản cục bộ [Wave: MVP]

Hệ thống SHALL cho phép tác giả chỉnh sửa hoặc xóa mềm tin nhắn của chính mình (`PATCH/DELETE /messages/{id}`) kèm nhãn hiển thị `Đã chỉnh sửa`, SHALL lưu bền vững các bản nháp chưa gửi cục bộ trong `FECO_APP_DATA_DIR`, và SHALL ghi lại các bản chụp lịch sử phiên bản cục bộ cho tin nhắn đã sửa để người dùng có thể xem lại các bản trước khi ngoại tuyến.

#### Scenario: Chỉnh sửa tin nhắn đã gửi ghi nhận lịch sử phiên bản cục bộ

- **WHEN** người dùng chỉnh sửa một tin nhắn đã gửi trước đó
- **THEN** máy chủ cập nhật nội dung tin nhắn và đánh dấu đã chỉnh sửa cho mọi người tham gia, còn ứng dụng desktop lưu bản chụp phiên bản trước đó vào bảng lịch sử phiên bản SQLite cục bộ.

### Requirement: Hàng đợi tin nhắn ngoại tuyến và gửi lại lũy đẳng [Wave: MVP]

Ứng dụng desktop SHALL cho phép người dùng soạn và xếp hàng đợi tin nhắn trò chuyện khi ngoại tuyến kèm khóa chống trùng (idempotency key), và SHALL gửi lại các tin nhắn trong hàng đợi theo thứ tự FIFO khi có mạng trở lại mà không tạo bản trùng lặp.

#### Scenario: Gửi tin nhắn khi ngoại tuyến

- **WHEN** người dùng gửi một tin nhắn trò chuyện lúc ngoại tuyến và sau đó kết nối mạng lại
- **THEN** giao diện hiển thị tin nhắn ở trạng thái đang chờ gửi cục bộ và gửi đi đúng một lần khi có mạng trở lại nhờ khóa chống trùng do phía máy khách sinh ra.

### Requirement: Tìm kiếm toàn văn trò chuyện và kênh hỗ trợ tiếng Việt [Wave: MVP]

Hệ thống SHALL cung cấp tìm kiếm toàn văn (`GET /search`) trên trò chuyện, bài đăng kênh, danh bạ và tên tệp có hỗ trợ khớp tiếng Việt không dấu (ví dụ truy vấn `hop du an` khớp với `họp dự án`) cả khi trực tuyến qua PostgreSQL lẫn ngoại tuyến qua SQLite FTS5 cục bộ.

#### Scenario: Truy vấn tìm kiếm tiếng Việt không dấu

- **WHEN** người dùng tìm kiếm `bien ban hop` trên thanh tìm kiếm toàn cục
- **THEN** kết quả bao gồm các tin nhắn và tệp chứa `Biên bản họp` được xếp hạng theo mức độ liên quan và thời gian gần nhất, kèm bộ lọc theo người gửi, hội thoại/kênh và khoảng ngày.

### Requirement: Luồng trả lời phụ và hẹn giờ gửi tin [Wave: Beta]

Hệ thống SHALL hỗ trợ thu gọn các phản hồi trong nhóm trò chuyện đông thành bảng luồng phụ (side thread) và SHALL cho phép người dùng hẹn giờ gửi tin nhắn tại một thời điểm địa phương trong tương lai (mặc định múi giờ `Asia/Ho_Chi_Minh`).

#### Scenario: Hẹn giờ gửi tin nhắn trò chuyện vào thời điểm sau

- **WHEN** người dùng hẹn giờ gửi một tin nhắn vào `09:00` sáng hôm sau
- **THEN** máy chủ giữ tin nhắn ở trạng thái `scheduled` (tác giả có thể sửa hoặc hủy) và tự động gửi đi đúng `09:00` theo giờ địa phương.

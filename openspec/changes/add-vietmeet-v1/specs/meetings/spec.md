## ADDED Requirements

### Requirement: Cuộc họp tức thì và đặt lịch kèm liên kết tham gia chia sẻ được [Wave: MVP]

Hệ thống SHALL cho phép người dùng bắt đầu cuộc họp tức thì ("Họp ngay") hoặc lên lịch cuộc họp (`POST /meetings`), sinh mã phòng duy nhất, đường dẫn tham gia HTTPS (`https://<host>/m/{code}`) và liên kết sâu desktop (`vietmeet://join/{code}`) mở VietMeet trực tiếp tới màn hình kiểm tra trước khi vào.

#### Scenario: Tham gia cuộc họp qua liên kết sâu

- **WHEN** người dùng mở `vietmeet://join/{code}`
- **THEN** VietMeet được đưa lên tiền cảnh, lấy siêu dữ liệu phòng qua `GET /meetings/{code}` và hiển thị màn hình kiểm tra thiết bị trước khi vào.

### Requirement: Phòng chờ và các vai trò trong cuộc họp [Wave: MVP]

Hệ thống SHALL thực thi các vai trò trong cuộc họp (`Host`, `Co-host`, `Presenter`, `Attendee`) và Phòng chờ cấu hình được (`Everyone bypasses`, `Org members bypass`, `Only host bypasses`). API SHALL NOT cấp LiveKit media JWT (`POST /meetings/{code}/join`) cho tới khi người tham gia được duyệt qua phòng chờ.

#### Scenario: Người tham gia ngoài tổ chức hoặc chưa được duyệt bị giữ ở phòng chờ

- **WHEN** một người tham gia thuộc diện áp dụng chính sách phòng chờ yêu cầu vào cuộc họp
- **THEN** API đặt họ ở trạng thái `waiting` mà chưa cấp token LiveKit, thông báo cho Host/Co-host theo thời gian thực, và chỉ cấp token LiveKit sau khi `POST /meetings/{code}/lobby/{user_id}/admit` được gọi.

### Requirement: Bố cục video, giơ tay, biểu cảm trực tiếp, trò chuyện cuộc họp và điểm danh [Wave: MVP]

Trong cuộc họp, ứng dụng desktop SHALL hiển thị các luồng video từ xa qua texture `wgpu` theo bố cục `Gallery` (Lưới) và `Active Speaker / Spotlight` (Người đang nói / Ghim nổi bật) kèm ghim video và thích ứng lớp simulcast, SHALL cung cấp tính năng giơ tay (theo hàng đợi có thứ tự), biểu cảm emoji trực tiếp tạm thời, trò chuyện cuộc họp bền vững, và SHALL cho phép chủ trì xuất báo cáo điểm danh CSV (`GET /meetings/{code}/attendance`) gồm mốc thời gian vào/ra và tổng thời lượng.

#### Scenario: Xuất báo cáo điểm danh cuộc họp

- **WHEN** chủ trì cuộc họp bấm "Tải báo cáo điểm danh" trong hoặc sau cuộc họp
- **THEN** máy chủ trả về tệp CSV mã hóa UTF-8 liệt kê tên hiển thị, thời điểm vào, thời điểm rời đi và thời lượng của từng người tham gia.

### Requirement: Bình chọn, hỏi đáp kiểm duyệt, phòng thảo luận nhóm và bảng trắng [Wave: Beta]

Hệ thống SHALL cung cấp Bình chọn trong cuộc họp (`POST /meetings/{code}/polls`) với kết quả trực tiếp, Hỏi đáp có cấu trúc (`POST /meetings/{code}/qa`) với bình chọn ủng hộ và kiểm duyệt của chủ trì, Phòng thảo luận nhóm (`POST /meetings/{code}/breakouts`) cho phép chủ trì chia/phân công người tham gia vào các phòng phụ và gọi về phòng chính, cùng Bảng trắng vector cộng tác đồng bộ qua WebSocket/data channel.

#### Scenario: Chia người tham gia vào phòng thảo luận nhóm và gọi về

- **WHEN** chủ trì tạo hai phòng thảo luận nhóm, phân công người dự và bắt đầu phiên thảo luận nhóm
- **THEN** các máy khách được phân công nhận token LiveKit phòng phụ và chuyển mượt sang phòng phụ, sau đó quay về phòng chính khi chủ trì đóng phiên thảo luận nhóm.

### Requirement: Tùy chọn mã hóa đầu cuối (E2EE) cho cuộc họp [Wave: Beta]

Hệ thống SHALL cho phép chủ trì các cuộc họp riêng tư bật Mã hóa đầu cuối sử dụng LiveKit Frame Cryptor (AES-GCM) với việc phân phối khóa qua kênh đã xác thực của VietMeet, hiển thị biểu tượng ổ khóa E2EE rõ ràng và tự động vô hiệu hóa mọi xử lý truyền thông phía máy chủ (chẳng hạn ghi hình máy chủ qua Egress).

#### Scenario: Bật E2EE tự động vô hiệu hóa ghi hình phía máy chủ

- **WHEN** chủ trì tạo hoặc bắt đầu một cuộc họp có bật E2EE
- **THEN** tất cả ứng dụng desktop mã hóa đầu cuối khung truyền thông trước khi gửi tới LiveKit SFU và tính năng ghi hình máy chủ qua Egress bị chặn kèm thông báo rõ ràng.

### Requirement: Together Mode và sân khấu Webinar / Town Hall [Wave: GA]

Hệ thống SHALL hỗ trợ Together Mode (bố cục khung cảnh dùng chung ghép người tham gia) và chế độ Webinar / Town Hall với đăng ký tham dự, phòng chuẩn bị/sân khấu riêng cho người trình bày, khả năng mở rộng lượng người dự chỉ xem trên nhiều nút LiveKit SFU, và Hỏi đáp có kiểm duyệt.

#### Scenario: Vận hành Webinar với người tham dự chỉ xem

- **WHEN** chủ trì bắt đầu một cuộc họp chế độ Webinar
- **THEN** chỉ các vai trò Host và Presenter mới có thể phát luồng âm thanh/video/màn hình trong khi Attendee tham gia ở chế độ chỉ xem và tương tác qua Hỏi đáp có kiểm duyệt và biểu cảm.

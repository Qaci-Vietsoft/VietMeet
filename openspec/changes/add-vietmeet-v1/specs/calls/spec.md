## ADDED Requirements

### Requirement: Cuộc gọi thoại và video VoIP 1:1 và nhóm [Wave: MVP]

Hệ thống SHALL cho phép người dùng thực hiện cuộc gọi thoại/video VoIP 1:1 và nhóm (`POST /calls`) trực tiếp từ hội thoại, thẻ liên hệ hoặc tab Cuộc gọi, đổ chuông cho người nhận qua WebSocket và thông báo hệ điều hành kèm nút Chấp nhận (thoại/video) và Từ chối, đồng thời duy trì lịch sử cuộc gọi tìm kiếm được (gọi đi, gọi đến, cuộc gọi nhỡ) cùng danh sách Gọi nhanh (Speed Dial).

#### Scenario: Cuộc gọi 1:1 đến đổ chuông và được chấp nhận

- **WHEN** người dùng A khởi tạo cuộc gọi video tới người dùng B
- **THEN** người dùng B nhận được thông báo cuộc gọi đến kèm các nút Chấp nhận thoại, Chấp nhận video và Từ chối, và khi chấp nhận cả hai người dùng cùng vào một phòng gọi LiveKit với thời gian thiết lập truyền thông dưới một giây.

### Requirement: Giữ máy, chuyển cuộc gọi và thư thoại [Wave: Beta]

Hệ thống SHALL cho phép người dùng trong một cuộc gọi VoIP 1:1 đang diễn ra đặt cuộc gọi ở trạng thái giữ máy (hold), thực hiện chuyển cuộc gọi trực tiếp (blind) hoặc có trao đổi trước (consultative) tới thành viên khác trong tổ chức, và để lại tin nhắn thư thoại âm thanh khi người nhận không nghe máy hoặc đang ở trạng thái Không làm phiền.

#### Scenario: Để lại thư thoại khi cuộc gọi nhỡ

- **WHEN** một cuộc gọi 1:1 đổ chuông trong 30 giây mà không có người trả lời
- **THEN** người gọi được gợi ý tùy chọn ghi âm một tin nhắn thư thoại ngắn, lưu trong kho đối tượng và hiển thị trong mục Cuộc gọi → Thư thoại của người nhận.

### Requirement: Điện thoại PSTN và SIP nằm ngoài phạm vi [Wave: GA]

VietMeet SHALL NOT triển khai số điện thoại gọi vào PSTN, gọi ra mạng viễn thông hay SIP trunking trong v1 (MVP–GA); tab Cuộc gọi SHALL chỉ tập trung vào cuộc gọi VoIP trên nền IP trong VietMeet và không hiển thị bàn phím quay số PSTN.

#### Scenario: Không có bàn phím quay số PSTN trong mục Cuộc gọi

- **WHEN** người dùng mở tab Cuộc gọi trong VietMeet
- **THEN** giao diện hiển thị Gọi nhanh, Danh bạ, Lịch sử cuộc gọi và Thư thoại (Beta) mà không có bộ điều khiển quay số điện thoại PSTN.

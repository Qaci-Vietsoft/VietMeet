## ADDED Requirements

### Requirement: Chia sẻ toàn màn hình và một cửa sổ ứng dụng [Wave: MVP]

Ứng dụng desktop SHALL cho phép Host và Presenter chia sẻ toàn bộ một màn hình hiển thị hoặc một cửa sổ ứng dụng cụ thể bằng `livekit::webrtc::desktop_capturer`, hiển thị khung viền/thanh công cụ chỉ báo rõ ràng trong khi chia sẻ và nút "Dừng chia sẻ" một chạm.

#### Scenario: Chia sẻ một cửa sổ ứng dụng cụ thể

- **WHEN** người trình bày bấm "Chia sẻ màn hình" và chọn một cửa sổ ứng dụng cụ thể
- **THEN** ứng dụng phát luồng video chia sẻ màn hình độ phân giải cao vào phòng LiveKit và hiển thị thanh chỉ báo nổi "Đang chia sẻ" kèm nút Dừng.

### Requirement: Chia sẻ âm thanh hệ thống và chế độ lớp phủ Người trình bày [Wave: Beta]

Ứng dụng desktop SHALL hỗ trợ chia sẻ âm thanh hệ thống/ứng dụng cùng với hình ảnh màn hình (khi quyền hệ điều hành trên Windows và macOS hỗ trợ) và SHALL cung cấp các chế độ bố cục Người trình bày (Song song và Lớp phủ nổi bật camera).

#### Scenario: Chia sẻ bài thuyết trình kèm âm thanh hệ thống

- **WHEN** người trình bày bật "Chia sẻ âm thanh hệ thống" khi bắt đầu chia sẻ màn hình
- **THEN** người tham gia từ xa nghe được luồng âm thanh chia sẻ đồng bộ với hình ảnh màn hình.

### Requirement: Chú thích trực tiếp trên màn hình và điều khiển từ xa có xác nhận [Wave: GA]

Hệ thống SHALL cho phép người tham gia (khi người trình bày cho phép) vẽ chú thích tạm thời lên màn hình đang chia sẻ và SHALL hỗ trợ yêu cầu điều khiển từ xa có xác nhận mà người trình bày phải phê duyệt tường minh và có thể thu hồi tức thì qua phím `Esc` hoặc nút trên thanh công cụ.

#### Scenario: Thu hồi quyền điều khiển từ xa tức thì

- **WHEN** người trình bày nhấn phím `Esc` hoặc bấm "Thu hồi quyền điều khiển" trong phiên điều khiển từ xa đang diễn ra
- **THEN** mọi sự kiện nhập liệu con trỏ và bàn phím từ xa bị chấm dứt ngay lập tức trên máy của người trình bày.

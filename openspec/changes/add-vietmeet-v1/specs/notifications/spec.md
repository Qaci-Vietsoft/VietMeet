## ADDED Requirements

### Requirement: Nguồn cấp Hoạt động tập trung và bộ lọc chưa đọc [Wave: MVP]

Ứng dụng desktop SHALL cung cấp nguồn cấp `Hoạt động` (Activity) tổng hợp các lượt `@mention`, trả lời luồng, biểu cảm, cuộc gọi nhỡ, bình luận trên tệp và cảnh báo phòng chờ/cuộc họp, kèm bộ lọc nhanh (`Chưa đọc`, `@Nhắc đến`, `Cuộc gọi nhỡ`) và điều hướng một chạm tới đúng ngữ cảnh nguồn.

#### Scenario: Bấm vào mục nhắc tên trong Hoạt động mở đúng tin nhắn

- **WHEN** người dùng bấm vào một mục `@mention` trong nguồn cấp Hoạt động
- **THEN** VietMeet điều hướng thẳng tới hội thoại hoặc luồng kênh đích, cuộn tới và làm nổi bật tin nhắn được tham chiếu, đồng thời đánh dấu mục Hoạt động đó là đã đọc.

### Requirement: Thông báo hệ điều hành gốc, Không làm phiền và chuyển tiếp F-Eco [Wave: MVP]

Ứng dụng desktop SHALL hiển thị thông báo gốc của hệ điều hành (Windows/macOS/Linux) cho cuộc gọi đến, tin nhắn trực tiếp, `@mention` và cuộc họp sắp diễn ra, SHALL tắt các cửa sổ bật lên không khẩn cấp khi người dùng ở trạng thái `Do Not Disturb` hoặc trong các kênh đã tắt tiếng/giờ yên tĩnh, SHALL đưa tiêu điểm tới hội thoại hoặc cuộc họp đích qua liên kết sâu khi bấm vào, và SHALL chuyển tiếp các cảnh báo phù hợp sang kênh thông báo của F-Eco khi được cấu hình.

#### Scenario: Chặn thông báo bật lên khi đang ở chế độ Không làm phiền

- **WHEN** người dùng đang ở trạng thái `Do Not Disturb` (bao gồm cả khi đang chia sẻ màn hình trong cuộc họp) và nhận một tin nhắn trò chuyện thông thường
- **THEN** ứng dụng desktop ghi nhận huy hiệu chưa đọc trong nguồn cấp Hoạt động mà không hiển thị thông báo bật lên gây xao nhãng của hệ điều hành.

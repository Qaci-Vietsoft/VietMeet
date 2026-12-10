## ADDED Requirements

### Requirement: Liệt kê thiết bị âm thanh/video, kiểm tra trước khi vào và đổi thiết bị nóng [Wave: MVP]

Ứng dụng desktop SHALL liệt kê camera, micro và loa của hệ thống, SHALL hiển thị màn hình xem trước khi vào họp với thanh đo mức âm lượng micro trực tiếp và hình xem trước camera trước khi vào bất kỳ cuộc họp nào, và SHALL hỗ trợ đổi thiết bị ngay giữa cuộc gọi (hot-swap) mà không làm rớt kết nối WebRTC.

#### Scenario: Đổi micro trong cuộc họp đang diễn ra

- **WHEN** người tham gia cắm tai nghe USB và chọn nó trong bảng Cài đặt thiết bị trong cuộc họp
- **THEN** ứng dụng chuyển luồng âm thanh LiveKit đang phát sang micro mới mà không bị ngắt kết nối khỏi cuộc họp.

### Requirement: Lọc tiếng ồn, khử vọng âm và chỉ báo chất lượng mạng [Wave: MVP]

Ứng dụng desktop SHALL bật khử vọng âm (AEC), tự động điều chỉnh độ lợi (AGC) và lọc tiếng ồn cấu hình được (Tắt / Tự động / Cao) trên đầu vào micro, và SHALL hiển thị chỉ báo chất lượng mạng theo thời gian thực (độ trễ, tỷ lệ mất gói, tốc độ bit) đồng thời dựa vào LiveKit simulcast/dynacast để hạ chất lượng video mượt mà trước khi làm gián đoạn âm thanh.

#### Scenario: Thích ứng băng thông mượt mà khi kết nối yếu

- **WHEN** băng thông khả dụng của người tham gia giảm xuống dưới 500 kbps trong cuộc họp video
- **THEN** ứng dụng hiển thị chỉ báo mạng yếu, đăng ký các lớp simulcast thấp hơn (hoặc tạm dừng video của người không phát biểu) và giữ âm thanh giọng nói rõ ràng.

### Requirement: Phông nền ảo và làm mờ nền [Wave: Beta]

Ứng dụng desktop SHALL cung cấp tính năng làm mờ nền cục bộ trên thiết bị và phông nền ảo bằng ảnh tĩnh tùy chỉnh được xử lý trước khi mã hóa video, không gửi khung hình video lên các dịch vụ đám mây bên ngoài để tách nền.

#### Scenario: Bật làm mờ nền trên màn hình kiểm tra trước khi vào

- **WHEN** người dùng bật "Làm mờ nền" ở màn hình xem trước khi vào họp
- **THEN** bộ lọc tách nền cục bộ làm mờ phông nền trong khung xem trước và trong luồng camera phát đi trong khi giữ mức tiêu thụ CPU/GPU trong giới hạn kiểm soát.

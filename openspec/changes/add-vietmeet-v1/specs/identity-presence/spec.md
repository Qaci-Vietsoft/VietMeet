## ADDED Requirements

### Requirement: Đăng nhập một lần F-Eco, lưu thông tin xác thực hệ điều hành và đóng gói chỉ qua TUF [Wave: MVP]

Ứng dụng desktop SHALL xác thực qua Rust F-SDK (`fsdk`) bằng `FECO_LAUNCH_CODE` khi mở từ F-Launcher (hoặc OIDC PKCE loopback khi mở trực tiếp), SHALL lưu refresh token duy nhất trong OS keychain, SHALL cô lập dữ liệu cục bộ theo tài khoản trong `FECO_APP_DATA_DIR`, và SHALL không tích hợp trình tự cập nhật để mọi cài đặt, cập nhật, khôi phục và thu hồi do F-Launcher TUF quản lý.

#### Scenario: Khởi chạy từ F-Launcher bằng mã khởi chạy một lần

- **WHEN** F-Launcher khởi chạy VietMeet với các biến môi trường `FECO_LAUNCH_CODE`, `FECO_CLIENT_ID`, `FECO_ISSUER_URL`, `FECO_SERVER_URL` và `FECO_APP_DATA_DIR` được thiết lập
- **THEN** VietMeet đổi mã khởi chạy qua `POST /auth/feco/exchange`, lưu refresh token vào OS keychain, tải hồ sơ người dùng và trạng thái không gian làm việc từ `FECO_APP_DATA_DIR` và không bao giờ hỏi mật khẩu F-Eco.

#### Scenario: Không có trình tự cập nhật tích hợp trong gói phát hành

- **WHEN** VietMeet được đóng gói qua `f-app.toml` và `f-dev pack` cho Windows hoặc macOS
- **THEN** tệp nhị phân không chứa trình tự cập nhật hay điểm cuối kiểm tra cập nhật và chỉ cập nhật thông qua F-Launcher TUF.

### Requirement: Trạng thái hoạt động người dùng và dòng trạng thái tùy chỉnh [Wave: MVP]

Hệ thống SHALL duy trì và phát tán trạng thái hoạt động thời gian thực của người dùng (`Available`, `Busy`, `Do Not Disturb`, `Away`, `Offline`) qua WebSocket, SHALL tự động chuyển sang `Busy` / `In a call` trong khi đang họp hoặc gọi điện, và SHALL cho phép người dùng đặt dòng trạng thái tùy chỉnh kèm thời gian hết hạn tùy chọn.

#### Scenario: Tự động chuyển trạng thái Bận khi tham gia cuộc họp

- **WHEN** một người dùng đang ở trạng thái `Available` tham gia một cuộc họp hoặc cuộc gọi VietMeet
- **THEN** backend cập nhật trạng thái của người dùng sang `Busy` (`In a meeting`) và phát tán thay đổi tới danh bạ và thành viên nhóm đang theo dõi trong vòng 5 giây.

### Requirement: Hoạt động ngoại tuyến trên desktop và kết nối lại mượt mà [Wave: MVP]

Ứng dụng desktop SHALL vẫn khởi chạy và đọc được dữ liệu khi ngoại tuyến bằng bộ nhớ đệm SQLite cục bộ trong `FECO_APP_DATA_DIR`, SHALL hiển thị rõ trạng thái ngoại tuyến trên giao diện, và SHALL tự động đồng bộ lại trạng thái hoạt động, số chưa đọc và các hành động trong hàng đợi khi có mạng trở lại.

#### Scenario: Mở VietMeet khi không có kết nối internet

- **WHEN** người dùng đã đăng nhập trước đó mở VietMeet lúc máy mất kết nối mạng
- **THEN** ứng dụng mở ra với các hội thoại, bài đăng kênh, siêu dữ liệu tệp và bản nháp đã lưu đệm có thể đọc được, vô hiệu hóa các nút vào họp trực tiếp kèm biểu ngữ ngoại tuyến, và tự động đồng bộ trực tuyến trở lại khi có kết nối.

### Requirement: Định danh khách ngoài và ranh giới liên tổ chức [Wave: Beta]

Hệ thống SHALL hỗ trợ tài khoản khách ngoài đã xác thực hoặc xác minh qua liên kết kèm nhãn trực quan `Guest` (Khách) rõ ràng, giới hạn tầm nhìn không gian làm việc (chỉ các cuộc họp hoặc kênh được mời) và bắt buộc qua phòng chờ trừ khi chính sách tổ chức cho phép miễn.

#### Scenario: Nhãn khách ngoài và quyền truy cập giới hạn phạm vi

- **WHEN** một khách ngoài tham gia một cuộc họp hoặc kênh được mời
- **THEN** giao diện hiển thị nhãn `Guest` cạnh tên của họ và API từ chối truy cập vào mọi nhóm, danh bạ hoặc tệp nằm ngoài tài nguyên được mời tường minh.

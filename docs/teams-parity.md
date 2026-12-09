# Bảng đối chiếu tính năng: Microsoft Teams ↔ VietMeet

Quy ước mã: `C` = có sẵn ở upstream (đã kiểm chứng); `C?` = có ở upstream (chưa kiểm chứng PoC); `V` = có nền tảng, cần Việt hóa / mở rộng; `M` = xây mới; `Không` = không làm.

Đợt phát hành: `MVP` (Đợt 1), `Beta`, `GA`, hoặc `—` (không làm).

9. VietMeet ↔ Microsoft Teams

| Tab / khu vực | Tính năng ở Microsoft Teams | VietMeet | Mã | Đợt |
| --- | --- | --- | --- | --- |
| Hoạt động | Activity: thông báo @nhắc tên, trả lời, cuộc gọi nhỡ | Có; lọc chưa đọc, @nhắc tên | M | MVP |
| Chat | Chat 1:1 và nhóm | Có | M | MVP |
| Chat | Định dạng chữ, đoạn mã, liên kết, @nhắc tên | Có | M | MVP |
| Chat | Biểu cảm, trả lời trích dẫn, ghim tin | Có | M | MVP |
| Chat | Sửa, xóa tin; bản nháp | Có | M | MVP |
| Chat | Xem và soạn tin khi mất mạng | Có; tự gửi khi có mạng | M | MVP |
| Chat | Tìm kiếm tin nhắn, người, tệp | Có; gõ không dấu vẫn tìm ra | V | MVP |
| Chat | Hẹn giờ gửi tin | Có | M | Beta |
| Nhóm & Kênh | Tạo nhóm, kênh chung, kênh riêng | Có | M | MVP |
| Nhóm & Kênh | Bài đăng theo luồng, thông báo nổi bật | Có | M | MVP |
| Nhóm & Kênh | Tab Tệp, Ghi chú trong kênh | Có | M | MVP |
| Nhóm & Kênh | Kênh dùng chung với nhóm khác, tổ chức khác | Có | M | GA |
| Cuộc họp | Họp ngay, đặt lịch họp, link tham gia | Có | M | MVP |
| Cuộc họp | Gắn phòng họp vào sự kiện lịch | Gắn vào sự kiện VietCalendar, như link Google Meet | V | Beta |
| Cuộc họp | Phòng chờ, vai trò chủ trì / người trình bày / người dự | Có | M | MVP |
| Cuộc họp | Họp âm thanh, video nhiều người | Có; máy chủ đặt trong nước | C | MVP |
| Cuộc họp | Bố cục lưới, người đang nói, ghim video | Có | C | MVP |
| Cuộc họp | Giơ tay, biểu cảm, chat trong cuộc họp | Có | M | MVP |
| Cuộc họp | Báo cáo điểm danh | Có; xuất Excel/CSV | M | MVP |
| Cuộc họp | Chia sẻ màn hình, cửa sổ | Có | C | MVP |
| Cuộc họp | Chia sẻ kèm âm thanh máy tính, chế độ người trình bày | Có | C? | Beta |
| Cuộc họp | Bình chọn, hỏi đáp (Q&A) | Có | M | Beta |
| Cuộc họp | Phòng thảo luận nhóm (breakout rooms) | Có | M | Beta |
| Cuộc họp | Bảng trắng | Có | M | Beta |
| Cuộc họp | Mã hóa đầu cuối | Có, tùy chọn | C | Beta |
| Cuộc họp | Vẽ chú thích trên màn hình chia sẻ, điều khiển từ xa | Có | M | GA |
| Cuộc họp | Webinar, sự kiện toàn công ty | Có | C? | GA |
| Cuộc họp | Together mode | Không làm: ít dùng | Không | — |
| Ghi hình | Ghi hình cuộc họp, báo cho người dự | Ghi trên máy: MVP; ghi trên máy chủ: GA | V | MVP |
| Ghi hình | Phụ đề trực tiếp, bản chép lời, tóm tắt cuộc họp (Copilot) | Không làm (tính năng AI) | Không | — |
| Cuộc gọi | Gọi thoại, video 1:1 và nhóm; lịch sử cuộc gọi | Có | C | MVP |
| Cuộc gọi | Giữ máy, chuyển cuộc gọi, thư thoại | Có | M | Beta |
| Cuộc gọi | Gọi số điện thoại thường (Teams Phone, PSTN) | Không làm: cần hợp đồng nhà mạng | Không | — |
| Thiết bị | Thử mic, loa, camera trước khi vào; lọc tiếng ồn | Có | C | MVP |
| Thiết bị | Làm mờ nền, phông nền ảo | Có | C? | Beta |
| Tệp | Gửi tệp trong chat, kênh; bình luận trên tệp | Có (S0, S1) | M | MVP |
| Tệp | Xem trước tệp, lịch sử phiên bản | Có | M | MVP |
| Tệp | Chia sẻ bằng link có hạn dùng | Có (S3) | M | Beta |
| Trạng thái | Rảnh, Bận, Không làm phiền, Vắng mặt | Có; tự chuyển Bận khi đang họp | M | MVP |
| Thông báo | Thông báo trên máy, tắt tiếng kênh | Có | V | MVP |
| Ứng dụng | Kho ứng dụng, bot bên thứ ba | Không làm: không chạy mã bên thứ ba | Không | — |
| Ứng dụng | Webhook | Có | M | Beta |
| Tài khoản | Đăng nhập một lần, tự cập nhật | Đăng nhập bằng tài khoản F-Eco; cập nhật qua F-Launcher | C | MVP |
| Quản trị | Chính sách tổ chức (phòng chờ, ghi hình, dung lượng) | Có | M | MVP |
| Quản trị | Khách ngoài tổ chức | Có; khách vào họp qua trình duyệt | M | Beta |
| Quản trị | Nhật ký kiểm toán, thời hạn lưu dữ liệu | Có | M | GA |
| Ngôn ngữ | Kiểm tra chính tả | Kiểm tra chính tả tiếng Việt dùng chung VietSoft | V | MVP |
| Ngôn ngữ | Đọc chính tả, đọc to | Dùng giọng nói có sẵn của Windows, macOS | V | Beta |
| Ngôn ngữ | Dịch tin nhắn, Copilot | Không làm (tính năng AI) | Không | — |
| Di động | App Teams trên điện thoại | Để sau GA | Không | — |

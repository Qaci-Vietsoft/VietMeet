# Bảng đối chiếu tính năng: Microsoft Teams ↔ VietMeet

> **Ghi chú quyết định phạm vi (09/12/2026):** Bảng rà soát toàn bộ bộ VietSoft trước đây từng ghi *"Trình chiếu trực tuyến, Q&A, Teams/Meet: không làm (cần máy chủ và hạ tầng video)"*. Chủ dự án đã **đảo ngược quyết định đó** bằng việc mở ứng dụng **VietMeet** với hạ tầng máy chủ + LiveKit SFU tự vận hành (chi tiết tại [ADR 0001](adr/0001-vietmeet-architecture.md)).
>
> **Quy ước mã:** `C` = có sẵn ở upstream (đã kiểm chứng); `C?` = có ở upstream (chưa kiểm chứng PoC); `V` = có nền tảng, cần Việt hóa / mở rộng; `M` = xây mới; `Không` = không làm (kèm lý do).
> **Đợt phát hành:** `MVP` (Đợt 1), `Beta`, `GA`, hoặc `—` (không làm).

9. VietMeet ↔ Microsoft Teams

| Tab / khu vực | Tính năng ở Microsoft Teams | VietMeet | Mã | Đợt |
| --- | --- | --- | --- | --- |
| Hoạt động (Activity) | Nguồn cấp thông báo tập trung (@mention, trả lời, biểu cảm, cuộc gọi nhỡ) | Tab `Hoạt động` gom @mention, trả lời, cuộc gọi nhỡ, bình luận tệp; bấm mở thẳng tin nhắn. | M | MVP |
| Hoạt động (Activity) | Lọc nguồn cấp (Chưa đọc, @Nhắc đến, Trả lời, Biểu cảm) | Bộ lọc nhanh `Chưa đọc`, `@Nhắc đến`, `Cuộc gọi nhỡ` và đánh dấu đã đọc. | M | MVP |
| Trò chuyện (Chat) | Nhắn tin 1:1 và nhóm theo thời gian thực | Chat 1:1 và nhóm qua WebSocket + PostgreSQL, đồng bộ nhiều thiết bị. | M | MVP |
| Trò chuyện (Chat) | Định dạng văn bản phong phú, đoạn mã, liên kết, @mention | Soạn thảo Markdown (đậm, nghiêng, danh sách, code block, liên kết) và @mention. | M | MVP |
| Trò chuyện (Chat) | Biểu cảm (reactions), trích dẫn trả lời, ghim tin nhắn | Thả biểu cảm, trích dẫn trả lời, ghim tin nhắn quan trọng trong hội thoại. | M | MVP |
| Trò chuyện (Chat) | Sửa / xóa tin nhắn, bản nháp tự lưu | Sửa/xóa tin đã gửi (ghi nhãn "Đã chỉnh sửa"), lưu bản nháp và lịch sử phiên bản cục bộ. | M | MVP |
| Trò chuyện (Chat) | Đọc và soạn tin khi ngoại tuyến | Bộ nhớ đệm SQLite trong `FECO_APP_DATA_DIR`, xếp hàng gửi FIFO không trùng khi có mạng. | M | MVP |
| Trò chuyện (Chat) | Tìm kiếm toàn cục (tin nhắn, người, tệp) | Tìm kiếm toàn văn hỗ trợ tiếng Việt không dấu cả trực tuyến và ngoại tuyến (FTS5). | V | MVP |
| Trò chuyện (Chat) | Luồng trả lời phụ (side threads) & hẹn giờ gửi | Gom luồng trả lời phụ trong nhóm đông và hẹn giờ gửi theo múi giờ địa phương. | M | Beta |
| Nhóm & Kênh (Teams) | Tạo Nhóm (Team), Kênh tiêu chuẩn và Kênh riêng tư | Quản lý Nhóm (Chủ sở hữu/Thành viên), Kênh tiêu chuẩn và Kênh riêng tư phân quyền chặt. | M | MVP |
| Nhóm & Kênh (Teams) | Bài đăng theo luồng (threaded posts) và Thông báo (Announcements) | Bài đăng có luồng trả lời lồng nhau, biểu ngữ Thông báo nổi bật và khóa quyền trả lời. | M | MVP |
| Nhóm & Kênh (Teams) | Tab Tệp và Wiki / Ghi chú trong kênh | Tab `Bài viết`, `Tệp`, `Ghi chú` (Markdown + lịch sử phiên bản cục bộ) và ghim liên kết HTTPS. | M | MVP |
| Nhóm & Kênh (Teams) | Kênh dùng chung (Shared channels) liên nhóm / liên tổ chức | Kênh dùng chung cho đối tác/nhóm khác mà không mở quyền vào toàn bộ Nhóm gốc. | M | GA |
| Lịch & Cuộc họp | Họp ngay (Meet Now) và lên lịch cuộc họp kèm liên kết tham gia | Tạo họp tức thì hoặc đặt lịch, sinh mã phòng, link `https://.../m/{code}` và `vietmeet://join/{code}`. | M | MVP |
| Lịch & Cuộc họp | Tích hợp lịch sự kiện (như Outlook Calendar / Google Calendar) | Tab `Lịch họp` riêng ở MVP; gắn phòng VietMeet vào sự kiện **VietCalendar** qua API ở Beta. | V | Beta |
| Lịch & Cuộc họp | Phòng chờ (Lobby) và phân quyền (Host, Co-host, Presenter, Attendee) | Kiểm soát phòng chờ theo chính sách tổ chức; chỉ cấp JWT LiveKit sau khi Host duyệt vào. | M | MVP |
| Lịch & Cuộc họp | Gọi âm thanh / video nhiều người (WebRTC SFU, simulcast) | Âm thanh/video qua LiveKit SFU tự vận hành + TURN/TLS, tự động hạ lớp video khi mạng yếu. | C | MVP |
| Lịch & Cuộc họp | Bố cục video: Lưới (Gallery), Người đang nói (Speaker), Ghim (Pin) | Hiển thị video gốc qua `wgpu` trên `egui` với bố cục Lưới, Người đang nói và Ghim/Tiêu điểm. | C | MVP |
| Lịch & Cuộc họp | Giơ tay, biểu cảm trực tiếp và chat trong cuộc họp | Hàng đợi giơ tay theo thứ tự, biểu cảm nổi tạm thời và chat cuộc họp lưu lịch sử. | M | MVP |
| Lịch & Cuộc họp | Báo cáo điểm danh (Attendance report) | Xuất CSV danh sách người tham gia, giờ vào/ra và tổng thời lượng họp. | M | MVP |
| Lịch & Cuộc họp | Chia sẻ màn hình / cửa sổ ứng dụng | Chia sẻ toàn màn hình hoặc một cửa sổ qua `livekit::webrtc::desktop_capturer`. | C | MVP |
| Lịch & Cuộc họp | Chia sẻ âm thanh hệ thống & chế độ Người thuyết trình (Presenter modes) | Kèm âm thanh hệ thống (Windows/macOS) và bố cục Song song / Nổi trước nội dung. | C? | Beta |
| Lịch & Cuộc họp | Chú thích trực tiếp trên màn hình & điều khiển từ xa (Remote control) | Vẽ chú thích trên màn hình chia sẻ và xin quyền điều khiển có nút thu hồi tức thì (`Esc`). | M | GA |
| Lịch & Cuộc họp | Khảo sát nhanh (Polls) và Hỏi & Đáp (Q&A) có kiểm duyệt | Tạo bình chọn trực tiếp và bảng Q&A có bình chọn câu hỏi, ghim và kiểm duyệt của Host. | M | Beta |
| Lịch & Cuộc họp | Phòng thảo luận nhóm (Breakout rooms) | Chia phòng con tự động/thủ công, gửi thông báo chung và gọi tất cả quay lại phòng chính. | M | Beta |
| Lịch & Cuộc họp | Bảng trắng cộng tác (Whiteboard) | Bảng trắng vector thời gian thực (vẽ, ghi chú dính, hình khối) đồng bộ qua WebSocket. | M | Beta |
| Lịch & Cuộc họp | Mã hóa đầu cuối (E2EE) cho cuộc họp riêng tư | Tùy chọn E2EE bằng LiveKit Frame Cryptor (AES-GCM); tự tắt ghi hình phía máy chủ khi bật. | C | Beta |
| Lịch & Cuộc họp | Chế độ Cùng nhau (Together Mode) | Ghép chân dung người tham dự vào khung cảnh chung (cần kiểm chứng mô hình tách nền cục bộ). | C? | GA |
| Lịch & Cuộc họp | Hội thảo trực tuyến (Webinars) & Sự kiện toàn công ty (Town Halls) | Chế độ Webinar có đăng ký, phòng chờ diễn giả, khán giả chỉ xem và SFU đa nút qua Redis. | C? | GA |
| Ghi hình & Chép lời | Ghi hình cuộc họp (Recording) kèm thông báo đồng ý | Ghi hình cục bộ `.webm`/`.mp4` kèm biểu ngữ báo đỏ bắt buộc (MVP); ghi máy chủ Egress ở GA. | V | MVP |
| Ghi hình & Chép lời | Phụ đề trực tiếp (Live captions) & bản chép lời (Transcription) | Chạy qua **AI plug-in** (Whisper cục bộ, API key riêng hoặc MCP), lưu bản chép lời cục bộ. | M | Beta |
| Ghi hình & Chép lời | Tóm tắt cuộc họp tự động (Intelligent Recap / Copilot) | Tóm tắt biên bản và đầu việc qua **AI plug-in** do người dùng chọn; không gắn tài khoản AI hãng. | M | Beta |
| Cuộc gọi (Calls) | Gọi thoại / video 1:1 và nhóm (VoIP), lịch sử cuộc gọi, gọi nhanh | Gọi VoIP trực tiếp từ chat hoặc tab `Cuộc gọi`, nhật ký cuộc gọi và danh sách Gọi nhanh. | C | MVP |
| Cuộc gọi (Calls) | Giữ máy (Hold), chuyển cuộc gọi (Transfer) và thư thoại (Voicemail) | Giữ/chuyển cuộc gọi nội bộ và ghi âm thư thoại khi người nhận bận hoặc không nghe máy. | M | Beta |
| Cuộc gọi (Calls) | Tổng đài điện thoại PSTN / số quay số vào / SIP trunk (Teams Phone) | Không làm: đòi hỏi hợp đồng nhà mạng viễn thông, đầu số và giấy phép hạ tầng thoại. | Không | — |
| Thiết bị & Âm thanh | Kiểm tra camera/mic trước khi vào họp, đổi thiết bị nóng, lọc ồn AEC/NS | Màn hình kiểm tra trước khi vào, đổi mic/loa/cam không rớt cuộc gọi, lọc ồn và chỉ báo mạng. | C | MVP |
| Thiết bị & Âm thanh | Làm mờ nền & phông nền ảo (Virtual background) | Tách nền và làm mờ cục bộ trên máy, không gửi khung hình camera lên đám mây ngoài. | C? | Beta |
| Tệp (Files) | Gửi tệp trong chat/kênh (S0) và bình luận trực tiếp trên tệp (S1) | Tải lên/gửi tệp qua S3/MinIO (S0), bình luận theo luồng gắn vào tệp (S1) và tab `Tệp` tổng hợp. | M | MVP |
| Tệp (Files) | Xem trước tệp và lịch sử phiên bản cục bộ | Xem trước ảnh/PDF/Markdown; giữ lịch sử phiên bản khi cập nhật tệp cùng tên trong kênh. | M | MVP |
| Tệp (Files) | Chia sẻ bằng liên kết có phân quyền và thời hạn (S3) | Tạo liên kết chia sẻ nội bộ hoặc khách ngoài kèm hạn dùng, mật khẩu tùy chọn và thu hồi tức thì. | M | Beta |
| Trạng thái & Thông báo | Trạng thái hoạt động (Rảnh, Bận, Không làm phiền, Vắng mặt) & dòng trạng thái | Tự động chuyển `Bận` khi họp/gọi, đặt dòng trạng thái có hạn và đồng bộ thời gian thực. | M | MVP |
| Trạng thái & Thông báo | Thông báo hệ điều hành, chế độ Không làm phiền, tắt tiếng theo kênh | Thông báo gốc Windows/macOS/Linux (bấm mở đúng ngữ cảnh), tắt tiếng kênh và chuyển tiếp F-Eco. | V | MVP |
| Ứng dụng & Tiện ích | Kho ứng dụng / bot bên thứ ba chạy mã (Teams Apps & Add-ins) | Không chạy mã bên thứ ba ở MVP (quy tắc VietSoft); chỉ hỗ trợ webhook ký số & thẻ liên kết ở Beta. | Không | — |
| Ứng dụng & Tiện ích | Webhook đến/đi và kết nối MCP an toàn | Hỗ trợ webhook HTTPS có chữ ký cho kênh và kết nối công cụ qua chuẩn MCP ở Beta. | M | Beta |
| Cài đặt & Đóng gói | Đăng nhập một lần (SSO), lưu phiên an toàn, cập nhật tự động | Đăng nhập F-Eco qua F-SDK (`FECO_LAUNCH_CODE`/PKCE), OS keychain, cập nhật duy nhất qua F-Launcher TUF. | C | MVP |
| Quản trị & Bảo mật | Chính sách tổ chức (phòng chờ, ghi hình, dung lượng), webhook tuân thủ | Cấu hình chính sách workspace và xử lý webhook F-Eco (`consent.revoked`, `user.deleted`) idempotent. | M | MVP |
| Quản trị & Bảo mật | Truy cập khách ngoài (Guests / External access) | Tài khoản khách gắn nhãn `Khách`, giới hạn đúng cuộc họp/kênh được mời, vào qua phòng chờ + bản web nhẹ. | M | Beta |
| Quản trị & Bảo mật | Nhật ký kiểm toán (Audit logs) và chính sách lưu trữ dữ liệu | Nhật ký kiểm toán chỉ ghi thêm, cấu hình thời hạn lưu trữ và xuất dữ liệu tuân thủ. | M | GA |
| AI & Ngôn ngữ Việt | Kiểm tra chính tả tiếng Việt khi soạn tin nhắn / ghi chú | Tích hợp công cụ kiểm tra chính tả tiếng Việt dùng chung toàn bộ VietSoft, chạy cục bộ. | V | MVP |
| AI & Ngôn ngữ Việt | Đọc chính tả (Dictation) và đọc to tin nhắn (Read-aloud) | Dùng API giọng nói có sẵn của hệ điều hành (Windows/macOS), không phụ thuộc khóa AI ngoài. | V | Beta |
| AI & Ngôn ngữ Việt | Dịch tin nhắn trực tiếp (Inline message translation) | Dịch tin nhắn theo yêu cầu qua **AI plug-in** (mô hình cục bộ, API key riêng hoặc MCP). | M | Beta |
| AI & Ngôn ngữ Việt | Trợ lý Copilot tích hợp sẵn / đăng nhập tài khoản AI độc quyền | Không làm: vi phạm nguyên tắc VietSoft (AI chỉ dạng plug-in, không "Sign in with Claude/Copilot"). | Không | — |
| Di động (Mobile) | Ứng dụng di động iOS / Android (Microsoft Teams Mobile) | Không làm trong v1 desktop-first (Windows/macOS, Linux phụ); xem xét app Flutter sau GA theo F-Launcher. | Không | — |

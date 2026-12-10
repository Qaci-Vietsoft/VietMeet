# Change: Bổ sung đặc tả sản phẩm VietMeet v1 (tương đương Microsoft Teams trên máy tính)

## Thông tin quy trình

- **Ứng dụng:** VietMeet (hệ sinh thái VietSoft / F-Eco)
- **VS-FEAT-01:** Tab `VietMeet` trong `01-doi-chieu-menu-microsoft-google.xlsx` hiện chưa có dòng (0 dòng); danh sách tính năng đầy đủ được theo dõi tại `Vietsoft_WBS_Timeline.xlsx`, sheet `Chi tiết tính năng`, dòng 310–355 (`MET-01.1`–`MET-12.3`) và bảng đối chiếu [docs/teams-parity.md](../../../docs/teams-parity.md). Change này cũng ghi nhận quyết định ngày 09/12/2026 đảo ngược mục loại trừ họp trực tuyến tại tab `Ý xuyên suốt`, dòng 13 của VS-FEAT-01.
- **Mã nhóm việc WBS:** `9` (`9.1`–`9.14`, sheet `WBS & Gantt`, dòng 133–147; mốc phát hành mục tiêu **M3 — 15/01/2027**).
- **ADR liên quan:** [docs/adr/0001-vietmeet-architecture.md](../../../docs/adr/0001-vietmeet-architecture.md)

## Why

Bộ ứng dụng văn phòng VietSoft (hệ sinh thái F-Eco) cần một ứng dụng họp trực tuyến và cộng tác nhóm gốc trên máy tính (**VietMeet**), đóng vai trò tương đương 1:1 với **Microsoft Teams**. Ngày 09/12/2026, chủ dự án đã đảo ngược quyết định phạm vi trước đó (vốn loại trừ họp trực tuyến và hạ tầng video), phê duyệt xây dựng VietMeet để người dùng giao tiếp qua trò chuyện, nhóm/kênh, cuộc họp âm thanh/video, cuộc gọi và chia sẻ tệp — đồng thời tích hợp gắn phòng họp VietMeet trực tiếp vào sự kiện của **VietCalendar**.

## What Changes

Đặc tả này định nghĩa toàn bộ sản phẩm mục tiêu v1 qua 12 nhóm capability, chia theo các đợt **PoC → MVP (Đợt 1) → Beta → GA**, tuân thủ các quy tắc của VietSoft và F-Eco:

- **Ứng dụng desktop gốc & tích hợp F-Eco:** Ứng dụng desktop Rust + `egui`/`eframe` (`wgpu`) cho Windows và macOS (Linux hỗ trợ bổ sung), đăng nhập một lần F-SDK (launch code + PKCE dự phòng), lưu token trong OS keychain, bộ nhớ đệm ngoại tuyến và lịch sử phiên bản cục bộ trong `FECO_APP_DATA_DIR`, cập nhật duy nhất qua F-Launcher TUF.
- **Nhắn tin & cộng tác có cấu trúc:** Trò chuyện 1:1 và nhóm với định dạng văn bản phong phú, biểu cảm, trả lời/luồng, tìm kiếm toàn văn tiếng Việt không dấu và hàng đợi gửi ngoại tuyến; Nhóm & Kênh với bài đăng theo luồng, thông báo nổi bật, tab, tệp và ghi chú kênh.
- **Cuộc họp & cuộc gọi âm thanh/video thời gian thực:** LiveKit SFU tự vận hành đặt trong nước kèm TURN/TLS, họp ngay và họp đặt lịch, liên kết sâu `vietmeet://join/{code}`, phòng chờ, vai trò chủ trì/người trình bày/người dự, bố cục lưới/người đang nói/Together Mode, chia sẻ màn hình/cửa sổ, giơ tay, biểu cảm trực tiếp, trò chuyện trong cuộc họp, bình chọn, hỏi đáp (Q&A), phòng thảo luận nhóm (breakout rooms), bảng trắng, báo cáo điểm danh, tùy chọn E2EE, và cuộc gọi VoIP 1:1/nhóm (không gồm điện thoại PSTN).
- **Ghi hình & trợ năng:** Ghi hình cục bộ ưu tiên trên máy kèm biểu ngữ thông báo bắt buộc (tùy chọn ghi trên máy chủ qua Egress ở GA); đọc chính tả và đọc to bằng giọng nói hệ điều hành ở Beta.
- **Tệp, thông báo, VietCalendar & quản trị:** Chia sẻ tệp mức S0/S1 ở MVP và liên kết chia sẻ S3 ở Beta; nguồn cấp Hoạt động, thông báo hệ điều hành và chuyển tiếp F-Eco; API tạo phòng họp cho VietCalendar (tôn trọng pairwise `sub` của F-Eco); chính sách quản trị tổ chức, kiểm soát truy cập khách ngoài, nhật ký kiểm toán, webhook vòng đời F-Eco (`consent.revoked`, `user.deleted`), và không chạy mã bên thứ ba trong MVP.

## Phần không làm

- **Tính năng AI:** Không làm phụ đề trực tiếp, chép lời, tóm tắt cuộc họp, dịch tin nhắn, Copilot, plug-in AI, `vs-ai-client` hay cổng MCP AI (quyết định chủ dự án ngày 09/12/2026).
- **Điện thoại truyền thống (PSTN / SIP):** Không hỗ trợ số điện thoại gọi vào, gọi ra mạng viễn thông hay SIP trunking trong v1.
- **Mã bên thứ ba trong ứng dụng desktop:** Không làm kho ứng dụng, bot bên thứ ba hoặc nạp/chạy mã thực thi bên thứ ba trong MVP.
- **Ứng dụng di động gốc:** Không nằm trong phạm vi MVP–GA (chỉ đánh giá/xem xét sau GA).
- **Mã nguồn triển khai:** Change này chỉ dừng ở đặc tả OpenSpec, ADR và bảng đối chiếu; chưa khởi tạo mã nguồn hay hạ tầng.

## Capabilities

- **Added:**
  - `identity-presence`
  - `chat`
  - `teams-channels`
  - `meetings`
  - `calls`
  - `media-devices`
  - `screen-share`
  - `recording-transcripts`
  - `files`
  - `notifications`
  - `calendar-integration`
  - `admin-policies`

## Impact

- `docs/adr/0001-vietmeet-architecture.md`: Quyết định kiến trúc (ADR) ghi nhận ngăn xếp desktop, LiveKit SFU, backend Rust Axum, API phòng họp VietCalendar, đóng gói F-Eco, quy mô hạ tầng và tiêu chí kết thúc PoC.
- `docs/teams-parity.md`: Bảng đối chiếu tính năng tiếng Việt Microsoft Teams ↔ VietMeet (`9. VietMeet ↔ Microsoft Teams`).
- Không gian triển khai tương lai (chưa tạo trong change chỉ đặc tả này): `Cargo.toml`, `apps/desktop`, `apps/api-rs`, `crates/vietmeet-core`, `crates/vietmeet-client`, `integrations/f-eco/f-app.toml`, `infra/docker-compose.yml`.

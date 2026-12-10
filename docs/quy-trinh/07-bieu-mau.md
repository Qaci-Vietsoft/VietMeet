# 07 · Biểu mẫu theo dõi: WBS, Daily report, Tracking, Kiểm thử, Lỗi

Cả nhóm dùng chung một file bảng tính (Excel hoặc Google Sheets): `…_BieuMau_vietsoft-wbs-daily-tracking_v0.1.xlsx`. Đơn vị theo dõi là change.

| Sheet | Ai ghi | Khi nào | Ghi gì | Dùng ở bước |
|---|---|---|---|---|
| WBS | PM, PIC | Thứ Hai; khi mở change mới | Mỗi change một dòng: app, dòng VS-FEAT-01, mã nhóm việc, tên change, người duyệt spec, effort, hạn, mốc, bản tuần | 1 |
| Daily | PIC | Cuối mỗi ngày | Mỗi change đang làm một dòng: bước hôm nay, số việc xong trên tổng số trong `tasks.md`, đã làm gì, vướng mắc, cần ai hỗ trợ, kế hoạch mai | 3 |
| Tracking change | PIC | Khi change qua một bước | Ngày propose, ngày duyệt spec (G1), người duyệt, ngày bắt đầu code, ngày mở review, ngày merge, ngày archive, bản tuần, link PR | 2, 4, 5 |
| Tracking bản phát hành | PIC, người rà soát, PM | Thứ Tư, Năm, Sáu | Mỗi app mỗi tuần một dòng: 9 tiêu chí Definition of Done, ngày nộp repo (G2), kết quả rà soát (G3), ngày deploy (G4), kết quả kiểm sau deploy | 6, 7, 8 |
| Kiểm thử | PIC (chép từ `test-report.md` của agent kiểm thử), người duyệt chéo | Sau mỗi lượt kiểm thử; trước khi nộp | Mỗi scenario hoặc mỗi mục kiểm một dòng: change, requirement, scenario, loại (Tự động (CI), Agent, Người), tầng kiểm thử, tên test, kết quả, người hoặc agent kiểm, bằng chứng, mã lỗi | 3, 4, 6 |
| Lỗi | Người tìm ra lỗi | Khi tìm thấy lỗi | Mô tả, bước tái hiện, mức, tìm ở tầng nào, change sửa lỗi, trạng thái, đã có test tái hiện chưa | 4, 6, 7, 8 |
| Tổng quan | Tự tính | Xem hằng ngày | Số change theo trạng thái của từng app, change trễ hạn, cảnh báo, ai chưa báo cáo hôm nay, thước đo | Họp 9:00, báo cáo tuần |
| Danh mục | PM | Khi đổi app, PIC, mốc | Danh sách cho các ô chọn | |

## Quy ước khi ghi
- Cột tiêu đề xanh đậm: nhập tay. Cột tiêu đề xanh nhạt, ô nền xám: tự tính, không nhập.
- Dòng nền cam nhạt là ví dụ; xóa trước khi dùng.
- Tên change nhập một lần ở sheet WBS; các sheet khác chọn từ danh sách đó.
- Bản tuần ghi dạng `W51`, giống nhau ở WBS, Tracking change và Tracking bản phát hành.
- "Việc xong / Tổng việc" ở Daily: đếm số ô đã đánh dấu và tổng số ô trong `tasks.md` của change.

## File tự tính
- Trạng thái change, suy từ các ngày đã ghi: Chưa bắt đầu → Chờ duyệt spec → Spec đã duyệt → Đang code → Chờ review → Đã merge → Đã archive.
- Tiến độ từng change, lấy từ sheet Daily.
- Cảnh báo: spec chờ duyệt quá 1 ngày làm việc; code khi spec chưa duyệt; đã merge khi còn kiểm thử chưa đạt; change mở quá 5 ngày làm việc; đã merge mà chưa archive.
- Change trễ hạn so với kế hoạch; số change của bản tuần chưa archive.
- Số mục kiểm thử đạt trên tổng số và số lỗi đang mở của từng change; số lỗi mức Chặn, Cao đang mở của từng app.
- Bảng "hôm nay ai đã báo cáo" và các thước đo.

## Thước đo
- Số app lũy kế trên Viet Dragon AI so với mốc.
- Số change đã archive mỗi tuần theo app; số change đang mở quá 5 ngày làm việc.
- Thời gian chờ duyệt spec ở G1 (mục tiêu: trong 1 ngày làm việc).
- Tỷ lệ scenario có test và đạt; tỷ lệ PR có CI xanh ngay lần đầu.
- Số lỗi mức Chặn, Cao đang mở; số lỗi lọt tới rà soát bảo mật hoặc sau deploy.
- Tỷ lệ bản phát hành qua rà soát bảo mật không còn lỗi mức cao: 100%.

## Quan hệ với WBS v3.0
Bộ biểu mẫu thay sheet Nhật ký trong file WBS v3.0 kể từ ngày áp dụng quy trình. WBS v3.0 vẫn là kế hoạch mức nhóm việc và mốc; mỗi nhóm việc được chia thành các change, ghi mã nhóm việc ở sheet WBS của biểu mẫu để đối chiếu.

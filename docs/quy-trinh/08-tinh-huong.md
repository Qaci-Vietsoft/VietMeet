# 08 · Tình huống thường gặp và quản lý thay đổi

| Tình huống | Cách xử lý | Người quyết định | Ghi ở đâu |
|---|---|---|---|
| Đang code thì thấy spec sai hoặc thiếu, ý định không đổi | Sửa tài liệu của change (update) rồi sửa code; sửa lớn về hành vi thì báo người đã duyệt | PIC; người duyệt G1 | Thư mục change |
| Việc phình to, hoặc ý định đã khác | Kết thúc change ở phần đã xong, mở change mới | PIC, PM | Change mới, sheet WBS |
| Sửa lỗi nhỏ, không đổi hành vi | Change chỉ cần proposal và tasks; khai `skip_specs: true` | PIC | Thư mục change |
| Đổi hành vi của tính năng đã phát hành | Mở change có mục MODIFIED hoặc REMOVED Requirements; đi lại G1 | Tech Lead; PO nếu ảnh hưởng người dùng | Delta spec |
| Thêm, bỏ hoặc đổi đợt của một dòng tính năng | BA sửa sheet, ghi lý do; PM cập nhật WBS; sau đó mới propose | PO | Sheet VS-FEAT-01 |
| Cần phương án kiến trúc khác khung chung | Lập hoặc sửa ADR trước; cập nhật context trong `config.yaml` | PO và Tech Lead | ADR, `config.yaml` |
| Hai change cùng sửa một requirement | Khi archive giữ phiên bản đúng với hành vi thật của code | PIC, Tech Lead | `openspec/specs/` |
| Spec chờ duyệt quá 1 ngày | Nêu ở họp nhanh 9:00 | PM | Sheet Tracking change tự cảnh báo |
| Change không kịp bản trong tuần | Chuyển sang bản tuần sau; không kéo dài sprint; ưu tiên cắt phạm vi | PM | Sheet WBS (cột Bản tuần) |
| Agent kiểm thử, CI hoặc kiểm thử bản phát hành tìm ra lỗi | Ghi sheet Lỗi; agent đề nghị mức, người xác nhận. Chặn, Cao: sửa trước khi merge hoặc nộp bản, kèm test tái hiện; agent kiểm thử chạy lại đạt, người xác nhận rồi mới đóng | PIC, người duyệt chéo; PM với mức Trung bình | Sheet Lỗi, sheet Kiểm thử |
| Agent viết code muốn sửa một test theo scenario | Không sửa. Test sai so với spec: PIC giao agent kiểm thử sửa. Spec sai: sửa spec qua change trước | PIC | `test-report.md` |
| Test lúc đạt lúc không | Ghi thành lỗi và sửa; không tắt test, không chạy lại cho tới khi đạt | PIC | Sheet Lỗi |
| Rà soát bảo mật trả lỗi | Mở change sửa lỗi; không đạt thì nộp lại thứ Năm tuần sau | Người rà soát, PIC | Tracking bản phát hành |
| Đổi danh mục app, số app cam kết hoặc ngày của mốc M1–M4 | Lập phiếu yêu cầu thay đổi theo QACI-PLC (Biểu mẫu 06) | Lãnh đạo Viện | Phiếu yêu cầu thay đổi |
| Vấn đề chặn tiến độ, phụ thuộc đội khác | Báo PM mở issue có người xử lý và hạn | PM | Issue log |

## Khi nào sửa change đang làm, khi nào mở change mới
- Sửa change đang làm: ý định vẫn như cũ, chỉ hiểu rõ hơn cách làm hoặc chi tiết hành vi.
- Mở change mới: ý định đã đổi; phạm vi phình to; hoặc phần ban đầu có thể coi là "xong" mà không cần phần mới.

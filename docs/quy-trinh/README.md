# Knowledge base: Quy trình phát triển phần mềm VietSoft

Quy trình theo Spec-Driven Development (SDD) với OpenSpec. Nguồn: tài liệu ECO-QT-01 v1.3 (10/12/2026), PM Bình Trần Đức.
Dành cho: 8 PIC app, Tech Lead, BA, người duyệt chéo, và trợ lý AI (Claude Code) làm việc trong repo của app.

## Ba ý chính
1. Viết spec trước, có người duyệt rồi mới để AI viết code. Kiểm thử tự động: test viết từ spec, một agent kiểm thử độc lập chạy trên bản build, người duyệt báo cáo trước khi merge.
2. Mỗi việc là một change nhỏ: một ý định, một người phụ trách, xong trong 2–3 ngày.
3. Mỗi tuần app ra một bản: thứ Tư nộp repo, thứ Năm rà soát bảo mật, thứ Sáu lên Viet Dragon AI.

## Đọc file nào
| Bạn cần | Đọc |
|---|---|
| Hiểu toàn cảnh trong 5 phút | `01-tong-quan.md` |
| Cài và dùng OpenSpec, tra lệnh | `02-openspec.md` |
| Làm một change từ đầu đến cuối | `03-vong-doi-change.md` |
| Viết hoặc duyệt spec | `04-viet-spec.md` |
| Quy ước nhánh, PR, CI | `05-git-pr-ci.md` |
| Nộp bản tuần, tiêu chí "xong", nhịp tuần, mốc | `06-phat-hanh-tuan-va-dod.md` |
| Kiểm thử tự động, agent kiểm thử, quản lý lỗi | `11-kiem-thu-va-xac-minh.md` |
| Prompt mẫu cho agent kiểm thử | `mau/agent-kiem-thu.md` |
| Ghi WBS, Daily, Tracking, Kiểm thử, Lỗi | `07-bieu-mau.md` |
| Gặp tình huống ngoài kế hoạch | `08-tinh-huong.md` |
| Ai làm gì, hỏi ai | `09-vai-tro.md` |
| Điểm chưa chốt, lộ trình áp dụng | `10-lo-trinh-va-diem-cho-chot.md` |
| Mẫu `config.yaml`, mẫu đoạn `CLAUDE.md` cho repo | `mau/` |

## Dùng với Claude Code
1. Chép thư mục này vào repo của app, ví dụ `docs/quy-trinh/`.
2. Chép nội dung `mau/CLAUDE-snippet.md` vào `CLAUDE.md` ở gốc repo. Từ đó Claude Code tự làm theo quy trình và tra thư mục này khi cần.
3. Hỏi trực tiếp, ví dụ: "theo quy trình VietSoft, tôi vừa code xong change add-insert-table thì làm gì tiếp?".

## Tài liệu đi kèm (cùng gói)
- Tài liệu quy trình đầy đủ: `…_DeXuat_quy-trinh-phat-trien-phan-mem-vietsoft_v1.3.docx`
- Bản tóm tắt cho PIC: `…_DeXuat_quy-trinh-vietsoft-ban-tom-tat_v0.1.docx`
- Slide hướng dẫn: `…_Slide_quy-trinh-vietsoft-sdd-openspec_v0.1.pptx`
- Bộ biểu mẫu WBS · Daily · Tracking: `…_BieuMau_vietsoft-wbs-daily-tracking_v0.1.xlsx`

## Cách đọc nhãn
- **Đã chốt**: theo đề xuất Viet Dragon AI 2027 đã được lãnh đạo duyệt, hoặc PM đã chốt.
- **OpenSpec**: cách dùng theo tài liệu chính thức của OpenSpec (github.com/Fission-AI/OpenSpec, openspec.dev; đọc 10/12/2026).
- **Đề xuất**: quy ước PM bổ sung cho VietSoft; có thể được điều chỉnh sau giai đoạn thí điểm.

Khi KB này khác tài liệu ECO-QT-01 bản mới nhất thì theo ECO-QT-01. Góp ý sửa: báo PM.

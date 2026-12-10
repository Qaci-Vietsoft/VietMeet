# 01 · Tổng quan quy trình

## Spec-Driven Development là gì
Người và AI thống nhất phần mềm phải làm gì bằng một bản đặc tả (spec) viết ra, trước khi viết code. Spec là nguồn sự thật: code, test và tài liệu sinh ra từ spec và được kiểm lại theo spec. Spec nằm trong repo cùng code.

## Phạm vi
- 8 app: VietWord, VietCell, VietSlide, VietPDF, VietBrowser, VietMail, VietCalendar (gồm phần VietMeet), VietNotion; và các khối dùng chung (thư viện AI vs-ai-client, cổng MCP).
- Áp dụng cho đợt MVP; đợt Beta và GA đi lại cùng quy trình.

## Hai vòng
**Vòng trong: một change** (lặp nhiều lần trong tuần)

| Bước | Việc | Điểm dừng |
|---|---|---|
| 1 | Chọn việc, explore | |
| 2 | Propose: viết spec | **G1 · Duyệt spec** |
| 3 | Apply: code theo spec | |
| 4 | Verify, review, merge | PR được duyệt |
| 5 | Archive | Spec của app đã cập nhật |

**Vòng ngoài: bản phát hành hằng tuần của app**

| Bước | Việc | Cổng |
|---|---|---|
| 6 | Gom change đã xong, tự kiểm Definition of Done | **G2 · Nộp repo** (thứ Tư) |
| 7 | Rà soát bảo mật | **G3 · Không lỗi mức cao** (thứ Năm) |
| 8 | Deploy, demo | **G4 · App trên market** (thứ Sáu) |

## Cổng
| Cổng | Điều kiện | Người duyệt | Khi nào |
|---|---|---|---|
| G1 mức app | Bảng tính năng VS-FEAT-01 của app đủ mã và đợt; phạm vi MVP được chấp nhận | PM | Thứ Hai |
| G1 mức change | proposal và delta spec được duyệt; `openspec validate <tên> --strict` đạt | Tech Lead hoặc người duyệt chéo | Trong 1 ngày làm việc |
| G2 | Đạt Definition of Done; repo nộp đủ | PIC tự kiểm, PM xác nhận | Thứ Tư |
| G3 | Rà soát bảo mật không còn lỗi mức cao | Người rà soát bảo mật | Thứ Năm |
| G4 | App cài được từ Viet Dragon AI; có demo và release notes | Team Casan deploy, PM ghi nhận | Thứ Sáu |

G1 mức app, G2, G3, G4: đã chốt. G1 mức change: đề xuất.

## Nguyên tắc
1. Đặc tả trước, code sau: không chạy apply khi delta spec chưa được duyệt.
2. Người quyết định và duyệt; AI soạn và làm. PIC chịu trách nhiệm về mọi thứ AI sinh ra.
3. Spec là nguồn sự thật, nằm trong repo. Code khác spec thì sửa code, hoặc sửa spec qua một change.
4. Mỗi change một ý định, một người phụ trách.
5. Kiểm thử tự động, agent kiểm thử độc lập: mỗi scenario có test tự động do agent kiểm thử viết từ spec trước khi cài đặt; agent kiểm thử chạy trên bản build và lập báo cáo có bằng chứng; người duyệt báo cáo (xem `11-kiem-thu-va-xac-minh.md`).
6. Cắt phạm vi thay vì lùi ngày: change chưa xong chuyển bản tuần sau.
7. Không đạt Definition of Done thì không nộp.
8. Mọi bản phát hành đều được rà soát bảo mật.
9. Dữ liệu ở lại trên máy người dùng; chỉ gọi AI đám mây khi dữ liệu đã qua Shield AI.
10. Quyết định kiến trúc phải ghi lại: trong phạm vi một change ghi ở `design.md`; chung nhiều app ghi thành ADR.

## Quan hệ với sheet VS-FEAT-01
Sheet VS-FEAT-01 vẫn là danh mục tính năng và phạm vi (làm những gì, mã C / C? / V / M / Không, đợt MVP / Beta / GA). Hành vi chi tiết của từng tính năng viết thành spec OpenSpec trong repo. Tính năng mã "Không" thì không viết spec.

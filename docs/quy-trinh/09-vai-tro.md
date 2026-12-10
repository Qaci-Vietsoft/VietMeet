# 09 · Vai trò và người liên hệ

| Vai trò | Ai | Trách nhiệm trong quy trình |
|---|---|---|
| Lãnh đạo Viện | Ban Giám đốc Viện QACI | Duyệt phạm vi; xem xét tại M0, M1, M3, M4; quyết định khi đổi mốc cam kết |
| PM | Bình Trần Đức | Kế hoạch, WBS, theo dõi change theo tuần, duyệt phạm vi ở G1, báo cáo, issue và rủi ro |
| PO (chủ sản phẩm) | [cần bổ sung] | Chốt danh mục app, thứ tự ưu tiên, phạm vi từng đợt; trả lời câu hỏi nghiệp vụ khi PIC viết spec |
| Tech Lead | [cần bổ sung] | Soạn `config.yaml` mẫu, ADR; duyệt delta spec và `design.md` của change (G1); review code |
| BA | [cần bổ sung] | Giữ sheet VS-FEAT-01; kiểm delta spec khớp dòng tính năng, mã, đợt |
| PIC app | 8 thực tập sinh (bảng dưới) | Chủ các change của app mình: propose, đọc và sửa spec, apply, test, mở PR, archive, ghi Daily và Tracking |
| Người duyệt chéo | Một PIC khác, theo phân công tuần | Đọc proposal, delta spec rồi mới đọc code trong PR; duyệt báo cáo của agent kiểm thử, chạy lại theo mẫu; xác nhận mức lỗi |
| Agent viết code | Claude Code, do PIC chạy | Soạn tài liệu change, cài đặt theo `tasks.md`, viết unit test và test tích hợp; không sửa test theo scenario |
| Agent kiểm thử | Claude Code ở phiên riêng hoặc trong CI | Viết test theo scenario từ spec, chạy trên bản build, lập `test-report.md`, đề nghị mức lỗi; không sửa code sản phẩm |
| Đội Craft Anything | Thành, Đạt | Framework và khung app; hỗ trợ kỹ thuật; giữ spec của khối dùng chung |
| Rà soát bảo mật | Thành | Quét source code mỗi thứ Năm; trả kết quả (G3) |
| Team Casan | [cần bổ sung đầu mối] | Vận hành môi trường market; deploy app mỗi thứ Sáu (G4) |
| Đầu mối VietSoft | a PhongNX1 | Tiếp nhận sản phẩm, phản hồi nhu cầu và ưu tiên |

## PIC theo app
| App | PIC |
|---|---|
| VietWord | Trần Huỳnh Hạ Lam (LamTHH) |
| VietCell | HuyNV99 |
| VietSlide | LongTG |
| VietPDF | Trinm94 |
| VietBrowser | Huỳnh Lê Đăng Khoa |
| VietMail | TinPT19 |
| VietCalendar (gồm VietMeet) | HuyVD31 |
| VietNotion | AnhPT140 |

## Hỏi ai
| Việc | Người |
|---|---|
| Phạm vi, thứ tự ưu tiên, tiến độ | PM Bình Trần Đức |
| Duyệt spec, kiến trúc, cài đặt OpenSpec | Tech Lead [cần bổ sung] |
| Bảng tính năng VS-FEAT-01 | BA [cần bổ sung] |
| Framework, khối dùng chung | Thành, Đạt |
| Rà soát bảo mật | Thành |

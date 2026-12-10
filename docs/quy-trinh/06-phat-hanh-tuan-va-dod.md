# 06 · Bản phát hành hằng tuần, Definition of Done, nhịp làm việc

## Bước 6 · Gom bản phát hành và nộp repo
- Chốt danh sách change vào bản tuần này; change chưa xong để lại nhánh riêng, không vào bản.
- Tự kiểm Definition of Done, đánh dấu 9 tiêu chí ở sheet Tracking bản phát hành; viết release notes từ các proposal đã archive.
- Kiểm thử bản phát hành (tự động): pipeline build gói cài, cài mới trên Windows và macOS, chạy bộ kiểm nhanh và bộ hồi quy đầu-cuối các tính năng đã phát hành (CI và agent kiểm thử); PIC duyệt báo cáo, ghi sheet Kiểm thử.
- Cho 3 người dùng thử, ghi phản hồi; lỗi chặn thì mở change sửa.
- **G2:** nộp repo trước hết ngày thứ Tư. Chưa đủ tiêu chí thì không nộp, chuyển sang đợt tuần sau.

## Bước 7 · Rà soát bảo mật
- Quét source code: khóa bí mật bị lộ, thư viện có lỗ hổng, giấy phép, mã độc.
- Lỗi trả về: mở change sửa lỗi, sửa trong ngày nếu kịp.
- **G3:** không còn lỗi mức cao. Không đạt thì nộp lại vào thứ Năm tuần sau. Mỗi đợt thứ Năm nhận tối đa 5 app.

## Bước 8 · Phát hành và sau phát hành
- Team Casan deploy lên môi trường market.
- Kiểm sau deploy: cài app từ Viet Dragon AI, đăng nhập, chạy bộ kiểm nhanh; ghi cột "Kiểm sau deploy" ở sheet Tracking bản phát hành.
- PIC demo theo các scenario chính.
- **G4:** app có trên market, đăng nhập được bằng tài khoản Viet Dragon AI, đã ký số, kiểm sau deploy đạt. Số app lũy kế tính từ cổng này.
- Phản hồi người dùng và lỗi sau phát hành: mỗi mục thành một change mới.

## Definition of Done
**Một change, trước khi merge**
- [ ] Delta spec đã được duyệt ở G1; `openspec validate <tên> --strict` đạt
- [ ] Mọi việc trong `tasks.md` đã đánh dấu xong
- [ ] Mỗi scenario có ít nhất một test tự động và test đạt; toàn bộ bộ test của app đạt (hồi quy)
- [ ] Agent kiểm thử độc lập đạt trên bản build, có bằng chứng; người duyệt chéo đã duyệt báo cáo; không còn lỗi mức Chặn, Cao của change
- [ ] Verify không còn mục CRITICAL; CI xanh; PR có ít nhất một người duyệt
- [ ] Sau merge: change đã archive, `openspec/specs/` đã cập nhật

**Một bản phát hành của app, trước khi nộp rà soát bảo mật**

| # | Tiêu chí | Cách kiểm |
|---|---|---|
| 1 | Chạy trên hệ điều hành mục tiêu | Chạy bản build trên Windows và macOS |
| 2 | Đăng nhập được bằng tài khoản của hệ sinh thái, gói đã ký số | Đăng nhập thử; kiểm chữ ký của gói cài |
| 3 | Test tự động đạt, độ phủ ≥ 70% | Báo cáo test trong repo |
| 4 | Có danh sách thư viện, giấy phép hợp lệ | File danh sách thư viện kèm giấy phép |
| 5 | 3 người dùng thử, không còn lỗi chặn | Nhật ký phản hồi |
| 6 | Có hướng dẫn tiếng Việt và release notes | File trong repo |
| 7 | Source code và repo nộp đủ để deploy | Build được bằng một lệnh theo README |
| 8 | Mọi change trong bản đã archive; spec hợp lệ | `openspec list` không còn change của bản; `openspec validate --all --strict` đạt |
| 9 | Kiểm thử bản phát hành đạt; không còn lỗi mức Chặn, Cao đang mở | Sheet Kiểm thử (tầng Bản phát hành); sheet Lỗi |

Tiêu chí 1–7: đã chốt. Tiêu chí 8, 9: đề xuất. Chi tiết các tầng kiểm thử: `11-kiem-thu-va-xac-minh.md`.

## Nhịp làm việc
| Khi nào | Việc | Ai |
|---|---|---|
| Hằng ngày 9:00 | Họp nhanh 15 phút, mở sheet Tổng quan: change đang làm, vướng mắc, spec chờ duyệt, ai chưa báo cáo | Cả nhóm, PM |
| Cuối mỗi ngày | Ghi sheet Daily | PIC |
| Thứ Hai | Lập kế hoạch tuần: chọn change cho bản tuần này; PM duyệt phạm vi; phân công người duyệt chéo | PM, PIC |
| Trong tuần | Duyệt spec của từng change trong 1 ngày làm việc | Tech Lead, người duyệt chéo |
| Thứ Tư | Chốt và nộp repo (G2) | PIC |
| Thứ Năm | Rà soát bảo mật (G3) | Người rà soát bảo mật |
| Thứ Sáu | Deploy (G4); demo; báo cáo tuần | Team Casan, PIC, PM |
| Thứ Sáu cuối sprint | Review sprint và rút kinh nghiệm 45 phút, gồm chất lượng spec | Cả nhóm |

## Mốc chương trình (theo đề xuất đã duyệt 27/11/2026)
| Mốc | Ngày | Phải có |
|---|---|---|
| M0 | 04/12/2026 | Khởi động, duyệt backlog (đã xong) |
| M1 | 18/12/2026 | 3 app lên Viet Dragon AI |
| M2 | 31/12/2026 | 7 app lũy kế |
| M3 | 15/01/2027 | 8 app, đủ 3 trụ cột |
| M4 | 29/01/2027 | 10 app, Demo Day |

Phạm vi đã chốt là 8 app; số app ở M2–M4 chưa được điều chỉnh.

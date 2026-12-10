# 11 · Kiểm thử và xác minh

Xác minh (verification): code có làm đúng spec không. Thẩm định (validation): app có đúng thứ người dùng cần không.

Kiểm thử của VietSoft là kiểm thử tự động: test chạy trong CI ở mỗi PR, và một agent kiểm thử độc lập chạy trên bản build. Người không chạy tay từng ca kiểm; người duyệt spec, duyệt báo cáo kiểm thử và quyết định về lỗi. Tầng 1–6 gắn với từng change; tầng 7–10 gắn với bản phát hành hằng tuần.

## Nguyên tắc
1. Tự động trước: mọi scenario trong spec có test tự động; mọi tầng kiểm thử chạy được bằng một lệnh và chạy trong CI.
2. Tách hai agent: agent viết code và agent kiểm thử chạy ở hai phiên riêng. Agent kiểm thử chỉ đọc spec và bản build, không đọc `design.md`, `tasks.md` hay lịch sử trao đổi của agent viết code.
3. Test theo scenario do agent kiểm thử viết từ spec đã duyệt, trước khi cài đặt. Agent viết code không sửa các test này; cần sửa thì qua PIC và agent kiểm thử.
4. Agent kiểm thử không sửa code sản phẩm. Nó viết test, chạy, thử trường hợp ngoài spec, lập báo cáo và ghi lỗi.
5. Kết luận "Đạt" phải có bằng chứng máy kiểm được: mã thoát của lệnh test, log, ảnh chụp màn hình. Không nhận kết luận chỉ bằng lời của agent.
6. Người chịu trách nhiệm cuối: PIC đọc báo cáo; người duyệt chéo duyệt báo cáo và chạy lại theo mẫu; lỗi mức Chặn, Cao do người quyết định cách xử lý.

## Hai agent, hai việc
| | Agent viết code | Agent kiểm thử |
|---|---|---|
| Đầu vào | Thư mục change: proposal, delta spec, design, tasks; code hiện có | Delta spec và `openspec/specs/`; bản build; không đọc design, tasks |
| Việc làm | Cài đặt theo `tasks.md`; viết unit test và test tích hợp | Viết test theo scenario; chạy kiểm thử đầu-cuối trên bản build; thử trường hợp ngoài spec; lập báo cáo; ghi lỗi |
| Được sửa | Code sản phẩm, unit test | Thư mục test theo scenario, `test-report.md` |
| Không được | Sửa hoặc tắt test theo scenario; tự kết luận change đã được xác minh | Sửa code sản phẩm; hạ mức lỗi; đánh dấu đạt khi thiếu bằng chứng |
| Ai chạy | PIC, trong phiên Claude Code của mình | CI khi PR sẵn sàng, hoặc PIC chạy ở phiên riêng |

Prompt mẫu cho agent kiểm thử: `mau/agent-kiem-thu.md`.

Cách agent kiểm thử điều khiển app (đề xuất, thử ở giai đoạn thí điểm): mỗi app VietSoft có cổng MCP cho AI agent thao tác, nên agent kiểm thử gọi các lệnh của app qua cổng này để đi qua scenario từ đầu đến cuối; phần chỉ kiểm được trên giao diện thì dùng công cụ tự động hóa giao diện do Tech Lead chọn.

## Mười tầng kiểm thử
| # | Tầng | Kiểm gì | Ai chạy | Khi nào | Người làm gì |
|---|---|---|---|---|---|
| 1 | Unit test | Hàm, module, phần logic | Agent viết code; CI | Bước 3; mỗi PR | PIC xem kết quả |
| 2 | Test theo scenario | Mỗi scenario trong delta spec có ít nhất một test tự động; tên test nhắc tên scenario | Agent kiểm thử viết; CI chạy | Sau G1, trước khi cài đặt; mỗi PR | PIC đọc test |
| 3 | Test tích hợp | Khối dùng chung (vs-ai-client, cổng MCP); mở và lưu đúng các định dạng file của app | Agent viết code; CI | Bước 3–4; mỗi PR | PIC xem kết quả |
| 4 | Hồi quy | Toàn bộ bộ test của app, gồm bộ test sẵn có của upstream | CI | Mỗi PR; chạy đêm trên nhánh chính | PIC xử lý test hỏng |
| 5 | Verify theo spec | OpenSpec verify: code và tasks khớp spec; `openspec validate --all --strict` | CI, agent viết code | Bước 4 | PIC xử lý mục CRITICAL |
| 6 | Agent kiểm thử độc lập | Trên bản build của nhánh: đi qua từng scenario từ đầu đến cuối, thử trường hợp ngoài spec, lập báo cáo kèm bằng chứng | Agent kiểm thử | Bước 4, trước merge | Người duyệt chéo duyệt báo cáo, chạy lại theo mẫu |
| 7 | Kiểm thử bản phát hành | Pipeline build gói cài, cài mới trên Windows và macOS; bộ kiểm nhanh; bộ hồi quy đầu-cuối các tính năng đã phát hành | CI, agent kiểm thử | Thứ Ba – thứ Tư, trước G2 | PIC duyệt báo cáo |
| 8 | Người dùng thử | 3 người dùng thử bản sắp nộp; không còn lỗi chặn | Người | Trước G2 | PIC ghi phản hồi |
| 9 | Rà soát bảo mật | Khóa bí mật bị lộ, thư viện có lỗ hổng, giấy phép, mã độc | Công cụ quét | Thứ Năm (G3) | Người rà soát kết luận |
| 10 | Kiểm sau deploy | Cài app từ Viet Dragon AI, đăng nhập, chạy bộ kiểm nhanh | Agent kiểm thử | Thứ Sáu (G4) | PM xem kết quả |

Tầng 8, 9 và ngưỡng độ phủ test ≥ 70%: đã chốt (đề xuất 27/11/2026). Tầng 5 dùng lệnh của OpenSpec. Tự động hóa và dùng agent kiểm thử: định hướng PM chốt 10/12/2026; công cụ cụ thể do Tech Lead chọn.

Phần vẫn cần người: đọc test, duyệt báo cáo, cảm nhận giao diện và chữ tiếng Việt, người dùng thử.

## Báo cáo của agent kiểm thử
Mỗi lượt chạy, agent kiểm thử ghi `test-report.md` vào thư mục change (bản phát hành: vào thư mục báo cáo của bản), gồm:
- Bản build đã kiểm (mã commit), hệ điều hành, thời điểm chạy, lệnh đã chạy.
- Bảng từng scenario: tên test, kết quả, đường dẫn bằng chứng.
- Các trường hợp ngoài spec đã thử và kết quả.
- Danh sách lỗi kèm bước tái hiện và mức đề nghị; các điểm agent không tự kết luận được, cần người xem.

PIC chép kết quả từng scenario từ báo cáo vào sheet Kiểm thử, lỗi vào sheet Lỗi.

## Truy vết từ spec tới kết quả
| Requirement | Scenario | Test tự động | Agent kiểm thử trên bản build | Kết quả |
|---|---|---|---|---|
| Chèn bảng theo kích thước | Chèn bảng 3 x 4 | `insert_table_3x4` | Đạt, có ảnh chụp và log | Đạt |
| Chèn bảng theo kích thước | Kích thước không hợp lệ | `insert_table_invalid_size` | Đạt, có log | Đạt |

## Quản lý lỗi
| Mức | Nghĩa là | Xử lý |
|---|---|---|
| Chặn | App không chạy, mất dữ liệu, không làm được luồng chính | Sửa ngay; không merge, không nộp bản khi còn lỗi này |
| Cao | Một tính năng trong phạm vi bản sai so với spec, không có cách làm khác | Sửa trước khi merge hoặc trước G2 |
| Trung bình | Sai so với spec nhưng có cách làm khác; lỗi giao diện gây khó dùng | Xếp vào bản tuần này hoặc tuần sau, PM quyết định |
| Thấp | Lỗi nhỏ về hiển thị, câu chữ | Gom lại sửa theo đợt |

- Agent kiểm thử đề nghị mức lỗi; PIC hoặc người duyệt chéo xác nhận mức. Chỉ người được hạ mức hoặc chọn "Không sửa".
- Lỗi của change đang mở: sửa ngay trong change đó. Lỗi tìm thấy sau merge: mở change `fix-…` riêng. Mỗi lỗi được sửa kèm một test tái hiện.
- Lỗi do spec sai hoặc thiếu: sửa spec trước (qua change), rồi sửa test và code.
- Test chập chờn (lúc đạt lúc không): ghi thành lỗi và sửa; không tắt test, không chạy lại cho tới khi đạt.
- Lỗi chỉ đóng khi agent kiểm thử chạy lại đạt và người tìm ra lỗi hoặc người duyệt chéo xác nhận.

## Giới hạn an toàn cho agent kiểm thử
- Chạy trong môi trường thử, với dữ liệu thử; không dùng dữ liệu người dùng thật, không có khóa bí mật của môi trường thật.
- Trong repo chỉ được ghi vào thư mục test và báo cáo; không đẩy thẳng vào nhánh chính.
- Không gọi AI đám mây với dữ liệu chưa qua Shield AI.

## Điều kiện qua
- **Một change được merge khi:** CI xanh, mọi scenario có test tự động đạt, báo cáo của agent kiểm thử đạt và có bằng chứng, người duyệt chéo đã duyệt báo cáo, không còn lỗi mức Chặn, Cao.
- **Một bản được nộp khi:** kiểm thử bản phát hành tự động đạt trên Windows và macOS, 3 người dùng thử xong, không còn lỗi mức Chặn, Cao đang mở, độ phủ test ≥ 70%.

## Đang chờ chốt
- Công cụ và hạ tầng kiểm thử tự động (khung test, công cụ tự động hóa giao diện, máy chạy Windows và macOS trong CI): Tech Lead chọn, dựng mẫu trên app thí điểm.
- Mức tin vào agent kiểm thử: trong tuần thí điểm, người duyệt chéo chạy lại toàn bộ scenario để so với báo cáo của agent; sau đó mới giảm xuống chạy lại theo mẫu.

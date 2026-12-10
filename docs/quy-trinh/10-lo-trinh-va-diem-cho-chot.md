# 10 · Lộ trình áp dụng và các điểm chờ chốt

## Lộ trình
| Giai đoạn | Thời gian | Việc làm |
|---|---|---|
| Chuẩn bị | 10–12/12/2026 | Tech Lead chỉ định bản OpenSpec, soạn `config.yaml` mẫu; PM đưa bộ biểu mẫu lên Google Sheets; một buổi hướng dẫn 60 phút cho 8 PIC |
| Thí điểm | 14–18/12/2026 | Một app không nằm trong nhóm M1 làm trọn 2–3 change theo quy trình; các app M1 chỉ chạy bước 0 và dùng quy trình cho việc mới bắt đầu |
| Áp dụng toàn bộ | Từ 21/12/2026 | Mọi việc mới của 8 app đi theo quy trình; việc đang code dở được hoàn tất, sau đó ghi lại hành vi thành spec khi có change chạm tới |

## Điểm chờ chốt
| # | Điểm | Hướng đề xuất |
|---|---|---|
| 1 | Tên PO, Tech Lead, BA | Chỉ định bằng tên; Tech Lead là người duyệt spec ở G1 |
| 2 | Người duyệt spec mức change | Tech Lead duyệt change có đổi kiến trúc; change còn lại do PIC duyệt chéo |
| 3 | Ngày bắt đầu áp dụng | Theo lộ trình trên |
| 4 | Phiên bản OpenSpec | Dùng bản 2.x mới nhất; Tech Lead thử trên một repo trước buổi hướng dẫn để xác nhận tên lệnh |
| 5 | Ngôn ngữ của spec | Nội dung tiếng Việt, giữ từ khóa tiếng Anh; kiểm lại bằng validate ở giai đoạn thí điểm |
| 6 | Spec cho code upstream có sẵn (dòng mã C) | Không viết lại; chỉ viết spec khi change chạm tới |
| 7 | Repo, nhánh chính, CI | Tech Lead ban hành một trang quy ước kèm file CI mẫu |
| 8 | Số app ở mốc M2–M4 | Đề xuất đã duyệt ghi 7 · 8 · 10 app; phạm vi chốt 8 app. Lãnh đạo quyết định |
| 9 | Kiến trúc VietBrowser và VietNotion | Chốt bằng ADR trước khi propose các change liên quan |
| 10 | Tiêu chí độ phủ test ≥ 70% | Áp cho phần code mới; phần upstream dùng bộ test sẵn có |
| 11 | Công cụ và hạ tầng kiểm thử tự động | Tech Lead chọn khung test, công cụ tự động hóa giao diện, máy chạy Windows và macOS trong CI; dựng pipeline mẫu có agent kiểm thử trên app thí điểm |
| 12 | Mức tin vào agent kiểm thử | Tuần thí điểm: người duyệt chéo chạy lại toàn bộ scenario để so với báo cáo của agent; sau đó giảm xuống chạy lại theo mẫu |

Trong lúc chờ chốt, làm theo cột "Hướng đề xuất". Khi có quyết định, PM cập nhật KB này.

# Đoạn chép vào CLAUDE.md ở gốc repo của app

## Quy trình phát triển (VietSoft, SDD với OpenSpec)
Repo này làm theo quy trình ở `docs/quy-trinh/` (đọc `README.md` trong đó trước). Tóm tắt các quy tắc bắt buộc:

- Mọi thay đổi về hành vi đi qua một change OpenSpec trong `openspec/changes/<tên-change>/`. Không sửa code tính năng khi chưa có change.
- Không viết code (apply) khi delta spec của change chưa được người duyệt đồng ý. Nếu chưa rõ đã duyệt chưa, hỏi người dùng.
- Tên change: chữ thường, gạch ngang, bắt đầu bằng động từ (`add-…`, `update-…`, `fix-…`, `remove-…`). Nhánh git cùng tên change.
- `proposal.md` ghi tab và dòng VS-FEAT-01, mã nhóm việc WBS, phần không làm.
- Spec viết tiếng Việt, giữ từ khóa Requirement, Scenario, SHALL, MUST, GIVEN, WHEN, THEN. Mỗi requirement một hành vi; có scenario cho trường hợp biên và lỗi. Cách làm ghi ở `design.md`, không ghi trong spec.
- Test theo scenario (thư mục test theo scenario) do agent kiểm thử viết từ spec. Bạn là agent viết code: không sửa, không xóa, không tắt các test đó; thấy test sai so với spec thì báo người dùng. Bạn viết unit test và test tích hợp cho phần mình cài đặt.
- Sửa lỗi: viết test tái hiện lỗi trước, rồi mới sửa.
- Không tự coi là đã xác minh: việc xác minh do agent kiểm thử làm ở phiên riêng trên bản build (xem `11-kiem-thu-va-xac-minh.md`, `mau/agent-kiem-thu.md`). Nhắc người dùng chạy bước đó trước khi merge.
- Khi code cần khác spec: sửa tài liệu của change trước, báo người dùng, rồi mới sửa code.
- Change quá lớn (hơn 2–3 ngày, hoặc nhiều ý định): đề nghị tách.
- Trước khi báo xong: build, toàn bộ bộ test, `openspec validate --all --strict` đều đạt; mọi ô trong `tasks.md` đã đánh dấu.
- Sau khi PR merge: archive change và commit.
- Dữ liệu người dùng ở lại trên máy; không thêm lời gọi AI đám mây nếu dữ liệu chưa qua Shield AI. Không đưa khóa bí mật vào repo.
- Cuối phiên, nhắc người dùng ghi sheet Daily, Tracking change và Kiểm thử (tên change, bước, số việc xong trên tổng số, kết quả test từng scenario).

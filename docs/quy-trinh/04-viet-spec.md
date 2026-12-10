# 04 · Quy ước viết spec và đặt tên

| Nội dung | Quy ước |
|---|---|
| Tên change | Chữ thường, nối bằng gạch ngang, bắt đầu bằng động từ: `add-…`, `update-…`, `fix-…`, `remove-…`. Ví dụ: `add-insert-table` |
| Liên kết | `proposal.md` ghi app, tab và số dòng trong VS-FEAT-01, mã nhóm việc WBS, ADR liên quan |
| Nhóm spec | Theo vùng chức năng của app, khớp tab hoặc menu trong VS-FEAT-01: `openspec/specs/insert-table/`, `openspec/specs/page-layout/`… |
| Requirement | Một hành vi, một câu có SHALL hoặc MUST; quan sát và kiểm được. Câu có nhiều "và" thì tách |
| Scenario | GIVEN điều kiện, WHEN hành động, THEN kết quả. Có trường hợp thường, biên và lỗi; tiêu đề nêu rõ trường hợp |
| Spec và design | Spec ghi hành vi người dùng thấy. Thư viện, cấu trúc dữ liệu, thuật toán ghi ở `design.md` |
| Delta | `## ADDED Requirements`, `## MODIFIED Requirements` (chép đủ phiên bản mới của requirement), `## REMOVED Requirements` |
| Ngôn ngữ | Nội dung tiếng Việt; giữ nguyên tiếng Anh các từ khóa Requirement, Scenario, SHALL, MUST, GIVEN, WHEN, THEN và tiêu đề mục delta |
| Cỡ change | Một ý định nói được bằng một câu; xong trong khoảng 2–3 ngày; người duyệt đọc xong trong 30 phút |
| Sửa lỗi nhỏ | Lỗi không đổi hành vi đã ghi trong spec: change chỉ cần proposal và tasks, khai `skip_specs: true` trong `.openspec.yaml` của change |
| Tính năng "Không" làm | Không viết spec; lý do giữ ở sheet VS-FEAT-01 |

## Ví dụ delta spec (minh họa, VietWord · chèn bảng)
```markdown
# Delta cho insert-table

## ADDED Requirements

### Requirement: Chèn bảng theo kích thước
Hệ thống SHALL chèn một bảng có số hàng và số cột do người dùng chọn vào vị trí con trỏ.

#### Scenario: Chèn bảng 3 x 4
- GIVEN một tài liệu đang mở và con trỏ nằm trong đoạn văn
- WHEN người dùng chọn Insert > Table và chọn 3 hàng, 4 cột
- THEN một bảng 3 hàng 4 cột xuất hiện ngay sau đoạn văn đó
- AND con trỏ nằm ở ô đầu tiên của bảng

#### Scenario: Kích thước không hợp lệ
- GIVEN hộp thoại chèn bảng đang mở
- WHEN người dùng nhập 0 hàng
- THEN hệ thống không chèn bảng và báo số hàng tối thiểu là 1
```

## Ví dụ tasks.md
```markdown
## 1. Mô hình dữ liệu
- [ ] 1.1 Thêm kiểu Table vào mô hình tài liệu
- [ ] 1.2 Lệnh chèn bảng, có hoàn tác

## 2. Giao diện
- [ ] 2.1 Hộp thoại chọn số hàng, số cột và kiểm giá trị nhập

## 3. Kiểm thử
- [ ] 3.1 Test cho scenario "Chèn bảng 3 x 4"
- [ ] 3.2 Test cho scenario "Kích thước không hợp lệ"
```

## Người duyệt spec kiểm gì
- Phạm vi khớp dòng tính năng và đợt trong VS-FEAT-01; có ghi rõ phần không làm.
- Mỗi requirement là một hành vi, đọc xong biết cách kiểm.
- Có scenario cho trường hợp biên và trường hợp lỗi, không chỉ trường hợp thường.
- Spec không lẫn cách làm; `design.md` không trái ADR.
- `tasks.md` có việc viết test cho từng scenario, xếp trước việc cài đặt; không việc nào quá 1 ngày.
- `openspec validate <tên> --strict` đạt.

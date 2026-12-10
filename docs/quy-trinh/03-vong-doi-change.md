# 03 · Vòng đời một change

## Bước 0 · Thiết lập repo (một lần cho mỗi app)
1. Cài OpenSpec đúng bản nhóm đã thống nhất; chạy `openspec init --tools claude` ở gốc repo.
2. Điền `openspec/config.yaml` theo mẫu của Tech Lead (xem `mau/config.yaml`).
3. `openspec config set telemetry.enabled false`.
4. Commit thư mục `openspec/` và file skill.
5. Repo đã có code (dựa trên upstream): không viết lại toàn bộ spec. Dùng explore để AI lập sơ đồ các vùng chức năng, đặt tên nhóm spec khớp tab, menu trong VS-FEAT-01. Spec lớn dần theo từng change.

Xong khi: `openspec validate --all --strict` không lỗi; Tech Lead đã xem `config.yaml`.

## Bước 1 · Chọn việc và explore
- Chọn dòng tính năng đợt MVP theo thứ tự ưu tiên. Một change ứng với một dòng hoặc một nhóm dòng cùng ý định.
- Đặt tên change (xem `04-viet-spec.md`), ghi một dòng vào sheet WBS của bộ biểu mẫu.
- Explore: cho AI đọc code liên quan, tab của app trong VS-FEAT-01, ADR; hỏi và chọn phương án.
- Dòng mã C? (chưa kiểm upstream có sẵn hay không): kiểm ngay ở bước này, báo BA mã đúng.

## Bước 2 · Propose: viết spec
1. Tạo nhánh git cùng tên change: `git switch -c <tên-change>`.
2. Chạy propose, mô tả kèm mã dòng VS-FEAT-01 và mã nhóm việc WBS.
3. Đọc và sửa `proposal.md` (lý do, phạm vi làm và không làm), delta spec, `design.md`, `tasks.md`. Việc nào quá 1 ngày thì tách.
4. `openspec validate <tên> --strict`.
5. Mở PR nháp chỉ chứa thư mục change, xin duyệt. Ghi ngày propose vào sheet Tracking change.

**Cổng G1 mức change.** Người duyệt đọc theo thứ tự proposal → delta spec → design. Duyệt khi: phạm vi khớp dòng tính năng và đợt; requirement kiểm được; scenario đủ trường hợp biên và lỗi; design không trái ADR; validate đạt. Phản hồi trong 1 ngày làm việc. **Chưa duyệt thì không apply.**

## Bước 3 · Apply: code theo spec
- Mở phiên Claude Code mới (xóa ngữ cảnh cũ) rồi chạy apply.
- Trước khi cài đặt: agent kiểm thử (phiên riêng, prompt `mau/agent-kiem-thu.md`) viết test cho từng scenario từ delta spec đã duyệt; chạy thấy chưa đạt. PIC đọc test.
- Agent viết code cài đặt theo `tasks.md` cho tới khi test đạt; không sửa, không tắt test theo scenario.
- Viết thêm unit test cho phần logic và test tích hợp với khối dùng chung, đọc ghi file.
- Thấy spec sai hoặc thiếu: sửa tài liệu của change trước (update), rồi sửa code. Sửa lớn về hành vi thì báo người đã duyệt.
- Ý định đổi hoặc phạm vi phình to: đóng phần đang làm, mở change mới.
- Cuối ngày ghi sheet Daily.

## Bước 4 · Verify, review, merge
1. Chạy verify; xử lý hết mục CRITICAL, xem xét WARNING.
2. Chạy build, test, `openspec validate --all --strict`; CI chạy lại cùng các lệnh này.
3. Chuyển PR sang sẵn sàng; mô tả PR dẫn delta spec lên đầu.
4. Người duyệt đọc proposal, delta spec, rồi diff code; đối chiếu test với scenario.
5. Agent kiểm thử độc lập chạy trên bản build của nhánh: đi qua từng scenario, thử trường hợp ngoài spec, ghi `test-report.md` kèm bằng chứng. Người duyệt chéo duyệt báo cáo và chạy lại theo mẫu. PIC chép kết quả vào sheet Kiểm thử, lỗi vào sheet Lỗi.

Điều kiện merge: mọi việc trong `tasks.md` đã đánh dấu; CI xanh (toàn bộ test đạt); báo cáo của agent kiểm thử đạt và có bằng chứng, người duyệt chéo đã duyệt báo cáo; không còn lỗi mức Chặn, Cao của change; ít nhất một người duyệt; không còn mục CRITICAL.

## Bước 5 · Archive
- Sau khi PR merge: chạy archive, commit kết quả (commit nhỏ ngay sau merge).
- Hai change cùng sửa một requirement: khi gộp giữ phiên bản đúng với hành vi thật của code; hỏi Tech Lead nếu không rõ.
- Ghi ngày archive vào sheet Tracking change; báo BA nếu mã hoặc đợt của dòng tính năng đổi.

## Checklist cho mỗi change
- [ ] Chọn dòng tính năng, đặt tên change, ghi sheet WBS, tạo nhánh cùng tên
- [ ] Explore nếu chưa rõ phạm vi hoặc phương án
- [ ] Propose; đọc và sửa proposal, delta spec, design, tasks
- [ ] `openspec validate <tên> --strict`; mở PR nháp; chờ duyệt spec (G1)
- [ ] Phiên Claude Code mới; viết test cho từng scenario trước; apply; ghi sheet Kiểm thử
- [ ] Spec đổi thì sửa tài liệu change trước, code sau
- [ ] Verify; build, test, validate; PR sẵn sàng; agent kiểm thử chạy trên bản build, người duyệt chéo duyệt báo cáo; chờ review và merge
- [ ] Archive, commit; ghi ngày vào sheet Tracking change

## Bốn điều không làm
1. Không code khi spec chưa được duyệt.
2. Không sửa code khác spec mà để nguyên spec.
3. Không để một change kéo quá 2–3 ngày: tách nhỏ.
4. Không để agent viết code tự xác nhận: test theo scenario do agent kiểm thử viết và chạy ở phiên riêng; không sửa, không tắt các test đó.

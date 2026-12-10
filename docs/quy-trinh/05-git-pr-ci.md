# 05 · Quy ước git, PR, CI và công cụ

| Nội dung | Quy ước |
|---|---|
| Phiên bản OpenSpec | Cả nhóm dùng một bản do Tech Lead chỉ định, ghi trong README của repo; nâng bản cùng lúc, sau đó chạy `openspec update` và commit |
| Trợ lý AI | Claude Code. Mở phiên mới trước khi apply để AI đọc lại spec từ đầu |
| Nhánh | Mỗi change một nhánh cùng tên change, tách từ nhánh chính |
| PR | Một PR cho một change, chứa cả thư mục change và code. Mở ở trạng thái nháp khi xin duyệt spec; chuyển sẵn sàng khi code xong |
| Thứ tự đọc khi review | `proposal.md` → delta spec → diff code |
| Archive | Chạy sau khi PR merge, commit riêng. Cả nhóm theo một cách này |
| Tránh xung đột spec | Một change một người; trước khi propose chạy `openspec list` để biết ai đang sửa nhóm spec nào |
| CI | Mỗi PR chạy: build, unit test, test theo scenario, test tích hợp, hồi quy, `openspec validate --all --strict`; khi PR sẵn sàng chạy thêm agent kiểm thử trên bản build. Chạy đêm bộ hồi quy trên nhánh chính |
| Thư mục `openspec/` | Commit toàn bộ vào git, kể cả archive; không sửa tay file trong archive |
| Khối dùng chung | Repo của khối dùng chung có `openspec/` riêng; app cần thay đổi ở khối chung thì đề nghị một change ở repo đó |

Quy ước repo, nhánh chính và file CI mẫu: Tech Lead ban hành (đang chờ, xem `10-lo-trinh-va-diem-cho-chot.md`).

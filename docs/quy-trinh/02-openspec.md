# 02 · OpenSpec: khái niệm, cài đặt, lệnh

Nguồn: tài liệu chính thức OpenSpec (github.com/Fission-AI/OpenSpec, openspec.dev), đọc 10/12/2026.

## Khái niệm
| Khái niệm | Ý nghĩa |
|---|---|
| Spec | Hành vi hiện tại của app, theo nhóm chức năng. Ở `openspec/specs/<nhóm>/spec.md`. Chỉ ghi app làm gì, không ghi làm bằng cách nào |
| Requirement | Một hành vi phải có, một câu có SHALL hoặc MUST |
| Scenario | Một tình huống kiểm được của requirement, theo GIVEN / WHEN / THEN |
| Change | Một thay đổi đang làm: thư mục `openspec/changes/<tên-change>/` |
| Delta spec | Phần spec mà change thêm, sửa, bỏ: `## ADDED / MODIFIED / REMOVED Requirements` |
| Archive | Khi change xong: delta gộp vào `openspec/specs/`, thư mục change chuyển sang `openspec/changes/archive/YYYY-MM-DD-<tên>/` |

## Cấu trúc thư mục
```
openspec/
  config.yaml                  bối cảnh dự án và quy tắc cho AI
  specs/                       NGUỒN SỰ THẬT: hành vi hiện tại của app
    <nhom-chuc-nang>/spec.md
  changes/
    <ten-change>/
      proposal.md              vì sao làm, phạm vi, cách tiếp cận
      specs/<nhom>/spec.md     delta
      design.md                phương án kỹ thuật
      tasks.md                 danh sách việc có ô đánh dấu
      .openspec.yaml           thông tin của change (vd. skip_specs: true)
    archive/YYYY-MM-DD-<ten-change>/
.claude/skills/openspec-*/     lệnh OpenSpec cho Claude Code (do `openspec init` sinh)
```

## Cài đặt
- `npm install -g @fission-ai/openspec@latest` (cần Node.js 22.20.0 trở lên), hoặc `brew install openspec`.
- Cả nhóm dùng cùng một bản do Tech Lead chỉ định, ghi trong README của repo.
- Thiết lập repo: `cd <repo>` rồi `openspec init --tools claude`.
- Sau khi nâng bản OpenSpec: `openspec update`, rồi commit.
- Tắt gửi số liệu sử dụng: `openspec config set telemetry.enabled false`.

## Lệnh trong Claude Code (AI làm từng bước)
| Bước | Bản 2.x | Bản 1.x | AI làm gì |
|---|---|---|---|
| Explore | skill explore | `/opsx:explore` | Đọc code và tài liệu, trao đổi phương án; không ghi file nếu chưa được đồng ý |
| Propose | `/openspec-propose <tên hoặc mô tả>` | `/opsx:propose` | Tạo thư mục change; sinh proposal, delta spec, design, tasks |
| Update | skill update | `/opsx:update` | Sửa tài liệu của change; không sửa code |
| Apply | `/openspec-apply-change <tên>` | `/opsx:apply` | Làm lần lượt các việc trong `tasks.md`, đánh dấu `[x]` |
| Verify | skill verify (profile mở rộng) | `/opsx:verify` | Đối chiếu code với spec và tasks; báo CRITICAL, WARNING, SUGGESTION |
| Sync | `/openspec-sync-specs <tên>` | `/opsx:sync` | Gộp delta vào `openspec/specs/`, chưa đóng change |
| Archive | `/openspec-archive-change <tên>` | `/opsx:archive` | Gộp delta và chuyển change vào archive |

**Lưu ý về phiên bản.** Bản 2.x đổi lệnh thành skill tên `openspec-…`; tài liệu chính thức ghi rõ tên 2.x của propose, apply, sync, archive. Tên các skill còn lại xem trong `.claude/skills/` sau khi chạy `openspec init`. Verify thuộc profile mở rộng: bật bằng `openspec config profile` rồi `openspec update`. Tên lệnh trong KB này chưa được nhóm chạy thử; Tech Lead xác nhận trước buổi hướng dẫn.

## Lệnh ở terminal (người xem và kiểm)
| Lệnh | Dùng để |
|---|---|
| `openspec init --tools claude` | Thiết lập OpenSpec cho repo (một lần) |
| `openspec update` | Sinh lại file hướng dẫn cho AI sau khi nâng bản |
| `openspec list` · `openspec list --specs` | Xem change đang mở · các spec hiện có |
| `openspec show <tên>` | Xem một change hoặc một spec |
| `openspec status --change <tên>` | Change đã có đủ tài liệu nào |
| `openspec validate <tên> --strict` | Kiểm định dạng spec của một change |
| `openspec validate --all --strict` | Kiểm toàn bộ spec và change trong repo |
| `openspec archive <tên> --yes` | Đóng change, gộp delta vào spec |
| `openspec view` | Bảng tổng hợp ngay trong terminal |

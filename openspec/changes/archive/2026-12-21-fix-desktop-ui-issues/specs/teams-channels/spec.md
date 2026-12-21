## ADDED Requirements

### Requirement: Member list offers only possible role changes [Wave: MVP]
The team member list SHALL NOT offer "Đặt làm thành viên" to the only owner of a team for themself.

#### Scenario: Only owner
- **GIVEN** the user is the only owner of the team
- **WHEN** the user opens the member list
- **THEN** their own row offers "Rời nhóm" and no "Đặt làm thành viên"

### Requirement: Channel dialog example [Wave: MVP]
The new-channel dialog SHALL show a channel name as its example.

#### Scenario: Placeholder
- **WHEN** the user opens "Thêm kênh"
- **THEN** the name field shows "Ví dụ: Báo cáo tuần"

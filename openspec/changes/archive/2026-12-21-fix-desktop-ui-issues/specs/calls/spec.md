## ADDED Requirements

### Requirement: Call ended notice is shown once [Wave: MVP]
The app SHALL tell the user once that a call ended: if the Calls tab already showed the notice, it SHALL NOT appear again as a pop-up on another tab.

#### Scenario: Callee after the caller hangs up
- **GIVEN** the user answered a call and the caller ended it, so the app shows the Calls tab with "Cuộc gọi đã kết thúc."
- **WHEN** the user opens Trò chuyện
- **THEN** no "Cuộc gọi đã kết thúc" pop-up covers the chat

### Requirement: Speed dial from the call history [Wave: MVP]
The call history SHALL offer "+" on a 1:1 call to add the other person to Quay số nhanh.

#### Scenario: Add after a call
- **GIVEN** the user just finished a 1:1 call with Linh, who is not in Quay số nhanh
- **WHEN** the user chooses "+" on that call in the history
- **THEN** Linh is listed in Quay số nhanh

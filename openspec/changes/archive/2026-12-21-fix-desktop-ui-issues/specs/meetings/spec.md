## ADDED Requirements

### Requirement: Lobby fits the window [Wave: MVP]
The pre-join screen SHALL keep "Tham gia" and "Quay lại" visible in a 1100x720 window, scrolling the device settings if they do not fit.

#### Scenario: No devices found
- **GIVEN** no camera or microphone is found, so the device warning and "Thử lại thiết bị" are shown
- **WHEN** the pre-join screen is shown in a 720 px high window
- **THEN** "Tham gia" is visible without scrolling

### Requirement: Join-by-code field resets [Wave: MVP]
The code field of the Lịch tab SHALL be empty after the user leaves a meeting.

#### Scenario: After leaving
- **GIVEN** the user joined a meeting by typing its code
- **WHEN** the user leaves the meeting and returns to Lịch
- **THEN** the code field is empty

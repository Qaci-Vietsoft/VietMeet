# meetings Specification

## Purpose

Instant and scheduled meetings, calendar tab, lobby and meeting roles, presenter-only sharing, hand raise, live reactions, video layouts, and attendance reports.

## Requirements

### Requirement: Meet now [Wave: MVP]
A signed-in user SHALL be able to start an instant meeting, becoming its organizer, and receive its code, its web join link `https://<host>/m/{code}` and its deep link `vietmeet://join/{code}`.

#### Scenario: Start Meet now
- **WHEN** a user chooses "Họp ngay"
- **THEN** a meeting with a new code starts, the user is in it as organizer, and "Sao chép liên kết" copies the join link

#### Scenario: Server unreachable
- **GIVEN** the device is offline
- **WHEN** the user chooses "Họp ngay"
- **THEN** no meeting is created and the user is told to check the connection

### Requirement: Schedule a meeting [Wave: MVP]
A signed-in user SHALL be able to schedule a meeting with a title, a start and end time in a chosen time zone (default Asia/Ho_Chi_Minh) and invitees from the organisation.

#### Scenario: Schedule a meeting
- **WHEN** a user schedules "Giao ban" tomorrow 09:00–09:30 and invites Linh
- **THEN** the meeting appears in both users' Lịch tab at 09:00 local time with its join link

#### Scenario: End before start
- **WHEN** the end time is not after the start time
- **THEN** the meeting is not saved and the time fields show an error

#### Scenario: Organizer edits or cancels
- **WHEN** the organizer moves or cancels the meeting
- **THEN** invitees' Lịch tab shows the new time or the cancellation and invitees get an Activity item

### Requirement: Meetings calendar tab [Wave: MVP]
The Lịch tab SHALL list the meetings the user organises or is invited to by day and week, with a Join button from 10 minutes before the start until the meeting ends.

#### Scenario: Join button timing
- **GIVEN** a meeting at 09:00
- **WHEN** the user opens Lịch at 08:49 and again at 08:51
- **THEN** the Join button is shown only the second time

#### Scenario: Meeting across midnight
- **GIVEN** a meeting from 23:30 to 00:30
- **WHEN** the user views the week
- **THEN** the meeting is shown on both days it covers

### Requirement: Join by link or code [Wave: MVP]
Opening `vietmeet://join/{code}` or entering a code SHALL take a signed-in user to the pre-join screen of that meeting.

#### Scenario: Deep link while the app is closed
- **WHEN** the user opens `vietmeet://join/abc12345` with VietMeet closed
- **THEN** VietMeet starts, signs in and shows pre-join for meeting abc12345

#### Scenario: Unknown or cancelled meeting
- **WHEN** the code is unknown or the meeting was cancelled
- **THEN** VietMeet says the meeting does not exist or was cancelled and does not connect media

### Requirement: Meeting roles [Wave: MVP]
Each participant SHALL have one role, Organizer, Co-host, Presenter or Attendee, and only the Organizer and Co-hosts SHALL change roles, admit from the lobby or remove participants.

#### Scenario: Promote to presenter
- **WHEN** the organizer makes an attendee a presenter
- **THEN** that participant has the Presenter role without rejoining

#### Scenario: Attendee tries to change a role
- **WHEN** an attendee tries to make someone a co-host
- **THEN** the request is refused

#### Scenario: Remove a participant
- **WHEN** a co-host removes a participant
- **THEN** the participant leaves the meeting and cannot rejoin without passing the lobby

### Requirement: Presenter-only sharing [Wave: MVP]
Only participants with the Organizer, Co-host or Presenter role SHALL be able to share a screen or window.

#### Scenario: Attendee tries to share
- **GIVEN** a participant with role Attendee
- **WHEN** they choose "Chia sẻ"
- **THEN** sharing does not start and they are told only presenters can share

#### Scenario: Demoted while sharing
- **GIVEN** a presenter is sharing a window
- **WHEN** the organizer makes them an attendee
- **THEN** their share stops for everyone

### Requirement: Lobby [Wave: MVP]
When a meeting's lobby setting requires it, a joining user SHALL wait in the lobby and SHALL receive media credentials only after an Organizer or Co-host admits them.

#### Scenario: Admit from the lobby
- **GIVEN** lobby is on and the organizer is in the meeting
- **WHEN** Linh joins and the organizer chooses "Cho vào"
- **THEN** Linh enters the meeting with media

#### Scenario: Deny
- **WHEN** the organizer chooses "Từ chối"
- **THEN** Linh sees that she was not admitted and receives no media credentials

#### Scenario: Nobody to admit
- **GIVEN** no organizer or co-host is in the meeting
- **WHEN** a user waits in the lobby
- **THEN** they keep waiting with the message "Đang chờ người tổ chức" and are admitted when one joins and admits them

#### Scenario: Invitee bypass
- **GIVEN** the lobby setting is "Người được mời vào thẳng"
- **WHEN** an invitee joins
- **THEN** they enter without waiting while non-invitees wait in the lobby

### Requirement: Audio and video quality on weak networks [Wave: MVP]
The desktop SHALL keep the meeting connected on a constrained network by receiving lower-resolution video layers before dropping audio.

#### Scenario: Bandwidth drops
- **GIVEN** a four-person meeting with cameras on
- **WHEN** the receiver's downlink is limited to 500 kbit/s
- **THEN** audio continues and remote video continues at a lower resolution or pauses with a notice

#### Scenario: Network recovers
- **GIVEN** remote video was paused for bandwidth
- **WHEN** the limit is removed
- **THEN** remote video resumes without rejoining

### Requirement: Video layouts [Wave: MVP]
The meeting view SHALL offer a Gallery layout, a Speaker layout that enlarges the active speaker, and pinning one participant as the main tile.

#### Scenario: Speaker layout
- **WHEN** the user picks Speaker and Linh starts talking
- **THEN** Linh's tile becomes the large tile

#### Scenario: Pinned participant leaves
- **GIVEN** the user pinned Linh
- **WHEN** Linh leaves
- **THEN** the pin is cleared and the previous layout is shown

### Requirement: Raise hand [Wave: MVP]
A participant SHALL be able to raise and lower their hand, and the participant list SHALL order raised hands by the time they were raised.

#### Scenario: Two hands raised
- **WHEN** Minh then Linh raise their hands
- **THEN** everyone sees Minh first and Linh second in the raised-hands list

#### Scenario: Organizer lowers a hand
- **WHEN** the organizer lowers Minh's hand
- **THEN** Minh's hand is lowered for everyone and Linh becomes first

### Requirement: Live reactions [Wave: MVP]
A participant SHALL be able to send a live reaction that floats over their tile for everyone for a few seconds and is not stored.

#### Scenario: Send a reaction
- **WHEN** a participant sends ❤️
- **THEN** every participant sees ❤️ over that participant's tile and it disappears after a few seconds

#### Scenario: Reaction flood
- **WHEN** a participant sends more than 5 reactions per second
- **THEN** extra reactions are dropped

### Requirement: Meeting chat history [Wave: MVP]
Each meeting SHALL have a chat that its invitees and participants can read during and after the meeting.

#### Scenario: Read after the meeting
- **GIVEN** participants chatted during a scheduled meeting
- **WHEN** an invitee opens the meeting in the Lịch tab the next day
- **THEN** the meeting chat history is shown

#### Scenario: Not invited
- **GIVEN** a user was neither invited nor a participant
- **WHEN** they request the meeting chat
- **THEN** the request is refused

### Requirement: Attendance report [Wave: MVP]
The organizer and co-hosts SHALL be able to export a CSV with each participant's name, first join time, last leave time and total time in the meeting.

#### Scenario: Rejoin counted once
- **GIVEN** Linh joined at 09:00, left at 09:10, rejoined at 09:15 and left at 09:30
- **WHEN** the organizer exports attendance
- **THEN** Linh has one row with 09:00, 09:30 and 25 minutes

#### Scenario: Attendee asks for the report
- **WHEN** an attendee requests the attendance report
- **THEN** the request is refused

#### Scenario: Vietnamese names in Excel
- **WHEN** the CSV is opened in a spreadsheet program
- **THEN** Vietnamese names show with correct diacritics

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

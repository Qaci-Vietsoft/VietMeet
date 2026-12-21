# presence-notifications Specification

## Purpose

User presence states, automatic idle detection, custom status messages, OS notifications, muting, and F-Eco notification forwarding.

## Requirements

### Requirement: Set presence [Wave: MVP]
A user SHALL be able to set their status to Rảnh (Available), Bận (Busy), Không làm phiền (Do not disturb) or Vắng mặt (Away), and other users SHALL see it in real time.

#### Scenario: Set Do not disturb
- **WHEN** Hà sets Không làm phiền
- **THEN** within a few seconds Linh sees Hà's status as Không làm phiền

#### Scenario: All devices offline
- **WHEN** all of a user's devices disconnect
- **THEN** others see the user as Ngoại tuyến (Offline) within 60 seconds

### Requirement: Automatic presence [Wave: MVP]
The system SHALL show a Rảnh user as Bận while they are in a meeting or call and as Vắng mặt after 10 minutes without input, and SHALL restore Rảnh afterwards.

#### Scenario: In a meeting
- **GIVEN** a user is Rảnh
- **WHEN** they join a meeting and later leave it
- **THEN** others see Bận during the meeting and Rảnh after it

#### Scenario: Manual status wins
- **GIVEN** a user set Không làm phiền
- **WHEN** they join a meeting
- **THEN** their status stays Không làm phiền

### Requirement: Status message [Wave: MVP]
A user SHALL be able to set a status message with an optional expiry, and the message SHALL disappear at expiry.

#### Scenario: Message expires
- **WHEN** a user sets "Đang công tác Đà Nẵng" until 17:00
- **THEN** others see it next to the user's name until 17:00 and not after

#### Scenario: Message too long
- **WHEN** a user enters a message over 280 characters
- **THEN** it is not saved and the limit is shown

### Requirement: OS notifications [Wave: MVP]
The desktop SHALL show an operating system notification for a new message, mention, incoming call or meeting start while VietMeet is not the focused window, and clicking it SHALL open the related chat, post, call or meeting.

#### Scenario: Click a message notification
- **GIVEN** VietMeet is minimised
- **WHEN** Hà sends Linh a message and Linh clicks the notification
- **THEN** VietMeet comes to the front with that chat open

#### Scenario: Do not disturb
- **GIVEN** the user's status is Không làm phiền
- **WHEN** a message arrives
- **THEN** no OS notification is shown and the item still appears in Activity

### Requirement: Mute a chat or channel [Wave: MVP]
A user SHALL be able to mute a chat or channel so that new messages there do not produce OS notifications, except mentions of that user.

#### Scenario: Muted channel
- **GIVEN** the user muted a channel
- **WHEN** a post arrives there
- **THEN** no OS notification is shown

#### Scenario: Mention in a muted channel
- **WHEN** someone mentions the user in the muted channel
- **THEN** an OS notification is shown

### Requirement: F-Eco notification forwarding [Wave: MVP]
When a user has no VietMeet device connected, the system SHALL forward mentions, missed calls and meeting invitations to the user's F-Eco notifications.

#### Scenario: Offline user is mentioned
- **GIVEN** Linh has no VietMeet device connected
- **WHEN** Hà mentions Linh
- **THEN** one F-Eco notification is sent to Linh

#### Scenario: F-Eco unavailable
- **WHEN** the F-Eco notification service fails
- **THEN** the forward is retried later and the Activity item is unaffected

### Requirement: Profile menu behaviour [Wave: MVP]
The profile menu SHALL open below the top bar, SHALL scroll inside the window when it is taller than the space, SHALL keep "Đăng xuất" in view, and SHALL close on Escape or a click outside it.

#### Scenario: Short window
- **WHEN** the user opens the menu in a 720 px high window
- **THEN** the menu ends inside the window, the theme button stays visible and "Đăng xuất" is visible

#### Scenario: Dismiss
- **GIVEN** the menu is open
- **WHEN** the user presses Escape, or clicks outside the menu
- **THEN** the menu closes

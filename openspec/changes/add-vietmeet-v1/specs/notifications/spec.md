## ADDED Requirements

### Requirement: Centralized Activity feed and unread filters [Wave: MVP]

The desktop client SHALL provide an `Hoạt động` (Activity) feed aggregating @mentions, thread replies, reactions, missed calls, file comments, and lobby/meeting alerts, with quick filters (`Chưa đọc`, `@Nhắc đến`, `Cuộc gọi nhỡ`) and one-click navigation to the source context.

#### Scenario: Clicking an Activity mention opens the exact message

- **WHEN** a user clicks an `@mention` item in the Activity feed
- **THEN** VietMeet navigates directly to the target chat or channel thread, scrolls to and highlights the referenced message, and marks the Activity item as read.

### Requirement: Native OS notifications, Do Not Disturb, and F-Eco forwarding [Wave: MVP]

The desktop client SHALL deliver native OS notifications (Windows/macOS/Linux) for incoming calls, direct messages, @mentions, and imminent meetings, SHALL suppress non-urgent popups when the user's status is `Do Not Disturb` or during muted channels/quiet hours, SHALL focus the target chat or meeting via deep link on click, and SHALL forward eligible alerts to F-Eco's notification channel when configured.

#### Scenario: Suppressing popups during Do Not Disturb

- **WHEN** a user is in `Do Not Disturb` (including while sharing their screen in a meeting) and receives a normal chat message
- **THEN** the desktop client records the unread badge in the Activity feed without displaying a distracting OS toast popup.

## ADDED Requirements

### Requirement: Threaded side-replies and scheduled send [Wave: Beta]

The system SHALL support collapsing replies in busy group chats into a side thread panel and SHALL allow users to schedule a message for delivery at a future local timestamp (`Asia/Ho_Chi_Minh` default).

#### Scenario: Scheduling a chat message for later

- **WHEN** a user schedules a chat message for `09:00` the next morning
- **THEN** the server holds the message in `scheduled` state (editable or cancellable by the author) and delivers it automatically at `09:00` local time.

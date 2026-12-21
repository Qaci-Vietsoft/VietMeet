# activity Specification

## Purpose

Unified activity feed for mentions, replies, reactions, and missed calls, with filtering, read state, and source navigation.

## Requirements

### Requirement: Activity feed [Wave: MVP]
The system SHALL add an item to a user's Activity feed when someone @mentions them, replies to or quotes their message or post, reacts to their message, comments on a file they shared, or calls them without an answer.

#### Scenario: Mention creates an item
- **WHEN** Hà mentions Linh in a group chat
- **THEN** Linh's Activity shows "Hà đã nhắc đến bạn" with the chat name and the start of the message

#### Scenario: Own actions create no item
- **WHEN** a user reacts to their own message
- **THEN** no Activity item is created

#### Scenario: Missed call
- **WHEN** a 1:1 call to a user ends without being answered
- **THEN** the callee's Activity shows a missed call item

#### Scenario: Source removed
- **GIVEN** an Activity item points to a message
- **WHEN** the author deletes that message
- **THEN** the item stays and opening it shows "Tin nhắn đã bị xóa"

### Requirement: Open the source from Activity [Wave: MVP]
Choosing an Activity item SHALL open the chat, channel post, file or call history entry it refers to, scrolled to the referenced item.

#### Scenario: Open a mention
- **WHEN** the user chooses a mention item
- **THEN** the chat opens with the mentioning message highlighted

#### Scenario: No longer a member
- **GIVEN** the user left the chat after the item was created
- **WHEN** they choose the item
- **THEN** VietMeet says they no longer have access and opens nothing

### Requirement: Activity filters [Wave: MVP]
The Activity tab SHALL filter the feed to Chưa đọc (unread), @Nhắc đến (mentions), Trả lời (replies), Biểu cảm (reactions) or Cuộc gọi nhỡ (missed calls).

#### Scenario: Filter mentions
- **GIVEN** the feed has two mentions and three reactions
- **WHEN** the user selects @Nhắc đến
- **THEN** only the two mention items are shown

#### Scenario: Filter with no results
- **WHEN** the user selects Cuộc gọi nhỡ and has none
- **THEN** an empty state "Không có cuộc gọi nhỡ" is shown

### Requirement: Activity read state [Wave: MVP]
The system SHALL mark an Activity item read when it is opened or when the user marks all as read, and SHALL show the unread count on the Activity button.

#### Scenario: Open an item
- **GIVEN** the Activity button shows 3
- **WHEN** the user opens one unread item
- **THEN** the button shows 2 on all of the user's devices

#### Scenario: Mark all as read
- **WHEN** the user chooses "Đánh dấu tất cả là đã đọc"
- **THEN** every item is read and the count disappears

### Requirement: Viewing the feed clears its badge [Wave: MVP]
The system SHALL mark the loaded Activity items read when the user leaves the Hoạt động tab, so the unread count on its button clears.

#### Scenario: Badge after viewing
- **GIVEN** the Activity button shows 1
- **WHEN** the user opens Hoạt động, then another tab
- **THEN** the button shows no count and the item is read

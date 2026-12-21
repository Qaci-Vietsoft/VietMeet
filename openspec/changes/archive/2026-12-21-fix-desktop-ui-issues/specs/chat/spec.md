## ADDED Requirements

### Requirement: Chat list contents and order [Wave: MVP]
The Trò chuyện list SHALL show direct and group chats and meeting chats that have at least one message, SHALL NOT show team channels, and SHALL keep its order while the pointer is over it.

#### Scenario: Channels are not in the chat list
- **GIVEN** the user is in a team with a channel that has messages
- **WHEN** the user opens Trò chuyện
- **THEN** the channel is not listed, and it is listed under Nhóm

#### Scenario: Meeting chat without messages
- **WHEN** the user starts a meeting and nobody has written in its chat
- **THEN** no meeting chat appears in the list

#### Scenario: Meeting chat with messages
- **GIVEN** somebody wrote in the chat of a meeting
- **THEN** the meeting chat appears in the list, ordered by its latest message

#### Scenario: No reshuffle under the pointer
- **GIVEN** the pointer is over the list
- **WHEN** a message arrives in a chat that is not first
- **THEN** the rows stay where they are, and the list reorders after the pointer leaves it

### Requirement: Message actions [Wave: MVP]
A message SHALL offer "Cảm xúc" and "Trả lời" in its action row, and pin, edit and delete in a "…" menu, so the row stays on one line.

#### Scenario: Own message at a narrow width
- **WHEN** the window is 1100 px wide and the user's own edited message is shown
- **THEN** the action row is one line and "Xóa" is in the "…" menu

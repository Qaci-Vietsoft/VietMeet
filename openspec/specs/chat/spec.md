# chat Specification

## Purpose

Real-time 1:1 and group chat, rich formatting, mentions, reactions, pins, edit/delete, drafts, offline sync, and Vietnamese unaccented search.

## Requirements

### Requirement: Start a 1:1 or group chat [Wave: MVP]
A signed-in user SHALL be able to start a 1:1 chat with one other user or a group chat with two to 250 other users of the same organisation.

#### Scenario: Start a 1:1 chat
- **GIVEN** a signed-in user and another user of the same organisation
- **WHEN** the user starts a chat with that person
- **THEN** a 1:1 chat with both members opens and appears in both users' chat lists

#### Scenario: Reopen an existing 1:1 chat
- **GIVEN** a 1:1 chat between two users already exists
- **WHEN** either of them starts a chat with the other again
- **THEN** the existing chat opens and no second 1:1 chat is created

#### Scenario: Start a group chat with a name
- **WHEN** a user starts a chat with three other people and names it "Dự án Sen"
- **THEN** a group chat named "Dự án Sen" with four members appears in every member's chat list

#### Scenario: Unknown member
- **WHEN** a user starts a chat with a user id that does not exist in the organisation
- **THEN** no chat is created and the user sees that the person was not found

### Requirement: Real-time message delivery [Wave: MVP]
The system SHALL deliver a sent chat message to every member's connected devices in the order the server committed it.

#### Scenario: Two members online
- **GIVEN** two members of a chat are online
- **WHEN** one sends "Chào buổi sáng"
- **THEN** the other sees the message without refreshing, after any message committed before it

#### Scenario: Same user on two devices
- **GIVEN** a user is signed in on two devices
- **WHEN** they send a message from one device
- **THEN** the message appears once on the other device

#### Scenario: Non-member
- **WHEN** a user who is not a member of a chat tries to read or send messages in it
- **THEN** the request is refused and no message content is returned

#### Scenario: Empty message
- **WHEN** a user tries to send a message that is empty or only whitespace
- **THEN** nothing is sent

### Requirement: Catch up after reconnecting [Wave: MVP]
A client that reconnects SHALL receive every chat change committed while it was disconnected, in order and without duplicates.

#### Scenario: Messages arrive while disconnected
- **GIVEN** a client was disconnected while three messages were committed in a chat
- **WHEN** it reconnects
- **THEN** it shows the three messages in order and no message twice

#### Scenario: Unacknowledged send is retried
- **GIVEN** a client sent a message and the connection dropped before the server confirmed it
- **WHEN** the client reconnects and sends it again with the same client message id
- **THEN** the chat contains the message exactly once

### Requirement: Markdown formatting [Wave: MVP]
The system SHALL render a message's bold, italic, bulleted and numbered lists, inline code, code blocks and links from Markdown source.

#### Scenario: Formatted message
- **WHEN** a user sends `**Hạn chót** thứ Sáu` followed by a code block
- **THEN** recipients see "Hạn chót" in bold and the code block in a monospace box

#### Scenario: Raw HTML is not rendered
- **WHEN** a message contains `<b>x</b>` or a `javascript:` link
- **THEN** the HTML is shown as text and the link is not clickable

### Requirement: @mentions [Wave: MVP]
A user SHALL be able to mention a member of the conversation with `@`, and the mentioned member SHALL be notified of the mention.

#### Scenario: Mention a member
- **WHEN** a user types `@Lin`, picks "Linh Trần" from the suggestions and sends
- **THEN** the message shows the highlighted name and Linh receives a mention in Activity

#### Scenario: Mention a non-member
- **WHEN** a message mentions a user who is not a member of the chat
- **THEN** the name is shown as plain text and that user receives no mention

### Requirement: Reactions [Wave: MVP]
A member SHALL be able to add or remove one of each emoji reaction on a message, and members SHALL see the count per emoji.

#### Scenario: Two members react
- **WHEN** two members add 👍 to a message
- **THEN** every member sees 👍 2 under the message

#### Scenario: Remove a reaction
- **GIVEN** a member reacted 👍
- **WHEN** they choose 👍 again
- **THEN** their reaction is removed and the count drops by one

### Requirement: Quote reply [Wave: MVP]
A member SHALL be able to reply to a message with a quote of it shown above the reply.

#### Scenario: Reply with quote
- **WHEN** a member replies to "Họp lúc 9 giờ?" with "Đồng ý"
- **THEN** the reply shows the quoted author and text, and choosing the quote scrolls to the original

#### Scenario: Original deleted
- **GIVEN** a reply quotes a message that was later deleted
- **THEN** the quote reads "Tin nhắn đã bị xóa"

### Requirement: Pin messages [Wave: MVP]
A member SHALL be able to pin and unpin messages, and pinned messages SHALL be listed at the top of the chat.

#### Scenario: Pin a message
- **WHEN** a member pins a message
- **THEN** every member sees it in the chat's pinned list

#### Scenario: Pin limit
- **GIVEN** a chat already has 20 pinned messages
- **WHEN** a member pins another
- **THEN** the pin is refused and the member is told to unpin one first

### Requirement: Edit a sent message [Wave: MVP]
The author SHALL be able to edit their own message, and members SHALL see the new text with the label "Đã chỉnh sửa".

#### Scenario: Author edits
- **WHEN** the author changes "9 giờ" to "10 giờ"
- **THEN** every member sees "10 giờ" with "Đã chỉnh sửa"

#### Scenario: Someone else tries to edit
- **WHEN** a member edits a message they did not write
- **THEN** the edit is refused and the message is unchanged

### Requirement: Delete a sent message [Wave: MVP]
The author SHALL be able to delete their own message, and members SHALL see "Tin nhắn đã bị xóa" in its place.

#### Scenario: Author deletes
- **WHEN** the author deletes a message
- **THEN** members see "Tin nhắn đã bị xóa" in its place and its text, reactions and pin are gone

#### Scenario: Delete twice
- **GIVEN** a message is already deleted
- **WHEN** the author deletes it again
- **THEN** the request succeeds and nothing changes

### Requirement: Local version history of edited messages [Wave: MVP]
The desktop SHALL keep each previous text of a message edited on or received by that device and SHALL show the versions on request.

#### Scenario: View previous versions
- **GIVEN** a message was edited twice while the device was syncing
- **WHEN** the user opens its version history
- **THEN** the three texts are listed newest first with their times

#### Scenario: Version history after delete
- **GIVEN** a message with local versions is deleted by its author
- **THEN** the device removes the stored versions of that message

### Requirement: Drafts [Wave: MVP]
The desktop SHALL keep an unsent draft per conversation across switching conversations and restarting the app.

#### Scenario: Restart with a draft
- **GIVEN** a user typed text in a chat without sending
- **WHEN** they quit and reopen VietMeet and open that chat
- **THEN** the text is back in the composer

#### Scenario: Draft cleared on send
- **WHEN** the user sends the draft
- **THEN** the composer is empty after restarting

### Requirement: Read chats offline [Wave: MVP]
The desktop SHALL show cached chats and messages for the signed-in account when the server cannot be reached.

#### Scenario: Open the app without network
- **GIVEN** the user synced chats earlier
- **WHEN** they open VietMeet with no network
- **THEN** the chat list and loaded messages are shown with an offline notice

#### Scenario: Another account on the same machine
- **GIVEN** account A cached chats on a machine
- **WHEN** account B signs in on that machine
- **THEN** B sees none of A's cached data

### Requirement: Send while offline [Wave: MVP]
The desktop SHALL queue messages sent while offline and deliver them once each, in the order sent, when the connection returns.

#### Scenario: Two messages sent offline
- **GIVEN** the device is offline
- **WHEN** the user sends "Một" then "Hai"
- **THEN** both show as pending, and after reconnecting members receive "Một" then "Hai" once each

#### Scenario: Queued message rejected
- **GIVEN** a message was queued while offline
- **WHEN** the server refuses it on reconnect because the user left the chat
- **THEN** the message is marked as not sent with a retry or delete choice, and later queued messages are still sent

### Requirement: Vietnamese unaccented search [Wave: MVP]
The system SHALL find messages, people and file names whose text matches the query when diacritics and case are ignored.

#### Scenario: Search without diacritics online
- **WHEN** a user searches `bien ban hop`
- **THEN** results include messages containing "Biên bản họp" from chats and channels the user can read

#### Scenario: Search offline
- **GIVEN** the device is offline
- **WHEN** the user searches `hop du an`
- **THEN** cached messages containing "họp dự án" are listed with a note that results are from this device only

#### Scenario: Result in a chat the user left
- **GIVEN** a message matches the query but the user is no longer a member of its chat
- **THEN** the online result list does not include it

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

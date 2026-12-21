# teams-channels Specification

## Purpose

Teams, membership and roles, standard and private channels, threaded posts, announcements, notes, and pinned links.

## Requirements

### Requirement: Create a team [Wave: MVP]
A signed-in user SHALL be able to create a team, becoming its first owner, and the team SHALL have a General channel.

#### Scenario: Create a team
- **WHEN** a user creates the team "Phòng Kế toán"
- **THEN** the team appears in their Teams list with them as owner and a channel "Chung"

#### Scenario: Name missing
- **WHEN** a user creates a team with an empty name
- **THEN** no team is created and the name field shows an error

### Requirement: Team membership and roles [Wave: MVP]
A team owner SHALL be able to add and remove members and to make a member an owner or an owner a member.

#### Scenario: Add a member
- **WHEN** an owner adds Linh
- **THEN** Linh sees the team and its standard channels

#### Scenario: Member tries to add someone
- **WHEN** a member who is not an owner adds a user
- **THEN** the request is refused

#### Scenario: Last owner
- **GIVEN** a team has one owner
- **WHEN** that owner demotes themself or leaves
- **THEN** the change is refused until another owner exists

### Requirement: Standard channels [Wave: MVP]
A team member SHALL be able to create a standard channel that every team member can see and post in.

#### Scenario: Create a standard channel
- **WHEN** a member creates channel "Báo cáo tuần"
- **THEN** every team member sees it in the team

#### Scenario: Duplicate name
- **WHEN** a member creates a channel with the same name as an existing channel in the team, ignoring case
- **THEN** no channel is created and the name is reported as taken

### Requirement: Private channels [Wave: MVP]
A team member SHALL be able to create a private channel whose existence, posts, files and notes are visible only to its members.

#### Scenario: Non-member of the private channel
- **GIVEN** a private channel with members Hà and Linh in a team that also includes Minh
- **WHEN** Minh opens the team or searches
- **THEN** Minh sees neither the channel nor its content

#### Scenario: Removed from the team
- **WHEN** a user is removed from the team
- **THEN** they also lose access to its private channels

### Requirement: Threaded channel posts [Wave: MVP]
A channel member SHALL be able to start a post and reply to a post, and replies SHALL be shown under their post.

#### Scenario: Reply to a post
- **WHEN** Linh replies to Hà's post
- **THEN** the reply shows under that post and the post moves to the bottom of the channel as most recently active

#### Scenario: Reply to a reply
- **WHEN** a member replies to a reply
- **THEN** the new reply is added to the same post thread, quoting the reply

### Requirement: Announcements [Wave: MVP]
A channel member SHALL be able to publish a post as an announcement with a headline shown as a highlighted banner.

#### Scenario: Publish an announcement
- **WHEN** a member posts an announcement with headline "Nghỉ Tết"
- **THEN** the post shows a banner with "Nghỉ Tết" above its body

#### Scenario: Announcement without headline
- **WHEN** a member publishes an announcement with an empty headline
- **THEN** it is not published and the headline field shows an error

### Requirement: Lock replies [Wave: MVP]
The author of a post or a team owner SHALL be able to restrict replies to the post to team owners.

#### Scenario: Member replies to a locked post
- **GIVEN** a post with replies locked
- **WHEN** a member who is not an owner replies
- **THEN** the reply is refused and the reply box says replies are limited

### Requirement: Channel Notes tab [Wave: MVP]
A channel SHALL have a Notes tab with one Markdown note that members can edit and whose previous versions the desktop keeps locally.

#### Scenario: Edit the note
- **WHEN** a member saves the note
- **THEN** other members see the new text and the device keeps the previous version

#### Scenario: Concurrent edit
- **GIVEN** two members opened the same note version
- **WHEN** both save
- **THEN** the second save is refused as outdated and that member can reload or copy their text

### Requirement: Pinned links [Wave: MVP]
A channel member SHALL be able to pin an HTTPS link as a tab of the channel.

#### Scenario: Pin an HTTPS link
- **WHEN** a member pins `https://example.vn/bao-cao` named "Báo cáo"
- **THEN** a "Báo cáo" tab appears and opens the link in the system browser

#### Scenario: Non-HTTPS link
- **WHEN** a member pins `http://` or `file://` link
- **THEN** the pin is refused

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

## ADDED Requirements

### Requirement: Teams and standard or private channels [Wave: MVP]

The system SHALL allow authorized users to create and manage Teams (`GET/POST /teams`) with `Owner` and `Member` roles, and organize work into Standard channels (visible to all team members) and Private channels (restricted to an explicit member subset) (`GET/POST /teams/{id}/channels`).

#### Scenario: Private channel membership enforcement

- **WHEN** a team member who is not in a Private channel requests `GET /channels/{id}/posts`
- **THEN** the API responds with `403 Forbidden` and the channel is hidden from that user's sidebar.

### Requirement: Threaded channel posts and announcements [Wave: MVP]

The system SHALL organize channel conversations into top-level posts with nested reply threads (`GET/POST /channels/{id}/posts`), supporting Announcement banners with headline styling and optional reply restrictions (moderators only).

#### Scenario: Replying to a channel announcement

- **WHEN** a team member replies to a channel post
- **THEN** the reply is nested under the parent post thread and notifies thread participants without creating a new top-level post.

### Requirement: Channel tabs, files, and collaborative notes [Wave: MVP]

Every channel SHALL provide built-in `Bài viết` (Posts), `Tệp` (Files), and `Ghi chú` (Wiki/Notes) tabs (`GET/PUT /channels/{id}/notes`), with local version history for channel notes and the ability to pin safe external HTTPS link tabs without executing third-party code.

#### Scenario: Editing channel notes with version history

- **WHEN** a channel member updates the channel's `Ghi chú` tab
- **THEN** the updated Markdown content is saved to the server, synced to members, and a revision snapshot is retained in version history.

### Requirement: Shared cross-team or cross-organization channels [Wave: GA]

The system SHALL support Shared channels that allow selected members from other teams or approved partner organizations to collaborate inside a single channel without granting access to the parent team.

#### Scenario: Inviting an external partner to a shared channel

- **WHEN** a team owner adds an approved partner user to a Shared channel
- **THEN** the partner sees only that Shared channel in their Teams sidebar and cannot access sibling channels in the parent team.

## ADDED Requirements

### Requirement: Instant and scheduled meetings with shareable join links [Wave: MVP]

The system SHALL allow users to start instant meetings ("Họp ngay") or schedule meetings (`POST /meetings`), generating a unique room code, an HTTPS join URL (`https://<host>/m/{code}`), and a desktop deep link (`vietmeet://join/{code}`) that opens VietMeet directly to the pre-join screen.

#### Scenario: Joining a meeting via deep link

- **WHEN** a user opens `vietmeet://join/{code}`
- **THEN** VietMeet comes to the foreground, fetches room metadata via `GET /meetings/{code}`, and displays the pre-join device check screen.

### Requirement: Lobby (waiting room) and meeting roles [Wave: MVP]

The system SHALL enforce meeting roles (`Host`, `Co-host`, `Presenter`, `Attendee`) and a configurable Lobby (`Everyone bypasses`, `Org members bypass`, `Only host bypasses`). The API SHALL NOT mint a LiveKit media JWT (`POST /meetings/{code}/join`) until the participant is admitted past the lobby.

#### Scenario: External or unapproved participant held in lobby

- **WHEN** a participant subject to the lobby policy requests to join a meeting
- **THEN** the API places them in `waiting` state without issuing a LiveKit token, notifies the Host/Co-host in real time, and issues a LiveKit token only after `POST /meetings/{code}/lobby/{user_id}/admit` is invoked.

### Requirement: Video layouts, hand raise, live reactions, meeting chat, and attendance [Wave: MVP]

During a meeting, the desktop client SHALL render remote video streams via `wgpu` textures in `Gallery` and `Active Speaker / Spotlight` layouts (with pinning and simulcast layer adaptation), SHALL provide hand raise (ordered queue), ephemeral live emoji reactions, persistent meeting chat, and SHALL allow hosts to export an attendance CSV report (`GET /meetings/{code}/attendance`) containing join/leave timestamps and total duration.

#### Scenario: Exporting meeting attendance report

- **WHEN** the meeting host clicks "Tải báo cáo điểm danh" after or during a meeting
- **THEN** the server returns a UTF-8 CSV file listing each participant's display name, join time, leave time, and duration.

### Requirement: Polls, moderated Q&A, breakout rooms, and whiteboard [Wave: Beta]

The system SHALL provide in-meeting Polls (`POST /meetings/{code}/polls`) with live results, structured Q&A (`POST /meetings/{code}/qa`) with upvoting and host moderation, Breakout rooms (`POST /meetings/{code}/breakouts`) allowing hosts to split/assign participants into sub-rooms and recall them to the main room, and a collaborative vector Whiteboard canvas synchronized over WebSocket/data channel.

#### Scenario: Splitting participants into breakout rooms and recalling them

- **WHEN** a host creates two breakout rooms, assigns attendees, and starts breakout sessions
- **THEN** assigned clients receive sub-room LiveKit tokens and seamlessly move into their sub-rooms, and return to the main room when the host closes breakouts.

### Requirement: Optional End-to-End Encryption (E2EE) for meetings [Wave: Beta]

The system SHALL allow hosts of private meetings to enable End-to-End Encryption using LiveKit Frame Cryptor (AES-GCM) with key distribution over VietMeet's authenticated channel, displaying a visible E2EE lock indicator and automatically disabling any server-side media processing (such as server-side Egress recording).

#### Scenario: Enabling E2EE disables server-side recording

- **WHEN** a host creates or starts a meeting with E2EE enabled
- **THEN** all desktop clients encrypt media frames end-to-end before sending to the LiveKit SFU and server-side Egress recording is blocked with a clear notice.

### Requirement: Together Mode and Webinar / Town Hall stage [Wave: GA]

The system SHALL support Together Mode (composited shared scene layout) and Webinar / Town Hall mode with participant registration, a dedicated presenter green room/stage, view-only attendee capacity scaling across multi-node LiveKit SFU, and moderated Q&A.

#### Scenario: Running a Webinar with view-only attendees

- **WHEN** a host starts a Webinar meeting
- **THEN** only Host and Presenter roles can publish audio/video/screen tracks while Attendees join in view-only mode and interact via moderated Q&A and reactions.

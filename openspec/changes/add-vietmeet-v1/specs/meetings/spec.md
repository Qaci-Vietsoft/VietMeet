## ADDED Requirements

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

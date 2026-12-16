## ADDED Requirements

### Requirement: OS voice dictation and read-aloud accessibility [Wave: Beta]

The desktop client SHALL integrate with native operating system voice dictation and text-to-speech read-aloud APIs so users can dictate chat messages or have selected messages read aloud.

#### Scenario: Reading a chat message aloud via OS TTS

- **WHEN** a user selects "Đọc to" on a chat message
- **THEN** the desktop client invokes the native OS speech synthesizer to read the message text.

### Requirement: Optional server-side Egress recording for organizations [Wave: GA]

The system SHALL support optional administrator-enabled server-side recording via LiveKit Egress stored in organization S3/MinIO object storage with access restricted to meeting participants, and SHALL automatically disable server-side recording in E2EE meetings.

#### Scenario: Server-side recording blocked in E2EE room

- **WHEN** a host attempts to start server-side cloud recording in a meeting with E2EE enabled
- **THEN** the system declines the request and instructs the host to use local recording instead.

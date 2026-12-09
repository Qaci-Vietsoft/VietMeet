## ADDED Requirements

### Requirement: Local-first meeting recording with mandatory consent banner [Wave: MVP]

The desktop client SHALL allow authorized roles (Host, Co-host, or Presenter when permitted by policy) to record meetings locally as `.webm` or `.mp4` files saved in `FECO_APP_DATA_DIR/recordings` (or a user-selected directory), and SHALL broadcast a recording-started signal so every participant sees a persistent, unmistakable recording banner before capture begins.

#### Scenario: Starting a local recording notifies all participants

- **WHEN** the meeting host clicks "Bắt đầu ghi hình"
- **THEN** the API broadcasts a recording state event to the room, all participants see a red "Cuộc họp đang được ghi hình" banner with a Leave option, and the host's client writes the local recording file until stopped.

### Requirement: Live captions and searchable transcripts via AI plug-in [Wave: Beta]

The system SHALL generate real-time speaker-attributed live captions and post-meeting searchable transcripts strictly through the user's configured AI plug-in (`crates/vietmeet-ai-plugin`, supporting local Whisper/faster-whisper, user's own API key, or MCP), storing transcripts locally under `FECO_APP_DATA_DIR` and optionally attaching them to the meeting chat.

#### Scenario: Enabling live captions with a local Whisper plug-in

- **WHEN** a participant enables "Phụ đề trực tiếp" with a local `whisper.cpp` plug-in configured
- **THEN** meeting audio is transcribed on-device with Vietnamese and English support, displayed as speaker-attributed captions in real time, and saved as a searchable transcript without transmitting audio to any third-party cloud.

### Requirement: OS voice dictation and read-aloud accessibility [Wave: Beta]

The desktop client SHALL integrate with native operating system voice dictation and text-to-speech read-aloud APIs so users can dictate chat messages or have selected messages and meeting summaries read aloud.

#### Scenario: Reading a chat message aloud via OS TTS

- **WHEN** a user selects "Đọc to" on a chat message
- **THEN** the desktop client invokes the native OS speech synthesizer to read the message text without requiring an external cloud AI key.

### Requirement: Optional server-side Egress recording for organizations [Wave: GA]

The system SHALL support optional administrator-enabled server-side recording via LiveKit Egress stored in organization S3/MinIO object storage with access restricted to meeting participants, and SHALL automatically disable server-side recording in E2EE meetings.

#### Scenario: Server-side recording blocked in E2EE room

- **WHEN** a host attempts to start server-side cloud recording in a meeting with E2EE enabled
- **THEN** the system declines the request and instructs the host to use local recording instead.

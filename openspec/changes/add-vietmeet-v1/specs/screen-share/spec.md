## ADDED Requirements

### Requirement: Full monitor and single-window screen sharing [Wave: MVP]

The desktop client SHALL allow Hosts and Presenters to share an entire display monitor or a specific application window using `livekit::webrtc::desktop_capturer`, displaying a clear border/toolbar indicator while sharing and a one-click "Dừng chia sẻ" control.

#### Scenario: Sharing a single application window

- **WHEN** a presenter clicks "Chia sẻ màn hình" and selects a specific application window
- **THEN** the client publishes a high-resolution screen-share video track to the LiveKit room and shows a floating "Đang chia sẻ" indicator with a Stop button.

### Requirement: System audio sharing and Presenter overlay modes [Wave: Beta]

The desktop client SHALL support sharing system/application audio alongside screen video (where supported by OS permissions on Windows and macOS) and SHALL provide Presenter layout modes (Side-by-Side and Standout camera overlay).

#### Scenario: Sharing a presentation with system audio

- **WHEN** a presenter enables "Chia sẻ âm thanh hệ thống" when starting a screen share
- **THEN** remote participants hear the shared audio track synchronized with the screen video.

### Requirement: Live screen annotation and opt-in remote control [Wave: GA]

The system SHALL allow participants (when permitted by the presenter) to draw temporary annotations over a shared screen and SHALL support opt-in remote control requests that the presenter must explicitly approve and can revoke instantaneously via `Esc` or toolbar button.

#### Scenario: Instant revocation of remote control

- **WHEN** a presenter presses `Esc` or clicks "Thu hồi quyền điều khiển" during an active remote-control session
- **THEN** all remote pointer and keyboard input events are terminated immediately on the presenter's machine.

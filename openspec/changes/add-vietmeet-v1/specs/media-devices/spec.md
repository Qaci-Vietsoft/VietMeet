## ADDED Requirements

### Requirement: Audio/video device enumeration, pre-join check, and hot-swap [Wave: MVP]

The desktop client SHALL enumerate system cameras, microphones, and speakers, SHALL present a pre-join preview screen with live mic level meter and camera preview before entering any meeting, and SHALL support switching devices mid-call (hot-swap) without dropping the WebRTC connection.

#### Scenario: Switching microphone during an active meeting

- **WHEN** a participant plugs in a USB headset and selects it in the in-meeting Device Settings panel
- **THEN** the client switches the published LiveKit audio track to the new microphone without disconnecting from the meeting.

### Requirement: Noise suppression, echo cancellation, and network quality indicator [Wave: MVP]

The desktop client SHALL enable acoustic echo cancellation (AEC), automatic gain control (AGC), and configurable noise suppression (Off / Auto / High) on microphone capture, and SHALL display a real-time network quality indicator (latency, packet loss, bitrate) while relying on LiveKit simulcast/dynacast to degrade video gracefully before dropping audio.

#### Scenario: Graceful bandwidth adaptation on poor connection

- **WHEN** a participant's available bandwidth drops below 500 kbps during a video meeting
- **THEN** the client displays a weak-network indicator, subscribes to lower simulcast layers (or pauses non-speaker video), and preserves clear voice audio.

### Requirement: Virtual background and background blur [Wave: Beta]

The desktop client SHALL provide local on-device background blur and custom static image virtual backgrounds processed before video encoding, with no video frames sent to external cloud services for segmentation.

#### Scenario: Enabling background blur on pre-join screen

- **WHEN** a user toggles "Làm mờ nền" in the pre-join preview
- **THEN** the local segmentation filter blurs the background in the preview and in the outgoing camera stream while keeping CPU/GPU overhead bounded.

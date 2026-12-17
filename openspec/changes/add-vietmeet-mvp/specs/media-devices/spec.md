## ADDED Requirements

### Requirement: Device check before joining [Wave: MVP]
The pre-join screen SHALL show the camera preview, a live microphone level and a speaker test sound, and let the user choose each device.

#### Scenario: Speaker test
- **WHEN** the user chooses "Thử loa"
- **THEN** a short sound plays on the selected speaker

#### Scenario: Microphone permission denied
- **GIVEN** the operating system denies microphone access
- **WHEN** the pre-join screen opens
- **THEN** it explains how to allow access and lets the user join with the microphone off

### Requirement: Switch devices during a meeting [Wave: MVP]
A participant SHALL be able to change microphone, speaker or camera during a meeting or call without leaving it.

#### Scenario: Switch to a headset
- **WHEN** the participant picks a newly connected headset as microphone and speaker
- **THEN** others keep hearing them, now from the headset, and the meeting continues

#### Scenario: Device unplugged
- **WHEN** the selected camera is unplugged
- **THEN** the camera turns off with a notice and the participant stays in the meeting

### Requirement: Noise suppression [Wave: MVP]
The desktop SHALL apply echo cancellation and noise suppression to the microphone by default and let the user turn noise suppression off.

#### Scenario: Default on first use
- **WHEN** a user joins a meeting for the first time
- **THEN** echo cancellation and noise suppression are on

#### Scenario: Setting remembered
- **WHEN** the user turns noise suppression off and rejoins
- **THEN** it is still off

### Requirement: Network indicator [Wave: MVP]
The meeting view SHALL show the user's connection quality as good, weak or lost.

#### Scenario: Weak network
- **WHEN** the user's connection quality drops
- **THEN** the indicator shows "Mạng yếu"

#### Scenario: Connection lost and back
- **WHEN** the connection is lost and returns within 30 seconds
- **THEN** the indicator shows "Mất kết nối" then returns to good without rejoining

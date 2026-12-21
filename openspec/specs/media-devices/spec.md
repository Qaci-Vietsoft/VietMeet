# media-devices Specification

## Purpose

Pre-join device check, in-call device switching, noise suppression, network quality indicator, and device settings.

## Requirements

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

### Requirement: Device settings panel in a meeting or call [Wave: MVP]
The meeting and call toolbar SHALL open a device settings panel, without leaving the meeting, with the choice of speaker, microphone and camera, a speaker volume and mute control, a speaker test, a live microphone level, a microphone volume control, a microphone mute control showing the current mute state, and a microphone test that plays back a short recording.

#### Scenario: Adjust devices without leaving
- **GIVEN** the participant is in a meeting or a 1:1 call
- **WHEN** the participant opens the device settings from the toolbar and picks another microphone, speaker or camera
- **THEN** the change applies at once and the participant is still in the meeting

#### Scenario: Mute state is visible
- **WHEN** the participant mutes the microphone from the panel
- **THEN** the panel and the toolbar both show the microphone as muted and others stop hearing the participant

#### Scenario: Test the microphone
- **WHEN** the participant starts the microphone test and speaks
- **THEN** the panel records a few seconds and plays them back on the chosen speaker, and nothing is sent to the others

#### Scenario: Volume cannot be changed on this system
- **GIVEN** the system gives the application no volume control
- **WHEN** the participant opens the panel
- **THEN** the volume sliders are replaced by a note pointing to the system sound settings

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

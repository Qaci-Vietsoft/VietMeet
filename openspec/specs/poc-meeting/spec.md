# poc-meeting Specification

## Purpose

Milestone 0 proof-of-concept desktop meeting capability: creating or joining a room by code with a display name, multi-participant audio/video and screen/window sharing, and persisted Vietnamese room chat.

## Requirements

### Requirement: Display-name meeting entry
A signed-in user SHALL be able to look up a meeting by code and join it under their account's display name.

#### Scenario: Two participants use the same name
- **GIVEN** an existing meeting
- **WHEN** two different users with the same display name join
- **THEN** each receives a distinct identity and credentials scoped to that room

#### Scenario: Same user joins from two devices
- **WHEN** one user joins the same meeting from two devices
- **THEN** both devices are in the meeting and the participant list shows the user once with two devices

#### Scenario: Room not found
- **WHEN** the supplied code is unknown
- **THEN** the service returns room_not_found and the desktop allows correcting the code

#### Scenario: Not signed in
- **WHEN** a client without a valid session asks to join
- **THEN** the service refuses and no media credentials are issued

#### Scenario: LiveKit unreachable
- **GIVEN** the API issued credentials but the SFU cannot be reached
- **WHEN** media connection fails
- **THEN** the desktop shows a retry action and preserves the meeting code and device choices

### Requirement: Native room media
Two to four desktop participants SHALL be able to exchange camera video and microphone audio with independent mute controls.

#### Scenario: Remote camera is published
- **WHEN** another participant enables their camera
- **THEN** their tile shows live video

#### Scenario: No camera
- **WHEN** a participant has no camera
- **THEN** pre-join offers entry with camera off and microphone available if present

### Requirement: Screen sharing
A participant SHALL be able to select a desktop or window to share and stop sharing.

#### Scenario: Share a window
- **WHEN** a participant chooses a window and starts sharing
- **THEN** other participants can see it until the sharer stops or leaves

### Requirement: Durable room chat
Participants SHALL receive committed room messages in order and be able to compose Vietnamese text.

#### Scenario: Confirm Vietnamese IME composition
- **WHEN** a participant confirms composition and sends “Tiếng Việt”
- **THEN** peers receive the committed text exactly once and see it in room history

#### Scenario: Reconnect after a dropped socket
- **GIVEN** messages were committed while a client was disconnected
- **WHEN** it reconnects after its last applied sequence and retries an unacknowledged send
- **THEN** it receives missing messages in sequence and the retry creates no duplicate

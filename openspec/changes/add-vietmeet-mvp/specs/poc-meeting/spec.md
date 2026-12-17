## MODIFIED Requirements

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

# calls Specification

## Purpose

1:1 audio/video calling, call ringing and timeout, call history, and speed dial.

## Requirements

### Requirement: Place a call [Wave: MVP]
A user SHALL be able to start an audio or video call with one person or with the members of a group chat, from the chat header or the Calls tab.

#### Scenario: Audio call from a 1:1 chat
- **WHEN** Hà chooses the audio call button in her chat with Linh
- **THEN** Linh's devices ring with Hà's name, and Hà hears ringing

#### Scenario: Callee offline
- **GIVEN** Linh has no device connected
- **WHEN** Hà calls her
- **THEN** Hà is told Linh is unavailable and Linh gets a missed call

### Requirement: Answer or decline a call [Wave: MVP]
The callee SHALL be able to accept the call with audio or video, or decline it, from any signed-in device, and the other devices SHALL stop ringing.

#### Scenario: Accept on one device
- **GIVEN** Linh is signed in on two devices
- **WHEN** she accepts on one
- **THEN** both parties are connected and the other device stops ringing

#### Scenario: Declined
- **WHEN** the callee declines
- **THEN** the caller sees "Không nhận cuộc gọi" and the call ends

#### Scenario: No answer
- **WHEN** nobody answers within 45 seconds
- **THEN** the call ends as missed for the callee

### Requirement: Call history [Wave: MVP]
The Calls tab SHALL list the user's calls with direction, the other party, time, duration and whether the call was missed, newest first.

#### Scenario: Missed call in history
- **WHEN** a user misses a call from Hà
- **THEN** the history shows an incoming missed call from Hà and a call-back button

#### Scenario: History on a second device
- **GIVEN** a call was made from one device
- **WHEN** the user opens the Calls tab on another device
- **THEN** the same call is listed

### Requirement: Speed dial [Wave: MVP]
A user SHALL be able to add people to a Speed dial list in the Calls tab and call them with one action.

#### Scenario: Add and call
- **WHEN** the user adds Linh to Speed dial and chooses her entry
- **THEN** an audio call to Linh starts

#### Scenario: Speed dial limit
- **GIVEN** the list has 50 entries
- **WHEN** the user adds another
- **THEN** the addition is refused

### Requirement: Call ended notice is shown once [Wave: MVP]
The app SHALL tell the user once that a call ended: if the Calls tab already showed the notice, it SHALL NOT appear again as a pop-up on another tab.

#### Scenario: Callee after the caller hangs up
- **GIVEN** the user answered a call and the caller ended it, so the app shows the Calls tab with "Cuộc gọi đã kết thúc."
- **WHEN** the user opens Trò chuyện
- **THEN** no "Cuộc gọi đã kết thúc" pop-up covers the chat

### Requirement: Speed dial from the call history [Wave: MVP]
The call history SHALL offer "+" on a 1:1 call to add the other person to Quay số nhanh.

#### Scenario: Add after a call
- **GIVEN** the user just finished a 1:1 call with Linh, who is not in Quay số nhanh
- **WHEN** the user chooses "+" on that call in the history
- **THEN** Linh is listed in Quay số nhanh

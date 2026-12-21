# recording Specification

## Purpose

Local meeting recording and pre-join/in-meeting recording notices.

## Requirements

### Requirement: Local meeting recording [Wave: MVP]
A participant allowed by the organisation's recording policy SHALL be able to record the meeting's audio, video and shared screen to a file on their own computer.

#### Scenario: Record and stop
- **WHEN** a permitted participant starts recording and stops after two minutes
- **THEN** a playable recording of about two minutes is saved in the folder they chose and VietMeet offers to open it

#### Scenario: Policy forbids recording
- **GIVEN** the organisation policy disallows recording
- **WHEN** a participant looks for the record action
- **THEN** recording cannot be started and the reason is shown

#### Scenario: Disk full
- **WHEN** the disk fills during recording
- **THEN** recording stops, the part written so far is kept playable and the participant is told why

### Requirement: Recording notice [Wave: MVP]
While anyone records, every participant SHALL see a red banner saying who is recording, and a participant joining during the recording SHALL see it before media connects.

#### Scenario: Notice shown to everyone
- **WHEN** Hà starts recording
- **THEN** every participant sees a red banner "Hà đang ghi hình cuộc họp" until Hà stops or leaves

#### Scenario: Joining during recording
- **GIVEN** a recording is in progress
- **WHEN** Linh joins
- **THEN** Linh's pre-join screen says the meeting is being recorded before she enters

#### Scenario: Recorder disconnects
- **WHEN** the recording participant's connection drops
- **THEN** the banner is removed for others within 30 seconds

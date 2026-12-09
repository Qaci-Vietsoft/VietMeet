## ADDED Requirements

### Requirement: 1:1 and group VoIP audio and video calls [Wave: MVP]

The system SHALL allow users to place 1:1 and group VoIP audio/video calls (`POST /calls`) directly from a chat, contact card, or the Calls tab, ringing recipients over WebSocket and OS notifications with Accept (audio/video) and Decline controls, and maintaining a searchable call history (outgoing, incoming, missed) plus Speed Dial contacts.

#### Scenario: Incoming 1:1 call ringing and acceptance

- **WHEN** user A initiates a video call to user B
- **THEN** user B receives an incoming call toast/notification with Accept Audio, Accept Video, and Decline actions, and accepting joins both users to a LiveKit call room with sub-second media setup.

### Requirement: Call hold, transfer, and voicemail [Wave: Beta]

The system SHALL allow users during an active 1:1 VoIP call to place the call on hold, perform a blind or consultative transfer to another organization member, and leave an audio voicemail message when a recipient does not answer or is in Do Not Disturb.

#### Scenario: Leaving voicemail on missed call

- **WHEN** a 1:1 call rings for 30 seconds without an answer
- **THEN** the caller is offered the option to record a short voicemail message stored in object storage and surfaced in the recipient's Calls → Voicemail list.

### Requirement: PSTN and SIP telephony explicitly out of scope [Wave: GA]

VietMeet SHALL NOT implement PSTN dial-in phone numbers, outbound telecom calling, or SIP trunking in v1 (MVP–GA); the Calls tab SHALL focus exclusively on IP-based VoIP calls within VietMeet and clearly omit a PSTN dial pad.

#### Scenario: No PSTN dial pad in Calls view

- **WHEN** a user opens the Calls tab in VietMeet
- **THEN** the interface presents Speed Dial, Contacts, Call History, and Voicemail (Beta) without PSTN phone-number dialing controls.

## MODIFIED Requirements

### Requirement: F-Eco lifecycle webhooks [Wave: MVP]
The server SHALL accept F-Eco `user.revoked` and `user.deleted` events signed the way V-Eco signs them, act on each event once, and reject events that are unsigned, wrongly signed, altered or stale.

#### Scenario: Consent revoked
- **WHEN** a valid `user.revoked` event arrives for a user
- **THEN** that user's VietMeet sessions end and their devices are signed out

#### Scenario: User deleted
- **WHEN** a valid `user.deleted` event arrives
- **THEN** the user's profile is removed from VietMeet and their messages show "Người dùng đã bị xóa" as author

#### Scenario: Same event delivered twice
- **WHEN** the same event arrives a second time, even with a newer signature
- **THEN** the server answers success and changes nothing

#### Scenario: Bad signature
- **WHEN** an event arrives with a missing or wrong signature
- **THEN** it is rejected and nothing changes

#### Scenario: Altered event
- **WHEN** an event arrives whose body or timestamp differs from what was signed
- **THEN** it is rejected and nothing changes

#### Scenario: Stale event
- **WHEN** a correctly signed event carries a timestamp more than five minutes from the server's clock
- **THEN** it is rejected and nothing changes

#### Scenario: Event of no interest
- **WHEN** a valid event of another type, or for a person unknown to VietMeet, arrives
- **THEN** the server answers success and changes nothing

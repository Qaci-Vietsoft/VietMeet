# admin-policies Specification

## Purpose

Organisation-level policy configuration and F-Eco lifecycle webhook handling.

## Requirements

### Requirement: Organisation policies [Wave: MVP]
An organisation administrator SHALL be able to set the default lobby setting for new meetings, whether participants may record, the file size limit and the organisation storage quota.

#### Scenario: Change the lobby default
- **WHEN** the administrator sets the lobby default to "Mọi người chờ ở phòng chờ"
- **THEN** meetings created afterwards start with that lobby setting and existing meetings keep theirs

#### Scenario: Non-administrator
- **WHEN** a user who is not an administrator changes a policy
- **THEN** the request is refused

#### Scenario: Invalid value
- **WHEN** the administrator sets a negative quota
- **THEN** the policy is not saved and the field shows an error

### Requirement: F-Eco lifecycle webhooks [Wave: MVP]
The server SHALL accept signed F-Eco `consent.revoked` and `user.deleted` events, act on each event id once, and reject unsigned or wrongly signed events.

#### Scenario: Consent revoked
- **WHEN** a valid `consent.revoked` event arrives for a user
- **THEN** that user's VietMeet sessions end and their devices are signed out

#### Scenario: User deleted
- **WHEN** a valid `user.deleted` event arrives
- **THEN** the user's profile is removed from VietMeet and their messages show "Người dùng đã bị xóa" as author

#### Scenario: Same event delivered twice
- **WHEN** the same event id arrives a second time
- **THEN** the server answers success and changes nothing

#### Scenario: Bad signature
- **WHEN** an event arrives with a missing or wrong signature
- **THEN** it is rejected and nothing changes

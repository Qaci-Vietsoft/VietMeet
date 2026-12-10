## ADDED Requirements

### Requirement: Workspace policies and no third-party code execution in MVP [Wave: MVP]

The system SHALL provide workspace administrator policies (`GET/PUT /admin/policies`) governing default lobby rules, who can create teams, who can record meetings, and maximum upload file sizes, and SHALL prohibit loading or executing third-party add-in code inside VietMeet in MVP.

#### Scenario: Enforcing organization lobby policy

- **WHEN** an administrator sets the workspace default lobby policy to `Org members bypass`
- **THEN** all newly created meetings default to holding non-organization participants in the lobby until admitted by the Host or Co-host.

### Requirement: F-Eco lifecycle webhooks and privacy compliance [Wave: MVP]

The backend SHALL expose a signed webhook endpoint (`POST /webhooks/feco`) that verifies F-Eco HMAC signatures, handles `consent.revoked` by revoking active user sessions and tokens immediately, and handles `user.deleted` idempotently by anonymizing or purging personal profile data while preserving referential integrity of team conversations according to org retention rules.

#### Scenario: Processing F-Eco user.deleted webhook idempotently

- **WHEN** F-Eco delivers a valid signed `user.deleted` webhook (including duplicate retries)
- **THEN** VietMeet revokes the user's sessions, anonymizes personal identifiers, logs the compliance action, and returns `200 OK` on both initial delivery and retries.

### Requirement: Safe webhook connectors and read-only link cards [Wave: Beta]

The system SHALL allow team owners to configure server-side incoming/outgoing HTTPS webhooks with signed payloads and read-only link preview cards without executing arbitrary third-party code inside the desktop client.

#### Scenario: Posting an automated CI notification via incoming webhook

- **WHEN** an external system sends a signed JSON payload to a channel's incoming webhook URL
- **THEN** VietMeet validates the token and renders a structured read-only card in the target channel.

### Requirement: Audit logs, retention policies, and compliance export [Wave: GA]

The system SHALL maintain append-only administrative audit logs (`GET /admin/audit-logs`) covering policy changes, team/channel lifecycle events, meeting recordings, and guest admissions, and SHALL support configurable message/file retention periods with compliance export.

#### Scenario: Administrator exports audit logs for a date range

- **WHEN** a workspace administrator queries `GET /admin/audit-logs` with a start and end timestamp
- **THEN** the API returns a tamper-evident paginated list of administrative and security events exportable to JSON/CSV.

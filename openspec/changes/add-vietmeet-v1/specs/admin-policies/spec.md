## ADDED Requirements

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

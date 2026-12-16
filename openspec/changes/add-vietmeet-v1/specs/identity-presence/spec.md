## ADDED Requirements

### Requirement: External guest identity and cross-org boundary [Wave: Beta]

The system SHALL support authenticated or link-verified external guest accounts with explicit visual `Guest` badges, restricted workspace visibility (only invited meetings or channels), and mandatory lobby admission unless exempted by organization policy.

#### Scenario: Guest badge and scoped access

- **WHEN** an external guest joins an invited meeting or channel
- **THEN** the UI displays a `Guest` badge next to their name and the API denies access to any team, directory, or file outside the explicitly invited resource.

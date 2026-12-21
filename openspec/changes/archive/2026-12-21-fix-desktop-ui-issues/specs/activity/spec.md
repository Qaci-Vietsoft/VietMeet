## ADDED Requirements

### Requirement: Viewing the feed clears its badge [Wave: MVP]
The system SHALL mark the loaded Activity items read when the user leaves the Hoạt động tab, so the unread count on its button clears.

#### Scenario: Badge after viewing
- **GIVEN** the Activity button shows 1
- **WHEN** the user opens Hoạt động, then another tab
- **THEN** the button shows no count and the item is read

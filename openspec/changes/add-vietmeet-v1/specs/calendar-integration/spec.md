## ADDED Requirements

### Requirement: VietCalendar Room Provisioning API (pairwise-sub safe) [Wave: Beta]

The backend SHALL expose an authenticated room provisioning API (`POST /integrations/calendar/rooms`, `PATCH/DELETE /integrations/calendar/rooms/{external_event_id}`) that allows VietCalendar to attach, update, and cancel VietMeet online meeting rooms on calendar events. Correlation SHALL use `external_event_id` and verified organizer email—never F-Eco pairwise `sub`.

#### Scenario: VietCalendar attaches a VietMeet room to a new event

- **WHEN** VietCalendar calls `POST /integrations/calendar/rooms` with `{ external_event_id, title, starts_at, ends_at, organizer_email, lobby_policy }`
- **THEN** VietMeet idempotently provisions a room and returns `{ room_id, code, join_url, deep_link }` where `deep_link` is `vietmeet://join/{code}` so VietCalendar can store and display the "Tham gia VietMeet" button.

#### Scenario: User clicks VietMeet link inside VietCalendar

- **WHEN** a user clicks the attached VietMeet meeting link on a VietCalendar event
- **THEN** the OS invokes `vietmeet://join/{code}`, launching or focusing VietMeet directly on the pre-join screen for that room.

### Requirement: Two-way calendar schedule display with VietCalendar [Wave: Beta]

When connected to VietCalendar, VietMeet's `Lịch họp` tab SHALL display synced VietCalendar meetings alongside native VietMeet meetings and respect RSVP state without duplicating VietCalendar's lunar calendar, holiday, or physical room-booking engines.

#### Scenario: Synced VietCalendar event appears in VietMeet

- **WHEN** a user schedules an event with a VietMeet room in VietCalendar
- **THEN** the event appears in VietMeet's `Lịch họp` tab with a one-click "Tham gia" action and updates automatically if rescheduled in VietCalendar.

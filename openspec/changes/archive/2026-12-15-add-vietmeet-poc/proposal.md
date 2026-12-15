## Why

Validate native media, screen capture and Vietnamese text input before committing the larger v1 UI and backend. VS-FEAT-01 tab VietMeet has zero rows. The owner reversed the exclusion on Ý xuyên suốt row 13. This change covers WBS 9, Milestone 0 tasks 0.1–0.5.

## What Changes

Deliver one local stack, a three-platform native desktop build and a display-name meeting with media and durable chat for two to four clients.

## Capabilities

### New Capabilities

- `poc-meeting` covers joining, media controls and reconnectable room chat.

## Impact

The workspace, HTTP and WebSocket contracts, native build dependencies and developer infrastructure become shared inputs for Backend and Frontend. SSO, lobby, teams/channels, files, recording, calendar, packaging and installers stay outside this change.

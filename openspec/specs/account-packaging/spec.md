# account-packaging Specification

## Purpose

F-Eco OAuth sign-in, OS credential store session persistence, per-account local data isolation, and F-Launcher packaging/update rules.

## Requirements

### Requirement: F-Eco sign-in [Wave: MVP]
The desktop SHALL sign the user in with their F-Eco account, using the launch code when started from F-Launcher and a browser sign-in otherwise, without asking for an F-Eco password inside VietMeet.

#### Scenario: Started from F-Launcher
- **WHEN** F-Launcher starts VietMeet with a valid launch code
- **THEN** the user is signed in without any prompt

#### Scenario: Launch code expired
- **WHEN** the launch code is expired or already used
- **THEN** VietMeet offers browser sign-in instead

### Requirement: Session kept in the OS credential store [Wave: MVP]
The desktop SHALL keep the user's session secret only in the operating system credential store and SHALL resume the session at the next start without signing in again.

#### Scenario: Restart
- **WHEN** a signed-in user quits and reopens VietMeet
- **THEN** they are signed in without a prompt

#### Scenario: Sign out
- **WHEN** the user signs out
- **THEN** the stored secret is removed and the next start asks for sign-in

#### Scenario: Session revoked
- **GIVEN** the server revoked the session
- **WHEN** VietMeet starts
- **THEN** it asks the user to sign in again and keeps their cached data

### Requirement: Per-account local data [Wave: MVP]
The desktop SHALL store cached data, drafts and local version history in a folder per account under `FECO_APP_DATA_DIR`.

#### Scenario: Two accounts
- **WHEN** two accounts use VietMeet on the same machine
- **THEN** each account's data is in its own folder and neither sees the other's

### Requirement: Development sign-in [Wave: MVP]
The server SHALL accept development sign-in by name and email only when it is started in development mode.

#### Scenario: Development mode off
- **GIVEN** the server is not in development mode
- **WHEN** a client calls development sign-in
- **THEN** the request is refused as not found

### Requirement: Updates only through F-Launcher [Wave: MVP]
The packaged desktop app SHALL contain no self-updater and SHALL be installed and updated only through F-Launcher.

#### Scenario: Release package
- **WHEN** the release package is inspected
- **THEN** it includes the F-Launcher app manifest and makes no update check of its own

#### Scenario: Started outside F-Launcher
- **WHEN** a user starts the installed app directly
- **THEN** VietMeet runs normally and makes no update check of its own

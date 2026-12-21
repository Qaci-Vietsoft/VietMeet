# account-packaging Specification

## Purpose

F-Eco OAuth sign-in, OS credential store session persistence, per-account local data isolation, and F-Launcher packaging/update rules.

## Requirements

### Requirement: F-Eco sign-in [Wave: MVP]
The desktop SHALL sign the user in with their F-Eco (V-Eco) account through the standard OpenID Connect authorization code flow with PKCE, using the launch code when started from F-Launcher and a browser sign-in otherwise, without asking for an F-Eco password inside VietMeet.

#### Scenario: Started from F-Launcher
- **WHEN** F-Launcher starts VietMeet with a valid launch code
- **THEN** the user is signed in without any prompt

#### Scenario: Launch code expired
- **WHEN** the launch code is expired or already used
- **THEN** VietMeet offers browser sign-in instead

#### Scenario: Launch code but no consent yet
- **GIVEN** the user has not yet agreed to share their name and email with VietMeet
- **WHEN** F-Launcher starts VietMeet with a launch code
- **THEN** VietMeet offers browser sign-in instead

#### Scenario: Browser sign-in
- **GIVEN** the server offers F-Eco sign-in
- **WHEN** the user signs in on the F-Eco page that VietMeet opens in the browser
- **THEN** the user is signed in to VietMeet as the person F-Eco identified

#### Scenario: F-Eco cannot be reached
- **WHEN** the user signs in and the F-Eco server does not answer
- **THEN** VietMeet reports that sign-in is temporarily unavailable and does not say the code was wrong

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

### Requirement: F-Eco identity is verified [Wave: MVP]
The server SHALL sign a person in with F-Eco only when F-Eco has vouched for them with an ID token that is signed by F-Eco, issued for VietMeet, not expired, and issued for this sign-in.

#### Scenario: Altered ID token
- **WHEN** the ID token is signed with a key that F-Eco does not publish, or was changed after signing
- **THEN** sign-in is refused and no session is created

#### Scenario: ID token for another app or issuer
- **WHEN** the ID token names another issuer or another app as audience
- **THEN** sign-in is refused and no session is created

#### Scenario: Expired ID token
- **WHEN** the ID token has expired
- **THEN** sign-in is refused and no session is created

#### Scenario: ID token from another sign-in
- **WHEN** a browser sign-in returns an ID token whose nonce does not belong to this sign-in
- **THEN** sign-in is refused and no session is created

#### Scenario: Authorization code taken by someone else
- **GIVEN** someone obtained an authorization code that was issued for another sign-in
- **WHEN** they present it without the code verifier of that sign-in
- **THEN** sign-in is refused and no session is created

#### Scenario: No usable email
- **WHEN** F-Eco gives no email for the person, or says the email is not verified
- **THEN** sign-in is refused and no session is created

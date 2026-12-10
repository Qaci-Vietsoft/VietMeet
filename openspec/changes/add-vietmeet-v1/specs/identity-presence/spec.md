## ADDED Requirements

### Requirement: F-Eco SSO, OS credential storage, and TUF-only packaging [Wave: MVP]

The desktop client SHALL authenticate via the Rust F-SDK (`fsdk`) using `FECO_LAUNCH_CODE` when started from F-Launcher (or OIDC PKCE loopback when launched directly), SHALL store refresh tokens exclusively in the OS secure credential store, SHALL isolate all local state per account under `FECO_APP_DATA_DIR`, and SHALL contain no built-in self-updater so all installs, updates, rollbacks, and revocations are managed exclusively by F-Launcher TUF.

#### Scenario: Launch from F-Launcher with one-time launch code

- **WHEN** F-Launcher starts VietMeet with `FECO_LAUNCH_CODE`, `FECO_CLIENT_ID`, `FECO_ISSUER_URL`, `FECO_SERVER_URL`, and `FECO_APP_DATA_DIR` set
- **THEN** VietMeet exchanges the launch code via `POST /auth/feco/exchange`, saves the refresh token in the OS keychain, loads the user's profile and workspace state from `FECO_APP_DATA_DIR`, and never prompts for an F-Eco password.

#### Scenario: No built-in updater in distributed binary

- **WHEN** VietMeet is packaged via `f-app.toml` and `f-dev pack` for Windows or macOS
- **THEN** the binary contains no self-update client or update polling endpoints and updates solely through F-Launcher TUF.

### Requirement: User presence states and custom status message [Wave: MVP]

The system SHALL maintain and broadcast real-time user presence (`Available`, `Busy`, `Do Not Disturb`, `Away`, `Offline`) over WebSocket, SHALL automatically transition to `Busy` / `In a call` during active meetings or calls, and SHALL allow users to set a custom status message with an optional expiration time.

#### Scenario: Automatic Busy status when joining a meeting

- **WHEN** an `Available` user joins a VietMeet meeting or call
- **THEN** the backend updates the user's presence to `Busy` (`In a meeting`) and broadcasts the change to subscribed contacts and team members within 5 seconds.

### Requirement: Offline desktop operation and graceful reconnect [Wave: MVP]

The desktop client SHALL remain launchable and readable when offline using its local SQLite cache under `FECO_APP_DATA_DIR`, SHALL clearly indicate offline state in the UI, and SHALL automatically resynchronize presence, unread counts, and queued actions upon network recovery.

#### Scenario: Opening VietMeet without internet access

- **WHEN** a previously signed-in user launches VietMeet while disconnected from the network
- **THEN** the client opens with cached chats, channel posts, files metadata, and drafts readable, disables live meeting join buttons with an offline banner, and resumes live sync automatically when connectivity returns.

### Requirement: External guest identity and cross-org boundary [Wave: Beta]

The system SHALL support authenticated or link-verified external guest accounts with explicit visual `Guest` badges, restricted workspace visibility (only invited meetings or channels), and mandatory lobby admission unless exempted by organization policy.

#### Scenario: Guest badge and scoped access

- **WHEN** an external guest joins an invited meeting or channel
- **THEN** the UI displays a `Guest` badge next to their name and the API denies access to any team, directory, or file outside the explicitly invited resource.

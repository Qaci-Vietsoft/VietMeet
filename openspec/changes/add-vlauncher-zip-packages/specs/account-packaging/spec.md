## ADDED Requirements

### Requirement: Portable packages for V-Launcher [Wave: MVP]
The release SHALL include, for each of Windows x64, macOS arm64 and Linux x64, a portable zip whose executable path equals the `entry` that `f-app.toml` declares for that platform, and the zip MUST NOT need an installer to run.

#### Scenario: Entry in the zip
- **WHEN** a release zip is listed
- **THEN** the file named by the platform's `entry` is in it, spelled exactly, and is an executable for that platform

#### Scenario: Manifest and zip disagree
- **GIVEN** `entry` in `f-app.toml` names a file that is not in the platform's zip
- **WHEN** the release workflow runs
- **THEN** it fails and publishes nothing

#### Scenario: Version mismatch
- **GIVEN** the `f-app.toml` version differs from the app version
- **WHEN** the release workflow runs
- **THEN** it fails

#### Scenario: Unsafe entry
- **WHEN** an `entry` has a space, `& ^ % ( )`, a backslash or a `..` segment
- **THEN** the check fails

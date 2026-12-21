## MODIFIED Requirements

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

## ADDED Requirements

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

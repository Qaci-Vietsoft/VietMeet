## ADDED Requirements

### Requirement: Suite Vietnamese spell-check integration [Wave: MVP]

The desktop client SHALL integrate with the VietSoft suite-wide Vietnamese spell-check tooling in chat composers, channel posts, and channel notes, highlighting misspelled Vietnamese words locally without requiring network access or an AI key.

#### Scenario: Local Vietnamese spell-check in chat composer

- **WHEN** a user types a message with a Vietnamese spelling error in the chat composer
- **THEN** the composer underlines the word locally and offers correction suggestions from the suite Vietnamese dictionary.

### Requirement: Opt-in AI plug-in architecture without vendor lock-in [Wave: Beta]

All AI features in VietMeet SHALL be implemented strictly as opt-in plug-ins (`crates/vietmeet-ai-plugin`) supporting three user-configured backends: (1) local on-device models (e.g., `whisper.cpp`, Ollama), (2) user's own API key (OpenAI-compatible or provider API key stored in OS keychain), or (3) user-configured MCP servers. VietMeet SHALL NOT bundle proprietary AI subscriptions or vendor-locked OAuth logins (such as "Sign in with Claude").

#### Scenario: Configuring a local model plug-in without cloud credentials

- **WHEN** a user configures a local Ollama endpoint and local `whisper.cpp` model in Settings → AI Plug-in
- **THEN** VietMeet enables meeting recap, live captions, and translation using only local inference with zero external API calls.

#### Scenario: Core VietMeet works completely without any AI plug-in

- **WHEN** no AI plug-in is configured
- **THEN** all non-AI features (chat, channels, meetings, calls, screen share, local recording, files) operate normally and AI actions remain unobtrusively disabled.

### Requirement: AI-powered meeting recap and message translation [Wave: Beta]

When an AI plug-in is configured, the desktop client SHALL allow users to generate a structured Vietnamese/English meeting summary and action-item draft from a local transcript, and translate individual chat or channel messages on demand.

#### Scenario: Translating an incoming chat message via AI plug-in

- **WHEN** a user clicks "Dịch" on an English message in a channel with an AI plug-in active
- **THEN** VietMeet sends only that message to the configured plug-in and displays the Vietnamese translation inline beneath the original message.

## ADDED Requirements

### Requirement: File sharing tier S0 (send files) and S1 (comments on files) [Wave: MVP]

The system SHALL support sharing tier **S0** (uploading and sending files in 1:1 chats, group chats, and channel posts via presigned S3/MinIO URLs `POST /files/upload-url` and `GET /files/{id}/download-url` with configurable size/MIME guardrails) and sharing tier **S1** (threaded comments attached to a shared file via `GET/POST /files/{id}/comments`).

#### Scenario: Uploading a file and commenting on it in a channel

- **WHEN** a user uploads a PDF report to a channel post and another member adds a comment on that file
- **THEN** the file is stored in object storage, previewable/downloadable by authorized channel members, and the comment thread is persisted and synced under that file's S1 comments panel.

### Requirement: Unified Files view, preview, and local version history [Wave: MVP]

The desktop client SHALL provide a unified `Tệp` (Files) navigation view aggregating recently shared files across chats and channels with search and filter, inline preview for common formats (images, PDF, plain text/Markdown), and local version history when a file with the same name is updated in a channel.

#### Scenario: Replacing a channel file preserves prior version

- **WHEN** a member uploads a new revision of an existing file in a channel's `Tệp` tab
- **THEN** the system retains the prior revision in version history so authorized members can inspect or restore earlier versions.

### Requirement: File sharing tier S3 (shareable links with permissions) [Wave: Beta]

The system SHALL support sharing tier **S3** (`POST /files/{id}/share-links`), allowing authorized users to generate shareable HTTPS links scoped to organization members, specific recipients, or optional external guests with configurable expiration date, optional passcode, and instant link revocation.

#### Scenario: Creating an expiring shareable link

- **WHEN** a user generates an S3 link for a channel file with a 7-day expiration and organization-only scope
- **THEN** authenticated organization members can access the file via the link until expiry, while unauthenticated requests or requests after revocation receive `403 Forbidden` or `410 Gone`.

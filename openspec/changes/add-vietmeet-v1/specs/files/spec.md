## ADDED Requirements

### Requirement: File sharing tier S3 (shareable links with permissions) [Wave: Beta]

The system SHALL support sharing tier **S3** (`POST /files/{id}/share-links`), allowing authorized users to generate shareable HTTPS links scoped to organization members, specific recipients, or optional external guests with configurable expiration date, optional passcode, and instant link revocation.

#### Scenario: Creating an expiring shareable link

- **WHEN** a user generates an S3 link for a channel file with a 7-day expiration and organization-only scope
- **THEN** authenticated organization members can access the file via the link until expiry, while unauthenticated requests or requests after revocation receive `403 Forbidden` or `410 Gone`.

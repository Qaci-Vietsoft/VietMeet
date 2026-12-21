# Tasks: fix F-Eco lifecycle webhooks

- [x] 1.1 Delta spec: modify "F-Eco lifecycle webhooks"; `openspec validate --all --strict`
- [ ] 1.2 Spec approved by the reviewer before the merge
- [x] 2.1 B: unit tests first (valid, wrong secret, stale and future timestamp, tampered body, malformed header, legacy not confused with V-Eco format)
- [x] 2.2 B: `V-Eco-Signature` verification, body-hash idempotency, `user.revoked`, client id check; legacy format dev-only
- [x] 2.3 B: Compose test `v1_webhook_veco.rs` (valid, wrong secret, stale, future, tampered, replay with same and fresh signature, delete, ignored events, malformed)
- [x] 3.1 Docs: `docs/feco-oidc.md`, `docs/handoff/backend.md`
- [x] 3.2 Run the test suites, clippy and `openspec validate --all --strict`
- [ ] 3.3 T: verification session on the build; move the scenario tests to the new format, then delete the legacy path
- [ ] 3.4 After the merge: archive the change

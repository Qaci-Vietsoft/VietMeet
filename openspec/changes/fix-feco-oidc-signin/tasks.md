# Tasks: fix F-Eco sign-in to use standard OIDC

Owners: **B** = Backend worker, **F** = Frontend worker, **T** = test agent (separate session). Scenario tests (T) are written from the approved spec and are not edited by B or F. Existing files in `crates/vietmeet-client/tests/scenario` are not touched.

## 1. Spec

- [x] 1.1 Delta spec: modify "F-Eco sign-in", add "F-Eco identity is verified"; `openspec validate --all --strict`
- [ ] 1.2 Spec approved by the reviewer before the merge (Tech Lead)

## 2. Backend

- [x] 2.1 B: unit tests first for each identity scenario against a stub OIDC provider (discovery, JWKS, token, userinfo, `/v1/me`, launch-code exchange; bad signature, issuer, audience, nonce, expiry, `alg` none and HS256, PKCE mismatch)
- [x] 2.2 B: `apps/api-rs/src/v1/oidc.rs` (discovery, JWKS cache, token exchange, ID token validation, launch-code exchange, profile); `Issuer::Oidc` replaces `Issuer::Http`; `GET /auth/config` takes the authorization endpoint from discovery
- [x] 2.3 B: remove `POST {url}/v1/exchange`, `VIETMEET_FECO_URL`, `VIETMEET_FECO_AUTHORIZE_URL` (the stub issuer keeps reading the latter in development)

## 3. Desktop

- [x] 3.1 F: authorization request carries `nonce` (the PKCE challenge); unit test of the URL

## 4. Docs and checks

- [x] 4.1 `docs/feco-oidc.md` (variables, what V-Eco must configure); update `docs/handoff/backend.md`
- [x] 4.2 Check against a real Ory Hydra v2.3.0 in Docker (browser flow, launch-code flow, bad verifier, bad nonce); result in the PR
- [x] 4.3 Run the whole test suite, clippy and `openspec validate --all --strict`
- [ ] 4.4 T: separate verification session on the build (`docs/quy-trinh/11-kiem-thu-va-xac-minh.md`), before the merge
- [ ] 4.5 After the merge: archive the change

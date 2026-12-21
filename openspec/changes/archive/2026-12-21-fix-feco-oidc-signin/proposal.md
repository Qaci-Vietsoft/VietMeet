# Change: Fix F-Eco sign-in to use standard OpenID Connect against V-Eco

## Process metadata

- **App:** VietMeet (VietSoft / V-Eco, formerly F-Eco).
- **VS-FEAT-01:** `01-doi-chieu-menu-microsoft-google.xlsx`, sheet `VietMeet`, tab Cài đặt & Đóng gói, row 48 (F-Eco sign-in, `Đợt` MVP). Behaviour of an existing row; no new row.
- **WBS:** 9.11 (F-Eco sign-in).
- **Branch:** `fix-feco-oidc-signin`.
- **Found by:** the V-Eco team when packaging `main` at `88c4094` (V-Eco `QUESTIONS.md` item 229, `integrations/vietmeet/README.md`).

## Why

M16 assumed an issuer endpoint `POST {VIETMEET_FECO_URL}/v1/exchange` that returns the identity for a launch or authorization code. V-Eco has no such endpoint: it issues identity through standard OIDC on Ory Hydra (authorization code, `/oauth2/token`, scopes `openid profile email`) and redeems the launcher's launch code with `POST {server}/v1/launch-codes/exchange`, which returns an authorization code for the app's PKCE challenge. So a V-Eco build of VietMeet cannot sign in.

## What Changes

- The server becomes a standard OIDC client of V-Eco: discovery from the issuer URL, token exchange, ID token validation (signature through the JWKS, issuer, audience, expiry, nonce), profile from the ID token, `userinfo` or V-Eco `GET /v1/me`.
- The launch code is redeemed the way V-Eco documents it (V-Eco integration guide §10): launch-code exchange, then the token endpoint with a PKCE verifier the server holds.
- The browser flow sends a `nonce` in the authorization request; the server checks it in the ID token.
- The `/v1/exchange` assumption and the variables `VIETMEET_FECO_URL` and `VIETMEET_FECO_AUTHORIZE_URL` are removed. New: `VIETMEET_FECO_ISSUER`, `VIETMEET_FECO_CLIENT_ID`, `VIETMEET_FECO_CLIENT_SECRET` (optional), `VIETMEET_FECO_REDIRECT_URI`, `VIETMEET_FECO_SERVER_URL`, `VIETMEET_FECO_ORG_NAME`, `VIETMEET_FECO_ADMIN_EMAILS` (documented in `docs/feco-oidc.md`).
- The spec adds scenarios for the identity checks. The wire format between desktop and server (`POST /auth/feco/exchange`, `GET /auth/config`) does not change.

## Out of Scope

- No endpoint is added to V-Eco and none is invented: nothing here depends on a V-Eco change beyond registering the client (see `design.md`).
- No change to the lifecycle webhooks (`POST /webhooks/feco`): their signature scheme is still our assumption; V-Eco documents `V-Eco-Signature: t=…,v1=…` (see `design.md`, open items).
- No change to F-Eco notification forwarding (still a stub).
- No refresh or reuse of V-Eco tokens: VietMeet keeps its own session after sign-in.
- No change to development sign-in or to the stub issuer used by CI.

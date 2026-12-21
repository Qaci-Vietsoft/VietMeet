# Design: F-Eco sign-in as an OIDC client

This replaces the real-issuer paragraph of §3.13 of the archived `add-vietmeet-mvp` design (the `POST {VIETMEET_FECO_URL}/v1/exchange` assumption). Everything else in §3.13 holds: the `/auth/feco/exchange` and `/auth/config` shapes, `(org, pairwise sub)` mapping, the stub issuer for CI.

## What V-Eco offers (source: V-Eco repo `docs/en/integration-guide.md` §1, §3, §5, §10; `services/feco-server/src/launch.rs`; `tools/feco-demo-app`)

| Piece | V-Eco |
|---|---|
| Discovery | `{issuer}/.well-known/openid-configuration` (Ory Hydra; `token_endpoint` points at V-Eco's `/oauth2/token` proxy) |
| Browser sign-in | Authorization code + PKCE (S256), scopes `openid profile email`, `sub` is pairwise per app. Loopback redirect URIs match any port |
| Client types | Desktop (public, PKCE only) or own server (`client_secret_basic`) |
| Launch code | F-Launcher sets `FECO_LAUNCH_CODE` (60 s, single use), `FECO_CLIENT_ID`, `FECO_SERVER_URL`, `FECO_ISSUER_URL`. Redeemed with `POST {FECO_SERVER_URL}/v1/launch-codes/exchange` `{code, client_id, redirect_uri, code_challenge, scope}` → `{authorization_code, redirect_uri}`; then the token endpoint with the verifier. `403 consent_required` when the user never agreed to the scopes |
| Name and email | Not in Hydra's ID token (only `sub`). Hydra `userinfo` also returns only `sub`. V-Eco `GET /v1/me` with the access token returns `name`, `email`, `email_verified`, `sub` per granted scope |
| Organisation, admin | V-Eco has neither as a claim |

## What VietMeet uses

The server is the OAuth client (the secret stays on the server). The desktop opens the browser at the discovery `authorization_endpoint` with `nonce` and relays the code and verifier as before.

- **Browser flow.** `POST /auth/feco/exchange {code, code_verifier, redirect_uri}` → token endpoint (`client_secret_basic`, or `client_id` in the form when no secret is set) → ID token verified → profile → user.
- **Launch flow.** `POST /auth/feco/exchange {launch_code}` → the server makes its own verifier, calls V-Eco's launch-code exchange with `VIETMEET_FECO_CLIENT_ID` (it must be the client id F-Launcher passes as `FECO_CLIENT_ID`) and `VIETMEET_FECO_REDIRECT_URI`, then redeems the returned code like the browser flow. The verifier never leaves the server, so a code seen elsewhere is useless. `400`, `403` and `404` from the launch endpoint become `invalid_grant`, which makes the desktop offer browser sign-in; other failures are `unavailable`.
- **ID token.** Algorithm must be asymmetric (RS/PS/ES, never `none` or HS) and listed by discovery; key by `kid` from `jwks_uri` (cached 10 minutes, one refresh when the `kid` is unknown, at most every 10 s); `iss` equals the configured issuer and the discovery document must say the same; `aud` contains the client id; `azp`, if present, is the client id and is required with several audiences; `exp` and `nbf` with 60 s leeway; `sub` required. Nonce: the browser flow sends `nonce = S256(code_verifier)` and the server recomputes it, so no new wire field is needed. The launch flow has no nonce (V-Eco's exchange takes none); PKCE binds the code instead.
- **Profile.** `name` and `email` from the ID token if present, else `userinfo` (its `sub` must equal the ID token's), else V-Eco `GET {server}/v1/me`. `email_verified: false` or no email refuses the sign-in.
- **Organisation.** One V-Eco directory is one VietMeet organisation: `org_id` = the issuer, name from `VIETMEET_FECO_ORG_NAME` (default `V-Eco`), unless the token has `org_id`/`org_name` claims.
- **Admin.** `admin: true` claim, or the verified email is in `VIETMEET_FECO_ADMIN_EMAILS`. The flag is refreshed at each sign-in (existing behaviour), so without a source nobody is an administrator.
- **Failures.** Only `invalid_grant` from the token endpoint, a bad ID token or an unusable identity is `invalid_grant` (the user's problem). Network errors, 5xx, a wrong client secret or redirect URI and a discovery issuer mismatch are `unavailable` and are logged to stderr without tokens.

## Configuration

`VIETMEET_FECO_ISSUER`, `VIETMEET_FECO_CLIENT_ID` (both required for the feature to turn on), `VIETMEET_FECO_CLIENT_SECRET`, `VIETMEET_FECO_REDIRECT_URI` (default `http://127.0.0.1:47280/callback`, used by the launch flow only), `VIETMEET_FECO_SERVER_URL` (default: the issuer, which is right when V-Eco serves both on one domain), `VIETMEET_FECO_ORG_NAME`, `VIETMEET_FECO_ADMIN_EMAILS`. `docs/feco-oidc.md` is the operator document.

## V-Eco side

Register VietMeet as an OAuth client (a developer app with ID `vietmeet`): own-server type for a secret, redirect URIs `http://127.0.0.1/callback` (loopback, any port) and the launch redirect, scopes `openid profile email` declared in `f-app.toml`.

## Open items

- Lifecycle webhooks (`POST /webhooks/feco`, M17) still use our assumed `X-FEco-Signature: sha256=` and body. V-Eco documents `V-Eco-Signature: t=<unix>,v1=<hex>` over `"<t>.<body>"` with events `user.revoked`, `user.deleted`, with a pairwise `sub` and `client_id` but no org. Aligning them is a separate change.
- `f-app.toml` declares scopes `profile` and `email` (V-Eco names); `openid` needs no declaration.

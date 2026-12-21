# F-Eco (V-Eco) sign-in

VietMeet signs people in with V-Eco through standard OpenID Connect (Ory Hydra). The server (`apps/api-rs`) is the OAuth client; the confidential client secret never reaches the desktop. Design: `openspec/changes/fix-feco-oidc-signin/design.md`.

## Server variables

| Variable | Required | Meaning |
|---|---|---|
| `VIETMEET_FECO_ISSUER` | yes | Issuer URL exactly as V-Eco's discovery document says (Hydra: with trailing slash, e.g. `https://id.example/`). The server reads `{issuer}/.well-known/openid-configuration` |
| `VIETMEET_FECO_CLIENT_ID` | yes | Client id of VietMeet in V-Eco. It must be the id F-Launcher passes to the app as `FECO_CLIENT_ID` |
| `VIETMEET_FECO_CLIENT_SECRET` | no | Secret of an own-server client (HTTP Basic at the token endpoint). Without it the server acts as a public client (PKCE only) |
| `VIETMEET_FECO_REDIRECT_URI` | no | Redirect URI used when redeeming a launch code. Default `http://127.0.0.1:47280/callback`; must be registered for the client |
| `VIETMEET_FECO_SERVER_URL` | no | V-Eco API base for `/v1/launch-codes/exchange` and `/v1/me`. Default: the issuer (V-Eco serves both on one domain in production) |
| `VIETMEET_FECO_ORG_NAME` | no | Name of the organisation created for the V-Eco directory. Default `V-Eco` |
| `VIETMEET_FECO_ADMIN_EMAILS` | no | Comma-separated verified emails that become VietMeet administrators. Re-applied at every sign-in |
| `VIETMEET_FECO_WEBHOOK_SECRET` | no | The app's webhook signing key from the V-Eco developer portal. Without it `POST /api/v1/webhooks/feco` answers 404 |

Sign-in is on when both required variables are set. `VIETMEET_FECO_STUB=1` (development mode only, with `VIETMEET_DEV_AUTH=1`) still selects the stub issuer used by CI. The old `VIETMEET_FECO_URL` and `VIETMEET_FECO_AUTHORIZE_URL` are gone; the authorization endpoint comes from discovery.

Keep the secret out of the repository: pass it from your secret store or an env file outside the repo.

## What V-Eco must configure

1. Register VietMeet as an app in the V-Eco developer portal (type "Own server" if you want a secret) and note the client id.
2. Redirect URIs: loopback `http://127.0.0.1/callback` (matches any port, for the browser flow) and the value of `VIETMEET_FECO_REDIRECT_URI` (default `http://127.0.0.1:47280/callback`).
3. Scopes `openid profile email` (`profile` and `email` in `f-app.toml`; the manifest already has them).
4. First launch from F-Launcher needs the person's consent to the scopes; without it V-Eco answers `consent_required` and VietMeet offers browser sign-in once.

## How a person is mapped

`sub` is pairwise per app, so `(organisation, sub)` identifies the user. V-Eco has no organisation or role claim: all V-Eco users are one organisation (`org_id` = the issuer) unless the token carries `org_id`/`org_name`, and administrators are chosen with `VIETMEET_FECO_ADMIN_EMAILS` (or an `admin: true` claim). Name and email come from the ID token, else `userinfo`, else V-Eco `/v1/me`. A person whose email V-Eco says is not verified cannot sign in.

## Check with a real Hydra

Run Hydra (`oryd/hydra:v2.3.0 serve all --dev`, in-memory DSN) with a login and consent app of your own, create a client with `token_endpoint_auth_method: client_secret_basic`, start `api-rs` with the variables above, then walk the authorization request with `nonce` equal to the PKCE challenge and post the code and verifier to `POST /api/v1/auth/feco/exchange`.

## Lifecycle webhooks

Set the webhook address of the app in the V-Eco developer portal to `https://<host>/api/v1/webhooks/feco`. V-Eco signs each request with `V-Eco-Signature: t=<unix seconds>,v1=<hex>` (`v1` = HMAC-SHA256 of `"<t>.<raw body>"` with the signing key). VietMeet refuses a timestamp more than 5 minutes from its clock, handles each event once (V-Eco sends no event id, so the body's SHA-256 is the key; V-Eco's retries resend the same body) and acts on `user.revoked` (sessions end) and `user.deleted` (sessions end, profile anonymised). Other events are acknowledged and ignored. The user is found by the pairwise `sub`; if `VIETMEET_FECO_CLIENT_ID` is set, events for another client id are refused. Keep the servers' clocks in sync (NTP).

The old `X-FEco-Signature: sha256=` format is accepted only when `VIETMEET_DEV_AUTH=1` (tests); a production server refuses it.

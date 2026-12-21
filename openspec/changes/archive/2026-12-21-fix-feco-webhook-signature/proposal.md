# Change: Fix F-Eco lifecycle webhooks to the format V-Eco documents

## Process metadata

- **App:** VietMeet (VietSoft / V-Eco).
- **VS-FEAT-01:** `01-doi-chieu-menu-microsoft-google.xlsx`, sheet `VietMeet`, tab Quản trị & Bảo mật, row 49 (F-Eco lifecycle webhooks, `Đợt` MVP). Behaviour of an existing row; no new row.
- **WBS:** 9.12 (organisation policies and lifecycle webhooks).
- **Branch:** `fix-feco-webhook-signature`.
- **Follows:** `fix-feco-oidc-signin` (PR #53), which listed this as an open item.

## Why

M17 assumed `X-FEco-Signature: sha256=<hmac of body>` and a body `{event_id, type, org_id, sub}`. V-Eco documents (integration guide §7; `services/feco-server/src/webhooks.rs`) `V-Eco-Signature: t=<unix>,v1=<hex>` with `v1 = HMAC-SHA256(key, "<t>.<body>")`, a body `{event, client_id, sub, occurred_at}` and the events `user.revoked` and `user.deleted`. V-Eco's webhooks would all be rejected today, and the assumed format had no replay protection.

## What Changes

- The webhook endpoint verifies `V-Eco-Signature`: HMAC over the timestamp and the raw body, a timestamp within 5 minutes of the server clock (either way, as V-SDK does), constant-time comparison.
- Replay protection: the stale-timestamp rule plus once-only handling. V-Eco sends no event id, so the SHA-256 of the raw body identifies the event (a retry is the same body).
- `user.revoked` ends the user's sessions (what `consent.revoked` did), `user.deleted` is unchanged; other events (`entitlement.changed`, `app.version.revoked`) are acknowledged and ignored. The user is found by the pairwise `sub` (V-Eco names no organisation). If `VIETMEET_FECO_CLIENT_ID` is set, an event for another `client_id` is refused.
- The old header and body are accepted only when development sign-in is on (`VIETMEET_DEV_AUTH=1`), because the existing scenario tests use them. A production configuration refuses them.
- Spec: the requirement names V-Eco's events and gains scenarios for stale timestamps and altered bodies.

## Out of Scope

- The shared secret variable stays `VIETMEET_FECO_WEBHOOK_SECRET`: it is the app's signing key from the V-Eco developer portal.
- Key rotation with several signing keys.
- Moving the existing scenario tests to the new format (they belong to the test agent). Once they move, the legacy path in `apps/api-rs/src/v1/admin.rs` can be deleted.

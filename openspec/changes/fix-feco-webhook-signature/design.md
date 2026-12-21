# Design: V-Eco webhook signature

Supersedes the webhook paragraph of §3.13 of the archived `add-vietmeet-mvp` design.

- **Header** `V-Eco-Signature: t=<unix seconds>,v1=<hex>`; parts are split on `,` and trimmed. `v1` is HMAC-SHA256 with the app's signing key over `"<t>.<raw body>"`; compared with the `hmac` crate's constant-time check. Missing or repeated-wrong parts, bad hex, a wrong key or an altered body or timestamp all give `401 invalid_token` and nothing is read.
- **Freshness** `|now - t| <= 300` s, like V-Eco's `verify` and V-SDK's `verify_webhook`.
- **Body** `{"event","client_id","sub","occurred_at"}` (V-Eco `connected::event_payload`). `sub` is pairwise per client. Malformed JSON or a missing `sub` is `400`.
- **Replay** The row in `webhook_events` is keyed `v-eco:<sha256 of body>`, inserted in the same transaction as the effects. A retried delivery has the same body, so it answers `200 {duplicate: true}` with no effects, with the original or a fresh signature. A captured request replayed later is already refused by the freshness rule, and replayed inside the window by the key.
- **Effects** `user.revoked` and (legacy) `consent.revoked` revoke sessions; `user.deleted` also anonymises. The user lookup ignores the organisation when the event has none.
- **client_id** When `VIETMEET_FECO_CLIENT_ID` is set, the body's `client_id` must equal it (`400` otherwise).
- **Legacy** `X-FEco-Signature: sha256=` with `{event_id,type,org_id,sub}` stays only when `VIETMEET_DEV_AUTH=1`, until the scenario tests move. Without dev mode it is `401`.

V-Eco side: the app page of the developer portal sets the webhook URL (`https://<host>/api/v1/webhooks/feco`) and shows the signing key once; put it in `VIETMEET_FECO_WEBHOOK_SECRET`.

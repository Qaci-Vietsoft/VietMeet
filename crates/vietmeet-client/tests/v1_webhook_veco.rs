//! M17 lifecycle webhooks in the format V-Eco documents: `V-Eco-Signature: t=<unix>,v1=<hex>`
//! over `"<t>.<body>"`, body `{event, client_id, sub, occurred_at}`.
use std::time::{SystemTime, UNIX_EPOCH};

use hmac::{Hmac, Mac};
use serde_json::json;
use sha2::Sha256;
use vietmeet_client::{HttpV1Client, V1Client};
use vietmeet_core::v1::*;

fn url() -> String {
    std::env::var("VIETMEET_API_URL").expect("Compose API URL")
}

fn secret() -> String {
    std::env::var("VIETMEET_FECO_WEBHOOK_SECRET")
        .unwrap_or_else(|_| "compose-test-feco-webhook".into())
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64
}

fn header(secret: &str, t: i64, body: &[u8]) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(format!("{t}.").as_bytes());
    mac.update(body);
    let hex: String = mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("t={t},v1={hex}")
}

async fn post(body: &[u8], signature: Option<String>) -> reqwest::Response {
    let mut request = reqwest::Client::new()
        .post(format!("{}/api/v1/webhooks/feco", url()))
        .header("content-type", "application/json")
        .body(body.to_vec());
    if let Some(signature) = signature {
        request = request.header("v-eco-signature", signature);
    }
    request.send().await.unwrap()
}

fn tag() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("{nanos}")
}

/// A signed-in person whose pairwise `sub` is `sub`.
async fn person(client: &HttpV1Client, sub: &str) -> Session {
    let identity = FecoIdentity {
        org_id: format!("veco-org-{sub}"),
        org_name: None,
        sub: sub.into(),
        name: "Hà".into(),
        email: format!("{sub}@example.test"),
        admin: false,
        nonce: Some(tag()),
    };
    client
        .feco_exchange(FecoExchange::LaunchCode {
            launch_code: identity.stub_code(),
        })
        .await
        .unwrap()
}

fn body(event: &str, sub: &str, occurred: &str) -> Vec<u8> {
    serde_json::to_vec(
        &json!({"event": event, "client_id": "vietmeet", "sub": sub, "occurred_at": occurred}),
    )
    .unwrap()
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn api_v_eco_webhooks_are_verified_fresh_and_idempotent() {
    let client = HttpV1Client::new(&url()).unwrap();
    let sub = format!("pw-{}", tag());
    let session = person(&client, &sub).await;
    let revoke = body("user.revoked", &sub, "2026-12-21T08:00:00Z");
    let t = now();
    let good = header(&secret(), t, &revoke);

    // Missing, wrong-secret, stale, future, tampered and malformed signatures change nothing.
    assert_eq!(post(&revoke, None).await.status(), 401);
    assert_eq!(
        post(&revoke, Some(header("wrong", t, &revoke)))
            .await
            .status(),
        401
    );
    assert_eq!(
        post(&revoke, Some(header(&secret(), t - 301, &revoke)))
            .await
            .status(),
        401
    );
    assert_eq!(
        post(&revoke, Some(header(&secret(), t + 301, &revoke)))
            .await
            .status(),
        401
    );
    let tampered = body("user.deleted", &sub, "2026-12-21T08:00:00Z");
    assert_eq!(post(&tampered, Some(good.clone())).await.status(), 401);
    assert_eq!(post(&revoke, Some("t=1,v1=zz".into())).await.status(), 401);
    // Nothing above touched the user.
    client.me(&session.token).await.unwrap();

    // A valid `user.revoked` ends the user's sessions.
    let response = post(&revoke, Some(good.clone())).await;
    assert_eq!(response.status(), 200);
    let ack: WebhookAck = response.json().await.unwrap();
    assert!(!ack.duplicate);
    assert_eq!(
        client.me(&session.token).await.unwrap_err().code,
        codes::INVALID_TOKEN
    );

    // The same event again (a retry or a replay, with a fresh or the same signature): success,
    // nothing changes, so a session made since survives it.
    let back = person(&client, &sub).await;
    for signature in [good, header(&secret(), now(), &revoke)] {
        let ack: WebhookAck = post(&revoke, Some(signature)).await.json().await.unwrap();
        assert!(ack.duplicate);
    }
    client.me(&back.token).await.unwrap();

    // `user.deleted` anonymises the user; sign-in is then forbidden.
    let delete = body("user.deleted", &sub, "2026-12-21T08:05:00Z");
    let response = post(&delete, Some(header(&secret(), now(), &delete))).await;
    assert_eq!(response.status(), 200);
    assert_eq!(
        client.me(&back.token).await.unwrap_err().code,
        codes::INVALID_TOKEN
    );

    // Events for unknown users and other types are accepted and ignored.
    for (event, who) in [
        ("user.revoked", "pw-nobody"),
        ("entitlement.changed", &sub[..]),
    ] {
        let ignored = body(event, who, "2026-12-21T08:10:00Z");
        let response = post(&ignored, Some(header(&secret(), now(), &ignored))).await;
        assert_eq!(response.status(), 200, "{event}");
    }
    // Not JSON, or without `sub`: a bad request, not a crash.
    for junk in [&b"not json"[..], br#"{"event":"user.revoked"}"#] {
        let response = post(junk, Some(header(&secret(), now(), junk))).await;
        assert_eq!(response.status(), 400);
    }
}

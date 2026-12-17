//! Cloud sign-in gate: invite code and rate limits on `POST /auth/dev`.
//! Run against the Compose `api-rs-gated` instance (`scripts/dev.sh test`).
use std::time::{SystemTime, UNIX_EPOCH};

use vietmeet_client::{HttpV1Client, V1Client};
use vietmeet_core::v1::DevSignIn;

fn api() -> String {
    std::env::var("VIETMEET_API_URL").unwrap_or_else(|_| "http://127.0.0.1:18082".into())
}

fn code() -> String {
    std::env::var("VIETMEET_INVITE_CODE").unwrap_or_else(|_| "compose-test-invite".into())
}

fn request(email: &str) -> DevSignIn {
    DevSignIn {
        display_name: "Hà".into(),
        email: email.into(),
    }
}

fn unique(key: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("{key}-{nanos}@example.test")
}

// All checks share one test: the per-IP limit is 10 attempts a minute, so separate tests
// running in parallel would exhaust it.
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn gated_sign_in_needs_the_code_and_is_rate_limited() {
    let open = HttpV1Client::new(&api()).unwrap();
    let invited = HttpV1Client::new(&api()).unwrap().with_invite_code(code());
    let wrong = HttpV1Client::new(&api())
        .unwrap()
        .with_invite_code("not-the-code");

    // Attempt 1-3: no code, wrong code, right code.
    let email = unique("gate");
    assert_eq!(
        open.dev_sign_in(request(&email)).await.unwrap_err().code,
        "forbidden"
    );
    assert_eq!(
        wrong.dev_sign_in(request(&email)).await.unwrap_err().code,
        "forbidden"
    );
    let session = invited.dev_sign_in(request(&email)).await.unwrap();
    assert!(!session.token.is_empty());
    // No session came out of the refused attempts.
    assert_eq!(invited.me(&session.token).await.unwrap().email, email);

    // Attempt 4: a malformed body is still counted but reports the body error.
    assert_eq!(
        invited
            .dev_sign_in(request("not-an-email"))
            .await
            .unwrap_err()
            .code,
        "invalid_request"
    );

    // Attempts 5-10 use fresh emails and the right code; attempt 11 and later from this IP are
    // limited, whatever the code. (The per-email limit uses the same counter and is unit tested.)
    for index in 0..6 {
        invited
            .dev_sign_in(request(&unique(&format!("gate{index}"))))
            .await
            .unwrap();
    }
    for _ in 0..3 {
        let error = invited.dev_sign_in(request(&email)).await.unwrap_err();
        assert_eq!(error.code, "rate_limited");
    }
}

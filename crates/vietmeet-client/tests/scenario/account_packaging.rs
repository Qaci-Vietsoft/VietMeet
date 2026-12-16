use reqwest::{Client, StatusCode};
use vietmeet_core::v1::{DevSignIn, codes};

use super::helpers::{api, parse_api_error, unique_email};

/// Requirement: Development sign-in
/// Scenario: Development mode off
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn development_mode_off() {
    let http = Client::new();
    let resp = http
        .post(format!("{}/api/v1/auth/dev", api()))
        .json(&DevSignIn {
            display_name: "An".into(),
            email: unique_email("an"),
        })
        .send()
        .await
        .expect("POST /api/v1/auth/dev");

    assert_eq!(resp.status(), StatusCode::NOT_FOUND);
    let err = parse_api_error(resp).await;
    assert_eq!(err.code, codes::NOT_FOUND);
}

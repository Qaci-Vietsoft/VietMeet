use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use vietmeet_client::{HttpV1Client, V1Client};
use vietmeet_core::v1::*;

fn api() -> HttpV1Client {
    HttpV1Client::new(&std::env::var("VIETMEET_API_URL").expect("Compose API URL")).unwrap()
}

/// A person of a fresh F-Eco organisation, so runs never see each other's data.
struct Tenant {
    org: String,
    suffix: String,
}

impl Tenant {
    fn new() -> Self {
        static SEQUENCE: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let suffix = format!("{nanos}-{}", SEQUENCE.fetch_add(1, Ordering::Relaxed));
        Self {
            org: format!("org-{suffix}"),
            suffix,
        }
    }

    fn person(&self, sub: &str, name: &str, admin: bool) -> FecoIdentity {
        static CODES: AtomicU64 = AtomicU64::new(0);
        FecoIdentity {
            org_id: self.org.clone(),
            org_name: Some(format!("Công ty {}", self.suffix)),
            sub: sub.into(),
            name: name.into(),
            email: format!("{sub}-{}@example.test", self.suffix),
            admin,
            nonce: Some(CODES.fetch_add(1, Ordering::Relaxed).to_string()),
        }
    }
}

fn launch(identity: &FecoIdentity) -> FecoExchange {
    FecoExchange::LaunchCode {
        launch_code: identity.stub_code(),
    }
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn started_from_f_launcher() {
    let client = api();
    let tenant = Tenant::new();
    let ha = tenant.person("sub-ha", "Hà", true);
    let session = client.feco_exchange(launch(&ha)).await.unwrap();
    assert_eq!(session.user.display_name, "Hà");
    assert!(session.user.is_admin);
    assert_eq!(client.me(&session.token).await.unwrap(), session.user);
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn launch_code_expired() {
    let client = api();
    let tenant = Tenant::new();
    let used = launch(&tenant.person("sub-ha", "Hà", true));
    client.feco_exchange(used.clone()).await.unwrap();
    assert_eq!(
        client.feco_exchange(used).await.unwrap_err().code,
        codes::INVALID_GRANT
    );

    let browser = client
        .feco_exchange(FecoExchange::AuthorizationCode {
            code: tenant.person("sub-ha", "Hà", true).stub_code(),
            code_verifier: "verifier".into(),
            redirect_uri: "vietmeet://signin".into(),
        })
        .await
        .unwrap();
    assert_eq!(client.me(&browser.token).await.unwrap().display_name, "Hà");
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn sign_out() {
    let client = api();
    let session = client
        .feco_exchange(launch(&Tenant::new().person("sub", "Hà", false)))
        .await
        .unwrap();
    client.me(&session.token).await.unwrap();
    client.logout(&session.token).await.unwrap();
    assert_eq!(
        client.me(&session.token).await.unwrap_err().code,
        codes::INVALID_TOKEN
    );
}

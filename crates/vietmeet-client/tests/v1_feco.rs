//! M16 sign-in with F-Eco through the stub issuer, which development servers accept.
use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use vietmeet_client::{FakeV1Client, HttpV1Client, V1Client};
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

/// `isolated`: the server keeps organisations apart (the fixture has a single directory).
async fn flow(client: &dyn V1Client, isolated: bool) {
    let tenant = Tenant::new();
    // Started from F-Launcher: a valid launch code signs the user in.
    let ha = tenant.person("sub-ha", "Hà", true);
    let session = client.feco_exchange(launch(&ha)).await.unwrap();
    assert_eq!(session.user.display_name, "Hà");
    assert!(session.user.is_admin);
    assert_eq!(client.me(&session.token).await.unwrap(), session.user);

    // The pairwise sub maps to the same user next time, with a new session and fresh details.
    let renamed = FecoIdentity {
        name: "Hà Nguyễn".into(),
        admin: false,
        ..tenant.person("sub-ha", "x", false)
    };
    let again = client.feco_exchange(launch(&renamed)).await.unwrap();
    assert_eq!(again.user.id, session.user.id);
    assert_eq!(again.user.display_name, "Hà Nguyễn");
    assert!(!again.user.is_admin);
    assert_ne!(again.token, session.token);
    client.me(&session.token).await.unwrap();

    // Browser sign-in uses an authorization code with PKCE.
    let linh = tenant.person("sub-linh", &format!("Linh {}", tenant.suffix), false);
    let browser = client
        .feco_exchange(FecoExchange::AuthorizationCode {
            code: linh.stub_code(),
            code_verifier: "verifier".into(),
            redirect_uri: "vietmeet://signin".into(),
        })
        .await
        .unwrap();
    assert_ne!(browser.user.id, session.user.id);
    // They share an organisation: Hà finds Linh.
    let found = client
        .users(&again.token, &format!("Linh {}", tenant.suffix), None)
        .await
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].id, browser.user.id);

    // Another organisation's user with the same sub is somebody else and cannot be seen.
    let other = Tenant::new().person("sub-ha", "Hà ở nơi khác", false);
    let stranger = client.feco_exchange(launch(&other)).await.unwrap();
    assert_ne!(stranger.user.id, session.user.id);
    if isolated {
        let seen = client.users(&stranger.token, "Hà", None).await.unwrap();
        assert!(seen.iter().all(|user| user.id != session.user.id));
    }

    // A launch code works once: expired or used, the client falls back to browser sign-in.
    let used = launch(&tenant.person("sub-ha", "Hà", true));
    client.feco_exchange(used.clone()).await.unwrap();
    assert_eq!(
        client.feco_exchange(used).await.unwrap_err().code,
        codes::INVALID_GRANT
    );
    for code in ["", "garbage", "stub:", r#"stub:{"org_id":1}"#] {
        let result = client
            .feco_exchange(FecoExchange::LaunchCode {
                launch_code: code.into(),
            })
            .await
            .unwrap_err()
            .code;
        let want = if code.is_empty() {
            codes::INVALID_REQUEST
        } else {
            codes::INVALID_GRANT
        };
        assert_eq!(result, want, "{code:?}");
    }
    // The issuer vouches for nonsense: an email that is not one.
    let bad = FecoIdentity {
        email: "not-an-email".into(),
        ..tenant.person("sub-bad", "Bad", false)
    };
    assert_eq!(
        client.feco_exchange(launch(&bad)).await.unwrap_err().code,
        codes::INVALID_GRANT
    );
    // The same email under a second sub of one organisation is refused rather than merged.
    let clash = FecoIdentity {
        email: linh.email.clone(),
        ..tenant.person("sub-clash", "Clash", false)
    };
    assert_eq!(
        client.feco_exchange(launch(&clash)).await.unwrap_err().code,
        codes::ALREADY_EXISTS
    );
    // Signing out ends the session.
    client.logout(&browser.token).await.unwrap();
    assert_eq!(
        client.me(&browser.token).await.unwrap_err().code,
        codes::INVALID_TOKEN
    );
}

#[tokio::test]
async fn fixture_feco_sign_in() {
    flow(&FakeV1Client::default(), false).await;
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn api_feco_sign_in() {
    let client = api();
    flow(&client, true).await;
    let config = client.auth_config().await.unwrap();
    assert!(config.dev_sign_in);
    assert!(config.feco.is_some());
}

/// With development mode off nothing in the stub path works either: the endpoint is not found
/// and the config offers neither method. The Compose "dev off" instance runs this.
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn development_mode_off_hides_feco_stub() {
    let client = api();
    let config = client.auth_config().await.unwrap();
    assert!(!config.dev_sign_in);
    assert_eq!(config.feco, None);
    let stub = Tenant::new().person("sub", "Stub", true);
    assert_eq!(
        client.feco_exchange(launch(&stub)).await.unwrap_err().code,
        codes::NOT_FOUND
    );
}

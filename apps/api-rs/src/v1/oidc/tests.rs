//! The OIDC client against a stub provider: discovery, JWKS, token, userinfo, `/v1/me` and the
//! launch-code exchange, with good and tampered answers.
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

use super::*;
use axum::{
    Form, Json, Router,
    extract::State,
    http::{HeaderMap, StatusCode, header},
    routing::{get, post},
};
use jsonwebtoken::{EncodingKey, Header};
use p256::{
    ecdsa::SigningKey,
    pkcs8::{EncodePrivateKey, der::zeroize::Zeroizing},
};
use serde_json::{Value, json};

const CLIENT: &str = "vietmeet-client";
const SECRET: &str = "s3cret/+ value";

struct Key {
    kid: String,
    encoding: EncodingKey,
    jwk: Value,
}

impl Key {
    fn new(kid: &str) -> Self {
        let seed = format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        let bytes: Vec<u8> = (0..32)
            .map(|i| u8::from_str_radix(&seed[i * 2..i * 2 + 2], 16).unwrap())
            .collect();
        let signing = SigningKey::from_slice(&bytes).unwrap();
        let der: Zeroizing<Vec<u8>> =
            Zeroizing::new(signing.to_pkcs8_der().unwrap().as_bytes().to_vec());
        let point = signing.verifying_key().to_encoded_point(false);
        let b64 = |bytes: &[u8]| URL_SAFE_NO_PAD.encode(bytes);
        Self {
            kid: kid.into(),
            encoding: EncodingKey::from_ec_der(&der),
            jwk: json!({"kty": "EC", "crv": "P-256", "alg": "ES256", "use": "sig", "kid": kid,
                "x": b64(point.x().unwrap()), "y": b64(point.y().unwrap())}),
        }
    }

    fn sign(&self, claims: &Value) -> String {
        let mut header = Header::new(Algorithm::ES256);
        header.kid = Some(self.kid.clone());
        jsonwebtoken::encode(&header, claims, &self.encoding).unwrap()
    }
}

/// What the stub does next; tests change it between calls.
struct Behaviour {
    /// The key in the JWKS.
    published: Vec<Value>,
    /// The key the ID token is signed with.
    signer: Arc<Key>,
    /// Replaces fields of the default ID token claims.
    claims: Value,
    userinfo: Option<Value>,
    me: Option<Value>,
    /// Launch code → what V-Eco answers: `ok:<authorization code>`, `403`, `404`, `500`.
    launch: HashMap<String, String>,
    /// Authorization code → PKCE challenge it was issued for (the launch flow).
    challenges: HashMap<String, String>,
    token_error: Option<(u16, &'static str)>,
    id_token_override: Option<String>,
    // What the stub saw.
    token_requests: Vec<(Option<String>, HashMap<String, String>)>,
    launch_requests: Vec<Value>,
    jwks_fetches: usize,
    discovery_fetches: usize,
    issuer_in_discovery: Option<String>,
}

type Shared = Arc<Mutex<Behaviour>>;

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

struct Stub {
    url: String,
    state: Shared,
    key: Arc<Key>,
}

impl Stub {
    async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let key = Arc::new(Key::new("k1"));
        let state: Shared = Arc::new(Mutex::new(Behaviour {
            published: vec![key.jwk.clone()],
            signer: key.clone(),
            claims: json!({}),
            userinfo: None,
            me: Some(
                json!({"sub": "pw-sub", "name": "Hà Nguyễn", "email": "ha@example.test", "email_verified": true}),
            ),
            launch: HashMap::new(),
            challenges: HashMap::new(),
            token_error: None,
            id_token_override: None,
            token_requests: vec![],
            launch_requests: vec![],
            jwks_fetches: 0,
            discovery_fetches: 0,
            issuer_in_discovery: None,
        }));
        let app = Router::new()
            .route("/.well-known/openid-configuration", get(discovery))
            .route("/jwks", get(jwks))
            .route("/oauth2/token", post(token))
            .route("/userinfo", get(userinfo))
            .route("/v1/me", get(me))
            .route("/v1/launch-codes/exchange", post(launch))
            .with_state((state.clone(), url.clone()));
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        Self { url, state, key }
    }

    fn oidc(&self, secret: Option<&str>) -> Oidc {
        let mut settings = Settings {
            issuer: self.url.clone(),
            client_id: CLIENT.into(),
            client_secret: secret.map(Into::into),
            redirect_uri: "http://127.0.0.1:47280/callback".into(),
            server_url: self.url.clone(),
            org_name: "V-Eco".into(),
            admin_emails: HashSet::new(),
        };
        settings.admin_emails.insert("boss@example.test".into());
        Oidc::new(settings)
    }

    fn with<R>(&self, f: impl FnOnce(&mut Behaviour) -> R) -> R {
        f(&mut self.state.lock().unwrap())
    }
}

type Ctx = State<(Shared, String)>;

async fn discovery(State((state, url)): Ctx) -> Json<Value> {
    let mut state = state.lock().unwrap();
    state.discovery_fetches += 1;
    Json(json!({
        "issuer": state.issuer_in_discovery.clone().unwrap_or_else(|| url.clone()),
        "authorization_endpoint": format!("{url}oauth2/auth"),
        "token_endpoint": format!("{url}oauth2/token"),
        "jwks_uri": format!("{url}jwks"),
        "userinfo_endpoint": format!("{url}userinfo"),
        "id_token_signing_alg_values_supported": ["ES256", "RS256"],
    }))
}

async fn jwks(State((state, _)): Ctx) -> Json<Value> {
    let mut state = state.lock().unwrap();
    state.jwks_fetches += 1;
    Json(json!({"keys": state.published}))
}

async fn token(
    State((state, url)): Ctx,
    headers: HeaderMap,
    Form(form): Form<HashMap<String, String>>,
) -> (StatusCode, Json<Value>) {
    let mut state = state.lock().unwrap();
    let auth = headers
        .get(header::AUTHORIZATION)
        .map(|v| v.to_str().unwrap().to_owned());
    state.token_requests.push((auth.clone(), form.clone()));
    if let Some((status, error)) = state.token_error {
        return (
            StatusCode::from_u16(status).unwrap(),
            Json(json!({"error": error})),
        );
    }
    let code = form["code"].clone();
    let verifier = form.get("code_verifier").cloned().unwrap_or_default();
    // PKCE, like Hydra: the code is bound to the challenge it was issued for.
    if let Some(expected) = state.challenges.get(&code)
        && *expected != challenge(&verifier)
    {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "invalid_grant"})),
        );
    }
    if code == "used" {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "invalid_grant"})),
        );
    }
    let launched = state.challenges.contains_key(&code);
    let mut claims = json!({"iss": url, "aud": [CLIENT], "sub": "pw-sub",
        "iat": now(), "exp": now() + 900});
    // The browser flow carries the nonce the app sent (here: the challenge of its verifier).
    if !launched {
        claims["nonce"] = json!(challenge(&verifier));
    }
    for (name, value) in state.claims.as_object().unwrap() {
        claims[name] = value.clone();
    }
    let id_token = state
        .id_token_override
        .clone()
        .unwrap_or_else(|| state.signer.sign(&claims));
    (
        StatusCode::OK,
        Json(json!({"id_token": id_token, "access_token": "at-1", "token_type": "bearer"})),
    )
}

async fn userinfo(State((state, _)): Ctx, headers: HeaderMap) -> (StatusCode, Json<Value>) {
    answer(&state.lock().unwrap().userinfo.clone(), &headers)
}

async fn me(State((state, _)): Ctx, headers: HeaderMap) -> (StatusCode, Json<Value>) {
    answer(&state.lock().unwrap().me.clone(), &headers)
}

fn answer(body: &Option<Value>, headers: &HeaderMap) -> (StatusCode, Json<Value>) {
    match (body, headers.get(header::AUTHORIZATION)) {
        (Some(body), Some(auth)) if auth == "Bearer at-1" => (StatusCode::OK, Json(body.clone())),
        (Some(_), _) => (StatusCode::UNAUTHORIZED, Json(json!({}))),
        _ => (StatusCode::NOT_FOUND, Json(json!({}))),
    }
}

async fn launch(State((state, _)): Ctx, Json(body): Json<Value>) -> (StatusCode, Json<Value>) {
    let mut state = state.lock().unwrap();
    state.launch_requests.push(body.clone());
    let code = body["code"].as_str().unwrap().to_owned();
    match state.launch.remove(&code).as_deref() {
        // One use, like V-Eco: the entry is gone.
        Some(answer) if answer.starts_with("ok:") => {
            let auth_code = answer[3..].to_owned();
            state.challenges.insert(
                auth_code.clone(),
                body["code_challenge"].as_str().unwrap().into(),
            );
            (
                StatusCode::OK,
                Json(
                    json!({"authorization_code": auth_code, "redirect_uri": body["redirect_uri"]}),
                ),
            )
        }
        Some("403") => (
            StatusCode::FORBIDDEN,
            Json(json!({"error": "consent_required"})),
        ),
        Some("404") => (StatusCode::NOT_FOUND, Json(json!({}))),
        Some("500") => (StatusCode::INTERNAL_SERVER_ERROR, Json(json!({}))),
        _ => (
            StatusCode::BAD_REQUEST,
            Json(json!({"error": "invalid_grant"})),
        ),
    }
}

fn browser(verifier: &str) -> FecoExchange {
    FecoExchange::AuthorizationCode {
        code: "auth-code".into(),
        code_verifier: verifier.into(),
        redirect_uri: "http://127.0.0.1:50123/callback".into(),
    }
}

fn launch_code(code: &str) -> FecoExchange {
    FecoExchange::LaunchCode {
        launch_code: code.into(),
    }
}

const VERIFIER: &str = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";

async fn error(oidc: &Oidc, request: &FecoExchange) -> Failure {
    oidc.sign_in(request).await.unwrap_err()
}

#[test]
fn the_nonce_is_the_s256_challenge_of_the_verifier() {
    // RFC 7636 appendix B.
    assert_eq!(
        challenge(VERIFIER),
        "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
    );
}

#[test]
fn credentials_are_form_encoded_before_basic_auth() {
    assert_eq!(encode("a b/+é~"), "a%20b%2F%2B%C3%A9~");
}

#[tokio::test]
async fn browser_flow_signs_in_and_takes_the_profile_from_v_eco() {
    let stub = Stub::start().await;
    let oidc = stub.oidc(Some(SECRET));
    let identity = oidc.sign_in(&browser(VERIFIER)).await.unwrap();
    assert_eq!(identity.sub, "pw-sub");
    assert_eq!(identity.name, "Hà Nguyễn");
    assert_eq!(identity.email, "ha@example.test");
    assert_eq!(identity.org_id, stub.url);
    assert_eq!(identity.org_name.as_deref(), Some("V-Eco"));
    assert!(!identity.admin);
    assert!(identity.checked().is_some());
    stub.with(|s| {
        let (auth, form) = &s.token_requests[0];
        // client_secret_basic, with both parts form-encoded first.
        let expected = format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD
                .encode(format!("{CLIENT}:{}", encode(SECRET)))
        );
        assert_eq!(auth.as_deref(), Some(expected.as_str()));
        assert_eq!(form["grant_type"], "authorization_code");
        assert_eq!(form["code"], "auth-code");
        assert_eq!(form["code_verifier"], VERIFIER);
        assert_eq!(form["redirect_uri"], "http://127.0.0.1:50123/callback");
        assert!(!form.contains_key("client_secret"));
    });
}

#[tokio::test]
async fn a_public_client_sends_its_id_instead_of_a_secret() {
    let stub = Stub::start().await;
    stub.oidc(None).sign_in(&browser(VERIFIER)).await.unwrap();
    stub.with(|s| {
        let (auth, form) = &s.token_requests[0];
        assert_eq!(*auth, None);
        assert_eq!(form["client_id"], CLIENT);
    });
}

#[tokio::test]
async fn claims_in_the_id_token_win_and_userinfo_comes_before_v_eco() {
    let stub = Stub::start().await;
    stub.with(|s| {
        s.claims = json!({"name": "From token", "email": "tok@example.test", "org_id": "org-7", "org_name": "Acme"});
        s.userinfo = Some(json!({"sub": "pw-sub", "name": "Other"}));
        s.me = None;
    });
    let identity = stub.oidc(None).sign_in(&browser(VERIFIER)).await.unwrap();
    assert_eq!(identity.name, "From token");
    assert_eq!(identity.email, "tok@example.test");
    assert_eq!(
        (identity.org_id.as_str(), identity.org_name.as_deref()),
        ("org-7", Some("Acme"))
    );

    // Only the email is missing from the token and userinfo: V-Eco's /v1/me fills it.
    stub.with(|s| {
        s.claims = json!({"name": "From token"});
        s.userinfo = Some(json!({"sub": "pw-sub", "name": "Other"}));
        s.me = Some(json!({"email": "me@example.test"}));
    });
    let identity = stub.oidc(None).sign_in(&browser(VERIFIER)).await.unwrap();
    assert_eq!(
        (identity.name.as_str(), identity.email.as_str()),
        ("From token", "me@example.test")
    );

    // A profile of somebody else (userinfo `sub` differs) is ignored.
    stub.with(|s| {
        s.claims = json!({});
        s.userinfo =
            Some(json!({"sub": "someone-else", "name": "Mallory", "email": "m@example.test"}));
        s.me = Some(json!({"name": "Real", "email": "real@example.test"}));
    });
    let identity = stub.oidc(None).sign_in(&browser(VERIFIER)).await.unwrap();
    assert_eq!(
        (identity.name.as_str(), identity.email.as_str()),
        ("Real", "real@example.test")
    );
}

#[tokio::test]
async fn an_identity_without_a_usable_email_is_refused() {
    let stub = Stub::start().await;
    let oidc = stub.oidc(None);
    stub.with(|s| s.me = None);
    assert_eq!(error(&oidc, &browser(VERIFIER)).await, Failure::Refused);
    stub.with(|s| {
        s.me = Some(json!({"name": "A", "email": "a@example.test", "email_verified": false}))
    });
    assert_eq!(error(&oidc, &browser(VERIFIER)).await, Failure::Refused);
}

#[tokio::test]
async fn administrators_come_from_the_claim_or_the_verified_email_list() {
    let stub = Stub::start().await;
    stub.with(|s| s.me = Some(json!({"name": "Boss", "email": "Boss@Example.test"})));
    assert!(
        stub.oidc(None)
            .sign_in(&browser(VERIFIER))
            .await
            .unwrap()
            .admin
    );
    stub.with(|s| s.claims = json!({"admin": true, "email": "x@example.test", "name": "X"}));
    assert!(
        stub.oidc(None)
            .sign_in(&browser(VERIFIER))
            .await
            .unwrap()
            .admin
    );
}

#[tokio::test]
async fn a_bad_signature_is_refused() {
    let stub = Stub::start().await;
    let oidc = stub.oidc(None);
    // Signed by a key the provider does not publish, with the right kid.
    let other = Arc::new(Key::new("k1"));
    stub.with(|s| s.signer = other);
    assert_eq!(error(&oidc, &browser(VERIFIER)).await, Failure::Refused);
    // A payload edited after signing.
    let good = stub
        .key
        .sign(&json!({"iss": stub.url, "aud": CLIENT, "sub": "a", "exp": now() + 60}));
    let mut parts: Vec<&str> = good.split('.').collect();
    let forged_payload = URL_SAFE_NO_PAD.encode(
        json!({"iss": stub.url, "aud": CLIENT, "sub": "admin", "exp": now() + 60}).to_string(),
    );
    parts[1] = &forged_payload;
    stub.with(|s| s.id_token_override = Some(parts.join(".")));
    assert_eq!(error(&oidc, &browser(VERIFIER)).await, Failure::Refused);
}

#[tokio::test]
async fn unsigned_and_symmetric_tokens_are_refused() {
    let stub = Stub::start().await;
    let oidc = stub.oidc(Some(SECRET));
    let claims = json!({"iss": stub.url, "aud": CLIENT, "sub": "a", "exp": now() + 60, "nonce": challenge(VERIFIER)});
    // alg=none
    let none = format!(
        "{}.{}.",
        URL_SAFE_NO_PAD.encode(r#"{"alg":"none","typ":"JWT"}"#),
        URL_SAFE_NO_PAD.encode(claims.to_string())
    );
    stub.with(|s| s.id_token_override = Some(none));
    assert_eq!(error(&oidc, &browser(VERIFIER)).await, Failure::Refused);
    // HS256 with the client secret as key
    let hs = jsonwebtoken::encode(
        &Header::new(Algorithm::HS256),
        &claims,
        &EncodingKey::from_secret(SECRET.as_bytes()),
    )
    .unwrap();
    stub.with(|s| s.id_token_override = Some(hs));
    assert_eq!(error(&oidc, &browser(VERIFIER)).await, Failure::Refused);
    stub.with(|s| s.id_token_override = Some("not a jwt".into()));
    assert_eq!(error(&oidc, &browser(VERIFIER)).await, Failure::Refused);
}

#[tokio::test]
async fn wrong_issuer_audience_nonce_and_times_are_refused() {
    let stub = Stub::start().await;
    let oidc = stub.oidc(None);
    let bad = [
        json!({"iss": "https://evil.example/"}),
        json!({"aud": ["someone-else"], "azp": "someone-else"}),
        json!({"aud": "someone-else"}),
        // Several audiences need us as the authorized party; an azp that is not us never passes.
        json!({"aud": [CLIENT, "other"], "azp": "other"}),
        json!({"aud": [CLIENT, "other"], "azp": null}),
        json!({"azp": "other"}),
        json!({"nonce": "not-ours"}),
        json!({"nonce": null}),
        json!({"exp": now() - 3600}),
        json!({"nbf": now() + 3600}),
        json!({"sub": ""}),
    ];
    for change in bad {
        stub.with(|s| s.claims = change.clone());
        assert_eq!(
            error(&oidc, &browser(VERIFIER)).await,
            Failure::Refused,
            "{change}"
        );
    }
    // The nonce binds the token to the verifier that started the flow.
    stub.with(|s| {
        s.claims = json!({"nonce": challenge("another-verifier-another-verifier-1234567")})
    });
    assert_eq!(error(&oidc, &browser(VERIFIER)).await, Failure::Refused);
    // The same token with the matching nonce works, and a small clock skew is tolerated.
    stub.with(|s| s.claims = json!({"exp": now() - 30}));
    assert!(oidc.sign_in(&browser(VERIFIER)).await.is_ok());
    stub.with(|s| s.claims = json!({"aud": [CLIENT, "other"], "azp": CLIENT}));
    assert!(oidc.sign_in(&browser(VERIFIER)).await.is_ok());
    // Hydra's shape: one audience, no azp.
    stub.with(|s| s.claims = json!({"aud": [CLIENT], "azp": null}));
    assert!(oidc.sign_in(&browser(VERIFIER)).await.is_ok());
}

#[tokio::test]
async fn a_token_without_a_nonce_is_refused_in_the_browser_flow() {
    let stub = Stub::start().await;
    let claims = json!({"iss": stub.url, "aud": CLIENT, "sub": "a", "exp": now() + 60});
    stub.with(|s| s.id_token_override = Some(s.signer.sign(&claims)));
    assert_eq!(
        error(&stub.oidc(None), &browser(VERIFIER)).await,
        Failure::Refused
    );
}

#[tokio::test]
async fn a_rotated_key_is_picked_up_and_an_unknown_kid_is_refused() {
    let stub = Stub::start().await;
    let oidc = stub.oidc(None);
    assert!(oidc.sign_in(&browser(VERIFIER)).await.is_ok());
    assert_eq!(stub.with(|s| s.jwks_fetches), 1);
    // Cached: no new fetch for the same key.
    assert!(oidc.sign_in(&browser(VERIFIER)).await.is_ok());
    assert_eq!(stub.with(|s| (s.jwks_fetches, s.discovery_fetches)), (1, 1));
    // The provider rotates to a new kid; the cache is older than the refresh gap.
    let next = Arc::new(Key::new("k2"));
    stub.with(|s| {
        s.published = vec![next.jwk.clone()];
        s.signer = next;
    });
    oidc.cache.lock().await.jwks.as_mut().unwrap().0 -= JWKS_REFRESH_GAP * 2;
    assert!(oidc.sign_in(&browser(VERIFIER)).await.is_ok());
    assert_eq!(stub.with(|s| s.jwks_fetches), 2);
    // A kid that is nowhere cannot make us fetch in a loop.
    stub.with(|s| s.signer = Arc::new(Key::new("ghost")));
    assert_eq!(error(&oidc, &browser(VERIFIER)).await, Failure::Refused);
    assert_eq!(error(&oidc, &browser(VERIFIER)).await, Failure::Refused);
    assert!(stub.with(|s| s.jwks_fetches) <= 3);
}

#[tokio::test]
async fn the_issuer_must_match_in_discovery() {
    let stub = Stub::start().await;
    stub.with(|s| s.issuer_in_discovery = Some("https://evil.example/".into()));
    assert_eq!(
        error(&stub.oidc(None), &browser(VERIFIER)).await,
        Failure::Unavailable
    );
    // And the sign-in page is withheld rather than taken from a document we do not trust.
    assert_eq!(stub.oidc(None).config().await.authorize_url, None);
}

#[tokio::test]
async fn config_offers_the_authorization_endpoint_from_discovery() {
    let stub = Stub::start().await;
    let config = stub.oidc(Some(SECRET)).config().await;
    assert_eq!(
        config.authorize_url,
        Some(format!("{}oauth2/auth", stub.url))
    );
    assert_eq!(config.client_id.as_deref(), Some(CLIENT));
}

#[tokio::test]
async fn token_errors_tell_a_bad_code_from_our_own_misconfiguration() {
    let stub = Stub::start().await;
    let oidc = stub.oidc(Some(SECRET));
    stub.with(|s| s.token_error = Some((400, "invalid_grant")));
    assert_eq!(error(&oidc, &browser(VERIFIER)).await, Failure::Refused);
    for (status, error_code) in [
        (401, "invalid_client"),
        (400, "invalid_request"),
        (500, "server_error"),
        (503, ""),
    ] {
        stub.with(|s| s.token_error = Some((status, error_code)));
        assert_eq!(
            error(&oidc, &browser(VERIFIER)).await,
            Failure::Unavailable,
            "{status}"
        );
    }
    // The provider down altogether.
    let mut settings = oidc.settings.clone();
    settings.issuer = "http://127.0.0.1:1/".into();
    assert_eq!(
        error(&Oidc::new(settings), &browser(VERIFIER)).await,
        Failure::Unavailable
    );
}

#[tokio::test]
async fn a_launch_code_is_redeemed_through_v_eco_with_our_own_verifier() {
    let stub = Stub::start().await;
    let oidc = stub.oidc(Some(SECRET));
    stub.with(|s| {
        s.launch.insert("L1".into(), "ok:ac-1".into());
        // No nonce is sent in the launch flow, so none comes back either.
    });
    let identity = oidc.sign_in(&launch_code("L1")).await.unwrap();
    assert_eq!(identity.email, "ha@example.test");
    stub.with(|s| {
        let request = &s.launch_requests[0];
        assert_eq!(request["code"], "L1");
        assert_eq!(request["client_id"], CLIENT);
        assert_eq!(request["redirect_uri"], "http://127.0.0.1:47280/callback");
        assert_eq!(request["scope"], "openid profile email");
        // The verifier never left the server; the token request proves it holds it.
        let (_, form) = &s.token_requests[0];
        assert_eq!(request["code_challenge"], challenge(&form["code_verifier"]));
        assert_eq!(form["code"], "ac-1");
        assert_eq!(form["redirect_uri"], "http://127.0.0.1:47280/callback");
    });
    // Used once: V-Eco refuses it the second time.
    assert_eq!(error(&oidc, &launch_code("L1")).await, Failure::Refused);
}

#[tokio::test]
async fn launch_code_failures_lead_to_the_browser_or_a_retry() {
    let stub = Stub::start().await;
    let oidc = stub.oidc(None);
    stub.with(|s| {
        s.launch.insert("noconsent".into(), "403".into());
        s.launch.insert("missing".into(), "404".into());
        s.launch.insert("boom".into(), "500".into());
    });
    // Unknown or expired: refused, so the desktop offers browser sign-in.
    assert_eq!(
        error(&oidc, &launch_code("unknown")).await,
        Failure::Refused
    );
    assert_eq!(
        error(&oidc, &launch_code("noconsent")).await,
        Failure::Refused
    );
    assert_eq!(
        error(&oidc, &launch_code("missing")).await,
        Failure::Refused
    );
    assert_eq!(
        error(&oidc, &launch_code("boom")).await,
        Failure::Unavailable
    );
    assert_eq!(stub.with(|s| s.token_requests.len()), 0);
}

#[tokio::test]
async fn an_authorization_code_from_a_launch_is_useless_without_the_servers_verifier() {
    let stub = Stub::start().await;
    stub.with(|s| s.launch.insert("L2".into(), "ok:ac-2".into()));
    let oidc = stub.oidc(None);
    oidc.sign_in(&launch_code("L2")).await.unwrap();
    // Somebody who saw the authorization code still lacks the verifier: the provider (like
    // Hydra) rejects the code for any other verifier.
    let stolen = FecoExchange::AuthorizationCode {
        code: "ac-2".into(),
        code_verifier: VERIFIER.into(),
        redirect_uri: "http://127.0.0.1:47280/callback".into(),
    };
    assert_eq!(error(&oidc, &stolen).await, Failure::Refused);
}

#[test]
fn settings_come_from_the_environment_only_when_complete() {
    // `from_env` reads process-wide variables, so everything is checked in one test.
    let set = |pairs: &[(&str, &str)]| {
        for name in [
            "VIETMEET_FECO_ISSUER",
            "VIETMEET_FECO_CLIENT_ID",
            "VIETMEET_FECO_CLIENT_SECRET",
            "VIETMEET_FECO_REDIRECT_URI",
            "VIETMEET_FECO_SERVER_URL",
            "VIETMEET_FECO_ORG_NAME",
            "VIETMEET_FECO_ADMIN_EMAILS",
        ] {
            // SAFETY: no other test reads or writes these names.
            unsafe { std::env::remove_var(name) };
        }
        for (name, value) in pairs {
            unsafe { std::env::set_var(name, value) };
        }
        Settings::from_env()
    };
    assert!(set(&[]).is_none());
    assert!(set(&[("VIETMEET_FECO_ISSUER", "https://id.example/")]).is_none());
    let minimal = set(&[
        ("VIETMEET_FECO_ISSUER", "https://id.example/"),
        ("VIETMEET_FECO_CLIENT_ID", "c"),
    ])
    .unwrap();
    assert_eq!(minimal.client_secret, None);
    assert_eq!(minimal.server_url, "https://id.example/");
    assert_eq!(minimal.redirect_uri, DEFAULT_REDIRECT);
    assert_eq!(minimal.org_name, "V-Eco");
    let full = set(&[
        ("VIETMEET_FECO_ISSUER", "https://id.example/"),
        ("VIETMEET_FECO_CLIENT_ID", "c"),
        ("VIETMEET_FECO_CLIENT_SECRET", "s"),
        ("VIETMEET_FECO_REDIRECT_URI", "http://127.0.0.1:1/cb"),
        ("VIETMEET_FECO_SERVER_URL", "https://api.example"),
        ("VIETMEET_FECO_ADMIN_EMAILS", " A@x.test, ,b@x.test"),
    ])
    .unwrap();
    assert_eq!(full.client_secret.as_deref(), Some("s"));
    assert_eq!(full.server_url, "https://api.example");
    assert_eq!(
        full.admin_emails,
        HashSet::from(["a@x.test".into(), "b@x.test".into()])
    );
    let _ = set(&[]);
}

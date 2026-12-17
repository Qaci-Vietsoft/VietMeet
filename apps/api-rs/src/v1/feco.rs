//! M16: sign in with F-Eco (design.md §3.13). The API trusts the issuer's answer for an
//! authorization or launch code and maps `(organisation, pairwise sub)` to a VietMeet user.
use std::{collections::HashSet, sync::Mutex, time::Duration};

use axum::{Json, extract::State, http::StatusCode};
use sqlx::{PgConnection, types::Json as SqlJson};
use uuid::Uuid;
use vietmeet_core::v1::*;

use super::{Body, identity};
use crate::{App, Error};

const INVALID_GRANT: Error = Error(StatusCode::BAD_REQUEST, codes::INVALID_GRANT);
const UNAVAILABLE: Error = Error(StatusCode::SERVICE_UNAVAILABLE, codes::UNAVAILABLE);
const FORBIDDEN: Error = Error(StatusCode::FORBIDDEN, codes::FORBIDDEN);

/// Where codes are validated.
pub(crate) enum Issuer {
    /// F-Eco sign-in is not configured: the endpoint answers `404`.
    Off,
    /// Codes carry the identity themselves ([`FecoIdentity::stub_code`]). Development servers only.
    Stub(Mutex<HashSet<String>>),
    /// `POST {url}/v1/exchange` with the client secret as bearer token (design.md §3.13).
    Http {
        url: String,
        secret: String,
        client: reqwest::Client,
    },
}

impl Issuer {
    /// `VIETMEET_FECO_STUB=1` needs development sign-in to be on as well, so a release
    /// configuration cannot accept stub codes. Otherwise `VIETMEET_FECO_URL` and
    /// `VIETMEET_FECO_CLIENT_SECRET` select the real issuer.
    pub(crate) fn from_env(dev_auth: bool) -> Self {
        let var = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
        if dev_auth && var("VIETMEET_FECO_STUB").as_deref() == Some("1") {
            return Self::Stub(Mutex::default());
        }
        match (var("VIETMEET_FECO_URL"), var("VIETMEET_FECO_CLIENT_SECRET")) {
            (Some(url), Some(secret)) => Self::Http {
                url: url.trim_end_matches('/').to_owned(),
                secret,
                client: reqwest::Client::builder()
                    .timeout(Duration::from_secs(10))
                    .redirect(reqwest::redirect::Policy::none())
                    .build()
                    .expect("HTTP client"),
            },
            _ => Self::Off,
        }
    }

    async fn identity(&self, request: &FecoExchange) -> Result<FecoIdentity, Error> {
        match self {
            Self::Off => Err(Error(StatusCode::NOT_FOUND, codes::NOT_FOUND)),
            Self::Stub(used) => {
                let identity = FecoIdentity::from_stub_code(request.code()).ok_or(INVALID_GRANT)?;
                // Like F-Eco, a code works once.
                if !used.lock().unwrap().insert(request.code().to_owned()) {
                    return Err(INVALID_GRANT);
                }
                Ok(identity)
            }
            Self::Http {
                url,
                secret,
                client,
            } => {
                let response = client
                    .post(format!("{url}/v1/exchange"))
                    .bearer_auth(secret)
                    .json(request)
                    .send()
                    .await
                    .map_err(|_| UNAVAILABLE)?;
                let status = response.status();
                if status.is_client_error() {
                    return Err(INVALID_GRANT);
                }
                if !status.is_success() {
                    return Err(UNAVAILABLE);
                }
                response.json().await.map_err(|_| UNAVAILABLE)
            }
        }
    }
}

pub(super) async fn config(State(app): State<App>) -> Json<AuthConfig> {
    let var = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
    Json(AuthConfig {
        dev_sign_in: app.dev_auth,
        feco: (!matches!(*app.issuer, Issuer::Off)).then(|| FecoConfig {
            authorize_url: var("VIETMEET_FECO_AUTHORIZE_URL"),
            client_id: var("VIETMEET_FECO_CLIENT_ID"),
        }),
    })
}

/// The organisation of an F-Eco organisation id, created on first sight.
async fn organisation(db: &mut PgConnection, id: &CheckedIdentity<'_>) -> Result<Uuid, Error> {
    let find = "SELECT id FROM orgs WHERE feco_org_id = $1";
    if let Some(org) = sqlx::query_scalar(find)
        .bind(id.org_id)
        .fetch_optional(&mut *db)
        .await?
    {
        return Ok(org);
    }
    // Two organisations may share a name: the second one gets a suffix from its F-Eco id.
    for name in [
        id.org_name.to_owned(),
        format!(
            "{} ({})",
            id.org_name,
            id.org_id.chars().take(8).collect::<String>()
        ),
    ] {
        sqlx::query("INSERT INTO orgs (name, feco_org_id) VALUES ($1, $2) ON CONFLICT DO NOTHING")
            .bind(&name)
            .bind(id.org_id)
            .execute(&mut *db)
            .await?;
        if let Some(org) = sqlx::query_scalar(find)
            .bind(id.org_id)
            .fetch_optional(&mut *db)
            .await?
        {
            return Ok(org);
        }
    }
    Err(Error::INTERNAL)
}

pub(super) async fn exchange(
    State(app): State<App>,
    Body(request): Body<FecoExchange>,
) -> Result<Json<Session>, Error> {
    if matches!(*app.issuer, Issuer::Off) {
        return Err(Error(StatusCode::NOT_FOUND, codes::NOT_FOUND));
    }
    if !request.is_valid() {
        return Err(Error::INVALID_REQUEST);
    }
    let identity = app.issuer.identity(&request).await?;
    let checked = identity.checked().ok_or(INVALID_GRANT)?;
    let mut tx = app.pool.begin().await?;
    let org = organisation(&mut tx, &checked).await?;
    let deleted: Option<bool> = sqlx::query_scalar(
        "SELECT deleted_at IS NOT NULL FROM users WHERE org_id = $1 AND feco_sub = $2",
    )
    .bind(org)
    .bind(checked.sub)
    .fetch_optional(&mut *tx)
    .await?;
    if deleted == Some(true) {
        return Err(FORBIDDEN);
    }
    let row = sqlx::query_as::<_, (Uuid, SqlJson<User>)>(
        "INSERT INTO users (org_id, display_name, email, feco_sub, is_admin)
         VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (org_id, feco_sub) DO UPDATE SET display_name = EXCLUDED.display_name,
             email = EXCLUDED.email, is_admin = EXCLUDED.is_admin
         RETURNING id, to_jsonb(users)",
    )
    .bind(org)
    .bind(checked.name)
    .bind(&checked.email)
    .bind(checked.sub)
    .bind(identity.admin)
    .fetch_one(&mut *tx)
    .await;
    let (id, SqlJson(user)) = match row {
        Ok(row) => row,
        // The same email under another sub of this organisation.
        Err(sqlx::Error::Database(error)) if error.is_unique_violation() => {
            return Err(Error(StatusCode::CONFLICT, codes::ALREADY_EXISTS));
        }
        Err(error) => return Err(error.into()),
    };
    let token = identity::new_session(&mut tx, id).await?;
    tx.commit().await?;
    Ok(Json(Session { token, user }))
}

#[cfg(test)]
mod tests {
    use axum::{Router, extract::Request, http::header, routing::post};

    use super::*;

    /// A stand-in for the F-Eco token service: `ok` answers an identity for the right secret.
    async fn serve() -> String {
        let app = Router::new().route(
            "/v1/exchange",
            post(|request: Request| async move {
                let authorized = request
                    .headers()
                    .get(header::AUTHORIZATION)
                    .is_some_and(|value| value == "Bearer shh");
                let body = axum::body::to_bytes(request.into_body(), 1 << 16)
                    .await
                    .unwrap();
                let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
                let code = body["launch_code"].as_str().unwrap_or_default().to_owned();
                match (authorized, code.as_str()) {
                    (false, _) => (StatusCode::UNAUTHORIZED, String::new()),
                    (_, "ok") => (
                        StatusCode::OK,
                        r#"{"org_id":"o1","org_name":"Acme","sub":"s1","name":"Hà","email":"ha@example.test","admin":true}"#.into(),
                    ),
                    (_, "used") => (StatusCode::BAD_REQUEST, String::new()),
                    (_, "broken") => (StatusCode::OK, "not json".into()),
                    _ => (StatusCode::INTERNAL_SERVER_ERROR, String::new()),
                }
            }),
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        url
    }

    fn issuer(url: String, secret: &str) -> Issuer {
        Issuer::Http {
            url,
            secret: secret.into(),
            client: reqwest::Client::new(),
        }
    }

    fn launch(code: &str) -> FecoExchange {
        FecoExchange::LaunchCode {
            launch_code: code.into(),
        }
    }

    /// The error code, or the identity when it worked.
    async fn ask(issuer: &Issuer, code: &str) -> Result<FecoIdentity, &'static str> {
        issuer
            .identity(&launch(code))
            .await
            .map_err(|error| error.1)
    }

    #[tokio::test]
    async fn http_issuer_maps_answers() {
        let url = serve().await;
        let good = issuer(url.clone(), "shh");
        let identity = ask(&good, "ok").await.unwrap();
        assert_eq!(identity.sub, "s1");
        assert!(identity.admin);
        assert!(identity.checked().is_some());
        // The issuer refusing the code is the user's problem; anything else is ours to retry.
        assert_eq!(ask(&good, "used").await.unwrap_err(), codes::INVALID_GRANT);
        assert_eq!(ask(&good, "broken").await.unwrap_err(), codes::UNAVAILABLE);
        assert_eq!(ask(&good, "boom").await.unwrap_err(), codes::UNAVAILABLE);
        // A wrong client secret comes back as a client error from the issuer.
        let wrong = issuer(url, "nope");
        assert_eq!(ask(&wrong, "ok").await.unwrap_err(), codes::INVALID_GRANT);
        let down = issuer("http://127.0.0.1:1".into(), "shh");
        assert_eq!(ask(&down, "ok").await.unwrap_err(), codes::UNAVAILABLE);
    }

    #[tokio::test]
    async fn stub_codes_work_once() {
        let stub = Issuer::Stub(Mutex::default());
        let identity = FecoIdentity {
            org_id: "o".into(),
            org_name: None,
            sub: "s".into(),
            name: "An".into(),
            email: "an@example.test".into(),
            admin: false,
            nonce: None,
        };
        let code = identity.stub_code();
        assert_eq!(ask(&stub, &code).await.unwrap(), identity);
        assert_eq!(ask(&stub, &code).await.unwrap_err(), codes::INVALID_GRANT);
        assert_eq!(
            ask(&stub, "garbage").await.unwrap_err(),
            codes::INVALID_GRANT
        );
    }
}

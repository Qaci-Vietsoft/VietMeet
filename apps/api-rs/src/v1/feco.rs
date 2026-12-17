//! M16: sign in with F-Eco (design.md §3.13). The API trusts the issuer's answer for an
//! authorization or launch code and maps `(organisation, pairwise sub)` to a VietMeet user.
use std::time::Duration;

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
    Stub,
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
            return Self::Stub;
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
            Self::Stub => FecoIdentity::from_stub_code(request.code()).ok_or(INVALID_GRANT),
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

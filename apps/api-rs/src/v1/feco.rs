//! M16: sign in with F-Eco. The API is an OpenID Connect client of V-Eco (see `oidc.rs`): it redeems
//! the authorization or launch code, verifies the ID token and maps `(organisation, pairwise sub)`
//! to a VietMeet user.
use std::{collections::HashSet, sync::Mutex};

use axum::{Json, extract::State, http::StatusCode};
use sqlx::{PgConnection, types::Json as SqlJson};
use uuid::Uuid;
use vietmeet_core::v1::*;

use super::{
    Body, identity,
    oidc::{Failure, Oidc, Settings},
};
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
    /// A standard OIDC provider found through discovery (V-Eco).
    Oidc(Box<Oidc>),
}

impl Issuer {
    /// `VIETMEET_FECO_STUB=1` needs development sign-in to be on as well, so a release
    /// configuration cannot accept stub codes. Otherwise `VIETMEET_FECO_ISSUER` and
    /// `VIETMEET_FECO_CLIENT_ID` (and usually `VIETMEET_FECO_CLIENT_SECRET`) select the real issuer.
    pub(crate) fn from_env(dev_auth: bool) -> Self {
        let stub = std::env::var("VIETMEET_FECO_STUB").is_ok_and(|value| value == "1");
        if dev_auth && stub {
            return Self::Stub(Mutex::default());
        }
        Settings::from_env().map_or(Self::Off, |settings| {
            Self::Oidc(Box::new(Oidc::new(settings)))
        })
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
            Self::Oidc(oidc) => oidc
                .sign_in(request)
                .await
                .map_err(|failure| match failure {
                    Failure::Refused => INVALID_GRANT,
                    Failure::Unavailable => UNAVAILABLE,
                }),
        }
    }
}

pub(super) async fn config(State(app): State<App>) -> Json<AuthConfig> {
    let var = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
    Json(AuthConfig {
        dev_sign_in: app.dev_auth,
        feco: match &*app.issuer {
            Issuer::Off => None,
            Issuer::Stub(_) => Some(FecoConfig {
                authorize_url: var("VIETMEET_FECO_AUTHORIZE_URL"),
                client_id: var("VIETMEET_FECO_CLIENT_ID"),
            }),
            Issuer::Oidc(oidc) => Some(oidc.config().await),
        },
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
    use super::*;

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
        let ask = |code: String| {
            let stub = &stub;
            async move {
                stub.identity(&FecoExchange::LaunchCode { launch_code: code })
                    .await
                    .map_err(|error| error.1)
            }
        };
        assert_eq!(ask(code.clone()).await.unwrap(), identity);
        assert_eq!(ask(code).await.unwrap_err(), codes::INVALID_GRANT);
        assert_eq!(
            ask("garbage".into()).await.unwrap_err(),
            codes::INVALID_GRANT
        );
    }
}

use std::net::SocketAddr;

use axum::{
    Json,
    extract::{ConnectInfo, FromRequestParts, Path, State},
    http::{HeaderMap, StatusCode, header::AUTHORIZATION, request::Parts},
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use sqlx::{PgConnection, PgPool, types::Json as SqlJson};
use uuid::Uuid;
use vietmeet_core::v1::{DevSignIn, INVITE_CODE_HEADER, Session, User, codes};

use super::{
    Body, FORBIDDEN, INVALID_TOKEN, Params, RATE_LIMITED, USER_NOT_FOUND, limit, parse_id,
    socket::{Hub, Push},
};
use crate::{App, Error};

pub(super) struct Auth {
    pub user_id: Uuid,
    pub org_id: Uuid,
    pub user: User,
    pub token_hash: Vec<u8>,
}

impl FromRequestParts<App> for Auth {
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self, Error> {
        let token = parts
            .headers
            .get(AUTHORIZATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.split_once(' '))
            .filter(|(scheme, token)| scheme.eq_ignore_ascii_case("bearer") && !token.is_empty())
            .map(|(_, token)| token)
            .ok_or(INVALID_TOKEN)?;
        let (user_id, org_id, SqlJson(user), token_hash) =
            sqlx::query_as::<_, (Uuid, Uuid, SqlJson<User>, Vec<u8>)>(
                "SELECT u.id, u.org_id, to_jsonb(u), s.token_hash
             FROM sessions s JOIN users u ON u.id = s.user_id
             WHERE s.token_hash = sha256(convert_to($1, 'UTF8'))
                AND s.revoked_at IS NULL AND u.deleted_at IS NULL",
            )
            .bind(token)
            .fetch_optional(&app.pool)
            .await?
            .ok_or(INVALID_TOKEN)?;
        Ok(Self {
            user_id,
            org_id,
            user,
            token_hash,
        })
    }
}

impl Auth {
    pub async fn active(&self, pool: &PgPool) -> Result<bool, Error> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM sessions s JOIN users u ON u.id = s.user_id
             WHERE s.token_hash = $1 AND s.revoked_at IS NULL AND u.deleted_at IS NULL)",
        )
        .bind(&self.token_hash)
        .fetch_one(pool)
        .await?)
    }
}

// Receive the rejection as a value so the disabled route returns 404 even on a malformed body.
pub(super) async fn dev_sign_in(
    State(app): State<App>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    payload: Result<Body<DevSignIn>, Error>,
) -> Result<Json<Session>, Error> {
    if !app.dev_auth {
        return Err(Error(StatusCode::NOT_FOUND, codes::NOT_FOUND));
    }
    let gated = app.gate.enabled();
    if gated
        && !app
            .gate
            .allow(&format!("ip:{}", app.gate.client_ip(peer, &headers)))
    {
        return Err(RATE_LIMITED);
    }
    let Body(request) = payload?;
    let (name, email) = request.normalized().ok_or(Error::INVALID_REQUEST)?;
    if gated {
        // Count the attempt before the code check so guesses against one account are limited too.
        if !app.gate.allow(&format!("email:{email}")) {
            return Err(RATE_LIMITED);
        }
        let offered = headers
            .get(INVITE_CODE_HEADER)
            .and_then(|value| value.to_str().ok());
        if !app.gate.code_matches(offered) {
            return Err(FORBIDDEN);
        }
    }

    let mut tx = app.pool.begin().await?;
    let org_id: Uuid = sqlx::query_scalar(
        "INSERT INTO orgs (name) VALUES ('dev')
         ON CONFLICT (name) DO UPDATE SET name = EXCLUDED.name RETURNING id",
    )
    .fetch_one(&mut *tx)
    .await?;
    let (id, SqlJson(user)) = sqlx::query_as::<_, (Uuid, SqlJson<User>)>(
        "INSERT INTO users (org_id, display_name, email) VALUES ($1, $2, $3)
         ON CONFLICT (org_id, email) DO UPDATE SET display_name = EXCLUDED.display_name
         WHERE users.deleted_at IS NULL RETURNING id, to_jsonb(users)",
    )
    .bind(org_id)
    .bind(name)
    .bind(email)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(USER_NOT_FOUND)?;
    let token = new_session(&mut tx, id).await?;
    tx.commit().await?;
    Ok(Json(Session { token, user }))
}

/// A random 32-byte token for `user`; only its hash is stored.
pub(super) async fn new_session(db: &mut PgConnection, user: Uuid) -> Result<String, Error> {
    let token: String = sqlx::query_scalar("SELECT encode(gen_random_bytes(32), 'hex')")
        .fetch_one(&mut *db)
        .await?;
    sqlx::query(
        "INSERT INTO sessions (token_hash, user_id) VALUES (sha256(convert_to($1, 'UTF8')), $2)",
    )
    .bind(&token)
    .bind(user)
    .execute(db)
    .await?;
    Ok(token)
}

pub(super) async fn logout(State(app): State<App>, auth: Auth) -> Result<StatusCode, Error> {
    let _write = app.chat_writes.lock().await;
    sqlx::query(
        "UPDATE sessions SET revoked_at = now() WHERE token_hash = $1 AND revoked_at IS NULL",
    )
    .bind(&auth.token_hash)
    .execute(&app.pool)
    .await?;
    app.hub
        .publish(auth.user_id, Push::Revoked(auth.token_hash));
    Ok(StatusCode::NO_CONTENT)
}

pub(super) async fn me(auth: Auth) -> Json<User> {
    Json(auth.user)
}

#[derive(Deserialize)]
pub(super) struct Search {
    q: Option<String>,
    limit: Option<u32>,
}

pub(super) async fn users(
    State(app): State<App>,
    auth: Auth,
    Params(query): Params<Search>,
) -> Result<Json<Vec<User>>, Error> {
    let q = query.q.unwrap_or_default();
    if q.contains('\0') {
        return Err(Error::INVALID_REQUEST);
    }
    let rows = sqlx::query_scalar::<_, SqlJson<User>>(
        "SELECT to_jsonb(u) FROM users u
         WHERE org_id = $1 AND deleted_at IS NULL
         AND (strpos(lower(unaccent(translate(display_name, 'đĐ', 'dD'))),
                    lower(unaccent(translate($2, 'đĐ', 'dD')))) > 0
           OR strpos(lower(unaccent(translate(email, 'đĐ', 'dD'))),
                    lower(unaccent(translate($2, 'đĐ', 'dD')))) > 0)
         ORDER BY lower(display_name), id LIMIT $3",
    )
    .bind(auth.org_id)
    .bind(q)
    .bind(limit(query.limit))
    .fetch_all(&app.pool)
    .await?;
    Ok(Json(rows.into_iter().map(|row| row.0).collect()))
}

pub(super) async fn user(
    State(app): State<App>,
    auth: Auth,
    Path(id): Path<String>,
) -> Result<Json<User>, Error> {
    let mut db = app.pool.acquire().await?;
    Ok(Json(
        find_user(&mut db, auth.org_id, parse_id(&id, USER_NOT_FOUND)?).await?,
    ))
}

pub(super) async fn find_user(
    db: &mut PgConnection,
    org_id: Uuid,
    id: Uuid,
) -> Result<User, Error> {
    let SqlJson(user) = sqlx::query_scalar::<_, SqlJson<User>>(
        "SELECT to_jsonb(u) FROM users u WHERE org_id = $1 AND id = $2 AND deleted_at IS NULL",
    )
    .bind(org_id)
    .bind(id)
    .fetch_optional(db)
    .await?
    .ok_or(USER_NOT_FOUND)?;
    Ok(user)
}

pub(super) async fn authenticate_socket(auth: &Auth, app: &App) -> Result<(), Error> {
    if auth.active(&app.pool).await? {
        Ok(())
    } else {
        Err(INVALID_TOKEN)
    }
}

pub(super) fn socket_rejection() -> Response {
    Error::INVALID_REQUEST.into_response()
}

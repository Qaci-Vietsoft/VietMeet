use std::{
    env,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use axum::{
    Json, Router,
    extract::{Path, State, rejection::JsonRejection},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use jsonwebtoken::{EncodingKey, Header, encode};
use serde::Serialize;
use sqlx::PgPool;
use uuid::Uuid;
use vietmeet_core::{ApiError, JoinRequest, Joined, Meeting};

#[derive(Clone)]
struct App {
    pool: PgPool,
    livekit: Arc<LiveKit>,
    chat_updates: tokio::sync::watch::Sender<()>,
    dev_auth: bool,
    gate: Arc<v1::SignInGate>,
    hub: Arc<v1::LocalHub>,
    chat_writes: Arc<tokio::sync::Mutex<()>>,
}

struct LiveKit {
    public_url: String,
    api_key: String,
    signing_key: EncodingKey,
}

struct Error(StatusCode, &'static str);

impl Error {
    const NOT_FOUND: Self = Self(StatusCode::NOT_FOUND, "room_not_found");
    const INVALID_REQUEST: Self = Self(StatusCode::BAD_REQUEST, "invalid_request");
    const INTERNAL: Self = Self(StatusCode::INTERNAL_SERVER_ERROR, "internal_error");
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        (
            self.0,
            Json(ApiError {
                code: self.1.into(),
            }),
        )
            .into_response()
    }
}

impl From<sqlx::Error> for Error {
    fn from(error: sqlx::Error) -> Self {
        // Database errors can include row contents. Keep only the database error code.
        if let Some(error) = error.as_database_error() {
            eprintln!("PostgreSQL query failed ({:?})", error.code());
        } else {
            eprintln!("PostgreSQL operation failed");
        }
        Self::INTERNAL
    }
}

#[derive(Serialize)]
struct Claims<'a> {
    iss: &'a str,
    sub: &'a str,
    name: &'a str,
    nbf: u64,
    exp: u64,
    video: VideoGrant<'a>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct VideoGrant<'a> {
    room: &'a str,
    room_join: bool,
    can_publish: bool,
    can_subscribe: bool,
    can_publish_data: bool,
}

impl LiveKit {
    fn token(&self, room: &str, identity: &str, name: &str) -> Result<String, Error> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| Error::INTERNAL)?
            .as_secs();
        let claims = Claims {
            iss: &self.api_key,
            sub: identity,
            name,
            nbf: now,
            exp: now + 300,
            video: VideoGrant {
                room,
                room_join: true,
                can_publish: true,
                can_subscribe: true,
                can_publish_data: false,
            },
        };
        encode(&Header::default(), &claims, &self.signing_key).map_err(|_| Error::INTERNAL)
    }
}

async fn create(State(app): State<App>) -> Result<(StatusCode, Json<Meeting>), Error> {
    loop {
        let id = Uuid::new_v4().simple().to_string();
        let code = id[..8].to_owned();
        let result = sqlx::query("INSERT INTO meetings (code) VALUES ($1) ON CONFLICT DO NOTHING")
            .bind(&code)
            .execute(&app.pool)
            .await?;
        if result.rows_affected() != 0 {
            return Ok((StatusCode::CREATED, Json(Meeting { code })));
        }
    }
}

async fn room(pool: &PgPool, code: &str) -> Result<(), Error> {
    sqlx::query_scalar::<_, String>("SELECT code FROM meetings WHERE code = $1")
        .bind(code)
        .fetch_optional(pool)
        .await?
        .ok_or(Error::NOT_FOUND)?;
    Ok(())
}

async fn lookup(State(app): State<App>, Path(code): Path<String>) -> Result<Json<Meeting>, Error> {
    room(&app.pool, &code).await?;
    Ok(Json(Meeting { code }))
}

async fn join(
    State(app): State<App>,
    Path(code): Path<String>,
    payload: Result<Json<JoinRequest>, JsonRejection>,
) -> Result<Json<Joined>, Error> {
    let Json(request) = payload.map_err(|_| Error::INVALID_REQUEST)?;
    let name = request.display_name.trim();
    if name.is_empty() || name.contains('\0') {
        return Err(Error::INVALID_REQUEST);
    }
    room(&app.pool, &code).await?;
    let participant_id = Uuid::new_v4().to_string();
    let livekit_token = app.livekit.token(&code, &participant_id, name)?;
    let chat_token = Uuid::new_v4().simple().to_string();
    sqlx::query(
        "INSERT INTO participants (room_code, id, display_name, chat_token_hash)
         VALUES ($1, $2, $3, sha256(convert_to($4, 'UTF8')))",
    )
    .bind(code)
    .bind(&participant_id)
    .bind(name)
    .bind(&chat_token)
    .execute(&app.pool)
    .await?;
    Ok(Json(Joined {
        participant_id,
        livekit_url: app.livekit.public_url.clone(),
        livekit_token,
        chat_token,
    }))
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let livekit = Arc::new(LiveKit {
        public_url: env::var("LIVEKIT_PUBLIC_URL")?,
        api_key: env::var("LIVEKIT_API_KEY")?,
        signing_key: EncodingKey::from_secret(env::var("LIVEKIT_API_SECRET")?.as_bytes()),
    });
    let pool = PgPool::connect(&env::var("DATABASE_URL")?).await?;
    sqlx::migrate!().run(&pool).await?;
    let app = Router::new()
        .nest("/api/v1", v1::routes())
        .route("/healthz", get(|| async { "ok" }))
        .route("/api/v1/meetings", post(create))
        .route("/api/v1/meetings/{code}", get(lookup))
        .route("/api/v1/meetings/{code}/join", post(join))
        .route("/api/v1/meetings/{code}/messages", get(chat::history))
        .route("/api/v1/meetings/{code}/ws", get(chat::upgrade))
        .with_state(App {
            pool,
            livekit,
            chat_updates: tokio::sync::watch::Sender::new(()),
            dev_auth: env::var("VIETMEET_DEV_AUTH").as_deref() == Ok("1"),
            gate: Arc::new(v1::SignInGate::from_env()),
            hub: Arc::default(),
            chat_writes: Arc::default(),
        });
    let port = env::var("VIETMEET_PORT").unwrap_or_else(|_| "8080".into());
    let listener = tokio::net::TcpListener::bind(format!("0.0.0.0:{port}")).await?;
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .await?;
    Ok(())
}
mod chat;
mod v1;

use std::{env, sync::Arc};

use axum::{
    Json, Router,
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
};
use sqlx::PgPool;
use vietmeet_core::ApiError;

use livekit::LiveKit;

#[derive(Clone)]
struct App {
    pool: PgPool,
    storage: Option<Arc<v1::Storage>>,
    livekit: Arc<LiveKit>,
    /// Base of join links (`VIETMEET_PUBLIC_URL`, no trailing slash).
    public_url: Arc<str>,
    dev_auth: bool,
    gate: Arc<v1::SignInGate>,
    hub: Arc<v1::LocalHub>,
    call_ring_seconds: u64,
    meeting_reactions: Arc<std::sync::Mutex<v1::ReactionLimit>>,
    chat_writes: Arc<tokio::sync::Mutex<()>>,
    presence: Arc<v1::PresenceState>,
    forwarder: Arc<v1::Forwarder>,
    issuer: Arc<v1::Issuer>,
    /// Shared secret of the F-Eco lifecycle webhooks; without it the endpoint answers `404`.
    webhook_secret: Option<Arc<str>>,
}

struct Error(StatusCode, &'static str);

impl Error {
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

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let livekit = Arc::new(LiveKit::from_env()?);
    let port = env::var("VIETMEET_PORT").unwrap_or_else(|_| "8080".into());
    let public_url = env::var("VIETMEET_PUBLIC_URL")
        .unwrap_or_else(|_| format!("http://127.0.0.1:{port}"))
        .trim_end_matches('/')
        .to_owned();
    let database_url = env::var("DATABASE_URL")?;
    let pool = PgPool::connect(&database_url).await?;
    let storage = v1::Storage::from_env(&database_url)?.map(Arc::new);
    sqlx::migrate!().run(&pool).await?;
    let call_ring_seconds = env::var("VIETMEET_CALL_RING_SECONDS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|&value| (1..=300).contains(&value))
        .unwrap_or(vietmeet_core::v1::CALL_RING_SECONDS);
    let dev_auth = env::var("VIETMEET_DEV_AUTH").as_deref() == Ok("1");
    let state = App {
        pool,
        storage,
        livekit,
        public_url: public_url.into(),
        dev_auth,
        gate: Arc::new(v1::SignInGate::from_env()),
        hub: Arc::default(),
        call_ring_seconds,
        meeting_reactions: Arc::default(),
        chat_writes: Arc::default(),
        presence: Arc::new(v1::PresenceState::from_env()),
        forwarder: Arc::new(v1::Forwarder::from_env()),
        issuer: Arc::new(v1::Issuer::from_env(dev_auth)),
        webhook_secret: env::var("VIETMEET_FECO_WEBHOOK_SECRET")
            .ok()
            .filter(|secret| !secret.is_empty())
            .map(Into::into),
    };
    if env::var("VIETMEET_CALL_SWEEP").as_deref() != Ok("0") {
        tokio::spawn(v1::sweep_calls(state.clone()));
    }
    tokio::spawn(v1::sweep_presence(state.clone()));
    // Forwarding to F-Eco needs the instance that owns the sockets, so it is opt-in.
    if env::var("VIETMEET_FORWARD_NOTIFICATIONS").as_deref() == Ok("1") {
        tokio::spawn(v1::sweep_notifications(state.clone()));
    }
    if state.storage.is_some() {
        tokio::spawn(v1::sweep_files(state.clone()));
    }
    let app = Router::new()
        .nest("/api/v1", v1::routes())
        .route("/livekit/webhook", axum::routing::post(v1::livekit_webhook))
        .route("/healthz", get(|| async { "ok" }))
        .with_state(state);
    let listener = tokio::net::TcpListener::bind(format!("0.0.0.0:{port}")).await?;
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .await?;
    Ok(())
}
mod livekit;
mod v1;

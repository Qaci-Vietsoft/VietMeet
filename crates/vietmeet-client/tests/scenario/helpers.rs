use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use futures_util::StreamExt;
use reqwest::{Client, Response, StatusCode};
use serde::Serialize;
use tokio::{net::TcpStream, time::timeout};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream,
    tungstenite::{Message as Frame, client::IntoClientRequest},
};
use vietmeet_core::{
    ApiError,
    v1::{DevSignIn, ServerEvent, Session},
};

pub type WsSocket = WebSocketStream<MaybeTlsStream<TcpStream>>;

static COUNTER: AtomicU64 = AtomicU64::new(1);

pub fn api() -> String {
    std::env::var("VIETMEET_API_URL").unwrap_or_else(|_| "http://127.0.0.1:18080".into())
}

pub fn unique_email(prefix: &str) -> String {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    format!("{prefix}-{ts}-{n}@vietmeet.local")
}

pub async fn dev_sign_in(http: &Client, display_name: &str, email: &str) -> Session {
    let resp = http
        .post(format!("{}/api/v1/auth/dev", api()))
        .json(&DevSignIn {
            display_name: display_name.into(),
            email: email.into(),
        })
        .send()
        .await
        .expect("POST /api/v1/auth/dev");
    assert_eq!(
        resp.status(),
        StatusCode::OK,
        "expected 200 from POST /api/v1/auth/dev"
    );
    resp.json::<Session>().await.expect("parse Session")
}

pub async fn auth_get(http: &Client, token: &str, path: &str) -> Response {
    http.get(format!("{}/api/v1{path}", api()))
        .bearer_auth(token)
        .send()
        .await
        .expect("GET request")
}

pub async fn auth_post<B: Serialize>(http: &Client, token: &str, path: &str, body: &B) -> Response {
    http.post(format!("{}/api/v1{path}", api()))
        .bearer_auth(token)
        .json(body)
        .send()
        .await
        .expect("POST request")
}

pub async fn auth_put(http: &Client, token: &str, path: &str) -> Response {
    http.put(format!("{}/api/v1{path}", api()))
        .bearer_auth(token)
        .send()
        .await
        .expect("PUT request")
}

pub async fn auth_put_json<B: Serialize>(
    http: &Client,
    token: &str,
    path: &str,
    body: &B,
) -> Response {
    http.put(format!("{}/api/v1{path}", api()))
        .bearer_auth(token)
        .json(body)
        .send()
        .await
        .expect("PUT JSON request")
}

pub async fn auth_patch<B: Serialize>(
    http: &Client,
    token: &str,
    path: &str,
    body: &B,
) -> Response {
    http.patch(format!("{}/api/v1{path}", api()))
        .bearer_auth(token)
        .json(body)
        .send()
        .await
        .expect("PATCH request")
}

pub async fn auth_delete(http: &Client, token: &str, path: &str) -> Response {
    http.delete(format!("{}/api/v1{path}", api()))
        .bearer_auth(token)
        .send()
        .await
        .expect("DELETE request")
}

pub async fn parse_api_error(resp: Response) -> ApiError {
    resp.json::<ApiError>().await.expect("parse ApiError")
}

pub async fn connect_ws(token: &str) -> WsSocket {
    let root = api().replacen("http", "ws", 1);
    let url = format!("{root}/api/v1/ws");
    let mut request = url.into_client_request().unwrap();
    request
        .headers_mut()
        .insert("authorization", format!("Bearer {token}").parse().unwrap());
    let (mut socket, _) = tokio_tungstenite::connect_async(request)
        .await
        .expect("WebSocket upgrade /api/v1/ws");
    let first = next_server_event(&mut socket).await;
    assert!(
        matches!(first, ServerEvent::Hello { .. }),
        "expected Hello as first WS event, got {first:?}"
    );
    socket
}

pub async fn next_server_event(socket: &mut WsSocket) -> ServerEvent {
    timeout(Duration::from_secs(5), async {
        loop {
            match socket.next().await {
                Some(Ok(Frame::Text(text))) => {
                    return serde_json::from_str::<ServerEvent>(&text).expect("parse ServerEvent");
                }
                Some(Ok(Frame::Ping(_) | Frame::Pong(_))) => continue,
                other => panic!("unexpected WebSocket frame: {other:?}"),
            }
        }
    })
    .await
    .expect("timed out waiting for ServerEvent")
}

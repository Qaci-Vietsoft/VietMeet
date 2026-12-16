use std::time::Duration;

use async_trait::async_trait;
use reqwest::{Client, Method, RequestBuilder, Url};
use serde::de::DeserializeOwned;

use crate::{ApiError, Chat, JoinRequest, Joined, Meeting, MeetingClient, Message, Result};

#[derive(Clone)]
pub struct HttpMeetingClient {
    client: Client,
    base: Url,
}

pub(crate) fn error(code: &str) -> ApiError {
    ApiError { code: code.into() }
}

pub(crate) fn transport(server: &str) -> Result<(Url, Client)> {
    let base = Url::parse(server).map_err(|_| error("invalid_url"))?;
    if !matches!(base.scheme(), "http" | "https")
        || base.host().is_none()
        || base.path() != "/"
        || base.query().is_some()
        || base.fragment().is_some()
    {
        return Err(error("invalid_url"));
    }
    let client = Client::builder()
        .timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| error("transport_error"))?;
    Ok((base, client))
}

impl HttpMeetingClient {
    /// Construct from the server root, e.g. http://127.0.0.1:18080.
    pub fn new(server: &str) -> Result<Self> {
        let (base, client) = transport(server)?;
        Ok(Self { client, base })
    }

    fn url(&self, path: &[&str]) -> Url {
        let mut url = self.base.clone();
        url.path_segments_mut()
            .expect("HTTP URL")
            .extend(["api", "v1", "meetings"])
            .extend(path);
        url
    }

    fn room_url(&self, code: &str, path: &[&str]) -> Result<Url> {
        // URL path construction drops dot segments.
        if matches!(code, "" | "." | "..") {
            return Err(error("room_not_found"));
        }
        let mut url = self.url(&[code]);
        url.path_segments_mut().expect("HTTP URL").extend(path);
        Ok(url)
    }

    async fn request<T: DeserializeOwned>(&self, request: RequestBuilder) -> Result<T> {
        let response = request.send().await.map_err(|_| error("transport_error"))?;
        if !response.status().is_success() {
            return Err(response
                .json()
                .await
                .unwrap_or_else(|_| error("server_error")));
        }
        response.json().await.map_err(|_| error("invalid_response"))
    }
}

#[async_trait]
impl MeetingClient for HttpMeetingClient {
    async fn create(&self) -> Result<Meeting> {
        self.request(self.client.request(Method::POST, self.url(&[])))
            .await
    }

    async fn get(&self, code: &str) -> Result<Meeting> {
        self.request(self.client.get(self.room_url(code, &[])?))
            .await
    }

    async fn join(&self, code: &str, request: JoinRequest) -> Result<Joined> {
        self.request(
            self.client
                .post(self.room_url(code, &["join"])?)
                .json(&request),
        )
        .await
    }

    async fn history(&self, code: &str, token: &str, after: u64) -> Result<Vec<Message>> {
        self.request(
            self.client
                .get(self.room_url(code, &["messages"])?)
                .bearer_auth(token)
                .query(&[("after", after)]),
        )
        .await
    }

    async fn chat(&self, code: &str, token: &str, after: u64) -> Result<Chat> {
        let mut url = self.room_url(code, &["ws"])?;
        let scheme = if url.scheme() == "https" { "wss" } else { "ws" };
        url.set_scheme(scheme).map_err(|_| error("invalid_url"))?;
        crate::socket::open(url, token, after).await
    }
}

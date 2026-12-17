use std::time::Duration;

use async_trait::async_trait;
use futures_util::{SinkExt, StreamExt};
use reqwest::{Client, Method, RequestBuilder, Response, Url};
use serde::{Serialize, de::DeserializeOwned};
use tokio::{net::TcpStream, time::timeout};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async,
    tungstenite::{
        Error as WsError, Message as Frame,
        client::IntoClientRequest,
        http::{HeaderValue, header},
    },
};
use vietmeet_core::v1::*;

use super::{Connection, Progress, V1Client, V1Socket};
use crate::{Result, http::error};

const IO_TIMEOUT: Duration = Duration::from_secs(10);
const SOCKET_TIMEOUT: Duration = Duration::from_secs(35);

#[derive(Clone)]
pub struct HttpV1Client {
    base: Url,
    client: Client,
    invite_code: Option<String>,
}

impl HttpV1Client {
    /// Construct from the server root, such as `http://127.0.0.1:18080`.
    pub fn new(server: &str) -> Result<Self> {
        let (base, client) = crate::http::transport(server)?;
        Ok(Self {
            base,
            client,
            invite_code: None,
        })
    }

    /// Send the shared invite code with [`V1Client::dev_sign_in`] (servers that set
    /// `VIETMEET_DEV_INVITE_CODE`).
    pub fn with_invite_code(mut self, code: impl Into<String>) -> Self {
        self.invite_code = Some(code.into());
        self
    }

    fn url(&self, path: &[&str]) -> Url {
        let mut url = self.base.clone();
        url.path_segments_mut()
            .expect("HTTP URL")
            .extend(["api", "v1"])
            .extend(path);
        url
    }

    fn transfer(&self, method: Method, path: &str, token: &str) -> Result<RequestBuilder> {
        let url = self
            .base
            .join(path)
            .map_err(|_| error("invalid_response"))?;
        if url.origin() != self.base.origin() || !url.path().starts_with("/api/v1/files/") {
            return Err(error("invalid_response"));
        }
        Ok(self
            .client
            .request(method, url)
            .bearer_auth(token)
            .timeout(Duration::from_secs(60)))
    }

    fn request(&self, method: Method, path: &[&str], token: &str) -> Result<RequestBuilder> {
        if path
            .iter()
            .any(|segment| matches!(*segment, "" | "." | ".."))
        {
            let code = if path.first() == Some(&"users") || path.get(2) == Some(&"members") {
                codes::USER_NOT_FOUND
            } else if path.first() == Some(&"messages") {
                codes::MESSAGE_NOT_FOUND
            } else if path.first() == Some(&"files") {
                codes::FILE_NOT_FOUND
            } else if path.first() == Some(&"teams") {
                codes::TEAM_NOT_FOUND
            } else if path.first() == Some(&"channels") {
                codes::CHANNEL_NOT_FOUND
            } else if path.first() == Some(&"calls") {
                codes::CALL_NOT_FOUND
            } else if path.first() == Some(&"speed-dial") {
                codes::USER_NOT_FOUND
            } else if path.first() == Some(&"meetings") {
                if path.get(2) == Some(&"participants") {
                    codes::PARTICIPANT_NOT_FOUND
                } else {
                    codes::ROOM_NOT_FOUND
                }
            } else {
                codes::CONVERSATION_NOT_FOUND
            };
            return Err(error(code));
        }
        Ok(self
            .client
            .request(method, self.url(path))
            .bearer_auth(token))
    }
}

async fn success(request: RequestBuilder) -> Result<Response> {
    let response = request.send().await.map_err(|_| error("transport_error"))?;
    if !response.status().is_success() {
        return Err(response
            .json()
            .await
            .unwrap_or_else(|_| error("server_error")));
    }
    Ok(response)
}

async fn json<T: DeserializeOwned>(request: RequestBuilder) -> Result<T> {
    success(request)
        .await?
        .json()
        .await
        .map_err(|_| error("invalid_response"))
}

async fn empty(request: RequestBuilder) -> Result<()> {
    success(request).await?;
    Ok(())
}

#[derive(Serialize)]
struct Page {
    limit: Option<u32>,
    before: Option<u64>,
    after: Option<u64>,
}

impl HttpV1Client {
    async fn connect(&self, token: &str, presence: bool) -> Result<V1Socket> {
        let mut url = self.url(&["ws"]);
        if presence {
            url.set_query(Some("presence=1"));
        }
        let scheme = if url.scheme() == "https" { "wss" } else { "ws" };
        url.set_scheme(scheme).map_err(|_| error("invalid_url"))?;
        let mut request = url
            .as_str()
            .into_client_request()
            .map_err(|_| error("invalid_url"))?;
        let mut auth = HeaderValue::from_str(&format!("Bearer {token}"))
            .map_err(|_| error(codes::INVALID_TOKEN))?;
        auth.set_sensitive(true);
        request.headers_mut().insert(header::AUTHORIZATION, auth);
        let (socket, _) = timeout(IO_TIMEOUT, connect_async(request))
            .await
            .map_err(|_| error("transport_error"))?
            .map_err(|failure| match failure {
                WsError::Http(response) => response
                    .body()
                    .as_deref()
                    .and_then(|body| serde_json::from_slice(body).ok())
                    .unwrap_or_else(|| error("server_error")),
                _ => error("transport_error"),
            })?;
        Ok(V1Socket {
            connection: Some(Connection::Http(Box::new(socket))),
            close_code: None,
        })
    }

    /// `GET /dev/notifications`: F-Eco forwards of the caller. Only development servers answer.
    pub async fn dev_notifications(&self, token: &str) -> Result<Vec<ForwardedNotification>> {
        json(self.request(Method::GET, &["dev", "notifications"], token)?).await
    }
}

#[async_trait]
impl V1Client for HttpV1Client {
    async fn dev_sign_in(&self, request: DevSignIn) -> Result<Session> {
        let mut post = self.client.post(self.url(&["auth", "dev"])).json(&request);
        if let Some(code) = &self.invite_code {
            post = post.header(INVITE_CODE_HEADER, code);
        }
        json(post).await
    }

    async fn feco_exchange(&self, request: FecoExchange) -> Result<Session> {
        json(
            self.client
                .post(self.url(&["auth", "feco", "exchange"]))
                .json(&request),
        )
        .await
    }

    async fn auth_config(&self) -> Result<AuthConfig> {
        json(self.client.get(self.url(&["auth", "config"]))).await
    }

    async fn policies(&self, token: &str) -> Result<Policies> {
        json(self.request(Method::GET, &["admin", "policies"], token)?).await
    }

    async fn set_policies(&self, token: &str, request: Policies) -> Result<Policies> {
        json(
            self.request(Method::PUT, &["admin", "policies"], token)?
                .json(&request),
        )
        .await
    }

    async fn logout(&self, token: &str) -> Result<()> {
        empty(self.request(Method::POST, &["auth", "logout"], token)?).await
    }

    async fn me(&self, token: &str) -> Result<User> {
        json(self.request(Method::GET, &["me"], token)?).await
    }

    async fn users(&self, token: &str, q: &str, limit: Option<u32>) -> Result<Vec<User>> {
        json(
            self.request(Method::GET, &["users"], token)?
                .query(&[("q", q)])
                .query(&Page {
                    limit,
                    before: None,
                    after: None,
                }),
        )
        .await
    }

    async fn user(&self, token: &str, id: &str) -> Result<User> {
        json(self.request(Method::GET, &["users", id], token)?).await
    }

    async fn conversations(
        &self,
        token: &str,
        limit: Option<u32>,
    ) -> Result<Vec<ConversationSummary>> {
        json(
            self.request(Method::GET, &["conversations"], token)?
                .query(&Page {
                    limit,
                    before: None,
                    after: None,
                }),
        )
        .await
    }

    async fn create_conversation(
        &self,
        token: &str,
        request: CreateConversation,
    ) -> Result<Conversation> {
        json(
            self.request(Method::POST, &["conversations"], token)?
                .json(&request),
        )
        .await
    }

    async fn conversation(&self, token: &str, id: &str) -> Result<Conversation> {
        json(self.request(Method::GET, &["conversations", id], token)?).await
    }

    async fn update_conversation(
        &self,
        token: &str,
        id: &str,
        request: UpdateConversation,
    ) -> Result<Conversation> {
        json(
            self.request(Method::PATCH, &["conversations", id], token)?
                .json(&request),
        )
        .await
    }

    async fn add_members(&self, token: &str, id: &str, request: AddMembers) -> Result<()> {
        empty(
            self.request(Method::POST, &["conversations", id, "members"], token)?
                .json(&request),
        )
        .await
    }

    async fn remove_member(&self, token: &str, id: &str, user_id: &str) -> Result<()> {
        empty(self.request(
            Method::DELETE,
            &["conversations", id, "members", user_id],
            token,
        )?)
        .await
    }

    async fn events(
        &self,
        token: &str,
        id: &str,
        after: u64,
        limit: Option<u32>,
    ) -> Result<Vec<Event>> {
        json(
            self.request(Method::GET, &["conversations", id, "events"], token)?
                .query(&Page {
                    limit,
                    before: None,
                    after: Some(after),
                }),
        )
        .await
    }

    async fn messages(
        &self,
        token: &str,
        id: &str,
        before: Option<u64>,
        limit: Option<u32>,
    ) -> Result<Vec<Message>> {
        json(
            self.request(Method::GET, &["conversations", id, "messages"], token)?
                .query(&Page {
                    limit,
                    before,
                    after: None,
                }),
        )
        .await
    }

    async fn send_message(&self, token: &str, id: &str, request: SendMessage) -> Result<Message> {
        json(
            self.request(Method::POST, &["conversations", id, "messages"], token)?
                .json(&request),
        )
        .await
    }

    async fn read(&self, token: &str, id: &str, request: ReadCursor) -> Result<()> {
        empty(
            self.request(Method::PUT, &["conversations", id, "read"], token)?
                .json(&request),
        )
        .await
    }

    async fn react(&self, token: &str, message_id: &str, emoji: &str) -> Result<()> {
        empty(self.request(
            Method::PUT,
            &["messages", message_id, "reactions", emoji],
            token,
        )?)
        .await
    }

    async fn unreact(&self, token: &str, message_id: &str, emoji: &str) -> Result<()> {
        empty(self.request(
            Method::DELETE,
            &["messages", message_id, "reactions", emoji],
            token,
        )?)
        .await
    }

    async fn pin(&self, token: &str, message_id: &str) -> Result<()> {
        empty(self.request(Method::PUT, &["messages", message_id, "pin"], token)?).await
    }

    async fn unpin(&self, token: &str, message_id: &str) -> Result<()> {
        empty(self.request(Method::DELETE, &["messages", message_id, "pin"], token)?).await
    }

    async fn pins(&self, token: &str, id: &str) -> Result<Vec<Message>> {
        json(self.request(Method::GET, &["conversations", id, "pins"], token)?).await
    }

    async fn edit_message(
        &self,
        token: &str,
        message_id: &str,
        request: EditMessage,
    ) -> Result<Message> {
        json(
            self.request(Method::PATCH, &["messages", message_id], token)?
                .json(&request),
        )
        .await
    }

    async fn delete_message(&self, token: &str, message_id: &str) -> Result<()> {
        empty(self.request(Method::DELETE, &["messages", message_id], token)?).await
    }

    async fn begin_file_upload(&self, token: &str, request: BeginFileUpload) -> Result<FileUpload> {
        json(
            self.request(Method::POST, &["files"], token)?
                .json(&request),
        )
        .await
    }

    async fn put_file(&self, token: &str, upload: &FileUpload, bytes: Vec<u8>) -> Result<()> {
        empty(
            self.transfer(Method::PUT, &upload.upload_url, token)?
                .body(bytes),
        )
        .await
    }

    async fn put_file_progress(
        &self,
        token: &str,
        upload: &FileUpload,
        bytes: Vec<u8>,
        progress: Progress,
    ) -> Result<()> {
        const CHUNK: usize = 64 * 1024;
        let total = bytes.len();
        let mut sent = 0usize;
        let chunks = bytes
            .chunks(CHUNK)
            .map(<[u8]>::to_vec)
            .collect::<Vec<_>>()
            .into_iter();
        let body =
            reqwest::Body::wrap_stream(futures_util::stream::iter(chunks.map(move |chunk| {
                sent += chunk.len();
                progress(sent as u64);
                Ok::<_, std::io::Error>(chunk)
            })));
        empty(
            self.transfer(Method::PUT, &upload.upload_url, token)?
                .header(reqwest::header::CONTENT_LENGTH, total)
                .body(body),
        )
        .await
    }

    async fn get_file_progress(
        &self,
        token: &str,
        download: &FileDownload,
        progress: Progress,
    ) -> Result<Vec<u8>> {
        let mut response = success(self.transfer(Method::GET, &download.url, token)?).await?;
        let mut all = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| error("transport_error"))?
        {
            all.extend_from_slice(&chunk);
            progress(all.len() as u64);
        }
        Ok(all)
    }

    async fn complete_file_upload(
        &self,
        token: &str,
        file: &str,
        version: u32,
    ) -> Result<FileSummary> {
        json(self.request(
            Method::POST,
            &["files", file, "versions", &version.to_string(), "complete"],
            token,
        )?)
        .await
    }

    async fn abort_file_upload(&self, token: &str, file: &str, version: u32) -> Result<()> {
        empty(self.request(
            Method::DELETE,
            &["files", file, "versions", &version.to_string()],
            token,
        )?)
        .await
    }

    async fn file_download(
        &self,
        token: &str,
        file: &str,
        version: Option<u32>,
    ) -> Result<FileDownload> {
        let mut request = self.request(Method::GET, &["files", file, "download"], token)?;
        if let Some(version) = version {
            request = request.query(&[("version", version)]);
        }
        json(request).await
    }

    async fn get_file(&self, token: &str, download: &FileDownload) -> Result<Vec<u8>> {
        let response = success(self.transfer(Method::GET, &download.url, token)?).await?;
        response
            .bytes()
            .await
            .map(|bytes| bytes.to_vec())
            .map_err(|_| error("transport_error"))
    }

    async fn files(&self, token: &str, conversation: &str) -> Result<Vec<FileSummary>> {
        json(self.request(
            Method::GET,
            &["conversations", conversation, "files"],
            token,
        )?)
        .await
    }

    async fn file_versions(&self, token: &str, file: &str) -> Result<Vec<FileVersionInfo>> {
        json(self.request(Method::GET, &["files", file, "versions"], token)?).await
    }

    async fn file_comments(&self, token: &str, file: &str) -> Result<Vec<FileComment>> {
        json(self.request(Method::GET, &["files", file, "comments"], token)?).await
    }

    async fn add_file_comment(
        &self,
        token: &str,
        file: &str,
        request: AddFileComment,
    ) -> Result<FileComment> {
        json(
            self.request(Method::POST, &["files", file, "comments"], token)?
                .json(&request),
        )
        .await
    }

    async fn set_presence(&self, token: &str, request: SetPresence) -> Result<Presence> {
        json(
            self.request(Method::PUT, &["me", "presence"], token)?
                .json(&request),
        )
        .await
    }

    async fn set_idle(&self, token: &str, idle: bool) -> Result<()> {
        empty(
            self.request(Method::PUT, &["me", "idle"], token)?
                .json(&SetIdle { idle }),
        )
        .await
    }

    async fn presence(
        &self,
        token: &str,
        user_ids: &[String],
    ) -> Result<std::collections::HashMap<String, Presence>> {
        json(
            self.request(Method::GET, &["presence"], token)?
                .query(&[("user_ids", user_ids.join(","))]),
        )
        .await
    }

    async fn set_muted(
        &self,
        token: &str,
        conversation: &str,
        muted: bool,
    ) -> Result<ConversationSummary> {
        json(
            self.request(Method::PUT, &["conversations", conversation, "mute"], token)?
                .json(&SetMuted { muted }),
        )
        .await
    }

    async fn search(&self, token: &str, query: SearchQuery) -> Result<SearchResults> {
        json(self.request(Method::GET, &["search"], token)?.query(&query)).await
    }

    async fn activity(&self, token: &str, query: ActivityQuery) -> Result<Vec<ActivityItem>> {
        json(
            self.request(Method::GET, &["activity"], token)?
                .query(&query),
        )
        .await
    }

    async fn activity_unread_count(&self, token: &str) -> Result<UnreadCount> {
        json(self.request(Method::GET, &["activity", "unread-count"], token)?).await
    }

    async fn mark_activity_read(&self, token: &str, id: &str) -> Result<()> {
        empty(self.request(Method::POST, &["activity", id, "read"], token)?).await
    }

    async fn mark_all_activity_read(&self, token: &str) -> Result<()> {
        empty(self.request(Method::POST, &["activity", "read-all"], token)?).await
    }

    async fn teams(&self, token: &str) -> Result<Vec<Team>> {
        json(self.request(Method::GET, &["teams"], token)?).await
    }

    async fn create_team(&self, token: &str, request: CreateTeam) -> Result<TeamDetail> {
        json(
            self.request(Method::POST, &["teams"], token)?
                .json(&request),
        )
        .await
    }

    async fn team(&self, token: &str, id: &str) -> Result<TeamDetail> {
        json(self.request(Method::GET, &["teams", id], token)?).await
    }

    async fn update_team(&self, token: &str, id: &str, request: UpdateTeam) -> Result<TeamDetail> {
        json(
            self.request(Method::PATCH, &["teams", id], token)?
                .json(&request),
        )
        .await
    }

    async fn add_team_member(
        &self,
        token: &str,
        id: &str,
        request: AddTeamMember,
    ) -> Result<TeamMember> {
        json(
            self.request(Method::POST, &["teams", id, "members"], token)?
                .json(&request),
        )
        .await
    }

    async fn set_team_role(
        &self,
        token: &str,
        id: &str,
        user_id: &str,
        request: UpdateTeamMember,
    ) -> Result<TeamMember> {
        json(
            self.request(Method::PATCH, &["teams", id, "members", user_id], token)?
                .json(&request),
        )
        .await
    }

    async fn remove_team_member(&self, token: &str, id: &str, user_id: &str) -> Result<()> {
        empty(self.request(Method::DELETE, &["teams", id, "members", user_id], token)?).await
    }

    async fn team_channels(&self, token: &str, id: &str) -> Result<Vec<Channel>> {
        json(self.request(Method::GET, &["teams", id, "channels"], token)?).await
    }

    async fn create_channel(
        &self,
        token: &str,
        id: &str,
        request: CreateChannel,
    ) -> Result<Channel> {
        json(
            self.request(Method::POST, &["teams", id, "channels"], token)?
                .json(&request),
        )
        .await
    }

    async fn update_channel(
        &self,
        token: &str,
        id: &str,
        request: UpdateChannel,
    ) -> Result<Channel> {
        json(
            self.request(Method::PATCH, &["channels", id], token)?
                .json(&request),
        )
        .await
    }

    async fn delete_channel(&self, token: &str, id: &str) -> Result<()> {
        empty(self.request(Method::DELETE, &["channels", id], token)?).await
    }

    async fn add_channel_members(&self, token: &str, id: &str, request: AddMembers) -> Result<()> {
        empty(
            self.request(Method::POST, &["channels", id, "members"], token)?
                .json(&request),
        )
        .await
    }

    async fn remove_channel_member(&self, token: &str, id: &str, user_id: &str) -> Result<()> {
        empty(self.request(Method::DELETE, &["channels", id, "members", user_id], token)?).await
    }

    async fn posts(
        &self,
        token: &str,
        id: &str,
        before: Option<u64>,
        limit: Option<u32>,
    ) -> Result<Vec<Post>> {
        json(
            self.request(Method::GET, &["conversations", id, "posts"], token)?
                .query(&Page {
                    limit,
                    before,
                    after: None,
                }),
        )
        .await
    }

    async fn post_replies(
        &self,
        token: &str,
        id: &str,
        message_id: &str,
        after: Option<u64>,
        limit: Option<u32>,
    ) -> Result<Vec<Message>> {
        json(
            self.request(
                Method::GET,
                &["conversations", id, "posts", message_id, "replies"],
                token,
            )?
            .query(&Page {
                limit,
                before: None,
                after,
            }),
        )
        .await
    }

    async fn lock_replies(&self, token: &str, message_id: &str, locked: bool) -> Result<Message> {
        json(
            self.request(Method::PATCH, &["messages", message_id], token)?
                .json(&LockReplies {
                    replies_locked: locked,
                }),
        )
        .await
    }

    async fn note(&self, token: &str, channel_id: &str) -> Result<Note> {
        json(self.request(Method::GET, &["channels", channel_id, "note"], token)?).await
    }

    async fn put_note(&self, token: &str, channel_id: &str, request: PutNote) -> Result<Note> {
        json(
            self.request(Method::PUT, &["channels", channel_id, "note"], token)?
                .json(&request),
        )
        .await
    }

    async fn links(&self, token: &str, channel_id: &str) -> Result<Vec<ChannelLink>> {
        json(self.request(Method::GET, &["channels", channel_id, "links"], token)?).await
    }

    async fn add_link(
        &self,
        token: &str,
        channel_id: &str,
        request: AddLink,
    ) -> Result<ChannelLink> {
        json(
            self.request(Method::POST, &["channels", channel_id, "links"], token)?
                .json(&request),
        )
        .await
    }

    async fn delete_link(&self, token: &str, channel_id: &str, link_id: &str) -> Result<()> {
        empty(self.request(
            Method::DELETE,
            &["channels", channel_id, "links", link_id],
            token,
        )?)
        .await
    }

    async fn create_meeting(&self, token: &str, request: CreateMeeting) -> Result<MeetingDetail> {
        json(
            self.request(Method::POST, &["meetings"], token)?
                .json(&request),
        )
        .await
    }

    async fn meetings(&self, token: &str, query: MeetingQuery) -> Result<Vec<MeetingDetail>> {
        json(
            self.request(Method::GET, &["meetings"], token)?
                .query(&query),
        )
        .await
    }

    async fn meeting(&self, token: &str, code: &str) -> Result<MeetingDetail> {
        json(self.request(Method::GET, &["meetings", code], token)?).await
    }

    async fn update_meeting(
        &self,
        token: &str,
        code: &str,
        request: UpdateMeeting,
    ) -> Result<MeetingDetail> {
        json(
            self.request(Method::PATCH, &["meetings", code], token)?
                .json(&request),
        )
        .await
    }

    async fn cancel_meeting(&self, token: &str, code: &str) -> Result<()> {
        empty(self.request(Method::DELETE, &["meetings", code], token)?).await
    }

    async fn join_meeting(&self, token: &str, code: &str) -> Result<JoinResult> {
        json(
            self.request(Method::POST, &["meetings", code, "join"], token)?
                .json(&JoinMeeting {}),
        )
        .await
    }

    async fn leave_meeting(&self, token: &str, code: &str) -> Result<()> {
        empty(self.request(Method::POST, &["meetings", code, "leave"], token)?).await
    }

    async fn meeting_participants(&self, token: &str, code: &str) -> Result<Vec<Participant>> {
        json(self.request(Method::GET, &["meetings", code, "participants"], token)?).await
    }

    async fn admit_participant(&self, token: &str, code: &str, id: &str) -> Result<Participant> {
        json(self.request(
            Method::POST,
            &["meetings", code, "participants", id, "admit"],
            token,
        )?)
        .await
    }

    async fn deny_participant(&self, token: &str, code: &str, id: &str) -> Result<Participant> {
        json(self.request(
            Method::POST,
            &["meetings", code, "participants", id, "deny"],
            token,
        )?)
        .await
    }

    async fn set_participant_role(
        &self,
        token: &str,
        code: &str,
        id: &str,
        role: MeetingRole,
    ) -> Result<Participant> {
        json(
            self.request(
                Method::PATCH,
                &["meetings", code, "participants", id],
                token,
            )?
            .json(&SetParticipantRole { role }),
        )
        .await
    }

    async fn remove_participant(&self, token: &str, code: &str, id: &str) -> Result<()> {
        empty(self.request(
            Method::DELETE,
            &["meetings", code, "participants", id],
            token,
        )?)
        .await
    }

    async fn set_hand(&self, token: &str, code: &str, raised: bool) -> Result<Participant> {
        json(
            self.request(Method::PUT, &["meetings", code, "hand"], token)?
                .json(&SetHand { raised }),
        )
        .await
    }

    async fn lower_hand(&self, token: &str, code: &str, id: &str) -> Result<Participant> {
        json(self.request(
            Method::DELETE,
            &["meetings", code, "participants", id, "hand"],
            token,
        )?)
        .await
    }

    async fn send_meeting_reaction(&self, token: &str, code: &str, emoji: &str) -> Result<()> {
        empty(
            self.request(Method::POST, &["meetings", code, "reactions"], token)?
                .json(&SendMeetingReaction {
                    emoji: emoji.into(),
                }),
        )
        .await
    }

    async fn attendance_csv(&self, token: &str, code: &str) -> Result<Vec<u8>> {
        let response =
            success(self.request(Method::GET, &["meetings", code, "attendance.csv"], token)?)
                .await?;
        Ok(response
            .bytes()
            .await
            .map_err(|_| error("invalid_response"))?
            .to_vec())
    }

    async fn set_recording(&self, token: &str, code: &str, active: bool) -> Result<()> {
        empty(
            self.request(Method::PUT, &["meetings", code, "recording"], token)?
                .json(&SetRecording { active }),
        )
        .await
    }

    async fn place_call(&self, token: &str, request: PlaceCall) -> Result<Call> {
        json(
            self.request(Method::POST, &["calls"], token)?
                .json(&request),
        )
        .await
    }

    async fn accept_call(&self, token: &str, id: &str) -> Result<Joined> {
        json(self.request(Method::POST, &["calls", id, "accept"], token)?).await
    }

    async fn decline_call(&self, token: &str, id: &str) -> Result<()> {
        empty(self.request(Method::POST, &["calls", id, "decline"], token)?).await
    }

    async fn end_call(&self, token: &str, id: &str) -> Result<()> {
        empty(self.request(Method::POST, &["calls", id, "end"], token)?).await
    }

    async fn calls(&self, token: &str, query: CallHistoryQuery) -> Result<Vec<Call>> {
        json(self.request(Method::GET, &["calls"], token)?.query(&query)).await
    }

    async fn speed_dial(&self, token: &str) -> Result<Vec<UserRef>> {
        json(self.request(Method::GET, &["speed-dial"], token)?).await
    }

    async fn add_speed_dial(&self, token: &str, user_id: &str) -> Result<()> {
        empty(self.request(Method::PUT, &["speed-dial", user_id], token)?).await
    }

    async fn remove_speed_dial(&self, token: &str, user_id: &str) -> Result<()> {
        empty(self.request(Method::DELETE, &["speed-dial", user_id], token)?).await
    }

    async fn socket(&self, token: &str) -> Result<V1Socket> {
        self.connect(token, false).await
    }

    async fn presence_socket(&self, token: &str) -> Result<V1Socket> {
        self.connect(token, true).await
    }
}

pub(super) type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub(super) async fn receive(
    socket: &mut Socket,
    close_code: &mut Option<u16>,
) -> Result<Option<ServerEvent>> {
    loop {
        match timeout(SOCKET_TIMEOUT, socket.next()).await {
            Ok(Some(Ok(Frame::Text(json)))) => {
                return serde_json::from_str(&json)
                    .map(Some)
                    .map_err(|_| error("invalid_response"));
            }
            Ok(Some(Ok(Frame::Close(frame)))) => {
                *close_code = frame.map(|frame| frame.code.into());
                let _ = timeout(IO_TIMEOUT, socket.flush()).await;
                return Ok(None);
            }
            Ok(Some(Ok(Frame::Ping(_)))) => {
                // Tungstenite queued the pong while reading the ping.
                timeout(IO_TIMEOUT, socket.flush())
                    .await
                    .map_err(|_| error("transport_error"))?
                    .map_err(|_| error("transport_error"))?;
            }
            Ok(Some(Ok(_))) => {}
            Ok(None) => return Ok(None),
            _ => return Err(error("transport_error")),
        }
    }
}

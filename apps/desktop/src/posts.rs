//! Posts, Notes and pinned links adapter (M7).
//!
//! `vietmeet-core` / `vietmeet-client` have no M7 types and the V1 fake drops `thread_root_id`,
//! `announcement_headline` and `replies_locked`, so the desktop keeps an adapter here that follows
//! design.md §3.7: the types, the [`PostsApi`] trait (the §3.7 M7 endpoints) and [`FakePosts`],
//! an in-memory implementation. When the Backend M7 routes exist, move the types to
//! `vietmeet-core`, add an HTTP `PostsApi` in `vietmeet-client` and delete [`FakePosts`]; the
//! views and [`PostsState`] stay.
//!
//! The socket events `post_updated`, `note_updated` and `links_changed` have no variant in
//! `ConversationEvent` yet. [`PostsState::mark_dirty`] is the hook they will call; until then the
//! open channel reloads itself every few seconds ([`REFRESH_EVERY`]).
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use vietmeet_client::ApiError;
use vietmeet_client::v1::{User, V1Client, codes};

use crate::teams::{FakeTeams, TeamRole};

pub type Result<T> = std::result::Result<T, ApiError>;

/// `403` for a reply to a locked post from someone who is not a team owner.
pub const REPLIES_LOCKED: &str = "replies_locked";
/// `409` for a note saved on an outdated version.
pub const VERSION_CONFLICT: &str = "version_conflict";
/// How often the open channel reloads while the socket has no M7 events.
pub const REFRESH_EVERY: Duration = Duration::from_secs(5);
const MAX_LINKS: usize = 20;
const MAX_TITLE_CHARS: usize = 60;

/// A post or a reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostMsg {
    pub id: String,
    pub author: User,
    pub body: String,
    pub created_at: String,
    /// Set for announcements.
    pub headline: Option<String>,
    pub thread_root_id: Option<String>,
    /// Author and excerpt of the reply this reply quotes.
    pub quote: Option<(String, String)>,
    pub replies_locked: bool,
}

/// One entry of `GET /conversations/{id}/posts`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Post {
    pub root: PostMsg,
    pub reply_count: usize,
    /// Up to two newest replies.
    pub last_replies: Vec<PostMsg>,
    pub last_activity_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub body: String,
    /// `0` while the channel has no note yet.
    pub version: u64,
    pub updated_by: Option<User>,
    pub updated_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinnedLink {
    pub id: String,
    pub title: String,
    pub url: String,
}

/// Failure of a note save: the stale base version carries the current note.
#[derive(Debug, Clone)]
pub enum PostsError {
    Api(ApiError),
    Conflict(Note),
}

impl From<ApiError> for PostsError {
    fn from(e: ApiError) -> Self {
        Self::Api(e)
    }
}

/// The M7 endpoints of design.md §3.7 that the UI uses.
#[async_trait]
pub trait PostsApi: Send + Sync {
    /// `GET /conversations/{id}/posts`, newest activity last.
    async fn posts(&self, token: &str, channel_id: &str) -> Result<Vec<Post>>;
    /// `GET /conversations/{id}/posts/{message_id}/replies`, oldest first.
    async fn replies(&self, token: &str, channel_id: &str, post_id: &str) -> Result<Vec<PostMsg>>;
    /// `POST /conversations/{id}/messages` with no thread; `headline` makes an announcement.
    async fn create_post(
        &self,
        token: &str,
        channel_id: &str,
        body: &str,
        headline: Option<&str>,
    ) -> Result<PostMsg>;
    /// `POST /conversations/{id}/messages` with `thread_root_id`; `403 replies_locked`.
    async fn reply(
        &self,
        token: &str,
        channel_id: &str,
        post_id: &str,
        body: &str,
        quote_of: Option<&str>,
    ) -> Result<PostMsg>;
    /// `PATCH /messages/{id} { replies_locked }` (author or team owner).
    async fn set_replies_locked(
        &self,
        token: &str,
        channel_id: &str,
        post_id: &str,
        locked: bool,
    ) -> Result<()>;
    /// `GET /channels/{id}/note`.
    async fn note(&self, token: &str, channel_id: &str) -> Result<Note>;
    /// `PUT /channels/{id}/note`: `409 version_conflict` with the current note.
    async fn put_note(
        &self,
        token: &str,
        channel_id: &str,
        body: &str,
        base_version: u64,
    ) -> std::result::Result<Note, PostsError>;
    /// `GET /channels/{id}/links`.
    async fn links(&self, token: &str, channel_id: &str) -> Result<Vec<PinnedLink>>;
    /// `POST /channels/{id}/links` (`400` unless `https://`).
    async fn add_link(
        &self,
        token: &str,
        channel_id: &str,
        title: &str,
        url: &str,
    ) -> Result<PinnedLink>;
    /// `DELETE /channels/{id}/links/{link_id}`.
    async fn delete_link(&self, token: &str, channel_id: &str, link_id: &str) -> Result<()>;
}

/// Whether `url` may be pinned: an absolute `https://` URL with a host and no blanks or control
/// characters (design.md §3.7: `400` unless `https://`). Returns the trimmed URL.
pub fn validate_link_url(url: &str) -> Option<String> {
    let url = url.trim();
    let scheme = url.get(..8)?;
    if !scheme.eq_ignore_ascii_case("https://") {
        return None;
    }
    let rest = &url[8..];
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or("");
    let host = host.split(':').next().unwrap_or("");
    if host.is_empty() || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return None;
    }
    Some(url.to_owned())
}

/// Text for an error of a Posts, Notes or links call.
pub fn error_text(error: &ApiError) -> &'static str {
    match error.code.as_str() {
        REPLIES_LOCKED => "Chỉ chủ nhóm được trả lời bài đăng này.",
        VERSION_CONFLICT => "Ghi chú đã được người khác cập nhật.",
        codes::FORBIDDEN => "Bạn không có quyền thực hiện thao tác này.",
        codes::INVALID_REQUEST => "Thông tin không hợp lệ. Hãy kiểm tra lại.",
        codes::NOT_FOUND => "Không tìm thấy bài đăng hoặc kênh.",
        codes::LIMIT_REACHED => "Đã đạt số liên kết tối đa của kênh.",
        "transport_error" | "invalid_url" => {
            "Không kết nối được máy chủ VietMeet. Hãy kiểm tra mạng rồi thử lại."
        }
        _ => "Không thực hiện được. Hãy thử lại.",
    }
}

fn err(code: &str) -> ApiError {
    ApiError { code: code.into() }
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

fn excerpt(body: &str) -> String {
    let flat: String = body.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out: String = flat.chars().take(80).collect();
    if flat.chars().count() > 80 {
        out.push('…');
    }
    out
}

#[derive(Default)]
struct ChannelData {
    /// Posts and replies in creation order.
    messages: Vec<PostMsg>,
    note: Option<Note>,
    links: Vec<PinnedLink>,
}

#[derive(Default)]
struct FakeState {
    channels: HashMap<String, ChannelData>,
    next: u64,
}

/// In-memory [`PostsApi`]. Identity comes from `v1`, channel membership and owners from `teams`.
pub struct FakePosts {
    v1: Arc<dyn V1Client>,
    teams: Arc<FakeTeams>,
    state: Mutex<FakeState>,
}

impl FakePosts {
    pub fn new(v1: Arc<dyn V1Client>, teams: Arc<FakeTeams>) -> Self {
        Self {
            v1,
            teams,
            state: Mutex::default(),
        }
    }

    /// The caller and their role in the channel's team (`404` for non-members).
    async fn access(&self, token: &str, channel_id: &str) -> Result<(User, TeamRole)> {
        let me = self.v1.me(token).await?;
        let role = self
            .teams
            .channel_role(&me.id, channel_id)
            .ok_or_else(|| err(codes::NOT_FOUND))?;
        Ok((me, role))
    }

    fn next_id(state: &mut FakeState, prefix: &str) -> String {
        state.next += 1;
        format!("{prefix}-{}", state.next)
    }
}

#[async_trait]
impl PostsApi for FakePosts {
    async fn posts(&self, token: &str, channel_id: &str) -> Result<Vec<Post>> {
        self.access(token, channel_id).await?;
        let state = self.state.lock().unwrap();
        let Some(data) = state.channels.get(channel_id) else {
            return Ok(Vec::new());
        };
        let mut posts: Vec<Post> = data
            .messages
            .iter()
            .filter(|m| m.thread_root_id.is_none())
            .map(|root| {
                let replies: Vec<&PostMsg> = data
                    .messages
                    .iter()
                    .filter(|m| m.thread_root_id.as_deref() == Some(root.id.as_str()))
                    .collect();
                let last_activity_at = replies
                    .last()
                    .map(|m| m.created_at.clone())
                    .unwrap_or_else(|| root.created_at.clone());
                Post {
                    root: root.clone(),
                    reply_count: replies.len(),
                    last_replies: replies
                        .iter()
                        .rev()
                        .take(2)
                        .rev()
                        .map(|m| (*m).clone())
                        .collect(),
                    last_activity_at,
                }
            })
            .collect();
        // Most recent activity last; ties keep creation order.
        posts.sort_by(|a, b| a.last_activity_at.cmp(&b.last_activity_at));
        Ok(posts)
    }

    async fn replies(&self, token: &str, channel_id: &str, post_id: &str) -> Result<Vec<PostMsg>> {
        self.access(token, channel_id).await?;
        let state = self.state.lock().unwrap();
        Ok(state
            .channels
            .get(channel_id)
            .map(|d| {
                d.messages
                    .iter()
                    .filter(|m| m.thread_root_id.as_deref() == Some(post_id))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default())
    }

    async fn create_post(
        &self,
        token: &str,
        channel_id: &str,
        body: &str,
        headline: Option<&str>,
    ) -> Result<PostMsg> {
        let (me, _) = self.access(token, channel_id).await?;
        let body = body.trim();
        let headline = headline.map(str::trim);
        if body.is_empty() || body.contains('\0') || headline.is_some_and(str::is_empty) {
            return Err(err(codes::INVALID_REQUEST));
        }
        let mut state = self.state.lock().unwrap();
        let id = Self::next_id(&mut state, "post");
        let msg = PostMsg {
            id,
            author: me,
            body: body.to_owned(),
            created_at: now(),
            headline: headline.map(str::to_owned),
            thread_root_id: None,
            quote: None,
            replies_locked: false,
        };
        state
            .channels
            .entry(channel_id.to_owned())
            .or_default()
            .messages
            .push(msg.clone());
        Ok(msg)
    }

    async fn reply(
        &self,
        token: &str,
        channel_id: &str,
        post_id: &str,
        body: &str,
        quote_of: Option<&str>,
    ) -> Result<PostMsg> {
        let (me, role) = self.access(token, channel_id).await?;
        let body = body.trim();
        if body.is_empty() || body.contains('\0') {
            return Err(err(codes::INVALID_REQUEST));
        }
        let mut state = self.state.lock().unwrap();
        let id = Self::next_id(&mut state, "reply");
        let data = state.channels.entry(channel_id.to_owned()).or_default();
        let root = data
            .messages
            .iter()
            .find(|m| m.id == post_id && m.thread_root_id.is_none())
            .ok_or_else(|| err(codes::NOT_FOUND))?;
        if root.replies_locked && role != TeamRole::Owner {
            return Err(err(REPLIES_LOCKED));
        }
        let quote = quote_of.and_then(|q| {
            data.messages
                .iter()
                .find(|m| m.id == q && m.thread_root_id.as_deref() == Some(post_id))
                .map(|m| (m.author.display_name.clone(), excerpt(&m.body)))
        });
        let msg = PostMsg {
            id,
            author: me,
            body: body.to_owned(),
            created_at: now(),
            headline: None,
            thread_root_id: Some(post_id.to_owned()),
            quote,
            replies_locked: false,
        };
        data.messages.push(msg.clone());
        Ok(msg)
    }

    async fn set_replies_locked(
        &self,
        token: &str,
        channel_id: &str,
        post_id: &str,
        locked: bool,
    ) -> Result<()> {
        let (me, role) = self.access(token, channel_id).await?;
        let mut state = self.state.lock().unwrap();
        let root = state
            .channels
            .get_mut(channel_id)
            .and_then(|d| {
                d.messages
                    .iter_mut()
                    .find(|m| m.id == post_id && m.thread_root_id.is_none())
            })
            .ok_or_else(|| err(codes::NOT_FOUND))?;
        if root.author.id != me.id && role != TeamRole::Owner {
            return Err(err(codes::FORBIDDEN));
        }
        root.replies_locked = locked;
        Ok(())
    }

    async fn note(&self, token: &str, channel_id: &str) -> Result<Note> {
        self.access(token, channel_id).await?;
        let state = self.state.lock().unwrap();
        Ok(state
            .channels
            .get(channel_id)
            .and_then(|d| d.note.clone())
            .unwrap_or(Note {
                body: String::new(),
                version: 0,
                updated_by: None,
                updated_at: None,
            }))
    }

    async fn put_note(
        &self,
        token: &str,
        channel_id: &str,
        body: &str,
        base_version: u64,
    ) -> std::result::Result<Note, PostsError> {
        let (me, _) = self.access(token, channel_id).await?;
        if body.contains('\0') || body.len() > 100_000 {
            return Err(err(codes::INVALID_REQUEST).into());
        }
        let mut state = self.state.lock().unwrap();
        let data = state.channels.entry(channel_id.to_owned()).or_default();
        let current = data.note.as_ref().map_or(0, |n| n.version);
        if current != base_version {
            let note = data.note.clone().unwrap_or(Note {
                body: String::new(),
                version: 0,
                updated_by: None,
                updated_at: None,
            });
            return Err(PostsError::Conflict(note));
        }
        let note = Note {
            body: body.to_owned(),
            version: current + 1,
            updated_by: Some(me),
            updated_at: Some(now()),
        };
        data.note = Some(note.clone());
        Ok(note)
    }

    async fn links(&self, token: &str, channel_id: &str) -> Result<Vec<PinnedLink>> {
        self.access(token, channel_id).await?;
        let state = self.state.lock().unwrap();
        Ok(state
            .channels
            .get(channel_id)
            .map(|d| d.links.clone())
            .unwrap_or_default())
    }

    async fn add_link(
        &self,
        token: &str,
        channel_id: &str,
        title: &str,
        url: &str,
    ) -> Result<PinnedLink> {
        self.access(token, channel_id).await?;
        let title = title.trim();
        let url = validate_link_url(url).ok_or_else(|| err(codes::INVALID_REQUEST))?;
        if title.is_empty() || title.chars().count() > MAX_TITLE_CHARS {
            return Err(err(codes::INVALID_REQUEST));
        }
        let mut state = self.state.lock().unwrap();
        let id = Self::next_id(&mut state, "link");
        let data = state.channels.entry(channel_id.to_owned()).or_default();
        if data.links.len() >= MAX_LINKS {
            return Err(err(codes::LIMIT_REACHED));
        }
        let link = PinnedLink {
            id,
            title: title.to_owned(),
            url,
        };
        data.links.push(link.clone());
        Ok(link)
    }

    async fn delete_link(&self, token: &str, channel_id: &str, link_id: &str) -> Result<()> {
        self.access(token, channel_id).await?;
        let mut state = self.state.lock().unwrap();
        let data = state
            .channels
            .get_mut(channel_id)
            .ok_or_else(|| err(codes::NOT_FOUND))?;
        let before = data.links.len();
        data.links.retain(|l| l.id != link_id);
        if data.links.len() == before {
            return Err(err(codes::NOT_FOUND));
        }
        Ok(())
    }
}

/// The tabs of a channel.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ChannelTab {
    #[default]
    Posts,
    Notes,
    /// A pinned link tab (link id).
    Link(String),
}

/// Everything one reload of a channel brings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelSnapshot {
    pub posts: Vec<Post>,
    /// Full threads of the expanded posts.
    pub threads: HashMap<String, Vec<PostMsg>>,
    pub note: Note,
    pub links: Vec<PinnedLink>,
}

/// Load a channel's posts, the expanded threads, note and links.
pub async fn load_channel(
    api: &dyn PostsApi,
    token: &str,
    channel_id: &str,
    expanded: &HashSet<String>,
) -> Result<ChannelSnapshot> {
    let posts = api.posts(token, channel_id).await?;
    let mut threads = HashMap::new();
    for post in posts.iter().filter(|p| expanded.contains(&p.root.id)) {
        threads.insert(
            post.root.id.clone(),
            api.replies(token, channel_id, &post.root.id).await?,
        );
    }
    let note = api.note(token, channel_id).await?;
    let links = api.links(token, channel_id).await?;
    Ok(ChannelSnapshot {
        posts,
        threads,
        note,
        links,
    })
}

/// Composer state of one reply box.
#[derive(Debug, Default, Clone)]
pub struct ReplyDraft {
    pub text: String,
    /// Id of the reply being quoted.
    pub quote: Option<String>,
    pub error: Option<&'static str>,
}

/// UI state of the open channel.
#[derive(Debug)]
pub struct PostsState {
    /// Channel the data belongs to.
    pub channel: Option<String>,
    pub tab: ChannelTab,
    pub posts: Vec<Post>,
    pub threads: HashMap<String, Vec<PostMsg>>,
    pub expanded: HashSet<String>,
    pub note: Option<Note>,
    pub links: Vec<PinnedLink>,
    pub loaded: bool,
    pub loading: bool,
    pub dirty: bool,
    pub last_load: Option<Instant>,
    pub error: Option<&'static str>,
    // Post composer.
    pub new_post: String,
    pub announce: bool,
    pub headline: String,
    pub post_error: Option<&'static str>,
    pub replies: HashMap<String, ReplyDraft>,
    // Notes.
    pub note_draft: String,
    /// The version `note_draft` was started from.
    pub note_base: u64,
    pub note_editing: bool,
    pub note_preview: bool,
    pub note_conflict: Option<Note>,
    pub note_error: Option<&'static str>,
    pub show_versions: bool,
    // Pinned links.
    pub link_dialog: bool,
    pub link_title: String,
    pub link_url: String,
    pub link_error: Option<&'static str>,
    pub busy: bool,
}

impl Default for PostsState {
    fn default() -> Self {
        Self {
            channel: None,
            tab: ChannelTab::Posts,
            posts: Vec::new(),
            threads: HashMap::new(),
            expanded: HashSet::new(),
            note: None,
            links: Vec::new(),
            loaded: false,
            loading: false,
            dirty: false,
            last_load: None,
            error: None,
            new_post: String::new(),
            announce: false,
            headline: String::new(),
            post_error: None,
            replies: HashMap::new(),
            note_draft: String::new(),
            note_base: 0,
            note_editing: false,
            note_preview: false,
            note_conflict: None,
            note_error: None,
            show_versions: false,
            link_dialog: false,
            link_title: String::new(),
            link_url: String::new(),
            link_error: None,
            busy: false,
        }
    }
}

impl PostsState {
    /// Switch to `channel`, dropping the state of the previous one.
    pub fn open(&mut self, channel: &str) {
        if self.channel.as_deref() != Some(channel) {
            *self = Self {
                channel: Some(channel.to_owned()),
                ..Self::default()
            };
        }
    }

    /// A `post_updated`, `note_updated` or `links_changed` event arrived for `channel`.
    pub fn mark_dirty(&mut self, channel: &str) {
        if self.channel.as_deref() == Some(channel) {
            self.dirty = true;
        }
    }

    /// Whether the open channel should be (re)loaded now.
    pub fn needs_load(&self) -> bool {
        self.channel.is_some()
            && !self.loading
            && (!self.loaded
                || self.dirty
                || self
                    .last_load
                    .is_none_or(|at| at.elapsed() >= REFRESH_EVERY))
    }

    pub fn apply(&mut self, snapshot: ChannelSnapshot) {
        self.posts = snapshot.posts;
        self.threads = snapshot.threads;
        self.links = snapshot.links;
        // An open edit keeps the draft; the base version tells whether it is outdated.
        if !self.note_editing {
            self.note_draft = snapshot.note.body.clone();
            self.note_base = snapshot.note.version;
        }
        self.note = Some(snapshot.note);
        self.loaded = true;
        self.loading = false;
        self.dirty = false;
        self.last_load = Some(Instant::now());
        self.error = None;
        if let ChannelTab::Link(id) = &self.tab
            && !self.links.iter().any(|l| l.id == *id)
        {
            self.tab = ChannelTab::Posts;
        }
    }

    /// Whether the saved note moved past the version being edited.
    pub fn note_outdated(&self) -> bool {
        self.note_editing
            && self
                .note
                .as_ref()
                .is_some_and(|n| n.version != self.note_base)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vietmeet_client::v1::{DevSignIn, FakeV1Client};

    #[test]
    fn https_links_only() {
        assert_eq!(
            validate_link_url(" https://example.vn/bao-cao ").as_deref(),
            Some("https://example.vn/bao-cao")
        );
        assert!(validate_link_url("HTTPS://example.vn").is_some());
        for bad in [
            "http://example.vn",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "https://",
            "https:///path",
            "https://exa mple.vn",
            "example.vn",
            "",
            "https:/",
        ] {
            assert!(validate_link_url(bad).is_none(), "{bad}");
        }
    }

    struct Rig {
        api: FakePosts,
        teams: Arc<FakeTeams>,
        owner: String,
        member: String,
        channel: String,
        team: String,
    }

    async fn rig() -> Rig {
        use crate::teams::TeamsApi;
        let v1: Arc<dyn V1Client> = Arc::new(FakeV1Client::default());
        let sign = |name: &str| {
            let v1 = v1.clone();
            let name = name.to_owned();
            async move {
                v1.dev_sign_in(DevSignIn {
                    email: format!("{name}@example.vn"),
                    display_name: name,
                })
                .await
                .unwrap()
            }
        };
        let owner = sign("Ha").await;
        let member = sign("Linh").await;
        let teams = Arc::new(FakeTeams::new(v1.clone()));
        let team = teams
            .create_team(&owner.token, "Kế toán", None)
            .await
            .unwrap();
        teams
            .add_member(&owner.token, &team.id, &member.user.id, TeamRole::Member)
            .await
            .unwrap();
        let channel = teams.channels(&owner.token, &team.id).await.unwrap()[0]
            .id
            .clone();
        Rig {
            api: FakePosts::new(v1, teams.clone()),
            teams,
            owner: owner.token,
            member: member.token,
            channel,
            team: team.id,
        }
    }

    #[tokio::test]
    async fn reply_moves_post_to_the_bottom_and_quotes() {
        let r = rig().await;
        let a = r
            .api
            .create_post(&r.owner, &r.channel, "Bài một", None)
            .await
            .unwrap();
        let _b = r
            .api
            .create_post(&r.owner, &r.channel, "Bài hai", None)
            .await
            .unwrap();
        tokio::time::sleep(Duration::from_millis(5)).await;
        let first = r
            .api
            .reply(&r.member, &r.channel, &a.id, "Đã rõ", None)
            .await
            .unwrap();
        r.api
            .reply(&r.owner, &r.channel, &a.id, "Cảm ơn", Some(&first.id))
            .await
            .unwrap();
        let posts = r.api.posts(&r.owner, &r.channel).await.unwrap();
        assert_eq!(posts.last().unwrap().root.id, a.id);
        assert_eq!(posts.last().unwrap().reply_count, 2);
        let replies = r.api.replies(&r.owner, &r.channel, &a.id).await.unwrap();
        assert_eq!(replies[1].quote.as_ref().unwrap().0, "Linh");
        assert_eq!(replies[1].thread_root_id.as_deref(), Some(a.id.as_str()));
    }

    #[tokio::test]
    async fn announcement_needs_a_headline() {
        let r = rig().await;
        let err = r
            .api
            .create_post(&r.member, &r.channel, "Nội dung", Some("  "))
            .await
            .unwrap_err();
        assert_eq!(err.code, codes::INVALID_REQUEST);
        let ok = r
            .api
            .create_post(&r.member, &r.channel, "Nội dung", Some("Nghỉ Tết"))
            .await
            .unwrap();
        assert_eq!(ok.headline.as_deref(), Some("Nghỉ Tết"));
    }

    #[tokio::test]
    async fn locked_post_refuses_members_but_not_owners() {
        let r = rig().await;
        let p = r
            .api
            .create_post(&r.member, &r.channel, "Thông báo", None)
            .await
            .unwrap();
        // The author may lock; another member may not.
        r.api
            .set_replies_locked(&r.member, &r.channel, &p.id, true)
            .await
            .unwrap();
        let q = r
            .api
            .create_post(&r.owner, &r.channel, "Của chủ nhóm", None)
            .await
            .unwrap();
        let e = r
            .api
            .set_replies_locked(&r.member, &r.channel, &q.id, true)
            .await
            .unwrap_err();
        assert_eq!(e.code, codes::FORBIDDEN);
        let e = r
            .api
            .reply(&r.member, &r.channel, &p.id, "Em hỏi", None)
            .await
            .unwrap_err();
        assert_eq!(e.code, REPLIES_LOCKED);
        r.api
            .reply(&r.owner, &r.channel, &p.id, "Ok", None)
            .await
            .unwrap();
        r.api
            .set_replies_locked(&r.owner, &r.channel, &p.id, false)
            .await
            .unwrap();
        r.api
            .reply(&r.member, &r.channel, &p.id, "Em hỏi", None)
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn concurrent_note_edit_conflicts() {
        let r = rig().await;
        let n = r.api.note(&r.owner, &r.channel).await.unwrap();
        assert_eq!(n.version, 0);
        r.api
            .put_note(&r.owner, &r.channel, "Của Hà", 0)
            .await
            .unwrap();
        let PostsError::Conflict(current) = r
            .api
            .put_note(&r.member, &r.channel, "Của Linh", 0)
            .await
            .unwrap_err()
        else {
            panic!("expected a conflict");
        };
        assert_eq!(current.body, "Của Hà");
        assert_eq!(current.version, 1);
        let saved = r
            .api
            .put_note(&r.member, &r.channel, "Của Linh", 1)
            .await
            .unwrap();
        assert_eq!(saved.version, 2);
    }

    #[tokio::test]
    async fn links_are_https_only_and_removable() {
        let r = rig().await;
        let link = r
            .api
            .add_link(
                &r.member,
                &r.channel,
                "Báo cáo",
                "https://example.vn/bao-cao",
            )
            .await
            .unwrap();
        for bad in ["http://example.vn", "file:///x"] {
            let e = r
                .api
                .add_link(&r.member, &r.channel, "X", bad)
                .await
                .unwrap_err();
            assert_eq!(e.code, codes::INVALID_REQUEST);
        }
        assert_eq!(r.api.links(&r.owner, &r.channel).await.unwrap().len(), 1);
        r.api
            .delete_link(&r.owner, &r.channel, &link.id)
            .await
            .unwrap();
        assert!(r.api.links(&r.owner, &r.channel).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn private_channel_content_is_hidden_from_non_members() {
        use crate::teams::TeamsApi;
        let r = rig().await;
        let ch = r
            .teams
            .create_channel(&r.owner, &r.team, "Riêng", true, vec![])
            .await
            .unwrap();
        r.api
            .create_post(&r.owner, &ch.id, "Mật", None)
            .await
            .unwrap();
        let e = r.api.posts(&r.member, &ch.id).await.unwrap_err();
        assert_eq!(e.code, codes::NOT_FOUND);
    }

    #[test]
    fn state_reload_rules() {
        let mut s = PostsState::default();
        assert!(!s.needs_load());
        s.open("c1");
        assert!(s.needs_load());
        s.apply(ChannelSnapshot {
            posts: vec![],
            threads: HashMap::new(),
            note: Note {
                body: "a".into(),
                version: 1,
                updated_by: None,
                updated_at: None,
            },
            links: vec![],
        });
        assert!(!s.needs_load());
        s.mark_dirty("other");
        assert!(!s.needs_load());
        s.mark_dirty("c1");
        assert!(s.needs_load());
        // An open edit is kept and flagged when the saved note moved on.
        s.dirty = false;
        s.note_editing = true;
        s.note_draft = "b".into();
        s.apply(ChannelSnapshot {
            posts: vec![],
            threads: HashMap::new(),
            note: Note {
                body: "c".into(),
                version: 2,
                updated_by: None,
                updated_at: None,
            },
            links: vec![],
        });
        assert_eq!(s.note_draft, "b");
        assert!(s.note_outdated());
    }
}

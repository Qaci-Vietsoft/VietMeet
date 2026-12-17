//! Posts, Notes and pinned links (M7): the UI-facing types and [`PostsApi`], implemented over the
//! M7 routes of [`V1Client`] by [`V1Posts`] (the real server and `FakeV1Client` alike).
//!
//! The socket events `post_updated`, `note_updated` and `links_changed` (and every other event of
//! the conversation) reach the open channel through `ChatStore::dirty_conversations`, which
//! marks [`PostsState`] for a reload; [`REFRESH_EVERY`] is only a safety net.
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use uuid::Uuid;
use vietmeet_client::ApiError;
use vietmeet_client::v1::{
    AddLink, Message, PutNote, SendMessage, UserRef, V1Client, codes, is_https_url,
};

pub type Result<T> = std::result::Result<T, ApiError>;

/// `403` for a reply to a locked post from someone who is not a team owner.
pub const REPLIES_LOCKED: &str = "replies_locked";
/// `409` for a note saved on an outdated version.
pub const VERSION_CONFLICT: &str = "version_conflict";
/// Safety-net reload interval of the open channel (events normally trigger it).
pub const REFRESH_EVERY: Duration = Duration::from_secs(30);
/// Posts loaded per channel (the newest by activity).
const POSTS_LIMIT: u32 = 50;
const REPLIES_LIMIT: u32 = 200;

/// A post or a reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostMsg {
    pub id: String,
    pub author: UserRef,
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
    pub updated_by: Option<UserRef>,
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
    is_https_url(url).then(|| url.to_owned())
}

/// Text for an error of a Posts, Notes or links call.
pub fn error_text(error: &ApiError) -> &'static str {
    match error.code.as_str() {
        REPLIES_LOCKED => "Chỉ chủ nhóm được trả lời bài đăng này.",
        VERSION_CONFLICT => "Ghi chú đã được người khác cập nhật.",
        codes::FORBIDDEN => "Bạn không có quyền thực hiện thao tác này.",
        codes::INVALID_REQUEST => "Thông tin không hợp lệ. Hãy kiểm tra lại.",
        codes::NOT_FOUND | codes::CHANNEL_NOT_FOUND | codes::MESSAGE_NOT_FOUND => {
            "Không tìm thấy bài đăng hoặc kênh."
        }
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

fn post_msg(m: Message) -> PostMsg {
    PostMsg {
        id: m.id,
        author: m.author,
        body: m.body,
        created_at: m.created_at,
        headline: m.announcement_headline,
        thread_root_id: m.thread_root_id,
        quote: m.reply_to.map(|q| (q.author.display_name, q.excerpt)),
        replies_locked: m.replies_locked,
    }
}

fn note_of(n: vietmeet_client::v1::Note) -> Note {
    Note {
        body: n.body,
        version: n.version,
        updated_by: n.updated_by,
        updated_at: n.updated_at,
    }
}

/// [`PostsApi`] over the M7 routes of a [`V1Client`].
pub struct V1Posts {
    v1: Arc<dyn V1Client>,
}

impl V1Posts {
    pub fn new(v1: Arc<dyn V1Client>) -> Self {
        Self { v1 }
    }

    async fn send(&self, token: &str, channel_id: &str, request: SendMessage) -> Result<PostMsg> {
        if !request.is_valid() {
            return Err(err(codes::INVALID_REQUEST));
        }
        self.v1
            .send_message(token, channel_id, request)
            .await
            .map(post_msg)
    }
}

#[async_trait]
impl PostsApi for V1Posts {
    async fn posts(&self, token: &str, channel_id: &str) -> Result<Vec<Post>> {
        let mut posts: Vec<Post> = self
            .v1
            .posts(token, channel_id, None, Some(POSTS_LIMIT))
            .await?
            .into_iter()
            .map(|p| Post {
                root: post_msg(p.root),
                reply_count: p.reply_count as usize,
                last_replies: p.last_replies.into_iter().map(post_msg).collect(),
                last_activity_at: p.last_activity_at,
            })
            .collect();
        // The server sends the newest activity first; the view shows it last.
        posts.reverse();
        Ok(posts)
    }

    async fn replies(&self, token: &str, channel_id: &str, post_id: &str) -> Result<Vec<PostMsg>> {
        Ok(self
            .v1
            .post_replies(token, channel_id, post_id, None, Some(REPLIES_LIMIT))
            .await?
            .into_iter()
            .filter(|m| !m.deleted)
            .map(post_msg)
            .collect())
    }

    async fn create_post(
        &self,
        token: &str,
        channel_id: &str,
        body: &str,
        headline: Option<&str>,
    ) -> Result<PostMsg> {
        let mut request = SendMessage::new(Uuid::new_v4().to_string(), body.trim());
        request.announcement_headline = headline.map(|h| h.trim().to_owned());
        self.send(token, channel_id, request).await
    }

    async fn reply(
        &self,
        token: &str,
        channel_id: &str,
        post_id: &str,
        body: &str,
        quote_of: Option<&str>,
    ) -> Result<PostMsg> {
        let mut request = SendMessage::new(Uuid::new_v4().to_string(), body.trim());
        request.thread_root_id = Some(post_id.to_owned());
        request.reply_to_id = quote_of.map(str::to_owned);
        self.send(token, channel_id, request).await
    }

    async fn set_replies_locked(
        &self,
        token: &str,
        _channel_id: &str,
        post_id: &str,
        locked: bool,
    ) -> Result<()> {
        self.v1
            .lock_replies(token, post_id, locked)
            .await
            .map(|_| ())
    }

    async fn note(&self, token: &str, channel_id: &str) -> Result<Note> {
        self.v1.note(token, channel_id).await.map(note_of)
    }

    async fn put_note(
        &self,
        token: &str,
        channel_id: &str,
        body: &str,
        base_version: u64,
    ) -> std::result::Result<Note, PostsError> {
        let request = PutNote {
            body: body.to_owned(),
            base_version,
        };
        match self.v1.put_note(token, channel_id, request).await {
            Ok(note) => Ok(note_of(note)),
            // The server answers with the code only: fetch the note that won.
            Err(e) if e.code == VERSION_CONFLICT => {
                Err(PostsError::Conflict(self.note(token, channel_id).await?))
            }
            Err(e) => Err(e.into()),
        }
    }

    async fn links(&self, token: &str, channel_id: &str) -> Result<Vec<PinnedLink>> {
        Ok(self
            .v1
            .links(token, channel_id)
            .await?
            .into_iter()
            .map(|l| PinnedLink {
                id: l.id,
                title: l.title,
                url: l.url,
            })
            .collect())
    }

    async fn add_link(
        &self,
        token: &str,
        channel_id: &str,
        title: &str,
        url: &str,
    ) -> Result<PinnedLink> {
        let request = AddLink {
            title: title.trim().to_owned(),
            url: url.trim().to_owned(),
        };
        let l = self.v1.add_link(token, channel_id, request).await?;
        Ok(PinnedLink {
            id: l.id,
            title: l.title,
            url: l.url,
        })
    }

    async fn delete_link(&self, token: &str, channel_id: &str, link_id: &str) -> Result<()> {
        self.v1.delete_link(token, channel_id, link_id).await
    }
}

/// The tabs of a channel.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum ChannelTab {
    #[default]
    Posts,
    Notes,
    /// Files shared in the channel (M13).
    Files,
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
    use crate::teams::{TeamRole, TeamsApi, V1Teams};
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
        api: V1Posts,
        owner: String,
        member: String,
        channel: String,
        team: String,
        teams: V1Teams,
    }

    async fn rig() -> Rig {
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
        let teams = V1Teams::new(v1.clone());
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
            api: V1Posts::new(v1),
            owner: owner.token,
            member: member.token,
            channel,
            team: team.id,
            teams,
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
        let first = r
            .api
            .reply(&r.member, &r.channel, &a.id, "Đã rõ", None)
            .await
            .unwrap();
        // A reply to a reply lands in the same thread and quotes it.
        let second = r
            .api
            .reply(&r.owner, &r.channel, &a.id, "Cảm ơn", Some(&first.id))
            .await
            .unwrap();
        assert_eq!(second.thread_root_id.as_deref(), Some(a.id.as_str()));
        let posts = r.api.posts(&r.owner, &r.channel).await.unwrap();
        assert_eq!(posts.last().unwrap().root.id, a.id);
        assert_eq!(posts.last().unwrap().reply_count, 2);
        let replies = r.api.replies(&r.owner, &r.channel, &a.id).await.unwrap();
        assert_eq!(replies[1].quote.as_ref().unwrap().0, "Linh");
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
        assert!(r.api.posts(&r.member, &ch.id).await.is_err());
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

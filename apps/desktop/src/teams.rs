//! Teams and channels adapter (M6).
//!
//! `vietmeet-core` and `vietmeet-client` have no M6 types yet (the Backend M6 API is still to
//! come), so the desktop keeps a thin adapter here that follows design.md §3.7: the types, the
//! [`TeamsApi`] trait with the endpoints of §3.7, and [`FakeTeams`], an in-memory implementation
//! used until the server routes exist. When they do, move the types to `vietmeet-core`, add an
//! HTTP `TeamsApi`, and delete [`FakeTeams`]; the views and [`TeamsState`] stay as they are.
//!
//! A channel's `id` is the id of its conversation. [`FakeTeams`] backs each channel with a group
//! chat in the V1 fake when the channel has at least three people (the fake's group minimum);
//! smaller channels have no conversation, and the channel view says so.
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use vietmeet_client::ApiError;
use vietmeet_client::v1::{
    Conversation, ConversationKind, CreateConversation, User, V1Client, codes,
};

pub type Result<T> = std::result::Result<T, ApiError>;

/// Error code of `DELETE /teams/{id}/members/{user_id}` for the last owner (`409`).
pub const LAST_OWNER: &str = "last_owner";
/// Name of the general channel every team starts with.
pub const GENERAL_NAME: &str = "Chung";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TeamRole {
    Owner,
    Member,
}

impl TeamRole {
    pub fn label(self) -> &'static str {
        match self {
            Self::Owner => "Chủ nhóm",
            Self::Member => "Thành viên",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamMember {
    pub user: User,
    pub role: TeamRole,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Team {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub members: Vec<TeamMember>,
}

impl Team {
    pub fn role_of(&self, user_id: &str) -> Option<TeamRole> {
        self.members
            .iter()
            .find(|m| m.user.id == user_id)
            .map(|m| m.role)
    }

    pub fn owner_count(&self) -> usize {
        self.members
            .iter()
            .filter(|m| m.role == TeamRole::Owner)
            .count()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Channel {
    /// The id of the channel's conversation.
    pub id: String,
    pub team_id: String,
    pub name: String,
    pub private: bool,
    pub is_general: bool,
}

/// The M6 endpoints of design.md §3.7 that the UI uses.
#[async_trait]
pub trait TeamsApi: Send + Sync {
    /// `GET /teams`: teams the caller belongs to.
    async fn teams(&self, token: &str) -> Result<Vec<Team>>;
    /// `POST /teams`: the caller becomes owner; a `Chung` channel is created.
    async fn create_team(&self, token: &str, name: &str, description: Option<&str>)
    -> Result<Team>;
    /// `GET /teams/{id}/channels`: standard channels, plus private ones the caller is in.
    async fn channels(&self, token: &str, team_id: &str) -> Result<Vec<Channel>>;
    /// `POST /teams/{id}/channels` (`already_exists` for a name taken in the team).
    async fn create_channel(
        &self,
        token: &str,
        team_id: &str,
        name: &str,
        private: bool,
        member_ids: Vec<String>,
    ) -> Result<Channel>;
    /// `POST /teams/{id}/members` (owner only).
    async fn add_member(
        &self,
        token: &str,
        team_id: &str,
        user_id: &str,
        role: TeamRole,
    ) -> Result<()>;
    /// `PATCH /teams/{id}/members/{user_id}` (owner only; `last_owner` when demoting the last).
    async fn set_role(
        &self,
        token: &str,
        team_id: &str,
        user_id: &str,
        role: TeamRole,
    ) -> Result<()>;
    /// `DELETE /teams/{id}/members/{user_id}` (owner, or the member leaving; `last_owner`).
    async fn remove_member(&self, token: &str, team_id: &str, user_id: &str) -> Result<()>;
}

fn err(code: &str) -> ApiError {
    ApiError { code: code.into() }
}

/// Lowercase, trimmed name used for the per-team uniqueness check (`name_key`).
pub fn name_key(name: &str) -> String {
    name.trim().to_lowercase()
}

struct FakeChannel {
    channel: Channel,
    members: HashSet<String>,
}

struct FakeTeam {
    team: Team,
    channels: Vec<FakeChannel>,
}

#[derive(Default)]
struct FakeState {
    teams: BTreeMap<String, FakeTeam>,
    next: u64,
}

/// In-memory [`TeamsApi`] following §3.7. Identity and channel conversations come from `v1`.
pub struct FakeTeams {
    v1: Arc<dyn V1Client>,
    state: Mutex<FakeState>,
    /// Conversations created for channels, so the UI can register them with the sync session.
    created: Mutex<HashMap<String, Conversation>>,
}

impl FakeTeams {
    pub fn new(v1: Arc<dyn V1Client>) -> Self {
        Self {
            v1,
            state: Mutex::default(),
            created: Mutex::default(),
        }
    }

    /// Take the conversation made for channel `id`, if any (registered once by the UI).
    pub fn take_conversation(&self, id: &str) -> Option<Conversation> {
        self.created.lock().unwrap().remove(id)
    }

    /// The caller's role in the team of channel `channel_id`, when they can see the channel.
    pub fn channel_role(&self, user_id: &str, channel_id: &str) -> Option<TeamRole> {
        let state = self.state.lock().unwrap();
        state.teams.values().find_map(|t| {
            let channel = t.channels.iter().find(|c| c.channel.id == channel_id)?;
            if !channel.members.contains(user_id) {
                return None;
            }
            t.team.role_of(user_id)
        })
    }

    /// Group chat for a channel; `None` below the three-person minimum of the V1 fake.
    async fn back_channel(
        &self,
        token: &str,
        title: &str,
        member_ids: Vec<String>,
    ) -> Option<Conversation> {
        if member_ids.len() < 2 {
            return None;
        }
        self.v1
            .create_conversation(
                token,
                CreateConversation {
                    kind: ConversationKind::Group,
                    member_ids,
                    title: Some(format!("# {title}")),
                },
            )
            .await
            .ok()
    }

    fn next_id(state: &mut FakeState, prefix: &str) -> String {
        state.next += 1;
        format!("{prefix}-{}", state.next)
    }
}

#[async_trait]
impl TeamsApi for FakeTeams {
    async fn teams(&self, token: &str) -> Result<Vec<Team>> {
        let me = self.v1.me(token).await?;
        let state = self.state.lock().unwrap();
        Ok(state
            .teams
            .values()
            .filter(|t| t.team.role_of(&me.id).is_some())
            .map(|t| t.team.clone())
            .collect())
    }

    async fn create_team(
        &self,
        token: &str,
        name: &str,
        description: Option<&str>,
    ) -> Result<Team> {
        let me = self.v1.me(token).await?;
        let name = name.trim();
        if name.is_empty() || name.contains('\0') || name.chars().count() > 80 {
            return Err(err(codes::INVALID_REQUEST));
        }
        let team_id = {
            let mut state = self.state.lock().unwrap();
            Self::next_id(&mut state, "team")
        };
        let team = Team {
            id: team_id.clone(),
            name: name.to_owned(),
            description: description
                .map(str::trim)
                .filter(|d| !d.is_empty())
                .map(str::to_owned),
            members: vec![TeamMember {
                user: me.clone(),
                role: TeamRole::Owner,
            }],
        };
        let general_id = match self.back_channel(token, GENERAL_NAME, vec![]).await {
            Some(c) => c.summary.id,
            None => {
                let mut state = self.state.lock().unwrap();
                Self::next_id(&mut state, "chan")
            }
        };
        let general = FakeChannel {
            channel: Channel {
                id: general_id,
                team_id: team_id.clone(),
                name: GENERAL_NAME.into(),
                private: false,
                is_general: true,
            },
            members: HashSet::from([me.id]),
        };
        self.state.lock().unwrap().teams.insert(
            team_id,
            FakeTeam {
                team: team.clone(),
                channels: vec![general],
            },
        );
        Ok(team)
    }

    async fn channels(&self, token: &str, team_id: &str) -> Result<Vec<Channel>> {
        let me = self.v1.me(token).await?;
        let state = self.state.lock().unwrap();
        let team = state
            .teams
            .get(team_id)
            .ok_or_else(|| err(codes::NOT_FOUND))?;
        if team.team.role_of(&me.id).is_none() {
            return Err(err(codes::NOT_FOUND));
        }
        Ok(team
            .channels
            .iter()
            .filter(|c| !c.channel.private || c.members.contains(&me.id))
            .map(|c| c.channel.clone())
            .collect())
    }

    async fn create_channel(
        &self,
        token: &str,
        team_id: &str,
        name: &str,
        private: bool,
        member_ids: Vec<String>,
    ) -> Result<Channel> {
        let me = self.v1.me(token).await?;
        let name = name.trim();
        if name.is_empty() || name.contains('\0') || name.chars().count() > 80 {
            return Err(err(codes::INVALID_REQUEST));
        }
        let members: HashSet<String> = {
            let state = self.state.lock().unwrap();
            let team = state
                .teams
                .get(team_id)
                .ok_or_else(|| err(codes::NOT_FOUND))?;
            if team.team.role_of(&me.id).is_none() {
                return Err(err(codes::NOT_FOUND));
            }
            if team
                .channels
                .iter()
                .any(|c| name_key(&c.channel.name) == name_key(name))
            {
                return Err(err(codes::ALREADY_EXISTS));
            }
            let team_members: HashSet<&str> = team
                .team
                .members
                .iter()
                .map(|m| m.user.id.as_str())
                .collect();
            if private {
                if !member_ids
                    .iter()
                    .all(|id| team_members.contains(id.as_str()))
                {
                    return Err(err(codes::INVALID_REQUEST));
                }
                member_ids
                    .into_iter()
                    .chain(std::iter::once(me.id.clone()))
                    .collect()
            } else {
                team_members.into_iter().map(str::to_owned).collect()
            }
        };
        let others: Vec<String> = members.iter().filter(|id| **id != me.id).cloned().collect();
        let conversation = self.back_channel(token, name, others).await;
        let mut state = self.state.lock().unwrap();
        let id = match &conversation {
            Some(c) => c.summary.id.clone(),
            None => Self::next_id(&mut state, "chan"),
        };
        let channel = Channel {
            id: id.clone(),
            team_id: team_id.to_owned(),
            name: name.to_owned(),
            private,
            is_general: false,
        };
        // A concurrent create of the same name loses.
        let team = state
            .teams
            .get_mut(team_id)
            .ok_or_else(|| err(codes::NOT_FOUND))?;
        if team
            .channels
            .iter()
            .any(|c| name_key(&c.channel.name) == name_key(name))
        {
            return Err(err(codes::ALREADY_EXISTS));
        }
        team.channels.push(FakeChannel {
            channel: channel.clone(),
            members,
        });
        if let Some(c) = conversation {
            self.created.lock().unwrap().insert(id, c);
        }
        Ok(channel)
    }

    async fn add_member(
        &self,
        token: &str,
        team_id: &str,
        user_id: &str,
        role: TeamRole,
    ) -> Result<()> {
        let me = self.v1.me(token).await?;
        let user = self.v1.user(token, user_id).await?;
        let mut state = self.state.lock().unwrap();
        let team = state
            .teams
            .get_mut(team_id)
            .ok_or_else(|| err(codes::NOT_FOUND))?;
        match team.team.role_of(&me.id) {
            Some(TeamRole::Owner) => {}
            Some(TeamRole::Member) => return Err(err(codes::FORBIDDEN)),
            None => return Err(err(codes::NOT_FOUND)),
        }
        if team.team.role_of(user_id).is_some() {
            return Err(err(codes::ALREADY_EXISTS));
        }
        team.team.members.push(TeamMember { user, role });
        // New members join the standard channels.
        for c in team.channels.iter_mut().filter(|c| !c.channel.private) {
            c.members.insert(user_id.to_owned());
        }
        Ok(())
    }

    async fn set_role(
        &self,
        token: &str,
        team_id: &str,
        user_id: &str,
        role: TeamRole,
    ) -> Result<()> {
        let me = self.v1.me(token).await?;
        let mut state = self.state.lock().unwrap();
        let team = state
            .teams
            .get_mut(team_id)
            .ok_or_else(|| err(codes::NOT_FOUND))?;
        match team.team.role_of(&me.id) {
            Some(TeamRole::Owner) => {}
            Some(TeamRole::Member) => return Err(err(codes::FORBIDDEN)),
            None => return Err(err(codes::NOT_FOUND)),
        }
        let owners = team.team.owner_count();
        let member = team
            .team
            .members
            .iter_mut()
            .find(|m| m.user.id == user_id)
            .ok_or_else(|| err(codes::NOT_FOUND))?;
        if member.role == TeamRole::Owner && role == TeamRole::Member && owners == 1 {
            return Err(err(LAST_OWNER));
        }
        member.role = role;
        Ok(())
    }

    async fn remove_member(&self, token: &str, team_id: &str, user_id: &str) -> Result<()> {
        let me = self.v1.me(token).await?;
        let mut state = self.state.lock().unwrap();
        let team = state
            .teams
            .get_mut(team_id)
            .ok_or_else(|| err(codes::NOT_FOUND))?;
        match team.team.role_of(&me.id) {
            Some(TeamRole::Owner) => {}
            Some(TeamRole::Member) if me.id == user_id => {}
            Some(TeamRole::Member) => return Err(err(codes::FORBIDDEN)),
            None => return Err(err(codes::NOT_FOUND)),
        }
        let target = team
            .team
            .role_of(user_id)
            .ok_or_else(|| err(codes::NOT_FOUND))?;
        if target == TeamRole::Owner && team.team.owner_count() == 1 {
            return Err(err(LAST_OWNER));
        }
        team.team.members.retain(|m| m.user.id != user_id);
        for c in &mut team.channels {
            c.members.remove(user_id);
        }
        Ok(())
    }
}

/// Text for an error of a Teams call.
pub fn error_text(error: &ApiError) -> &'static str {
    match error.code.as_str() {
        codes::ALREADY_EXISTS => "Tên này đã được dùng trong nhóm. Hãy chọn tên khác.",
        codes::FORBIDDEN => "Chỉ chủ nhóm mới thực hiện được thao tác này.",
        LAST_OWNER => "Nhóm phải có ít nhất một chủ nhóm.",
        codes::INVALID_REQUEST => "Thông tin không hợp lệ. Hãy kiểm tra tên.",
        codes::NOT_FOUND => "Không tìm thấy nhóm hoặc kênh.",
        "transport_error" | "invalid_url" => {
            "Không kết nối được máy chủ VietMeet. Hãy kiểm tra mạng rồi thử lại."
        }
        _ => "Không thực hiện được. Hãy thử lại.",
    }
}

/// Teams, their channels and the UI selection (dialogs live in the views).
#[derive(Debug, Default)]
pub struct TeamsState {
    pub teams: Vec<Team>,
    pub channels: HashMap<String, Vec<Channel>>,
    pub loaded: bool,
    pub loading: bool,
    pub expanded: HashSet<String>,
    /// Selected channel `(team id, channel id)`.
    pub selected: Option<(String, String)>,
    /// Team whose members panel is open.
    pub members_of: Option<String>,
    pub error: Option<&'static str>,
}

impl TeamsState {
    pub fn apply(&mut self, teams: Vec<(Team, Vec<Channel>)>) {
        self.channels = teams
            .iter()
            .map(|(t, c)| (t.id.clone(), c.clone()))
            .collect();
        self.teams = teams.into_iter().map(|(t, _)| t).collect();
        self.loaded = true;
        self.loading = false;
        if let Some((team, channel)) = &self.selected
            && !self
                .channels
                .get(team)
                .is_some_and(|c| c.iter().any(|c| c.id == *channel))
        {
            self.selected = None;
        }
        if let Some(team) = &self.members_of
            && !self.teams.iter().any(|t| t.id == *team)
        {
            self.members_of = None;
        }
    }

    pub fn team(&self, id: &str) -> Option<&Team> {
        self.teams.iter().find(|t| t.id == id)
    }

    pub fn selected_channel(&self) -> Option<(&Team, &Channel)> {
        let (team_id, channel_id) = self.selected.as_ref()?;
        let team = self.team(team_id)?;
        let channel = self
            .channels
            .get(team_id)?
            .iter()
            .find(|c| c.id == *channel_id)?;
        Some((team, channel))
    }
}

/// Load every team with its channels.
pub async fn load_all(api: &dyn TeamsApi, token: &str) -> Result<Vec<(Team, Vec<Channel>)>> {
    let mut out = Vec::new();
    for team in api.teams(token).await? {
        let channels = api.channels(token, &team.id).await?;
        out.push((team, channels));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use vietmeet_client::v1::{DevSignIn, FakeV1Client};

    struct Fixture {
        api: FakeTeams,
        an: (String, User),
        linh: (String, User),
        duc: (String, User),
    }

    async fn fixture() -> Fixture {
        let v1 = Arc::new(FakeV1Client::default());
        let mut people = Vec::new();
        for (name, email) in [
            ("Anh Nguyễn", "anh@example.test"),
            ("Linh Phạm", "linh@example.test"),
            ("Đức Trần", "duc@example.test"),
        ] {
            let s = v1
                .dev_sign_in(DevSignIn {
                    display_name: name.into(),
                    email: email.into(),
                })
                .await
                .unwrap();
            people.push((s.token, s.user));
        }
        let duc = people.pop().unwrap();
        let linh = people.pop().unwrap();
        let an = people.pop().unwrap();
        Fixture {
            api: FakeTeams::new(v1),
            an,
            linh,
            duc,
        }
    }

    #[tokio::test]
    async fn create_team_makes_me_owner_with_a_general_channel() {
        let f = fixture().await;
        let team = f
            .api
            .create_team(&f.an.0, " Dự án Sen ", None)
            .await
            .unwrap();
        assert_eq!(team.name, "Dự án Sen");
        assert_eq!(team.role_of(&f.an.1.id), Some(TeamRole::Owner));
        let channels = f.api.channels(&f.an.0, &team.id).await.unwrap();
        assert_eq!(channels.len(), 1);
        assert!(channels[0].is_general && channels[0].name == GENERAL_NAME);
        // Nobody else sees the team.
        assert!(f.api.teams(&f.linh.0).await.unwrap().is_empty());
        assert!(f.api.create_team(&f.an.0, "  ", None).await.is_err());
    }

    #[tokio::test]
    async fn channel_names_are_unique_per_team_ignoring_case() {
        let f = fixture().await;
        let team = f.api.create_team(&f.an.0, "Nhóm", None).await.unwrap();
        f.api
            .create_channel(&f.an.0, &team.id, "Kế hoạch", false, vec![])
            .await
            .unwrap();
        for name in ["kế hoạch", "chung"] {
            let e = f
                .api
                .create_channel(&f.an.0, &team.id, name, false, vec![])
                .await
                .unwrap_err();
            assert_eq!(e.code, codes::ALREADY_EXISTS);
        }
    }

    #[tokio::test]
    async fn private_channels_are_visible_to_their_members_only() {
        let f = fixture().await;
        let team = f.api.create_team(&f.an.0, "Nhóm", None).await.unwrap();
        for u in [&f.linh.1, &f.duc.1] {
            f.api
                .add_member(&f.an.0, &team.id, &u.id, TeamRole::Member)
                .await
                .unwrap();
        }
        let private = f
            .api
            .create_channel(
                &f.an.0,
                &team.id,
                "Ban lãnh đạo",
                true,
                vec![f.linh.1.id.clone()],
            )
            .await
            .unwrap();
        assert!(private.private);
        let names = |cs: Vec<Channel>| cs.into_iter().map(|c| c.name).collect::<Vec<_>>();
        assert_eq!(
            names(f.api.channels(&f.linh.0, &team.id).await.unwrap()),
            ["Chung", "Ban lãnh đạo"]
        );
        assert_eq!(
            names(f.api.channels(&f.duc.0, &team.id).await.unwrap()),
            ["Chung"]
        );
    }

    #[tokio::test]
    async fn only_owners_manage_members_and_the_last_owner_stays() {
        let f = fixture().await;
        let team = f.api.create_team(&f.an.0, "Nhóm", None).await.unwrap();
        f.api
            .add_member(&f.an.0, &team.id, &f.linh.1.id, TeamRole::Member)
            .await
            .unwrap();
        let e = f
            .api
            .add_member(&f.linh.0, &team.id, &f.duc.1.id, TeamRole::Member)
            .await
            .unwrap_err();
        assert_eq!(e.code, codes::FORBIDDEN);
        let e = f
            .api
            .set_role(&f.an.0, &team.id, &f.an.1.id, TeamRole::Member)
            .await
            .unwrap_err();
        assert_eq!(e.code, LAST_OWNER);
        let e = f
            .api
            .remove_member(&f.an.0, &team.id, &f.an.1.id)
            .await
            .unwrap_err();
        assert_eq!(e.code, LAST_OWNER);
        f.api
            .set_role(&f.an.0, &team.id, &f.linh.1.id, TeamRole::Owner)
            .await
            .unwrap();
        // With two owners the first can leave.
        f.api
            .remove_member(&f.an.0, &team.id, &f.an.1.id)
            .await
            .unwrap();
        assert!(f.api.teams(&f.an.0).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn channels_of_three_or_more_people_get_a_conversation() {
        let f = fixture().await;
        let team = f.api.create_team(&f.an.0, "Nhóm", None).await.unwrap();
        for u in [&f.linh.1, &f.duc.1] {
            f.api
                .add_member(&f.an.0, &team.id, &u.id, TeamRole::Member)
                .await
                .unwrap();
        }
        let channel = f
            .api
            .create_channel(&f.an.0, &team.id, "Thiết kế", false, vec![])
            .await
            .unwrap();
        let conv = f.api.take_conversation(&channel.id).unwrap();
        assert_eq!(conv.summary.id, channel.id);
        assert!(f.api.take_conversation(&channel.id).is_none());
    }
}

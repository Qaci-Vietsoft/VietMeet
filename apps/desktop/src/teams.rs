//! Teams and channels (M6): the UI-facing types and [`TeamsApi`], implemented over the M6
//! routes of [`V1Client`] by [`V1Teams`] (the real server and `FakeV1Client` alike).
//!
//! A channel's `id` is the id of its conversation.
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use async_trait::async_trait;
use vietmeet_client::ApiError;
use vietmeet_client::v1::{
    self as api, AddTeamMember, CreateChannel, CreateTeam, TeamDetail, UpdateTeamMember, User,
    V1Client, codes,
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

fn from_core_role(role: api::TeamRole) -> TeamRole {
    match role {
        api::TeamRole::Owner => TeamRole::Owner,
        api::TeamRole::Member => TeamRole::Member,
    }
}

fn to_core_role(role: TeamRole) -> api::TeamRole {
    match role {
        TeamRole::Owner => api::TeamRole::Owner,
        TeamRole::Member => api::TeamRole::Member,
    }
}

fn team_of(detail: TeamDetail) -> Team {
    Team {
        id: detail.team.id,
        name: detail.team.name,
        description: detail.team.description,
        members: detail
            .members
            .into_iter()
            .map(|m| TeamMember {
                user: m.user,
                role: from_core_role(m.role),
            })
            .collect(),
    }
}

fn channel_of(channel: api::Channel) -> Channel {
    Channel {
        id: channel.id,
        team_id: channel.team_id,
        name: channel.name,
        private: channel.private,
        is_general: channel.is_general,
    }
}

/// [`TeamsApi`] over the M6 routes of a [`V1Client`].
pub struct V1Teams {
    v1: Arc<dyn V1Client>,
}

impl V1Teams {
    pub fn new(v1: Arc<dyn V1Client>) -> Self {
        Self { v1 }
    }
}

#[async_trait]
impl TeamsApi for V1Teams {
    async fn teams(&self, token: &str) -> Result<Vec<Team>> {
        let mut teams = Vec::new();
        for team in self.v1.teams(token).await? {
            // A team can vanish between the list and the detail (removed meanwhile).
            match self.v1.team(token, &team.id).await {
                Ok(detail) => teams.push(team_of(detail)),
                Err(e) if e.code == codes::TEAM_NOT_FOUND => {}
                Err(e) => return Err(e),
            }
        }
        Ok(teams)
    }

    async fn create_team(
        &self,
        token: &str,
        name: &str,
        description: Option<&str>,
    ) -> Result<Team> {
        let request = CreateTeam {
            name: name.trim().to_owned(),
            description: description
                .map(str::trim)
                .filter(|d| !d.is_empty())
                .map(str::to_owned),
        };
        self.v1.create_team(token, request).await.map(team_of)
    }

    async fn channels(&self, token: &str, team_id: &str) -> Result<Vec<Channel>> {
        Ok(self
            .v1
            .team_channels(token, team_id)
            .await?
            .into_iter()
            .map(channel_of)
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
        let request = CreateChannel {
            name: name.trim().to_owned(),
            private,
            member_ids,
        };
        self.v1
            .create_channel(token, team_id, request)
            .await
            .map(channel_of)
    }

    async fn add_member(
        &self,
        token: &str,
        team_id: &str,
        user_id: &str,
        role: TeamRole,
    ) -> Result<()> {
        let request = AddTeamMember {
            user_id: user_id.to_owned(),
            role: to_core_role(role),
        };
        self.v1
            .add_team_member(token, team_id, request)
            .await
            .map(|_| ())
    }

    async fn set_role(
        &self,
        token: &str,
        team_id: &str,
        user_id: &str,
        role: TeamRole,
    ) -> Result<()> {
        let request = UpdateTeamMember {
            role: to_core_role(role),
        };
        self.v1
            .set_team_role(token, team_id, user_id, request)
            .await
            .map(|_| ())
    }

    async fn remove_member(&self, token: &str, team_id: &str, user_id: &str) -> Result<()> {
        self.v1.remove_team_member(token, team_id, user_id).await
    }
}

/// Text for an error of a Teams call.
pub fn error_text(error: &ApiError) -> &'static str {
    match error.code.as_str() {
        codes::ALREADY_EXISTS => "Tên này đã được dùng trong nhóm. Hãy chọn tên khác.",
        codes::FORBIDDEN => "Chỉ chủ nhóm mới thực hiện được thao tác này.",
        LAST_OWNER => "Nhóm phải có ít nhất một chủ nhóm.",
        codes::INVALID_REQUEST => "Thông tin không hợp lệ. Hãy kiểm tra tên.",
        codes::NOT_FOUND | codes::TEAM_NOT_FOUND | codes::CHANNEL_NOT_FOUND => {
            "Không tìm thấy nhóm hoặc kênh."
        }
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
        api: V1Teams,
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
            api: V1Teams::new(v1),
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
}

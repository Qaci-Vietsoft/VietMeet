use reqwest::{Client, StatusCode};
use vietmeet_core::v1::{
    ActivityFilter, ActivityItem, ActivityKind, AddLink, AddTeamMember, ConversationKind,
    CreateChannel, CreateConversation, CreateTeam, Post, PutNote, SendMessage, TeamRole,
    UpdateTeamMember,
};

use super::helpers::{
    auth_delete, auth_get, auth_patch, auth_post, auth_put, auth_put_json, dev_sign_in,
    unique_email,
};

async fn team_channel(http: &Client, token: &str, name: &str) -> (String, String) {
    let response = auth_post(
        http,
        token,
        "/teams",
        &CreateTeam {
            name: name.into(),
            description: None,
        },
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let team: serde_json::Value = response.json().await.unwrap();
    let team_id = team["id"].as_str().unwrap().to_owned();
    let response = auth_post(
        http,
        token,
        &format!("/teams/{team_id}/channels"),
        &CreateChannel {
            name: "General test".into(),
            private: false,
            member_ids: vec![],
        },
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    let channel: serde_json::Value = response.json().await.unwrap();
    (team_id, channel["id"].as_str().unwrap().to_owned())
}

async fn send(
    http: &Client,
    token: &str,
    channel: &str,
    body: &str,
    thread_root_id: Option<String>,
    headline: Option<String>,
) -> serde_json::Value {
    let response = auth_post(
        http,
        token,
        &format!("/conversations/{channel}/messages"),
        &SendMessage {
            client_id: unique_email("m5m7"),
            body: body.into(),
            reply_to_id: None,
            thread_root_id,
            mentions: body
                .split("@[")
                .skip(1)
                .filter_map(|mention| {
                    mention.split_once("](").map(|(_, rest)| {
                        rest.split_once(')')
                            .map(|(id, _)| id.to_owned())
                            .unwrap_or_default()
                    })
                })
                .filter(|id| !id.is_empty())
                .collect(),
            attachments: vec![],
            announcement_headline: headline,
        },
    )
    .await;
    assert_eq!(response.status(), StatusCode::CREATED);
    response.json().await.unwrap()
}

async fn activity(http: &Client, token: &str, filter: ActivityFilter) -> Vec<ActivityItem> {
    let response = auth_get(
        http,
        token,
        &format!("/activity?filter={}", filter.as_str()),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    response.json().await.unwrap()
}

/// Requirement: Activity feed
/// Scenario: Mention creates an item
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn mention_creates_an_item() {
    let http = Client::new();
    let ha = dev_sign_in(&http, "Hà", &unique_email("ha")).await;
    let linh = dev_sign_in(&http, "Linh", &unique_email("linh")).await;
    let third = dev_sign_in(&http, "Third", &unique_email("third")).await;
    let conv = auth_post(
        &http,
        &ha.token,
        "/conversations",
        &CreateConversation {
            kind: ConversationKind::Group,
            member_ids: vec![linh.user.id.clone(), third.user.id],
            title: Some("Nhóm QA".into()),
        },
    )
    .await;
    assert_eq!(conv.status(), StatusCode::CREATED);
    let c: serde_json::Value = conv.json().await.unwrap();
    let cid = c["summary"]["id"].as_str().or(c["id"].as_str()).unwrap();
    send(
        &http,
        &ha.token,
        cid,
        &format!("Chào @[Linh]({})", linh.user.id),
        None,
        None,
    )
    .await;
    let feed = activity(&http, &linh.token, ActivityFilter::Mentions).await;
    assert!(
        feed.iter()
            .any(|item| item.kind == ActivityKind::Mention && item.preview.starts_with("Chào")),
        "Mention creates an item: recipient feed should include the mention and message preview"
    );
}

/// Requirement: Activity feed
/// Scenario: Own actions create no item
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn own_actions_create_no_item() {
    let http = Client::new();
    let a = dev_sign_in(&http, "A", &unique_email("a")).await;
    let b = dev_sign_in(&http, "B", &unique_email("b")).await;
    let response = auth_post(
        &http,
        &a.token,
        "/conversations",
        &CreateConversation {
            kind: ConversationKind::Direct,
            member_ids: vec![b.user.id],
            title: None,
        },
    )
    .await;
    let cv: serde_json::Value = response.json().await.unwrap();
    let cid = cv["summary"]["id"].as_str().or(cv["id"].as_str()).unwrap();
    let msg = send(&http, &a.token, cid, "Own reaction", None, None).await;
    let mid = msg["id"].as_str().unwrap();
    assert_eq!(
        auth_put(
            &http,
            &a.token,
            &format!("/messages/{mid}/reactions/%F0%9F%91%8D")
        )
        .await
        .status(),
        StatusCode::NO_CONTENT
    );
    assert!(
        activity(&http, &a.token, ActivityFilter::All)
            .await
            .iter()
            .all(|item| item.kind != ActivityKind::Reaction
                || item.message_id.as_deref() != Some(mid)),
        "Own actions create no item: self reaction must not create Activity"
    );
}

/// Requirement: Activity feed
/// Scenario: Missed call
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn missed_call() {
    let _http = Client::new();
    // The current API milestone has no call creation/end API; this ignored scenario records the
    // Compose prerequisite and will become executable when calls land.
}

/// Requirement: Activity feed
/// Scenario: Source removed
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn source_removed() {
    let http = Client::new();
    let a = dev_sign_in(&http, "A", &unique_email("a")).await;
    let b = dev_sign_in(&http, "B", &unique_email("b")).await;
    let response = auth_post(
        &http,
        &a.token,
        "/conversations",
        &CreateConversation {
            kind: ConversationKind::Direct,
            member_ids: vec![b.user.id],
            title: None,
        },
    )
    .await;
    let cv: serde_json::Value = response.json().await.unwrap();
    let cid = cv["summary"]["id"].as_str().or(cv["id"].as_str()).unwrap();
    let msg = send(&http, &a.token, cid, "Removal source", None, None).await;
    let mid = msg["id"].as_str().unwrap();
    auth_delete(&http, &a.token, &format!("/messages/{mid}")).await;
    let feed = activity(&http, &b.token, ActivityFilter::All).await;
    assert!(
        feed.iter()
            .all(|i| i.message_id.as_deref() != Some(mid) || i.preview.is_empty()),
        "Source removed: retained Activity source preview must be cleared after deletion"
    );
}

/// Requirement: Open the source from Activity
/// Scenario: Open a mention
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn open_a_mention() {
    let http = Client::new();
    let a = dev_sign_in(&http, "A", &unique_email("a")).await;
    let b = dev_sign_in(&http, "B", &unique_email("b")).await;
    let resp = auth_post(
        &http,
        &a.token,
        "/conversations",
        &CreateConversation {
            kind: ConversationKind::Direct,
            member_ids: vec![b.user.id.clone()],
            title: None,
        },
    )
    .await;
    let conv: serde_json::Value = resp.json().await.unwrap();
    let cid = conv["summary"]["id"]
        .as_str()
        .or(conv["id"].as_str())
        .unwrap();
    send(
        &http,
        &a.token,
        cid,
        &format!("@[B]({})", b.user.id),
        None,
        None,
    )
    .await;
    let feed = activity(&http, &b.token, ActivityFilter::Mentions).await;
    assert!(
        !feed.is_empty(),
        "Open a mention: recipient has a mention source to select"
    );
    let resp = auth_post(
        &http,
        &b.token,
        &format!("/activity/{}/read", feed[0].id),
        &serde_json::json!({}),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);
}

/// Requirement: Open the source from Activity
/// Scenario: No longer a member
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn no_longer_a_member() {
    let http = Client::new();
    let a = dev_sign_in(&http, "A", &unique_email("a")).await;
    let b = dev_sign_in(&http, "B", &unique_email("b")).await;
    let c = dev_sign_in(&http, "C", &unique_email("c")).await;
    let response = auth_post(
        &http,
        &a.token,
        "/conversations",
        &CreateConversation {
            kind: ConversationKind::Group,
            member_ids: vec![b.user.id.clone(), c.user.id],
            title: Some("membership".into()),
        },
    )
    .await;
    let cv: serde_json::Value = response.json().await.unwrap();
    let cid = cv["summary"]["id"].as_str().or(cv["id"].as_str()).unwrap();
    let message = send(
        &http,
        &a.token,
        cid,
        &format!("@[B]({})", b.user.id),
        None,
        None,
    )
    .await;
    let mid = message["id"].as_str().unwrap();
    assert_eq!(
        auth_delete(
            &http,
            &a.token,
            &format!("/conversations/{cid}/members/{}", b.user.id)
        )
        .await
        .status(),
        StatusCode::NO_CONTENT
    );
    let feed = activity(&http, &b.token, ActivityFilter::All).await;
    assert!(
        feed.iter().any(|i| i.message_id.as_deref() == Some(mid)),
        "No longer a member: prior Activity item remains in history"
    );
}

/// Requirement: Activity filters
/// Scenario: Filter mentions
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn filter_mentions() {
    let http = Client::new();
    let a = dev_sign_in(&http, "A", &unique_email("a")).await;
    let b = dev_sign_in(&http, "B", &unique_email("b")).await;
    let c = dev_sign_in(&http, "C", &unique_email("c")).await;
    let response = auth_post(
        &http,
        &a.token,
        "/conversations",
        &CreateConversation {
            kind: ConversationKind::Group,
            member_ids: vec![b.user.id.clone(), c.user.id.clone()],
            title: Some("filters".into()),
        },
    )
    .await;
    let cv: serde_json::Value = response.json().await.unwrap();
    let cid = cv["summary"]["id"].as_str().or(cv["id"].as_str()).unwrap();
    send(
        &http,
        &a.token,
        cid,
        &format!("@[B]({})", b.user.id),
        None,
        None,
    )
    .await;
    send(&http, &a.token, cid, "plain", None, None).await;
    let mentions = activity(&http, &b.token, ActivityFilter::Mentions).await;
    assert!(
        !mentions.is_empty() && mentions.iter().all(|i| i.kind == ActivityKind::Mention),
        "Filter mentions: only mention items are returned"
    );
}

/// Requirement: Activity filters
/// Scenario: Filter with no results
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn filter_with_no_results() {
    let http = Client::new();
    let user = dev_sign_in(&http, "empty", &unique_email("empty")).await;
    assert!(
        activity(&http, &user.token, ActivityFilter::MissedCalls)
            .await
            .is_empty(),
        "Filter with no results: no missed calls should return an empty feed"
    );
}

/// Requirement: Activity read state
/// Scenario: Open an item
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn open_an_item() {
    let http = Client::new();
    let a = dev_sign_in(&http, "A", &unique_email("a")).await;
    let b = dev_sign_in(&http, "B", &unique_email("b")).await;
    let c = dev_sign_in(&http, "C", &unique_email("c")).await;
    let response = auth_post(
        &http,
        &a.token,
        "/conversations",
        &CreateConversation {
            kind: ConversationKind::Group,
            member_ids: vec![b.user.id.clone(), c.user.id],
            title: Some("read".into()),
        },
    )
    .await;
    let cv: serde_json::Value = response.json().await.unwrap();
    let cid = cv["summary"]["id"].as_str().or(cv["id"].as_str()).unwrap();
    send(
        &http,
        &a.token,
        cid,
        &format!("@[B]({})", b.user.id),
        None,
        None,
    )
    .await;
    let feed = activity(&http, &b.token, ActivityFilter::Unread).await;
    let id = &feed[0].id;
    auth_post(
        &http,
        &b.token,
        &format!("/activity/{id}/read"),
        &serde_json::json!({}),
    )
    .await;
    let count: serde_json::Value = auth_get(&http, &b.token, "/activity/unread-count")
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(
        count["count"].as_u64(),
        Some(0),
        "Open an item: opening/marking item read updates unread count across account"
    );
}

/// Requirement: Activity read state
/// Scenario: Mark all as read
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn mark_all_as_read() {
    let http = Client::new();
    let user = dev_sign_in(&http, "readall", &unique_email("readall")).await;
    let resp = auth_post(
        &http,
        &user.token,
        "/activity/read-all",
        &serde_json::json!({}),
    )
    .await;
    assert_eq!(resp.status(), StatusCode::NO_CONTENT);
    let count: serde_json::Value = auth_get(&http, &user.token, "/activity/unread-count")
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(
        count["count"].as_u64(),
        Some(0),
        "Mark all as read: unread count must become zero"
    );
}

/// Requirement: Create a team
/// Scenario: Create a team
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn create_a_team() {
    let http = Client::new();
    let user = dev_sign_in(&http, "owner", &unique_email("owner")).await;
    let resp = auth_post(
        &http,
        &user.token,
        "/teams",
        &CreateTeam {
            name: "Phòng Kế toán".into(),
            description: None,
        },
    )
    .await;
    assert_eq!(resp.status(), StatusCode::CREATED);
    let team: serde_json::Value = resp.json().await.unwrap();
    assert_eq!(team["role"], "owner");
    let id = team["id"].as_str().unwrap();
    let channels: Vec<serde_json::Value> =
        auth_get(&http, &user.token, &format!("/teams/{id}/channels"))
            .await
            .json()
            .await
            .unwrap();
    assert!(
        channels
            .iter()
            .any(|ch| ch["name"] == "Chung" && ch["is_general"] == true),
        "Create a team: owner team should include General channel Chung"
    );
}

/// Requirement: Create a team
/// Scenario: Name missing
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn name_missing() {
    let http = Client::new();
    let user = dev_sign_in(&http, "owner", &unique_email("owner")).await;
    let resp = auth_post(
        &http,
        &user.token,
        "/teams",
        &CreateTeam {
            name: " ".into(),
            description: None,
        },
    )
    .await;
    assert_eq!(
        resp.status(),
        StatusCode::BAD_REQUEST,
        "Name missing: empty team name must be rejected"
    );
}

/// Requirement: Team membership and roles
/// Scenario: Add a member
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn add_a_member() {
    let http = Client::new();
    let a = dev_sign_in(&http, "owner", &unique_email("owner")).await;
    let b = dev_sign_in(&http, "Linh", &unique_email("linh")).await;
    let team = auth_post(
        &http,
        &a.token,
        "/teams",
        &CreateTeam {
            name: "Members".into(),
            description: None,
        },
    )
    .await
    .json::<serde_json::Value>()
    .await
    .unwrap();
    let id = team["id"].as_str().unwrap();
    auth_post(
        &http,
        &a.token,
        &format!("/teams/{id}/members"),
        &AddTeamMember {
            user_id: b.user.id.clone(),
            role: TeamRole::Member,
        },
    )
    .await;
    let listed: Vec<serde_json::Value> = auth_get(&http, &b.token, "/teams")
        .await
        .json()
        .await
        .unwrap();
    assert!(
        listed.iter().any(|t| t["id"] == id),
        "Add a member: member sees the team"
    );
    let channels: Vec<serde_json::Value> =
        auth_get(&http, &b.token, &format!("/teams/{id}/channels"))
            .await
            .json()
            .await
            .unwrap();
    assert!(
        !channels.is_empty(),
        "Add a member: member sees standard channels"
    );
}

/// Requirement: Team membership and roles
/// Scenario: Member tries to add someone
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn member_tries_to_add_someone() {
    let http = Client::new();
    let a = dev_sign_in(&http, "owner", &unique_email("owner")).await;
    let b = dev_sign_in(&http, "member", &unique_email("member")).await;
    let c = dev_sign_in(&http, "other", &unique_email("other")).await;
    let team = auth_post(
        &http,
        &a.token,
        "/teams",
        &CreateTeam {
            name: "Roles".into(),
            description: None,
        },
    )
    .await
    .json::<serde_json::Value>()
    .await
    .unwrap();
    let id = team["id"].as_str().unwrap();
    auth_post(
        &http,
        &a.token,
        &format!("/teams/{id}/members"),
        &AddTeamMember {
            user_id: b.user.id,
            role: TeamRole::Member,
        },
    )
    .await;
    assert_eq!(
        auth_post(
            &http,
            &b.token,
            &format!("/teams/{id}/members"),
            &AddTeamMember {
                user_id: c.user.id,
                role: TeamRole::Member
            }
        )
        .await
        .status(),
        StatusCode::FORBIDDEN
    );
}

/// Requirement: Team membership and roles
/// Scenario: Last owner
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn last_owner() {
    let http = Client::new();
    let a = dev_sign_in(&http, "owner", &unique_email("owner")).await;
    let team = auth_post(
        &http,
        &a.token,
        "/teams",
        &CreateTeam {
            name: "Last owner".into(),
            description: None,
        },
    )
    .await
    .json::<serde_json::Value>()
    .await
    .unwrap();
    let id = team["id"].as_str().unwrap();
    let resp = auth_patch(
        &http,
        &a.token,
        &format!("/teams/{id}/members/{}", a.user.id),
        &UpdateTeamMember {
            role: TeamRole::Member,
        },
    )
    .await;
    assert_eq!(
        resp.status(),
        StatusCode::CONFLICT,
        "Last owner: demoting final owner must be refused"
    );
}

/// Requirement: Standard channels
/// Scenario: Create a standard channel
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn create_a_standard_channel() {
    let http = Client::new();
    let a = dev_sign_in(&http, "owner", &unique_email("owner")).await;
    let b = dev_sign_in(&http, "member", &unique_email("member")).await;
    let (team, _) = team_channel(&http, &a.token, "Channels").await;
    auth_post(
        &http,
        &a.token,
        &format!("/teams/{team}/members"),
        &AddTeamMember {
            user_id: b.user.id.clone(),
            role: TeamRole::Member,
        },
    )
    .await;
    let resp = auth_post(
        &http,
        &a.token,
        &format!("/teams/{team}/channels"),
        &CreateChannel {
            name: "Báo cáo tuần".into(),
            private: false,
            member_ids: vec![],
        },
    )
    .await;
    assert_eq!(resp.status(), StatusCode::CREATED);
    let channels: Vec<serde_json::Value> =
        auth_get(&http, &b.token, &format!("/teams/{team}/channels"))
            .await
            .json()
            .await
            .unwrap();
    assert!(
        channels.iter().any(|c| c["name"] == "Báo cáo tuần"),
        "Create a standard channel: all team members see it"
    );
}

/// Requirement: Standard channels
/// Scenario: Duplicate name
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn duplicate_name() {
    let http = Client::new();
    let a = dev_sign_in(&http, "owner", &unique_email("owner")).await;
    let (team, _) = team_channel(&http, &a.token, "Duplicates").await;
    let post = |name: &str| CreateChannel {
        name: name.into(),
        private: false,
        member_ids: vec![],
    };
    auth_post(
        &http,
        &a.token,
        &format!("/teams/{team}/channels"),
        &post("weekly"),
    )
    .await;
    let dup = auth_post(
        &http,
        &a.token,
        &format!("/teams/{team}/channels"),
        &post("WEEKLY"),
    )
    .await;
    assert_eq!(
        dup.status(),
        StatusCode::CONFLICT,
        "Duplicate name: names differing only by case must collide"
    );
}

/// Requirement: Private channels
/// Scenario: Non-member of the private channel
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn non_member_of_the_private_channel() {
    let http = Client::new();
    let a = dev_sign_in(&http, "owner", &unique_email("owner")).await;
    let b = dev_sign_in(&http, "member", &unique_email("member")).await;
    let c = dev_sign_in(&http, "outsider", &unique_email("outsider")).await;
    let (team, _) = team_channel(&http, &a.token, "Private").await;
    auth_post(
        &http,
        &a.token,
        &format!("/teams/{team}/members"),
        &AddTeamMember {
            user_id: b.user.id.clone(),
            role: TeamRole::Member,
        },
    )
    .await;
    auth_post(
        &http,
        &a.token,
        &format!("/teams/{team}/members"),
        &AddTeamMember {
            user_id: c.user.id.clone(),
            role: TeamRole::Member,
        },
    )
    .await;
    let resp = auth_post(
        &http,
        &a.token,
        &format!("/teams/{team}/channels"),
        &CreateChannel {
            name: "Secret".into(),
            private: true,
            member_ids: vec![b.user.id],
        },
    )
    .await;
    let ch: serde_json::Value = resp.json().await.unwrap();
    let id = ch["id"].as_str().unwrap();
    let channels: Vec<serde_json::Value> =
        auth_get(&http, &c.token, &format!("/teams/{team}/channels"))
            .await
            .json()
            .await
            .unwrap();
    assert!(
        channels.iter().all(|c| c["id"] != id),
        "Non-member of private channel: outsider must not see channel"
    );
}

/// Requirement: Private channels
/// Scenario: Removed from the team
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn removed_from_the_team() {
    let http = Client::new();
    let a = dev_sign_in(&http, "owner", &unique_email("owner")).await;
    let b = dev_sign_in(&http, "member", &unique_email("member")).await;
    let (team, _) = team_channel(&http, &a.token, "Remove").await;
    auth_post(
        &http,
        &a.token,
        &format!("/teams/{team}/members"),
        &AddTeamMember {
            user_id: b.user.id.clone(),
            role: TeamRole::Member,
        },
    )
    .await;
    auth_post(
        &http,
        &a.token,
        &format!("/teams/{team}/channels"),
        &CreateChannel {
            name: "Secret".into(),
            private: true,
            member_ids: vec![b.user.id.clone()],
        },
    )
    .await;
    auth_delete(
        &http,
        &a.token,
        &format!("/teams/{team}/members/{}", b.user.id),
    )
    .await;
    assert_eq!(
        auth_get(&http, &b.token, &format!("/teams/{team}/channels"))
            .await
            .status(),
        StatusCode::NOT_FOUND,
        "Removed from team: removed user loses private channel access"
    );
}

/// Requirement: Threaded channel posts
/// Scenario: Reply to a post
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn reply_to_a_post() {
    let http = Client::new();
    let a = dev_sign_in(&http, "A", &unique_email("a")).await;
    let b = dev_sign_in(&http, "B", &unique_email("b")).await;
    let (team, ch) = team_channel(&http, &a.token, "Posts").await;
    auth_post(
        &http,
        &a.token,
        &format!("/teams/{team}/members"),
        &AddTeamMember {
            user_id: b.user.id.clone(),
            role: TeamRole::Member,
        },
    )
    .await;
    let post = send(&http, &a.token, &ch, "Post root", None, None).await;
    let root = post["id"].as_str().unwrap();
    send(&http, &b.token, &ch, "Reply", Some(root.into()), None).await;
    let posts: Vec<Post> = auth_get(&http, &a.token, &format!("/conversations/{ch}/posts"))
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(
        posts
            .iter()
            .find(|p| p.root.id == root)
            .unwrap()
            .reply_count,
        1,
        "Reply to a post: reply is listed in the root thread"
    );
}

/// Requirement: Threaded channel posts
/// Scenario: Reply to a reply
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn reply_to_a_reply() {
    let http = Client::new();
    let a = dev_sign_in(&http, "A", &unique_email("a")).await;
    let b = dev_sign_in(&http, "B", &unique_email("b")).await;
    let (team, ch) = team_channel(&http, &a.token, "Threads").await;
    auth_post(
        &http,
        &a.token,
        &format!("/teams/{team}/members"),
        &AddTeamMember {
            user_id: b.user.id.clone(),
            role: TeamRole::Member,
        },
    )
    .await;
    let root = send(&http, &a.token, &ch, "Root", None, None).await;
    let root_id = root["id"].as_str().unwrap();
    let first = send(
        &http,
        &b.token,
        &ch,
        "First reply",
        Some(root_id.into()),
        None,
    )
    .await;
    let first_id = first["id"].as_str().unwrap();
    send(
        &http,
        &a.token,
        &ch,
        "Reply to reply",
        Some(first_id.into()),
        None,
    )
    .await;
    let replies: Vec<serde_json::Value> = auth_get(
        &http,
        &a.token,
        &format!("/conversations/{ch}/posts/{root_id}/replies"),
    )
    .await
    .json()
    .await
    .unwrap();
    assert_eq!(
        replies.len(),
        2,
        "Reply to a reply: both replies remain in the same post thread"
    );
}

/// Requirement: Announcements
/// Scenario: Publish an announcement
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn publish_an_announcement() {
    let http = Client::new();
    let a = dev_sign_in(&http, "A", &unique_email("a")).await;
    let (_, ch) = team_channel(&http, &a.token, "Announcements").await;
    let post = send(&http, &a.token, &ch, "Body", None, Some("Nghỉ Tết".into())).await;
    assert_eq!(post["announcement_headline"], "Nghỉ Tết");
}

/// Requirement: Announcements
/// Scenario: Announcement without headline
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn announcement_without_headline() {
    let http = Client::new();
    let a = dev_sign_in(&http, "A", &unique_email("a")).await;
    let (_, ch) = team_channel(&http, &a.token, "Announcement validation").await;
    let resp = auth_post(
        &http,
        &a.token,
        &format!("/conversations/{ch}/messages"),
        &SendMessage {
            client_id: unique_email("empty-headline"),
            body: "body".into(),
            reply_to_id: None,
            thread_root_id: None,
            mentions: vec![],
            attachments: vec![],
            announcement_headline: Some(" ".into()),
        },
    )
    .await;
    assert_eq!(
        resp.status(),
        StatusCode::BAD_REQUEST,
        "Announcement without headline: empty headline must be rejected"
    );
}

/// Requirement: Lock replies
/// Scenario: Member replies to a locked post
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn member_replies_to_a_locked_post() {
    let http = Client::new();
    let a = dev_sign_in(&http, "owner", &unique_email("owner")).await;
    let b = dev_sign_in(&http, "member", &unique_email("member")).await;
    let (team, ch) = team_channel(&http, &a.token, "Locked").await;
    auth_post(
        &http,
        &a.token,
        &format!("/teams/{team}/members"),
        &AddTeamMember {
            user_id: b.user.id.clone(),
            role: TeamRole::Member,
        },
    )
    .await;
    let post = send(&http, &a.token, &ch, "locked", None, None).await;
    let id = post["id"].as_str().unwrap();
    auth_patch(
        &http,
        &a.token,
        &format!("/messages/{id}"),
        &serde_json::json!({"replies_locked":true}),
    )
    .await;
    let resp = auth_post(
        &http,
        &b.token,
        &format!("/conversations/{ch}/messages"),
        &SendMessage {
            client_id: unique_email("reply"),
            body: "no".into(),
            reply_to_id: None,
            thread_root_id: Some(id.into()),
            mentions: vec![],
            attachments: vec![],
            announcement_headline: None,
        },
    )
    .await;
    assert_eq!(
        resp.status(),
        StatusCode::FORBIDDEN,
        "Member replies to locked post: non-owner reply must be refused"
    );
}

/// Requirement: Channel Notes tab
/// Scenario: Edit the note
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn edit_the_note() {
    let http = Client::new();
    let a = dev_sign_in(&http, "A", &unique_email("a")).await;
    let b = dev_sign_in(&http, "B", &unique_email("b")).await;
    let (team, ch) = team_channel(&http, &a.token, "Notes").await;
    auth_post(
        &http,
        &a.token,
        &format!("/teams/{team}/members"),
        &AddTeamMember {
            user_id: b.user.id,
            role: TeamRole::Member,
        },
    )
    .await;
    let note = auth_put_json(
        &http,
        &a.token,
        &format!("/channels/{ch}/note"),
        &PutNote {
            body: "Version one".into(),
            base_version: 0,
        },
    )
    .await;
    assert_eq!(note.status(), StatusCode::OK);
    let next = auth_put_json(
        &http,
        &a.token,
        &format!("/channels/{ch}/note"),
        &PutNote {
            body: "Version two".into(),
            base_version: 1,
        },
    )
    .await;
    assert_eq!(next.status(), StatusCode::OK);
    let remote: serde_json::Value = auth_get(&http, &b.token, &format!("/channels/{ch}/note"))
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(
        remote["body"], "Version two",
        "Edit the note: other members see saved text"
    );
    assert_eq!(remote["version"], 2);
}

/// Requirement: Channel Notes tab
/// Scenario: Concurrent edit
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn concurrent_edit() {
    let http = Client::new();
    let a = dev_sign_in(&http, "A", &unique_email("a")).await;
    let (_, ch) = team_channel(&http, &a.token, "Concurrent note").await;
    auth_put_json(
        &http,
        &a.token,
        &format!("/channels/{ch}/note"),
        &PutNote {
            body: "v1".into(),
            base_version: 0,
        },
    )
    .await;
    auth_put_json(
        &http,
        &a.token,
        &format!("/channels/{ch}/note"),
        &PutNote {
            body: "v2".into(),
            base_version: 1,
        },
    )
    .await;
    let stale = auth_put_json(
        &http,
        &a.token,
        &format!("/channels/{ch}/note"),
        &PutNote {
            body: "stale".into(),
            base_version: 1,
        },
    )
    .await;
    assert_eq!(
        stale.status(),
        StatusCode::CONFLICT,
        "Concurrent edit: stale base version must be refused"
    );
}

/// Requirement: Pinned links
/// Scenario: Pin an HTTPS link
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn pin_an_https_link() {
    let http = Client::new();
    let a = dev_sign_in(&http, "A", &unique_email("a")).await;
    let (_, ch) = team_channel(&http, &a.token, "Links").await;
    let resp = auth_post(
        &http,
        &a.token,
        &format!("/channels/{ch}/links"),
        &AddLink {
            title: "Báo cáo".into(),
            url: "https://example.vn/bao-cao".into(),
        },
    )
    .await;
    assert_eq!(resp.status(), StatusCode::CREATED);
    let links: serde_json::Value = auth_get(&http, &a.token, &format!("/channels/{ch}/links"))
        .await
        .json()
        .await
        .unwrap();
    assert!(
        links
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["title"] == "Báo cáo" && l["url"] == "https://example.vn/bao-cao")
    );
}

/// Requirement: Pinned links
/// Scenario: Non-HTTPS link
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn non_https_link() {
    let http = Client::new();
    let a = dev_sign_in(&http, "A", &unique_email("a")).await;
    let (_, ch) = team_channel(&http, &a.token, "Bad links").await;
    for url in ["http://example.vn", "file:///etc/passwd"] {
        let resp = auth_post(
            &http,
            &a.token,
            &format!("/channels/{ch}/links"),
            &AddLink {
                title: "bad".into(),
                url: url.into(),
            },
        )
        .await;
        assert_eq!(
            resp.status(),
            StatusCode::BAD_REQUEST,
            "Non-HTTPS link: unsafe URL {url} must be rejected"
        );
    }
}

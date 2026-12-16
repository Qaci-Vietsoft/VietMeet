//! M6 API tests (design.md §3.7): teams, roles, standard and private channels, visibility.
//! The `*_fake` tests run the same flows against the in-memory fixture.
use std::{
    collections::HashSet,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use tokio::time::timeout;
use vietmeet_client::{FakeV1Client, HttpV1Client, V1Client, V1Socket};
use vietmeet_core::v1::*;

fn run_id() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

async fn sign_in(client: &dyn V1Client, key: &str, name: &str) -> Session {
    client
        .dev_sign_in(DevSignIn {
            display_name: name.into(),
            email: format!("{key}-{}@example.test", run_id()),
        })
        .await
        .unwrap()
}

struct Crew {
    ha: Session,
    linh: Session,
    minh: Session,
}

/// Hà, Linh and Minh, signed in and in no team.
async fn crew(client: &dyn V1Client) -> Crew {
    Crew {
        ha: sign_in(client, "ha", "Hà").await,
        linh: sign_in(client, "linh", "Linh").await,
        minh: sign_in(client, "minh", "Minh").await,
    }
}

fn new_team(name: &str) -> CreateTeam {
    CreateTeam {
        name: name.into(),
        description: None,
    }
}

fn member(user: &Session, role: TeamRole) -> AddTeamMember {
    AddTeamMember {
        user_id: user.user.id.clone(),
        role,
    }
}

fn standard(name: &str) -> CreateChannel {
    CreateChannel {
        name: name.into(),
        private: false,
        member_ids: Vec::new(),
    }
}

fn private(name: &str, members: &[&Session]) -> CreateChannel {
    CreateChannel {
        name: name.into(),
        private: true,
        member_ids: members.iter().map(|s| s.user.id.clone()).collect(),
    }
}

/// Hà's team "Phòng Kế toán" with Linh and Minh as members.
async fn team_of_three(client: &dyn V1Client, c: &Crew) -> String {
    let team = client
        .create_team(&c.ha.token, new_team("Phòng Kế toán"))
        .await
        .unwrap();
    for user in [&c.linh, &c.minh] {
        client
            .add_team_member(&c.ha.token, &team.team.id, member(user, TeamRole::Member))
            .await
            .unwrap();
    }
    team.team.id
}

async fn code_of<T: std::fmt::Debug>(result: vietmeet_client::Result<T>) -> String {
    result.unwrap_err().code
}

async fn channels(client: &dyn V1Client, user: &Session, team: &str) -> Vec<String> {
    client
        .team_channels(&user.token, team)
        .await
        .unwrap()
        .into_iter()
        .map(|channel| channel.name)
        .collect()
}

async fn chat_ids(client: &dyn V1Client, user: &Session) -> HashSet<String> {
    client
        .conversations(&user.token, None)
        .await
        .unwrap()
        .into_iter()
        .map(|c| c.id)
        .collect()
}

/// Everything the socket has queued, without waiting for more.
async fn drain(socket: &mut V1Socket) -> Vec<ServerEvent> {
    let mut events = Vec::new();
    while let Ok(Ok(Some(event))) = timeout(Duration::from_millis(400), socket.recv()).await {
        events.push(event);
    }
    events
}

async fn create_flow(client: &dyn V1Client) {
    let c = crew(client).await;
    let mut socket = client.socket(&c.ha.token).await.unwrap();
    let team = client
        .create_team(
            &c.ha.token,
            CreateTeam {
                name: "  Phòng Kế toán ".into(),
                description: Some("Báo cáo tuần".into()),
            },
        )
        .await
        .unwrap();
    assert_eq!(team.team.name, "Phòng Kế toán");
    assert_eq!(team.team.description.as_deref(), Some("Báo cáo tuần"));
    assert_eq!(team.team.role, TeamRole::Owner);
    assert_eq!(team.team.member_count, 1);
    assert_eq!(team.members.len(), 1);
    assert_eq!(team.members[0].user.id, c.ha.user.id);

    let listed = client.teams(&c.ha.token).await.unwrap();
    assert_eq!(listed, vec![team.team.clone()]);
    let general = client
        .team_channels(&c.ha.token, &team.team.id)
        .await
        .unwrap();
    assert_eq!(general.len(), 1);
    assert_eq!(general[0].name, "Chung");
    assert!(general[0].is_general && !general[0].private);
    assert_eq!(general[0].team_id, team.team.id);
    // The channel is a conversation of kind channel and takes messages like any other.
    let chats = client.conversations(&c.ha.token, None).await.unwrap();
    let chat = chats.iter().find(|c| c.id == general[0].id).unwrap();
    assert_eq!(chat.kind, ConversationKind::Channel);
    assert_eq!(chat.title.as_deref(), Some("Chung"));
    client
        .send_message(
            &c.ha.token,
            &general[0].id,
            SendMessage::new("c1", "Chào cả team"),
        )
        .await
        .unwrap();
    assert_eq!(client.team(&c.ha.token, &team.team.id).await.unwrap(), team);
    let pushed = drain(&mut socket).await;
    assert!(pushed.iter().any(|event| matches!(
        event,
        ServerEvent::TeamUpserted { team: pushed } if **pushed == team.team
    )));

    // Not a member: the team does not exist for them.
    assert!(client.teams(&c.linh.token).await.unwrap().is_empty());
    assert_eq!(
        code_of(client.team(&c.linh.token, &team.team.id).await).await,
        codes::TEAM_NOT_FOUND
    );
    assert_eq!(
        code_of(client.team_channels(&c.linh.token, &team.team.id).await).await,
        codes::TEAM_NOT_FOUND
    );
    assert_eq!(
        code_of(client.team(&c.ha.token, "not-an-id").await).await,
        codes::TEAM_NOT_FOUND
    );

    // Invalid names and descriptions create nothing.
    for name in ["", "   ", "a\0b", &"x".repeat(MAX_NAME_CHARS + 1)] {
        assert_eq!(
            code_of(client.create_team(&c.ha.token, new_team(name)).await).await,
            codes::INVALID_REQUEST
        );
    }
    let long = CreateTeam {
        name: "Dài".into(),
        description: Some("x".repeat(MAX_DESCRIPTION_CHARS + 1)),
    };
    assert_eq!(
        code_of(client.create_team(&c.ha.token, long).await).await,
        codes::INVALID_REQUEST
    );
    assert_eq!(client.teams(&c.ha.token).await.unwrap().len(), 1);
    assert_eq!(
        code_of(client.create_team("bad-token", new_team("X")).await).await,
        codes::INVALID_TOKEN
    );

    // Owners rename the team and clear the description; members cannot.
    client
        .add_team_member(
            &c.ha.token,
            &team.team.id,
            member(&c.linh, TeamRole::Member),
        )
        .await
        .unwrap();
    let renamed = client
        .update_team(
            &c.ha.token,
            &team.team.id,
            UpdateTeam {
                name: Some("Kế toán".into()),
                description: Some(String::new()),
            },
        )
        .await
        .unwrap();
    assert_eq!(renamed.team.name, "Kế toán");
    assert_eq!(renamed.team.description, None);
    assert_eq!(
        code_of(
            client
                .update_team(
                    &c.linh.token,
                    &team.team.id,
                    UpdateTeam {
                        name: Some("Khác".into()),
                        description: None
                    }
                )
                .await
        )
        .await,
        codes::FORBIDDEN
    );
    assert_eq!(
        code_of(
            client
                .update_team(&c.ha.token, &team.team.id, UpdateTeam::default())
                .await
        )
        .await,
        codes::INVALID_REQUEST
    );
}

async fn membership_flow(client: &dyn V1Client) {
    let c = crew(client).await;
    let team = client
        .create_team(&c.ha.token, new_team("Phòng Kế toán"))
        .await
        .unwrap()
        .team
        .id;
    let mut linh_socket = client.socket(&c.linh.token).await.unwrap();
    let added = client
        .add_team_member(&c.ha.token, &team, member(&c.linh, TeamRole::Member))
        .await
        .unwrap();
    assert_eq!(added.user.id, c.linh.user.id);
    assert_eq!(added.role, TeamRole::Member);
    // Linh sees the team and its standard channels, in the chat list too.
    let linh_team = client.team(&c.linh.token, &team).await.unwrap();
    assert_eq!(linh_team.team.role, TeamRole::Member);
    assert_eq!(linh_team.team.member_count, 2);
    assert_eq!(linh_team.members.len(), 2);
    assert_eq!(linh_team.members[0].user.id, c.ha.user.id, "owners first");
    assert_eq!(channels(client, &c.linh, &team).await, ["Chung"]);
    let general = client.team_channels(&c.linh.token, &team).await.unwrap()[0]
        .id
        .clone();
    assert!(chat_ids(client, &c.linh).await.contains(&general));
    let pushed = drain(&mut linh_socket).await;
    assert!(pushed.iter().any(|e| matches!(
        e,
        ServerEvent::TeamUpserted { team: t } if t.id == team && t.role == TeamRole::Member
    )));
    assert!(
        pushed
            .iter()
            .any(|e| matches!(e, ServerEvent::ConversationUpserted { conversation } if conversation.id == general))
    );

    // A member cannot manage members or roles; the outsider cannot even see the team.
    assert_eq!(
        code_of(
            client
                .add_team_member(&c.linh.token, &team, member(&c.minh, TeamRole::Member))
                .await
        )
        .await,
        codes::FORBIDDEN
    );
    assert_eq!(
        code_of(
            client
                .set_team_role(
                    &c.linh.token,
                    &team,
                    &c.linh.user.id,
                    UpdateTeamMember {
                        role: TeamRole::Owner
                    }
                )
                .await
        )
        .await,
        codes::FORBIDDEN
    );
    assert_eq!(
        code_of(
            client
                .add_team_member(&c.minh.token, &team, member(&c.minh, TeamRole::Owner))
                .await
        )
        .await,
        codes::TEAM_NOT_FOUND
    );
    assert_eq!(
        client.team(&c.ha.token, &team).await.unwrap().members.len(),
        2
    );
    // Adding again, or someone unknown, is refused.
    assert_eq!(
        code_of(
            client
                .add_team_member(&c.ha.token, &team, member(&c.linh, TeamRole::Member))
                .await
        )
        .await,
        codes::ALREADY_EXISTS
    );
    let nobody = AddTeamMember {
        user_id: "00000000-0000-4000-8000-0000000000ff".into(),
        role: TeamRole::Member,
    };
    assert_eq!(
        code_of(client.add_team_member(&c.ha.token, &team, nobody).await).await,
        codes::USER_NOT_FOUND
    );

    // Last owner: demoting or leaving is refused until another owner exists.
    let demote = UpdateTeamMember {
        role: TeamRole::Member,
    };
    assert_eq!(
        code_of(
            client
                .set_team_role(&c.ha.token, &team, &c.ha.user.id, demote)
                .await
        )
        .await,
        codes::LAST_OWNER
    );
    assert_eq!(
        code_of(client.remove_team_member(&c.ha.token, &team, "me").await).await,
        codes::LAST_OWNER
    );
    assert_eq!(
        code_of(
            client
                .remove_team_member(&c.ha.token, &team, &c.ha.user.id)
                .await
        )
        .await,
        codes::LAST_OWNER
    );
    let promoted = client
        .set_team_role(
            &c.ha.token,
            &team,
            &c.linh.user.id,
            UpdateTeamMember {
                role: TeamRole::Owner,
            },
        )
        .await
        .unwrap();
    assert_eq!(promoted.role, TeamRole::Owner);
    assert_eq!(
        client.team(&c.linh.token, &team).await.unwrap().team.role,
        TeamRole::Owner
    );
    client
        .set_team_role(&c.ha.token, &team, &c.ha.user.id, demote)
        .await
        .unwrap();
    // Hà is a plain member now and cannot take the role back; Linh is the last owner.
    assert_eq!(
        code_of(
            client
                .set_team_role(
                    &c.ha.token,
                    &team,
                    &c.ha.user.id,
                    UpdateTeamMember {
                        role: TeamRole::Owner
                    }
                )
                .await
        )
        .await,
        codes::FORBIDDEN
    );
    assert_eq!(
        code_of(
            client
                .set_team_role(&c.linh.token, &team, &c.linh.user.id, demote)
                .await
        )
        .await,
        codes::LAST_OWNER
    );
    // A member removes only themself.
    client
        .add_team_member(&c.linh.token, &team, member(&c.minh, TeamRole::Member))
        .await
        .unwrap();
    assert_eq!(
        code_of(
            client
                .remove_team_member(&c.ha.token, &team, &c.minh.user.id)
                .await
        )
        .await,
        codes::FORBIDDEN
    );
    let mut minh_socket = client.socket(&c.minh.token).await.unwrap();
    client
        .remove_team_member(&c.linh.token, &team, &c.minh.user.id)
        .await
        .unwrap();
    assert_eq!(
        code_of(client.team(&c.minh.token, &team).await).await,
        codes::TEAM_NOT_FOUND
    );
    assert!(client.teams(&c.minh.token).await.unwrap().is_empty());
    assert!(!chat_ids(client, &c.minh).await.contains(&general));
    assert_eq!(
        code_of(client.messages(&c.minh.token, &general, None, None).await).await,
        codes::CONVERSATION_NOT_FOUND
    );
    let pushed = drain(&mut minh_socket).await;
    assert!(pushed.iter().any(|e| matches!(
        e,
        ServerEvent::TeamRemoved { team_id } if *team_id == team
    )));
    assert!(pushed.iter().any(|e| matches!(
        e,
        ServerEvent::ConversationRemoved { conversation_id } if *conversation_id == general
    )));
    assert_eq!(
        code_of(
            client
                .remove_team_member(&c.linh.token, &team, &c.minh.user.id)
                .await
        )
        .await,
        codes::USER_NOT_FOUND
    );
    // Hà leaves; the owner stays.
    client
        .remove_team_member(&c.ha.token, &team, "me")
        .await
        .unwrap();
    let left = client.team(&c.linh.token, &team).await.unwrap();
    assert_eq!(left.members.len(), 1);
    assert_eq!(left.team.member_count, 1);
}

async fn standard_flow(client: &dyn V1Client) {
    let c = crew(client).await;
    let team = team_of_three(client, &c).await;
    let mut linh_socket = client.socket(&c.linh.token).await.unwrap();
    let created = client
        .create_channel(&c.linh.token, &team, standard("Báo cáo tuần"))
        .await
        .unwrap();
    assert_eq!(created.name, "Báo cáo tuần");
    assert!(!created.private && !created.is_general);
    assert_eq!(created.team_id, team);
    for user in [&c.ha, &c.linh, &c.minh] {
        assert_eq!(
            channels(client, user, &team).await,
            ["Chung", "Báo cáo tuần"]
        );
        assert!(chat_ids(client, user).await.contains(&created.id));
    }
    // Every team member can post and sees it.
    let sent = client
        .send_message(
            &c.minh.token,
            &created.id,
            SendMessage::new("m1", "Nộp báo cáo"),
        )
        .await
        .unwrap();
    let seen = client
        .messages(&c.ha.token, &created.id, None, None)
        .await
        .unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].id, sent.id);
    let pushed = drain(&mut linh_socket).await;
    assert!(pushed.iter().any(|e| matches!(
        e,
        ServerEvent::ConversationEvent { conversation_id, event: ConversationEvent::MessageCreated { .. }, .. }
            if *conversation_id == created.id
    )));
    assert!(
        pushed
            .iter()
            .any(|e| matches!(e, ServerEvent::TeamUpserted { team: t } if t.id == team))
    );

    // Names are unique per team ignoring case; the check spares other teams.
    for name in ["báo cáo tuần", "BÁO CÁO TUẦN", " Chung "] {
        assert_eq!(
            code_of(
                client
                    .create_channel(&c.ha.token, &team, standard(name))
                    .await
            )
            .await,
            codes::ALREADY_EXISTS,
            "{name}"
        );
    }
    assert_eq!(channels(client, &c.ha, &team).await.len(), 2);
    let other = client
        .create_team(&c.ha.token, new_team("Khác"))
        .await
        .unwrap();
    client
        .create_channel(&c.ha.token, &other.team.id, standard("Báo cáo tuần"))
        .await
        .unwrap();
    for name in ["", " ", "a\0"] {
        assert_eq!(
            code_of(
                client
                    .create_channel(&c.ha.token, &team, standard(name))
                    .await
            )
            .await,
            codes::INVALID_REQUEST
        );
    }
    // Outside the team: no team, so no channel.
    let outsider = sign_in(client, "out", "Ngoài").await;
    assert_eq!(
        code_of(
            client
                .create_channel(&outsider.token, &team, standard("X"))
                .await
        )
        .await,
        codes::TEAM_NOT_FOUND
    );

    // A member joining later sees the standard channel.
    let late = sign_in(client, "late", "Muộn").await;
    client
        .add_team_member(&c.ha.token, &team, member(&late, TeamRole::Member))
        .await
        .unwrap();
    assert_eq!(
        channels(client, &late, &team).await,
        ["Chung", "Báo cáo tuần"]
    );
    assert_eq!(
        client
            .messages(&late.token, &created.id, None, None)
            .await
            .unwrap()
            .len(),
        1
    );

    // Rename: the creator or a team owner, never into a taken name, never the general channel.
    let renamed = client
        .update_channel(
            &c.linh.token,
            &created.id,
            UpdateChannel {
                name: "Báo cáo".into(),
            },
        )
        .await
        .unwrap();
    assert_eq!(renamed.name, "Báo cáo");
    let chat = client.conversation(&c.ha.token, &created.id).await.unwrap();
    assert_eq!(chat.summary.title.as_deref(), Some("Báo cáo"));
    assert_eq!(
        code_of(
            client
                .update_channel(
                    &c.linh.token,
                    &created.id,
                    UpdateChannel {
                        name: "chung".into()
                    }
                )
                .await
        )
        .await,
        codes::ALREADY_EXISTS
    );
    client
        .update_channel(
            &c.linh.token,
            &created.id,
            UpdateChannel {
                name: "BÁO CÁO".into(),
            },
        )
        .await
        .unwrap();
    assert_eq!(
        code_of(
            client
                .update_channel(
                    &c.minh.token,
                    &created.id,
                    UpdateChannel {
                        name: "Khác".into()
                    }
                )
                .await
        )
        .await,
        codes::FORBIDDEN
    );
    let general = client.team_channels(&c.ha.token, &team).await.unwrap()[0]
        .id
        .clone();
    for call in [
        client
            .update_channel(
                &c.ha.token,
                &general,
                UpdateChannel {
                    name: "Khác".into(),
                },
            )
            .await
            .map(|_| ()),
        client.delete_channel(&c.ha.token, &general).await,
    ] {
        assert_eq!(call.unwrap_err().code, codes::FORBIDDEN);
    }
    // Members cannot delete it; the creator can, and it disappears for everyone.
    assert_eq!(
        code_of(client.delete_channel(&c.minh.token, &created.id).await).await,
        codes::FORBIDDEN
    );
    client
        .delete_channel(&c.linh.token, &created.id)
        .await
        .unwrap();
    for user in [&c.ha, &c.linh, &c.minh] {
        assert_eq!(channels(client, user, &team).await, ["Chung"]);
        assert!(!chat_ids(client, user).await.contains(&created.id));
    }
    assert_eq!(
        code_of(client.messages(&c.ha.token, &created.id, None, None).await).await,
        codes::CONVERSATION_NOT_FOUND
    );
    assert_eq!(
        code_of(client.delete_channel(&c.linh.token, &created.id).await).await,
        codes::CHANNEL_NOT_FOUND
    );
    // The name is free again.
    client
        .create_channel(&c.ha.token, &team, standard("Báo cáo tuần"))
        .await
        .unwrap();
    // The team owner may delete a channel someone else made.
    let by_member = client
        .create_channel(&c.minh.token, &team, standard("Của Minh"))
        .await
        .unwrap();
    client
        .delete_channel(&c.ha.token, &by_member.id)
        .await
        .unwrap();
}

async fn private_flow(client: &dyn V1Client) {
    let c = crew(client).await;
    let team = team_of_three(client, &c).await;
    let mut minh_socket = client.socket(&c.minh.token).await.unwrap();
    let mut linh_socket = client.socket(&c.linh.token).await.unwrap();
    let secret = client
        .create_channel(&c.ha.token, &team, private("Lương", &[&c.linh]))
        .await
        .unwrap();
    assert!(secret.private);
    client
        .send_message(
            &c.ha.token,
            &secret.id,
            SendMessage::new("s1", "bảng lương quý này"),
        )
        .await
        .unwrap();
    // Members see it everywhere.
    for user in [&c.ha, &c.linh] {
        assert_eq!(channels(client, user, &team).await, ["Chung", "Lương"]);
        assert!(chat_ids(client, user).await.contains(&secret.id));
        let hits = client
            .search(
                &user.token,
                SearchQuery {
                    q: "bảng lương".into(),
                    ..SearchQuery::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(hits.messages.len(), 1);
    }
    let pushed = drain(&mut linh_socket).await;
    assert!(pushed.iter().any(|e| matches!(
        e,
        ServerEvent::ConversationEvent { conversation_id, .. } if *conversation_id == secret.id
    )));

    // Minh is in the team but sees nothing of it: list, chats, search, history, socket.
    assert_eq!(channels(client, &c.minh, &team).await, ["Chung"]);
    assert!(!chat_ids(client, &c.minh).await.contains(&secret.id));
    let hits = client
        .search(
            &c.minh.token,
            SearchQuery {
                q: "bảng lương".into(),
                ..SearchQuery::default()
            },
        )
        .await
        .unwrap();
    assert!(hits.messages.is_empty());
    assert_eq!(
        code_of(client.conversation(&c.minh.token, &secret.id).await).await,
        codes::CONVERSATION_NOT_FOUND
    );
    assert_eq!(
        code_of(client.events(&c.minh.token, &secret.id, 0, None).await).await,
        codes::CONVERSATION_NOT_FOUND
    );
    assert_eq!(
        code_of(client.messages(&c.minh.token, &secret.id, None, None).await).await,
        codes::CONVERSATION_NOT_FOUND
    );
    assert_eq!(
        code_of(
            client
                .send_message(&c.minh.token, &secret.id, SendMessage::new("x", "hi"))
                .await
        )
        .await,
        codes::CONVERSATION_NOT_FOUND
    );
    for call in [
        client
            .update_channel(
                &c.minh.token,
                &secret.id,
                UpdateChannel {
                    name: "Khác".into(),
                },
            )
            .await
            .map(|_| ()),
        client.delete_channel(&c.minh.token, &secret.id).await,
        client
            .add_channel_members(
                &c.minh.token,
                &secret.id,
                AddMembers {
                    user_ids: vec![c.minh.user.id.clone()],
                },
            )
            .await,
    ] {
        assert_eq!(call.unwrap_err().code, codes::CHANNEL_NOT_FOUND);
    }
    let pushed = drain(&mut minh_socket).await;
    assert!(
        !pushed.iter().any(|e| format!("{e:?}").contains(&secret.id)),
        "{pushed:?}"
    );
    // Even a team owner who is not in the channel does not see it or manage it.
    let owner = sign_in(client, "own", "Chủ").await;
    client
        .add_team_member(&c.ha.token, &team, member(&owner, TeamRole::Owner))
        .await
        .unwrap();
    assert_eq!(channels(client, &owner, &team).await, ["Chung"]);
    assert_eq!(
        code_of(client.delete_channel(&owner.token, &secret.id).await).await,
        codes::CHANNEL_NOT_FOUND
    );
    // Only team members can be chosen.
    let outsider = sign_in(client, "out", "Ngoài").await;
    assert_eq!(
        code_of(
            client
                .create_channel(&c.ha.token, &team, private("Khác", &[&outsider]))
                .await
        )
        .await,
        codes::INVALID_REQUEST
    );
    // The duplicate rule covers private names too, for the team members who made them.
    assert_eq!(
        code_of(
            client
                .create_channel(&c.minh.token, &team, standard("lương"))
                .await
        )
        .await,
        codes::ALREADY_EXISTS
    );

    // The owner of a private channel manages its members.
    let add_minh = AddMembers {
        user_ids: vec![c.minh.user.id.clone()],
    };
    assert_eq!(
        code_of(
            client
                .add_channel_members(&c.linh.token, &secret.id, add_minh.clone())
                .await
        )
        .await,
        codes::FORBIDDEN
    );
    assert_eq!(
        code_of(
            client
                .add_channel_members(
                    &c.ha.token,
                    &secret.id,
                    AddMembers {
                        user_ids: vec![outsider.user.id.clone()]
                    }
                )
                .await
        )
        .await,
        codes::INVALID_REQUEST
    );
    client
        .add_channel_members(&c.ha.token, &secret.id, add_minh.clone())
        .await
        .unwrap();
    // Adding again is a no-op.
    client
        .add_channel_members(&c.ha.token, &secret.id, add_minh)
        .await
        .unwrap();
    assert_eq!(channels(client, &c.minh, &team).await, ["Chung", "Lương"]);
    assert_eq!(
        client
            .messages(&c.minh.token, &secret.id, None, None)
            .await
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        client
            .conversation(&c.ha.token, &secret.id)
            .await
            .unwrap()
            .members
            .len(),
        3
    );
    // Remove Linh; she can leave on her own as well.
    assert_eq!(
        code_of(
            client
                .remove_channel_member(&c.minh.token, &secret.id, &c.linh.user.id)
                .await
        )
        .await,
        codes::FORBIDDEN
    );
    client
        .remove_channel_member(&c.ha.token, &secret.id, &c.linh.user.id)
        .await
        .unwrap();
    assert_eq!(channels(client, &c.linh, &team).await, ["Chung"]);
    assert!(!chat_ids(client, &c.linh).await.contains(&secret.id));
    client
        .remove_channel_member(&c.minh.token, &secret.id, "me")
        .await
        .unwrap();
    assert_eq!(channels(client, &c.minh, &team).await, ["Chung"]);
    // Standard channels have fixed membership.
    let general = client.team_channels(&c.ha.token, &team).await.unwrap()[0]
        .id
        .clone();
    assert_eq!(
        code_of(
            client
                .remove_channel_member(&c.minh.token, &general, "me")
                .await
        )
        .await,
        codes::FORBIDDEN
    );
    assert_eq!(
        code_of(
            client
                .add_channel_members(
                    &c.ha.token,
                    &general,
                    AddMembers {
                        user_ids: vec![c.ha.user.id.clone()]
                    }
                )
                .await
        )
        .await,
        codes::FORBIDDEN
    );
}

async fn removed_from_team_flow(client: &dyn V1Client) {
    let c = crew(client).await;
    let team = team_of_three(client, &c).await;
    let secret = client
        .create_channel(&c.ha.token, &team, private("Lương", &[&c.linh, &c.minh]))
        .await
        .unwrap();
    client
        .send_message(
            &c.ha.token,
            &secret.id,
            SendMessage::new("s1", "nội dung kín"),
        )
        .await
        .unwrap();
    assert_eq!(channels(client, &c.linh, &team).await, ["Chung", "Lương"]);
    client
        .remove_team_member(&c.ha.token, &team, &c.linh.user.id)
        .await
        .unwrap();
    // Linh lost the standard and the private channel along with the team.
    assert!(!chat_ids(client, &c.linh).await.contains(&secret.id));
    assert_eq!(
        code_of(client.messages(&c.linh.token, &secret.id, None, None).await).await,
        codes::CONVERSATION_NOT_FOUND
    );
    let hits = client
        .search(
            &c.linh.token,
            SearchQuery {
                q: "nội dung".into(),
                ..SearchQuery::default()
            },
        )
        .await
        .unwrap();
    assert!(hits.messages.is_empty());
    // The others stay, and the leaver shows in the history.
    let events = client
        .events(&c.ha.token, &secret.id, 0, None)
        .await
        .unwrap();
    assert!(events.iter().any(|e| matches!(
        &e.event,
        ConversationEvent::MemberRemoved { user_id } if *user_id == c.linh.user.id
    )));
    assert_eq!(
        client
            .conversation(&c.ha.token, &secret.id)
            .await
            .unwrap()
            .members
            .len(),
        2
    );
    // Added back, Linh gets the standard channels again but not the private one.
    client
        .add_team_member(&c.ha.token, &team, member(&c.linh, TeamRole::Member))
        .await
        .unwrap();
    assert_eq!(channels(client, &c.linh, &team).await, ["Chung"]);
    // The last member leaving a private channel deletes it and frees the name.
    for user in [&c.ha, &c.minh] {
        client
            .remove_channel_member(&user.token, &secret.id, "me")
            .await
            .unwrap();
    }
    client
        .create_channel(&c.ha.token, &team, standard("Lương"))
        .await
        .unwrap();
}

async fn auth_flow(client: &dyn V1Client) {
    let c = crew(client).await;
    let team = team_of_three(client, &c).await;
    assert_eq!(
        code_of(client.teams("bad-token").await).await,
        codes::INVALID_TOKEN
    );
    assert_eq!(
        code_of(client.team("bad-token", &team).await).await,
        codes::INVALID_TOKEN
    );
    assert_eq!(
        code_of(client.team_channels("bad-token", &team).await).await,
        codes::INVALID_TOKEN
    );
    assert_eq!(
        code_of(client.delete_channel(&c.ha.token, "not-an-id").await).await,
        codes::CHANNEL_NOT_FOUND
    );
    assert_eq!(
        code_of(
            client
                .remove_team_member(&c.ha.token, &team, "not-an-id")
                .await
        )
        .await,
        codes::USER_NOT_FOUND
    );
}

fn http() -> HttpV1Client {
    let url = std::env::var("VIETMEET_API_URL").unwrap_or_else(|_| "http://127.0.0.1:18080".into());
    HttpV1Client::new(&url).unwrap()
}

macro_rules! both {
    ($flow:ident, $fake:ident, $api:ident) => {
        #[tokio::test]
        async fn $fake() {
            $flow(&FakeV1Client::default()).await;
        }

        #[tokio::test]
        #[ignore = "requires the VietMeet Compose stack"]
        async fn $api() {
            $flow(&http()).await;
        }
    };
}

both!(create_flow, create_fake, create_api);
both!(membership_flow, membership_fake, membership_api);
both!(standard_flow, standard_fake, standard_api);
both!(private_flow, private_fake, private_api);
both!(removed_from_team_flow, removed_fake, removed_api);
both!(auth_flow, auth_fake, auth_api);

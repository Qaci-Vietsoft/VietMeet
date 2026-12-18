//! M6 fixture: teams, roles and channels with the same rules as the API.
use std::collections::BTreeSet;

use vietmeet_core::v1::*;

use super::{Fixture, FixturePush, Room};
use crate::{Result, http::error};

pub(super) struct TeamState {
    id: String,
    name: String,
    description: Option<String>,
    created_at: String,
    /// In the order added.
    members: Vec<(String, TeamRole)>,
    channels: Vec<ChannelState>,
}

struct ChannelState {
    room: String,
    name: String,
    private: bool,
    general: bool,
    deleted: bool,
}

impl ChannelState {
    fn view(&self, team: &str) -> Channel {
        Channel {
            id: self.room.clone(),
            team_id: team.into(),
            name: self.name.clone(),
            private: self.private,
            is_general: self.general,
        }
    }
}

fn forbidden() -> crate::ApiError {
    error(codes::FORBIDDEN)
}

fn same_name(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}

impl TeamState {
    fn role(&self, user: &str) -> Option<TeamRole> {
        self.members
            .iter()
            .find(|(id, _)| id == user)
            .map(|(_, role)| *role)
    }

    fn owners(&self) -> usize {
        self.members
            .iter()
            .filter(|(_, role)| *role == TeamRole::Owner)
            .count()
    }

    fn channel(&self, room: &str) -> Option<&ChannelState> {
        self.channels
            .iter()
            .find(|channel| channel.room == room && !channel.deleted)
    }
}

impl Fixture {
    fn team_for(&self, id: &str, user: &str) -> Result<&TeamState> {
        self.teams
            .get(id)
            .filter(|team| team.role(user).is_some())
            .ok_or_else(|| error(codes::TEAM_NOT_FOUND))
    }

    fn team_owned(&self, id: &str, user: &str) -> Result<&TeamState> {
        let team = self.team_for(id, user)?;
        if team.role(user) == Some(TeamRole::Owner) {
            Ok(team)
        } else {
            Err(forbidden())
        }
    }

    fn team_view(&self, team: &TeamState, viewer: &str) -> Team {
        Team {
            id: team.id.clone(),
            name: team.name.clone(),
            description: team.description.clone(),
            role: team.role(viewer).unwrap_or(TeamRole::Member),
            member_count: team.members.len() as u32,
            created_at: team.created_at.clone(),
        }
    }

    fn team_detail(&self, team: &TeamState, viewer: &str) -> TeamDetail {
        let mut members: Vec<TeamMember> = team
            .members
            .iter()
            .map(|(id, role)| TeamMember {
                user: self.users[id].clone(),
                role: *role,
            })
            .collect();
        members.sort_by_key(|member| {
            (
                member.role != TeamRole::Owner,
                member.user.display_name.to_lowercase(),
                member.user.id.clone(),
            )
        });
        TeamDetail {
            team: self.team_view(team, viewer),
            members,
        }
    }

    /// Tell `users` (all members when `None`) how the team looks to them now.
    fn push_team(&self, id: &str, users: Option<&[String]>) {
        let team = &self.teams[id];
        for (user, _) in &team.members {
            if users.is_none_or(|users| users.contains(user)) {
                self.publish(
                    user,
                    FixturePush::Event(ServerEvent::TeamUpserted {
                        team: Box::new(self.team_view(team, user)),
                    }),
                );
            }
        }
    }

    /// Whether `user` owns the team of channel `room`.
    pub(super) fn is_team_owner(&self, room: &str, user: &str) -> bool {
        self.teams
            .values()
            .any(|team| team.channel(room).is_some() && team.role(user) == Some(TeamRole::Owner))
    }

    pub(super) fn tick(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    pub(super) fn join_room(&mut self, room: &str, user: &str, owner: bool) {
        let activity = self.tick();
        let user = self.users[user].clone();
        let room = self.rooms.get_mut(room).unwrap();
        if room.members.contains_key(&user.id) {
            return;
        }
        if owner {
            room.owner = user.id.clone();
        }
        room.members.insert(user.id.clone(), 0);
        room.add(activity, ConversationEvent::MemberAdded { user });
    }

    /// Make `user` leave a channel: ownership passes on, an emptied private channel goes away.
    fn leave_room(&mut self, team: &str, room_id: &str, user: &str) {
        let activity = self.tick();
        let room = self.rooms.get_mut(room_id).unwrap();
        if room.members.remove(user).is_none() {
            return;
        }
        if room.owner == user
            && let Some(next) = room.members.keys().min()
        {
            room.owner = next.clone();
        }
        let after = room.events.len();
        let empty = room.members.is_empty();
        room.add(
            activity,
            ConversationEvent::MemberRemoved {
                user_id: user.into(),
            },
        );
        if empty
            && let Some(channel) = self
                .teams
                .get_mut(team)
                .and_then(|team| team.channels.iter_mut().find(|c| c.room == room_id))
            && channel.private
        {
            channel.deleted = true;
        }
        self.publish_events(room_id, after, true);
        self.publish(
            user,
            FixturePush::Event(ServerEvent::ConversationRemoved {
                conversation_id: room_id.into(),
            }),
        );
    }

    fn add_channel(
        &mut self,
        team: &str,
        creator: &str,
        name: &str,
        private: bool,
        general: bool,
        others: &[String],
    ) -> Result<String> {
        if self.teams[team]
            .channels
            .iter()
            .any(|channel| !channel.deleted && same_name(&channel.name, name))
        {
            return Err(error(codes::ALREADY_EXISTS));
        }
        let id = self.next_id();
        let activity = self.tick();
        self.rooms.insert(
            id.clone(),
            Room {
                id: id.clone(),
                kind: ConversationKind::Channel,
                title: Some(name.into()),
                owner: creator.into(),
                members: Default::default(),
                events: Vec::new(),
                messages: Vec::new(),
                reactions: Vec::new(),
                pins: Vec::new(),
                note: None,
                links: Vec::new(),
                muted: Default::default(),
                activity,
            },
        );
        self.join_room(&id, creator, true);
        for user in others {
            self.join_room(&id, user, false);
        }
        self.teams
            .get_mut(team)
            .unwrap()
            .channels
            .push(ChannelState {
                room: id.clone(),
                name: name.into(),
                private,
                general,
                deleted: false,
            });
        self.publish_events(&id, 0, true);
        Ok(id)
    }
}

fn valid_description(text: &str) -> Result<Option<String>> {
    let text = text.trim();
    if text.chars().count() > MAX_DESCRIPTION_CHARS || text.contains('\0') {
        return Err(error(codes::INVALID_REQUEST));
    }
    Ok((!text.is_empty()).then(|| text.to_owned()))
}

fn valid_name(name: &str) -> Result<&str> {
    clean_name(name).ok_or_else(|| error(codes::INVALID_REQUEST))
}

impl super::FakeV1Client {
    pub(super) fn teams_of(&self, token: &str) -> Result<Vec<Team>> {
        let state = self.0.lock().unwrap();
        let user = state.signed_in(token)?;
        let mut teams: Vec<&TeamState> = state
            .teams
            .values()
            .filter(|team| team.role(user).is_some())
            .collect();
        teams.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(teams
            .into_iter()
            .map(|team| state.team_view(team, user))
            .collect())
    }

    pub(super) fn new_team(&self, token: &str, request: CreateTeam) -> Result<TeamDetail> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        let name = valid_name(&request.name)?.to_owned();
        let description = valid_description(request.description.as_deref().unwrap_or_default())?;
        let id = state.next_id();
        state.teams.insert(
            id.clone(),
            TeamState {
                id: id.clone(),
                name,
                description,
                created_at: "2026-01-01T00:00:00Z".into(),
                members: vec![(user.clone(), TeamRole::Owner)],
                channels: Vec::new(),
            },
        );
        state.add_channel(&id, &user, GENERAL_CHANNEL, false, true, &[])?;
        state.push_team(&id, None);
        Ok(state.team_detail(&state.teams[&id], &user))
    }

    pub(super) fn team_of(&self, token: &str, id: &str) -> Result<TeamDetail> {
        let state = self.0.lock().unwrap();
        let user = state.signed_in(token)?;
        Ok(state.team_detail(state.team_for(id, user)?, user))
    }

    pub(super) fn change_team(
        &self,
        token: &str,
        id: &str,
        request: UpdateTeam,
    ) -> Result<TeamDetail> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        if request.name.is_none() && request.description.is_none() {
            return Err(error(codes::INVALID_REQUEST));
        }
        let name = request.name.as_deref().map(valid_name).transpose()?;
        let description = request
            .description
            .as_deref()
            .map(valid_description)
            .transpose()?;
        state.team_owned(id, &user)?;
        let team = state.teams.get_mut(id).unwrap();
        if let Some(name) = name {
            team.name = name.into();
        }
        if let Some(description) = description {
            team.description = description;
        }
        state.push_team(id, None);
        Ok(state.team_detail(&state.teams[id], &user))
    }

    pub(super) fn new_team_member(
        &self,
        token: &str,
        id: &str,
        request: AddTeamMember,
    ) -> Result<TeamMember> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        state.team_owned(id, &user)?;
        let member = state.user(&request.user_id)?.clone();
        if state.teams[id].role(&member.id).is_some() {
            return Err(error(codes::ALREADY_EXISTS));
        }
        state
            .teams
            .get_mut(id)
            .unwrap()
            .members
            .push((member.id.clone(), request.role));
        let rooms: Vec<String> = state.teams[id]
            .channels
            .iter()
            .filter(|channel| !channel.private && !channel.deleted)
            .map(|channel| channel.room.clone())
            .collect();
        for room in rooms {
            let after = state.rooms[&room].events.len();
            state.join_room(&room, &member.id, false);
            state.publish_events(&room, after, true);
        }
        state.push_team(id, None);
        Ok(TeamMember {
            user: member,
            role: request.role,
        })
    }

    pub(super) fn change_team_role(
        &self,
        token: &str,
        id: &str,
        user_id: &str,
        request: UpdateTeamMember,
    ) -> Result<TeamMember> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        let team = state.team_owned(id, &user)?;
        let current = team
            .role(user_id)
            .ok_or_else(|| error(codes::USER_NOT_FOUND))?;
        if current == TeamRole::Owner && request.role == TeamRole::Member && team.owners() < 2 {
            return Err(error(codes::LAST_OWNER));
        }
        let member = state.user(user_id)?.clone();
        if current != request.role {
            let team = state.teams.get_mut(id).unwrap();
            if let Some(entry) = team.members.iter_mut().find(|(id, _)| id == user_id) {
                entry.1 = request.role;
            }
            state.push_team(id, Some(&[user_id.to_owned()]));
        }
        Ok(TeamMember {
            user: member,
            role: request.role,
        })
    }

    pub(super) fn drop_team_member(&self, token: &str, id: &str, user_id: &str) -> Result<()> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        let team = state.team_for(id, &user)?;
        let user_id = if user_id == "me" { &user } else { user_id };
        if user_id != user && team.role(&user) != Some(TeamRole::Owner) {
            return Err(forbidden());
        }
        let target = team
            .role(user_id)
            .ok_or_else(|| error(codes::USER_NOT_FOUND))?;
        if target == TeamRole::Owner && team.owners() < 2 {
            return Err(error(codes::LAST_OWNER));
        }
        let rooms: Vec<String> = team
            .channels
            .iter()
            .filter(|channel| !channel.deleted)
            .map(|channel| channel.room.clone())
            .collect();
        state
            .teams
            .get_mut(id)
            .unwrap()
            .members
            .retain(|(member, _)| member != user_id);
        for room in rooms {
            state.leave_room(id, &room, user_id);
        }
        state.push_team(id, None);
        state.publish(
            user_id,
            FixturePush::Event(ServerEvent::TeamRemoved { team_id: id.into() }),
        );
        Ok(())
    }

    pub(super) fn channels_of(&self, token: &str, id: &str) -> Result<Vec<Channel>> {
        let state = self.0.lock().unwrap();
        let user = state.signed_in(token)?;
        let team = state.team_for(id, user)?;
        let mut channels: Vec<&ChannelState> = team
            .channels
            .iter()
            .filter(|channel| {
                !channel.deleted && state.rooms[&channel.room].members.contains_key(user)
            })
            .collect();
        channels.sort_by_key(|channel| (!channel.general, channel.name.to_lowercase()));
        Ok(channels.into_iter().map(|c| c.view(id)).collect())
    }

    pub(super) fn new_channel_in(
        &self,
        token: &str,
        id: &str,
        request: CreateChannel,
    ) -> Result<Channel> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        let name = valid_name(&request.name)?.to_owned();
        let team = state.team_for(id, &user)?;
        let chosen: BTreeSet<String> = request.member_ids.into_iter().collect();
        let others: Vec<String> = if request.private {
            if chosen.iter().any(|member| team.role(member).is_none()) {
                return Err(error(codes::INVALID_REQUEST));
            }
            chosen
                .into_iter()
                .filter(|member| *member != user)
                .collect()
        } else {
            team.members
                .iter()
                .map(|(member, _)| member.clone())
                .filter(|member| *member != user)
                .collect()
        };
        let room = state.add_channel(id, &user, &name, request.private, false, &others)?;
        let mut seen = others;
        seen.push(user);
        state.push_team(id, Some(&seen));
        Ok(state.teams[id].channel(&room).unwrap().view(id))
    }

    /// Find the team of channel `room` for a current member of it.
    fn channel_team(state: &Fixture, user: &str, room: &str) -> Result<String> {
        state
            .teams
            .values()
            .find(|team| {
                team.role(user).is_some()
                    && team.channel(room).is_some()
                    && state.rooms[room].members.contains_key(user)
            })
            .map(|team| team.id.clone())
            .ok_or_else(|| error(codes::CHANNEL_NOT_FOUND))
    }

    /// The team of the channel and whether the caller may rename or delete it.
    fn manage(state: &Fixture, user: &str, room: &str) -> Result<String> {
        let id = Self::channel_team(state, user, room)?;
        let team = &state.teams[&id];
        let channel = team.channel(room).unwrap();
        let owner = state.rooms[room].owner == user;
        let team_owner = team.role(user) == Some(TeamRole::Owner);
        if channel.general || !(owner || (team_owner && !channel.private)) {
            return Err(forbidden());
        }
        Ok(id)
    }

    pub(super) fn rename_channel(
        &self,
        token: &str,
        room: &str,
        request: UpdateChannel,
    ) -> Result<Channel> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        let name = valid_name(&request.name)?.to_owned();
        let team = Self::manage(&state, &user, room)?;
        if state.teams[&team]
            .channels
            .iter()
            .any(|c| !c.deleted && c.room != room && same_name(&c.name, &name))
        {
            return Err(error(codes::ALREADY_EXISTS));
        }
        let activity = state.tick();
        let channel = state
            .teams
            .get_mut(&team)
            .unwrap()
            .channels
            .iter_mut()
            .find(|c| c.room == room)
            .unwrap();
        channel.name = name.clone();
        let room_state = state.rooms.get_mut(room).unwrap();
        if room_state.title.as_deref() != Some(&name) {
            let after = room_state.events.len();
            room_state.title = Some(name.clone());
            room_state.add(activity, ConversationEvent::TitleUpdated { title: name });
            state.publish_events(room, after, true);
            let members: Vec<String> = state.rooms[room].members.keys().cloned().collect();
            state.push_team(&team, Some(&members));
        }
        Ok(state.teams[&team].channel(room).unwrap().view(&team))
    }

    pub(super) fn remove_channel(&self, token: &str, room: &str) -> Result<()> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        let team = Self::manage(&state, &user, room)?;
        let members: Vec<String> = state.rooms[room].members.keys().cloned().collect();
        state
            .teams
            .get_mut(&team)
            .unwrap()
            .channels
            .iter_mut()
            .find(|c| c.room == room)
            .unwrap()
            .deleted = true;
        state.rooms.get_mut(room).unwrap().members.clear();
        for member in &members {
            state.publish(
                member,
                FixturePush::Event(ServerEvent::ConversationRemoved {
                    conversation_id: room.into(),
                }),
            );
        }
        state.push_team(&team, Some(&members));
        Ok(())
    }

    pub(super) fn join_channel_members(
        &self,
        token: &str,
        room: &str,
        request: AddMembers,
    ) -> Result<()> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        let team = Self::channel_team(&state, &user, room)?;
        if !state.teams[&team].channel(room).unwrap().private || state.rooms[room].owner != user {
            return Err(forbidden());
        }
        let ids: BTreeSet<String> = request.user_ids.into_iter().collect();
        if ids
            .iter()
            .any(|member| state.teams[&team].role(member).is_none())
        {
            return Err(error(codes::INVALID_REQUEST));
        }
        let after = state.rooms[room].events.len();
        let mut joined = Vec::new();
        for member in ids {
            if !state.rooms[room].members.contains_key(&member) {
                state.join_room(room, &member, false);
                joined.push(member);
            }
        }
        if !joined.is_empty() {
            state.publish_events(room, after, true);
            state.push_team(&team, Some(&joined));
        }
        Ok(())
    }

    pub(super) fn leave_channel_member(
        &self,
        token: &str,
        room: &str,
        user_id: &str,
    ) -> Result<()> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        let team = Self::channel_team(&state, &user, room)?;
        let user_id = if user_id == "me" { &user } else { user_id };
        if !state.teams[&team].channel(room).unwrap().private {
            return Err(forbidden());
        }
        if user_id != user && state.rooms[room].owner != user {
            return Err(forbidden());
        }
        if state.rooms[room].members.contains_key(user_id) {
            state.leave_room(&team, room, user_id);
            state.push_team(&team, Some(&[user_id.to_owned()]));
        }
        Ok(())
    }
}

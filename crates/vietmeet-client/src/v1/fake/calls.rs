use std::time::Duration;

use vietmeet_core::v1::*;

use super::{FakeV1Client, Fixture, FixturePush};
use crate::{Result, http::error};

pub(super) struct FixtureCall {
    call: Call,
    conversation_id: Option<String>,
}

fn user_ref(state: &Fixture, id: &str) -> Result<UserRef> {
    let user = state.user(id)?;
    Ok(UserRef {
        id: user.id.clone(),
        display_name: user.display_name.clone(),
    })
}

impl Fixture {
    fn call_time(&mut self) -> String {
        super::meetings::format_time(1_800_000_000 + self.tick() as i64)
    }

    fn call_missed(&mut self, call: &Call, conversation_id: Option<String>) {
        for party in &call.parties {
            let user = &party.user.id;
            if party.outcome != Some(CallOutcome::Missed)
                || self.activity.iter().any(|(owner, item)| {
                    owner == user
                        && item.kind == ActivityKind::MissedCall
                        && item.call_id.as_ref() == Some(&call.id)
                })
            {
                continue;
            }
            let item = ActivityItem {
                id: self.next_id(),
                kind: ActivityKind::MissedCall,
                actor: call.caller.clone(),
                conversation_id: conversation_id.clone(),
                message_id: None,
                file_id: None,
                call_id: Some(call.id.clone()),
                meeting_code: Some(call.meeting_code.clone()),
                emoji: None,
                preview: String::new(),
                read: false,
                created_at: self.call_time(),
            };
            self.activity.push((user.clone(), item.clone()));
            self.publish(
                user,
                FixturePush::Event(ServerEvent::ActivityCreated {
                    item: Box::new(item),
                }),
            );
        }
    }

    fn call_for(&self, user: &str, id: &str) -> Result<&FixtureCall> {
        self.calls
            .get(id)
            .filter(|entry| {
                entry.call.caller.id == user || entry.call.parties.iter().any(|p| p.user.id == user)
            })
            .ok_or_else(|| error(codes::CALL_NOT_FOUND))
    }

    fn update_call(&mut self, id: &str, action: CallAction<'_>) -> Result<()> {
        let at = self.call_time();
        let entry = self
            .calls
            .get_mut(id)
            .ok_or_else(|| error(codes::CALL_NOT_FOUND))?;
        let changed = entry.call.apply(action, &at).map_err(error)?;
        if changed {
            let call = entry.call.clone();
            let conversation = entry.conversation_id.clone();
            self.call_missed(&call, conversation);
            let event = FixturePush::Event(ServerEvent::CallUpdated { call: call.clone() });
            self.publish(&call.caller.id, event.clone());
            for party in &call.parties {
                self.publish(&party.user.id, event.clone());
            }
        }
        Ok(())
    }
}

impl FakeV1Client {
    pub(super) fn call_place(&self, token: &str, request: PlaceCall) -> Result<Call> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        let mut targets = match (&request.user_ids, &request.conversation_id) {
            (Some(ids), None)
                if (1..=CALL_PARTY_LIMIT).contains(&ids.len()) && !ids.contains(&user) =>
            {
                ids.clone()
            }
            (None, Some(id)) => {
                let room = state
                    .rooms
                    .get(id)
                    .filter(|r| r.members.contains_key(&user))
                    .ok_or_else(|| error(codes::CONVERSATION_NOT_FOUND))?;
                if !matches!(
                    room.kind,
                    ConversationKind::Direct | ConversationKind::Group
                ) {
                    return Err(error(codes::INVALID_REQUEST));
                }
                room.members
                    .keys()
                    .filter(|&id| id != &user)
                    .cloned()
                    .collect()
            }
            _ => return Err(error(codes::INVALID_REQUEST)),
        };
        targets.sort();
        targets.dedup();
        if !(1..=CALL_PARTY_LIMIT).contains(&targets.len()) {
            return Err(error(codes::INVALID_REQUEST));
        }

        let mut parties = Vec::new();
        for id in targets {
            let connected = state
                .channels
                .get(&id)
                .is_some_and(|channel| channel.receiver_count() > 0);
            parties.push(CallParty {
                user: user_ref(&state, &id)?,
                outcome: (!connected).then_some(CallOutcome::Missed),
                left_at: None,
            });
        }
        let id = state.next_id();
        let at = state.call_time();
        let mut call = Call {
            meeting_code: id.replace('-', ""),
            id: id.clone(),
            caller: user_ref(&state, &user)?,
            parties,
            video: request.video,
            state: CallState::Ringing,
            end_reason: None,
            started_at: at.clone(),
            answered_at: None,
            ended_at: None,
        };
        let ringing = call.has_pending_callees();
        if !ringing {
            call.close(CallEndReason::Unavailable, &at);
        }
        state.calls.insert(
            id.clone(),
            FixtureCall {
                call: call.clone(),
                conversation_id: request.conversation_id.clone(),
            },
        );
        state.call_missed(&call, request.conversation_id);
        if !ringing {
            state.publish(&user, FixturePush::Event(ServerEvent::CallUpdated { call }));
            return Err(error(codes::UNAVAILABLE));
        }
        for party in call.parties.iter().filter(|p| p.outcome.is_none()) {
            state.publish(
                &party.user.id,
                FixturePush::Event(ServerEvent::CallRinging { call: call.clone() }),
            );
        }
        let fixture = std::sync::Arc::downgrade(&self.0);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(CALL_RING_SECONDS)).await;
            if let Some(fixture) = fixture.upgrade() {
                let _ = fixture
                    .lock()
                    .unwrap()
                    .update_call(&id, CallAction::Timeout);
            }
        });
        Ok(call)
    }

    pub(super) fn call_accept(&self, token: &str, id: &str) -> Result<Joined> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        let code = state.call_for(&user, id)?.call.meeting_code.clone();
        state.update_call(id, CallAction::Accept(&user))?;
        Ok(Joined {
            participant_id: format!("{id}:{user}"),
            livekit_url: "ws://localhost:17880".into(),
            livekit_token: format!("fixture-call-{code}-{user}"),
        })
    }

    pub(super) fn call_finish(&self, token: &str, id: &str, decline: bool) -> Result<()> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        state.call_for(&user, id)?;
        let action = if decline {
            CallAction::Decline(&user)
        } else {
            CallAction::End(&user)
        };
        state.update_call(id, action)
    }

    pub(super) fn call_history(&self, token: &str, query: CallHistoryQuery) -> Result<Vec<Call>> {
        let state = self.0.lock().unwrap();
        let user = state.signed_in(token)?;
        let before = query
            .before
            .as_deref()
            .map(|id| state.call_for(user, id))
            .transpose()?;
        let mut calls: Vec<_> = state
            .calls
            .values()
            .filter(|entry| {
                state.call_for(user, &entry.call.id).is_ok()
                    && before.is_none_or(|older| entry.call.id < older.call.id)
            })
            .map(|entry| entry.call.clone())
            .collect();
        calls.sort_by(|a, b| b.id.cmp(&a.id));
        calls.truncate(query.limit.unwrap_or(50).min(200) as usize);
        Ok(calls)
    }

    pub(super) fn speed_list(&self, token: &str) -> Result<Vec<UserRef>> {
        let state = self.0.lock().unwrap();
        let user = state.signed_in(token)?;
        state
            .speed_dial
            .get(user)
            .into_iter()
            .flatten()
            .map(|id| user_ref(&state, id))
            .collect()
    }

    pub(super) fn speed_set(&self, token: &str, target: &str, add: bool) -> Result<()> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        if add {
            if user == target {
                return Err(error(codes::INVALID_REQUEST));
            }
            state.user(target)?;
        }
        let list = state.speed_dial.entry(user).or_default();
        if add && !list.iter().any(|id| id == target) {
            if list.len() >= SPEED_DIAL_LIMIT {
                return Err(error(codes::LIMIT_REACHED));
            }
            list.push(target.to_owned());
        }
        if !add {
            list.retain(|id| id != target);
        }
        Ok(())
    }
}

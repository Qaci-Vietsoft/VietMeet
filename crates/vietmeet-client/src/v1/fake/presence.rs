//! M15 fixture: presence, status message and mute, with the same rules as the API.
use std::collections::{HashMap, HashSet};

use chrono::DateTime;
use vietmeet_core::v1::*;

use super::{FakeV1Client, Fixture, FixturePush};
use crate::{Result, http::error};

#[derive(Default)]
pub(super) struct Manual {
    status: Option<PresenceStatus>,
    message: Option<String>,
    /// Seconds since the Unix epoch.
    expires_at: Option<i64>,
    idle: bool,
}

fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() as i64)
}

impl Fixture {
    /// The effective presence of `user`. The fixture has no grace period: no open socket is offline.
    fn effective(&self, user: &str) -> Presence {
        let manual = self.presence.get(user);
        let connected = self
            .channels
            .get(user)
            .is_some_and(|channel| channel.receiver_count() > 0);
        let live_message = manual
            .filter(|m| m.expires_at.is_none_or(|at| at > now()))
            .and_then(|m| m.message.clone());
        let status = if !connected {
            PresenceStatus::Offline
        } else if let Some(status) = manual.and_then(|m| m.status) {
            status
        } else if self
            .meetings
            .values()
            .any(|meeting| meeting.is_admitted(user))
        {
            PresenceStatus::Busy
        } else if manual.is_some_and(|m| m.idle) {
            PresenceStatus::Away
        } else {
            PresenceStatus::Available
        };
        Presence {
            status,
            message_expires_at: live_message.as_ref().and_then(|_| {
                manual
                    .and_then(|m| m.expires_at)
                    .and_then(|at| DateTime::from_timestamp(at, 0))
                    .map(|time| time.format("%Y-%m-%dT%H:%M:%SZ").to_string())
            }),
            message: live_message,
        }
    }

    fn publish_presence(&self, user: &str) {
        let presence = self.effective(user);
        for viewer in self.users.keys() {
            self.publish(
                viewer,
                FixturePush::Event(ServerEvent::PresenceChanged {
                    user_id: user.to_owned(),
                    presence: presence.clone(),
                }),
            );
        }
    }
}

impl FakeV1Client {
    pub(super) fn put_presence(&self, token: &str, request: SetPresence) -> Result<Presence> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        let message = request
            .cleaned()
            .ok_or_else(|| error(codes::INVALID_REQUEST))?
            .map(str::to_owned);
        let expires_at = request
            .message_expires_at
            .as_deref()
            .map(|text| {
                DateTime::parse_from_rfc3339(text)
                    .ok()
                    .map(|time| time.timestamp())
                    .filter(|&at| at > now())
                    .ok_or_else(|| error(codes::INVALID_REQUEST))
            })
            .transpose()?;
        let manual = state.presence.entry(user.clone()).or_default();
        manual.status = request.status;
        manual.message = message;
        manual.expires_at = expires_at;
        state.publish_presence(&user);
        // The caller is online by definition.
        let mut own = state.effective(&user);
        if own.status == PresenceStatus::Offline {
            own.status = request.status.unwrap_or(PresenceStatus::Available);
        }
        Ok(own)
    }

    /// Joining or leaving a meeting changes what others see (the fixture has no background job).
    pub(super) fn refresh_presence(&self, token: &str) {
        let state = self.0.lock().unwrap();
        if let Ok(user) = state.signed_in(token) {
            state.publish_presence(user);
        }
    }

    pub(super) fn put_idle(&self, token: &str, idle: bool) -> Result<()> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        state.presence.entry(user.clone()).or_default().idle = idle;
        state.publish_presence(&user);
        Ok(())
    }

    pub(super) fn presence_of(
        &self,
        token: &str,
        user_ids: &[String],
    ) -> Result<HashMap<String, Presence>> {
        let state = self.0.lock().unwrap();
        state.signed_in(token)?;
        let wanted: HashSet<_> = user_ids.iter().collect();
        if wanted.len() > MAX_PRESENCE_IDS {
            return Err(error(codes::INVALID_REQUEST));
        }
        Ok(wanted
            .into_iter()
            .filter(|id| state.users.contains_key(*id))
            .map(|id| (id.clone(), state.effective(id)))
            .collect())
    }

    pub(super) fn put_muted(
        &self,
        token: &str,
        conversation: &str,
        muted: bool,
    ) -> Result<ConversationSummary> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        let room = state.room_mut(&user, conversation)?;
        if muted {
            room.muted.insert(user.clone());
        } else {
            room.muted.remove(&user);
        }
        let summary = room.summary(&user);
        state.publish(
            &user,
            FixturePush::Event(ServerEvent::ConversationUpserted {
                conversation: summary.clone(),
            }),
        );
        Ok(summary)
    }
}

use serde::{Deserialize, Serialize};

use super::{UserRef, codes};

pub const CALL_RING_SECONDS: u64 = 45;
pub const SPEED_DIAL_LIMIT: usize = 50;
pub const CALL_PARTY_LIMIT: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaceCall {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_ids: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation_id: Option<String>,
    pub video: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallHistoryQuery {
    /// Return calls older than this call ID.
    pub before: Option<String>,
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CallState {
    Ringing,
    Active,
    Ended,
}

impl CallState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ringing => "ringing",
            Self::Active => "active",
            Self::Ended => "ended",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CallEndReason {
    Completed,
    Cancelled,
    Declined,
    Missed,
    Unavailable,
}

impl CallEndReason {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Completed => "completed",
            Self::Cancelled => "cancelled",
            Self::Declined => "declined",
            Self::Missed => "missed",
            Self::Unavailable => "unavailable",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CallOutcome {
    Answered,
    Declined,
    Missed,
}

impl CallOutcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Answered => "answered",
            Self::Declined => "declined",
            Self::Missed => "missed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallParty {
    pub user: UserRef,
    pub outcome: Option<CallOutcome>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub left_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Call {
    pub id: String,
    pub meeting_code: String,
    pub caller: UserRef,
    pub parties: Vec<CallParty>,
    pub video: bool,
    pub state: CallState,
    pub end_reason: Option<CallEndReason>,
    pub started_at: String,
    pub answered_at: Option<String>,
    pub ended_at: Option<String>,
}

#[derive(Clone, Copy)]
pub enum CallAction<'a> {
    Accept(&'a str),
    Decline(&'a str),
    End(&'a str),
    Timeout,
}

impl Call {
    pub fn has_pending_callees(&self) -> bool {
        self.parties.iter().any(|party| party.outcome.is_none())
    }

    pub fn close(&mut self, reason: CallEndReason, at: &str) {
        self.state = CallState::Ended;
        self.end_reason = Some(reason);
        self.ended_at = Some(at.to_owned());
    }

    /// Apply a call action after the caller of this method has checked access and the deadline.
    /// The return value tells storage and realtime whether the public state changed.
    pub fn apply(&mut self, action: CallAction<'_>, at: &str) -> Result<bool, &'static str> {
        if self.state == CallState::Ended {
            return match action {
                CallAction::End(_) | CallAction::Timeout => Ok(false),
                CallAction::Decline(user)
                    if self
                        .parties
                        .iter()
                        .any(|p| p.user.id == user && p.outcome == Some(CallOutcome::Declined)) =>
                {
                    Ok(false)
                }
                _ => Err(codes::CALL_ENDED),
            };
        }
        match action {
            CallAction::Accept(user) if self.caller.id == user => {
                if self.state != CallState::Active {
                    return Err(codes::CALL_NOT_ANSWERED);
                }
                return Ok(false);
            }
            CallAction::Accept(user) => {
                let party = self
                    .parties
                    .iter_mut()
                    .find(|p| p.user.id == user)
                    .ok_or(codes::FORBIDDEN)?;
                match party.outcome {
                    Some(CallOutcome::Answered) if party.left_at.is_none() => return Ok(false),
                    Some(_) => return Err(codes::CALL_ENDED),
                    None => party.outcome = Some(CallOutcome::Answered),
                }
                self.state = CallState::Active;
                self.answered_at.get_or_insert_with(|| at.to_owned());
            }
            CallAction::Decline(user) => {
                let party = self
                    .parties
                    .iter_mut()
                    .find(|p| p.user.id == user)
                    .ok_or(codes::FORBIDDEN)?;
                match party.outcome {
                    Some(CallOutcome::Declined) => return Ok(false),
                    Some(_) => return Err(codes::CALL_ENDED),
                    None => party.outcome = Some(CallOutcome::Declined),
                }
                self.finish_if_empty(CallEndReason::Declined, at);
            }
            CallAction::End(user) if self.caller.id == user => {
                let reason = if self.state == CallState::Ringing {
                    CallEndReason::Cancelled
                } else {
                    CallEndReason::Completed
                };
                self.close(reason, at);
            }
            CallAction::End(user) => {
                let party = self
                    .parties
                    .iter_mut()
                    .find(|p| p.user.id == user)
                    .ok_or(codes::FORBIDDEN)?;
                if party.outcome != Some(CallOutcome::Answered) {
                    return Err(codes::FORBIDDEN);
                }
                if party.left_at.is_some() {
                    return Ok(false);
                }
                party.left_at = Some(at.to_owned());
                self.finish_if_empty(CallEndReason::Completed, at);
            }
            CallAction::Timeout => {
                if !self.has_pending_callees() {
                    return Ok(false);
                }
                for party in &mut self.parties {
                    if party.outcome.is_none() {
                        party.outcome = Some(CallOutcome::Missed);
                    }
                }
                self.finish_if_empty(CallEndReason::Missed, at);
            }
        }
        Ok(true)
    }

    fn finish_if_empty(&mut self, reason: CallEndReason, at: &str) {
        let remaining = self.parties.iter().any(|party| {
            party.outcome.is_none()
                || (party.outcome == Some(CallOutcome::Answered) && party.left_at.is_none())
        });
        if !remaining {
            let reason = if self.state == CallState::Active {
                CallEndReason::Completed
            } else {
                reason
            };
            self.close(reason, at);
        }
    }
}

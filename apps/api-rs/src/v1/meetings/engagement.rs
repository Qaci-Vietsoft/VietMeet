use std::{
    collections::{HashMap, VecDeque},
    time::{Duration, Instant},
};

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use sqlx::PgConnection;
use uuid::Uuid;
use vietmeet_core::v1::*;

use super::{
    App, Auth, Body, Error, FORBIDDEN, MEETING_CANCELLED, Meeting, Outbox, PARTICIPANT_NOT_FOUND,
    begin_write, lock, manager_of, participant, present,
};

async fn admitted_id(db: &mut PgConnection, code: &str, user: Uuid) -> Result<String, Error> {
    sqlx::query_scalar(
        "SELECT id FROM participants WHERE room_code = $1 AND user_id = $2 AND state = 'admitted'",
    )
    .bind(code)
    .bind(user)
    .fetch_optional(db)
    .await?
    .ok_or(FORBIDDEN)
}

async fn change_hand(
    db: &mut PgConnection,
    meeting: &Meeting,
    id: &str,
    raised: bool,
) -> Result<(Participant, Outbox), Error> {
    let effect = sqlx::query(
        "UPDATE participants SET hand_raised_at =
              CASE WHEN $3 THEN clock_timestamp() ELSE NULL END
         WHERE room_code = $1 AND id = $2 AND state = 'admitted'
           AND (hand_raised_at IS NOT NULL) <> $3",
    )
    .bind(&meeting.code)
    .bind(id)
    .bind(raised)
    .execute(&mut *db)
    .await?;
    let person = participant(db, &meeting.code, id).await?;
    if person.state != ParticipantState::Admitted {
        return Err(PARTICIPANT_NOT_FOUND);
    }
    let mut out = Outbox::default();
    if effect.rows_affected() != 0 {
        out.to(
            &present(db, meeting).await?,
            &ServerEvent::ParticipantChanged {
                code: meeting.code.clone(),
                participant: person.clone(),
            },
        );
    }
    Ok((person, out))
}

pub(in crate::v1) async fn set_hand(
    State(app): State<App>,
    auth: Auth,
    Path(code): Path<String>,
    Body(body): Body<SetHand>,
) -> Result<Json<Participant>, Error> {
    let (_write, mut tx) = begin_write(&app, &auth).await?;
    let meeting = lock(&mut tx, auth.org_id, &code).await?;
    if meeting.cancelled {
        return Err(MEETING_CANCELLED);
    }
    let id = admitted_id(&mut tx, &code, auth.user_id).await?;
    let (person, out) = change_hand(&mut tx, &meeting, &id, body.raised).await?;
    tx.commit().await?;
    out.send(&app);
    Ok(Json(person))
}

pub(in crate::v1) async fn lower_hand(
    State(app): State<App>,
    auth: Auth,
    Path((code, id)): Path<(String, String)>,
) -> Result<Json<Participant>, Error> {
    let (_write, mut tx) = begin_write(&app, &auth).await?;
    let meeting = lock(&mut tx, auth.org_id, &code).await?;
    if meeting.cancelled {
        return Err(MEETING_CANCELLED);
    }
    manager_of(&mut tx, &meeting, auth.user_id).await?;
    let (person, out) = change_hand(&mut tx, &meeting, &id, false).await?;
    tx.commit().await?;
    out.send(&app);
    Ok(Json(person))
}

pub(in crate::v1) async fn react(
    State(app): State<App>,
    auth: Auth,
    Path(code): Path<String>,
    Body(body): Body<SendMeetingReaction>,
) -> Result<StatusCode, Error> {
    if !MEETING_REACTION_EMOJI.contains(&body.emoji.as_str()) {
        return Err(Error::INVALID_REQUEST);
    }
    let (_write, mut tx) = begin_write(&app, &auth).await?;
    let meeting = lock(&mut tx, auth.org_id, &code).await?;
    if meeting.cancelled {
        return Err(MEETING_CANCELLED);
    }
    let id = admitted_id(&mut tx, &code, auth.user_id).await?;
    let audience = present(&mut tx, &meeting).await?;
    tx.commit().await?;
    if !app.meeting_reactions.lock().unwrap().allow(id.clone()) {
        return Err(crate::v1::RATE_LIMITED);
    }
    let mut out = Outbox::default();
    out.to(
        &audience,
        &ServerEvent::MeetingReaction {
            code,
            participant_id: id,
            emoji: body.emoji,
        },
    );
    out.send(&app);
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Default)]
pub(crate) struct ReactionLimit {
    recent: HashMap<String, VecDeque<Instant>>,
    last_cleanup: Option<Instant>,
}

impl ReactionLimit {
    fn allow(&mut self, participant: String) -> bool {
        let now = Instant::now();
        let window = Duration::from_secs(1);
        if self
            .last_cleanup
            .is_none_or(|last| now.duration_since(last) >= window)
        {
            self.recent.retain(|_, times| {
                times
                    .back()
                    .is_some_and(|time| now.duration_since(*time) < window)
            });
            self.last_cleanup = Some(now);
        }
        let times = self.recent.entry(participant).or_default();
        while times
            .front()
            .is_some_and(|time| now.duration_since(*time) >= window)
        {
            times.pop_front();
        }
        if times.len() >= MEETING_REACTIONS_PER_SECOND {
            return false;
        }
        times.push_back(now);
        true
    }
}

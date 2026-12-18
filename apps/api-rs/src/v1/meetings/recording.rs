use axum::{
    extract::{Path, State},
    http::StatusCode,
};
use sqlx::PgConnection;
use uuid::Uuid;
use vietmeet_core::v1::{ServerEvent, SetRecording, codes};

use super::{
    App, Auth, Body, Error, FORBIDDEN, MEETING_CANCELLED, Outbox, begin_write, lock, present,
    role_of,
};

pub(in crate::v1) async fn set(
    State(app): State<App>,
    auth: Auth,
    Path(code): Path<String>,
    Body(SetRecording { active }): Body<SetRecording>,
) -> Result<StatusCode, Error> {
    let (_write, mut db) = begin_write(&app, &auth).await?;
    let meeting = lock(&mut db, auth.org_id, &code).await?;
    if meeting.cancelled {
        return Err(MEETING_CANCELLED);
    }
    let mut out = Outbox::default();
    if active {
        let eligible: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM participants
                WHERE room_code = $1 AND user_id = $2 AND state = 'admitted')",
        )
        .bind(&code)
        .bind(auth.user_id)
        .fetch_one(&mut *db)
        .await?;
        if !eligible
            || !role_of(&mut db, &meeting, auth.user_id)
                .await?
                .is_some_and(|role| role.can_record())
        {
            return Err(FORBIDDEN);
        }
        let allowed: bool = sqlx::query_scalar(
            "SELECT coalesce(policies->'recording_allowed', 'true'::jsonb) = 'true'::jsonb
             FROM orgs WHERE id = $1",
        )
        .bind(auth.org_id)
        .fetch_one(&mut *db)
        .await?;
        if !allowed {
            return Err(Error(StatusCode::FORBIDDEN, codes::RECORDING_DISABLED));
        }
        let changed = sqlx::query(
            "UPDATE meetings SET recording_by = $2, recording_since = clock_timestamp()
             WHERE id = $1 AND recording_by IS NULL",
        )
        .bind(meeting.id)
        .bind(auth.user_id)
        .execute(&mut *db)
        .await?;
        if changed.rows_affected() > 0 {
            audit(
                &mut db,
                meeting.id,
                auth.user_id,
                Some(auth.user_id),
                true,
                "start",
            )
            .await?;
            out.to(
                &present(&mut db, &meeting).await?,
                &ServerEvent::RecordingChanged {
                    code,
                    by: Some(vietmeet_core::v1::UserRef {
                        id: auth.user.id,
                        display_name: auth.user.display_name,
                    }),
                },
            );
        } else if meeting.recording_by != Some(auth.user_id) {
            return Err(Error(StatusCode::CONFLICT, codes::RECORDING_ACTIVE));
        }
    } else {
        if meeting.recording_by.is_some_and(|id| id != auth.user_id) {
            return Err(FORBIDDEN);
        }
        clear(
            &mut db,
            &meeting,
            &mut out,
            Some(auth.user_id),
            Some(auth.user_id),
            "stop",
        )
        .await?;
    }
    db.commit().await?;
    out.send(&app);
    Ok(StatusCode::NO_CONTENT)
}

async fn audit(
    db: &mut PgConnection,
    meeting: Uuid,
    recorder: Uuid,
    actor: Option<Uuid>,
    active: bool,
    reason: &str,
) -> Result<(), Error> {
    sqlx::query(
        "INSERT INTO recording_audit (meeting_id, recorder_id, actor_id, active, reason)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(meeting)
    .bind(recorder)
    .bind(actor)
    .bind(active)
    .bind(reason)
    .execute(db)
    .await?;
    Ok(())
}

/// Callers hold the meeting row lock and commit before publishing.
pub(super) async fn clear(
    db: &mut PgConnection,
    meeting: &super::Meeting,
    out: &mut Outbox,
    only_recorder: Option<Uuid>,
    actor: Option<Uuid>,
    reason: &str,
) -> Result<(), Error> {
    let Some(recorder) = meeting.recording_by else {
        return Ok(());
    };
    if only_recorder.is_some_and(|id| id != recorder) {
        return Ok(());
    }
    sqlx::query("UPDATE meetings SET recording_by = NULL, recording_since = NULL WHERE id = $1")
        .bind(meeting.id)
        .execute(&mut *db)
        .await?;
    audit(db, meeting.id, recorder, actor, false, reason).await?;
    out.to(
        &present(db, meeting).await?,
        &ServerEvent::RecordingChanged {
            code: meeting.code.clone(),
            by: None,
        },
    );
    Ok(())
}

pub(super) async fn disconnected(
    db: &mut PgConnection,
    out: &mut Outbox,
    code: &str,
    device: &str,
    sid: &str,
    left_at: i64,
) -> Result<(), Error> {
    let org: Option<Uuid> = sqlx::query_scalar(
        "SELECT m.org_id FROM meetings m JOIN attendance a ON a.meeting_id = m.id
         WHERE m.code = $1 AND a.device_identity = $2 AND a.connection_sid = $3
           AND m.recording_by = a.user_id
           AND date_trunc('second', m.recording_since) <= to_timestamp($4::bigint)",
    )
    .bind(code)
    .bind(device)
    .bind(sid)
    .bind(left_at)
    .fetch_optional(&mut *db)
    .await?;
    if let Some(org) = org {
        let meeting = lock(db, org, code).await?;
        clear(db, &meeting, out, meeting.recording_by, None, "disconnect").await?;
    }
    Ok(())
}

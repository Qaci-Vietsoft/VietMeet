//! M4: search (design.md §3.5).
use axum::{Json, extract::State};
use serde::Deserialize;
use sqlx::types::Json as SqlJson;
use uuid::Uuid;
use vietmeet_core::v1::*;

use super::{
    CONVERSATION_NOT_FOUND, Params,
    chat::{access, load_message, summary},
    identity::Auth,
    limit, parse_id,
};
use crate::{App, Error};

const MAX_QUERY_CHARS: usize = 200;
const DEFAULT_LIMIT: u32 = 20;

#[derive(Deserialize)]
pub(super) struct Query {
    q: Option<String>,
    kind: Option<SearchKind>,
    conversation_id: Option<String>,
    limit: Option<u32>,
    before: Option<u64>,
}

/// `$1` is the raw query. Folded the same way as the indexed expressions, then escaped for LIKE.
const FOLD: &str = "lower(vm_unaccent($1))";
const PATTERN: &str = "'%' || replace(replace(replace(lower(vm_unaccent($1)), '\\', '\\\\'), '%', '\\%'), '_', '\\_') || '%'";

pub(super) async fn search(
    State(app): State<App>,
    auth: Auth,
    Params(query): Params<Query>,
) -> Result<Json<SearchResults>, Error> {
    let q = query.q.unwrap_or_default();
    let q = q.trim();
    if q.contains('\0')
        || q.chars().count() < MIN_SEARCH_CHARS
        || q.chars().count() > MAX_QUERY_CHARS
    {
        return Err(Error::INVALID_REQUEST);
    }
    let conversation = query
        .conversation_id
        .as_deref()
        .map(|id| parse_id(id, CONVERSATION_NOT_FOUND))
        .transpose()?;
    let kind = query.kind;
    let wants = |k: SearchKind| kind.is_none() || kind == Some(k);
    let limit = limit(Some(query.limit.unwrap_or(DEFAULT_LIMIT)));
    let skip = i64::try_from(query.before.unwrap_or(0)).unwrap_or(i64::MAX);

    let mut tx = app.pool.begin().await?;
    if let Some(id) = conversation {
        access(&mut tx, &auth, id, false).await?;
    }
    let mut results = SearchResults::default();

    if wants(SearchKind::Messages) {
        let sql = format!(
            "SELECT m.conversation_id, m.id FROM chat.messages m
             JOIN conversation_members cm ON cm.conversation_id = m.conversation_id
                 AND cm.user_id = $2 AND cm.left_at IS NULL
             WHERE m.deleted_at IS NULL AND ($3::uuid IS NULL OR m.conversation_id = $3)
               AND lower(vm_unaccent(m.body)) LIKE {PATTERN}
             ORDER BY word_similarity({FOLD}, lower(vm_unaccent(m.body))) DESC,
                      m.created_at DESC, m.id DESC
             LIMIT $4 OFFSET $5"
        );
        let hits: Vec<(Uuid, Uuid)> = sqlx::query_as(&sql)
            .bind(q)
            .bind(auth.user_id)
            .bind(conversation)
            .bind(limit)
            .bind(skip)
            .fetch_all(&mut *tx)
            .await?;
        for (conversation_id, message_id) in hits {
            results.messages.push(SearchHit {
                message: load_message(&mut tx, auth.user_id, conversation_id, message_id).await?,
                conversation: summary(&mut tx, conversation_id, auth.user_id).await?,
            });
        }
    }

    if wants(SearchKind::People) {
        let sql = format!(
            "SELECT to_jsonb(u) FROM users u
             WHERE u.org_id = $2 AND u.deleted_at IS NULL
               AND ($3::uuid IS NULL OR EXISTS (
                    SELECT 1 FROM conversation_members cm
                    WHERE cm.conversation_id = $3 AND cm.user_id = u.id AND cm.left_at IS NULL))
               AND (lower(vm_unaccent(u.display_name)) LIKE {PATTERN}
                    OR lower(vm_unaccent(u.email)) LIKE {PATTERN})
             ORDER BY word_similarity({FOLD}, lower(vm_unaccent(u.display_name))) DESC,
                      lower(u.display_name), u.id
             LIMIT $4 OFFSET $5"
        );
        let rows = sqlx::query_scalar::<_, SqlJson<User>>(&sql)
            .bind(q)
            .bind(auth.org_id)
            .bind(conversation)
            .bind(limit)
            .bind(skip)
            .fetch_all(&mut *tx)
            .await?;
        results.people = rows.into_iter().map(|row| row.0).collect();
    }
    if wants(SearchKind::Files) {
        use super::files::{CURRENT_FILES, SUMMARY};
        let sql = format!(
            "SELECT {SUMMARY} {CURRENT_FILES}
             JOIN conversation_members cm ON cm.conversation_id = f.conversation_id
                 AND cm.user_id = $2 AND cm.left_at IS NULL
             WHERE ($3::uuid IS NULL OR f.conversation_id = $3)
               AND lower(vm_unaccent(f.name)) LIKE {PATTERN}
             ORDER BY word_similarity({FOLD}, lower(vm_unaccent(f.name))) DESC,
                      v.ready_at DESC, f.id DESC
             LIMIT $4 OFFSET $5"
        );
        let rows = sqlx::query_scalar::<_, SqlJson<FileSummary>>(&sql)
            .bind(q)
            .bind(auth.user_id)
            .bind(conversation)
            .bind(limit)
            .bind(skip)
            .fetch_all(&mut *tx)
            .await?;
        results.files = rows.into_iter().map(|row| row.0).collect();
    }
    Ok(Json(results))
}

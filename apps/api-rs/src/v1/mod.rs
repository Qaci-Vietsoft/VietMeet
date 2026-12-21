mod activity;
mod admin;
mod chat;
mod edit;
mod feco;
mod files;
mod gate;
mod identity;
mod meetings;
mod notifications;
mod oidc;
mod posts;
mod presence;
mod rich;
mod search;
mod socket;
mod teams;

use axum::{
    Json, Router,
    extract::{FromRequest, FromRequestParts, Request, rejection::QueryRejection},
    http::{StatusCode, request::Parts},
    routing::{delete, get, patch, post, put},
};
use serde::de::DeserializeOwned;
use uuid::Uuid;
use vietmeet_core::v1::codes;

use crate::{App, Error};

const INVALID_TOKEN: Error = Error(StatusCode::UNAUTHORIZED, codes::INVALID_TOKEN);
const USER_NOT_FOUND: Error = Error(StatusCode::NOT_FOUND, codes::USER_NOT_FOUND);
const CONVERSATION_NOT_FOUND: Error = Error(StatusCode::NOT_FOUND, codes::CONVERSATION_NOT_FOUND);
const MESSAGE_NOT_FOUND: Error = Error(StatusCode::NOT_FOUND, codes::MESSAGE_NOT_FOUND);
const TEAM_NOT_FOUND: Error = Error(StatusCode::NOT_FOUND, codes::TEAM_NOT_FOUND);
const CHANNEL_NOT_FOUND: Error = Error(StatusCode::NOT_FOUND, codes::CHANNEL_NOT_FOUND);
const ALREADY_EXISTS: Error = Error(StatusCode::CONFLICT, codes::ALREADY_EXISTS);
const LAST_OWNER: Error = Error(StatusCode::CONFLICT, codes::LAST_OWNER);
const REPLIES_LOCKED: Error = Error(StatusCode::FORBIDDEN, codes::REPLIES_LOCKED);
const FORBIDDEN: Error = Error(StatusCode::FORBIDDEN, codes::FORBIDDEN);
const VERSION_CONFLICT: Error = Error(StatusCode::CONFLICT, codes::VERSION_CONFLICT);
const RATE_LIMITED: Error = Error(StatusCode::TOO_MANY_REQUESTS, codes::RATE_LIMITED);
const LIMIT_REACHED: Error = Error(StatusCode::UNPROCESSABLE_ENTITY, codes::LIMIT_REACHED);

pub(super) use feco::Issuer;
pub(super) use files::{Storage, sweep as sweep_files};
pub(super) use gate::SignInGate;
pub(super) use meetings::attendance::webhook as livekit_webhook;
pub(super) use meetings::calls::sweep as sweep_calls;
pub(super) use meetings::engagement::ReactionLimit;
pub(super) use notifications::{Forwarder, sweep as sweep_notifications};
pub(super) use presence::{PresenceState, sweep as sweep_presence};
pub(super) use socket::LocalHub;

pub(super) fn routes() -> Router<App> {
    Router::new()
        .route("/auth/dev", post(identity::dev_sign_in))
        .route("/auth/config", get(feco::config))
        .route("/auth/feco/exchange", post(feco::exchange))
        .route("/auth/logout", post(identity::logout))
        .route("/me", get(identity::me))
        .route("/me/presence", put(presence::put))
        .route("/me/idle", put(presence::idle))
        .route("/presence", get(presence::get))
        .route("/admin/policies", get(admin::get).put(admin::put))
        .route("/webhooks/feco", post(admin::webhook))
        .route("/dev/notifications", get(notifications::dev_list))
        .route("/conversations/{id}/mute", put(chat::mute))
        .route("/users", get(identity::users))
        .route("/users/{id}", get(identity::user))
        .route("/conversations", get(chat::list).post(chat::create))
        .route("/conversations/{id}", get(chat::get).patch(chat::rename))
        .route("/conversations/{id}/members", post(chat::add_members))
        .route(
            "/conversations/{id}/members/{user_id}",
            delete(chat::remove_member),
        )
        .route(
            "/conversations/{id}/messages",
            get(chat::messages).post(chat::send),
        )
        .route("/conversations/{id}/events", get(chat::events))
        .route("/conversations/{id}/read", put(chat::read))
        .route("/conversations/{id}/pins", get(rich::pins))
        .route(
            "/messages/{id}/reactions/{emoji}",
            put(rich::react).delete(rich::unreact),
        )
        .route("/messages/{id}", patch(edit::patch).delete(edit::delete))
        .route("/messages/{id}/pin", put(rich::pin).delete(rich::unpin))
        .route("/files", post(files::begin))
        .route("/files/{id}/versions/{v}/upload", put(files::upload))
        .route("/files/{id}/versions/{v}/complete", post(files::complete))
        .route("/files/{id}/versions/{v}", delete(files::abort))
        .route("/files/{id}/download", get(files::download))
        .route("/files/{id}/versions", get(files::versions))
        .route(
            "/files/{id}/comments",
            get(files::comments).post(files::add_comment),
        )
        .route("/files/{id}/versions/{v}/content", get(files::content))
        .route("/conversations/{id}/files", get(files::list))
        .route("/search", get(search::search))
        .route("/activity", get(activity::list))
        .route("/activity/unread-count", get(activity::unread_count))
        .route("/activity/read-all", post(activity::read_all))
        .route("/activity/{id}/read", post(activity::read))
        .route("/teams", get(teams::list).post(teams::create))
        .route("/teams/{id}", get(teams::get).patch(teams::update))
        .route("/teams/{id}/members", post(teams::add_member))
        .route(
            "/teams/{id}/members/{user_id}",
            patch(teams::set_role).delete(teams::remove_member),
        )
        .route(
            "/teams/{id}/channels",
            get(teams::channels).post(teams::create_channel),
        )
        .route(
            "/channels/{id}",
            patch(teams::update_channel).delete(teams::delete_channel),
        )
        .route("/channels/{id}/members", post(teams::add_channel_members))
        .route(
            "/channels/{id}/members/{user_id}",
            delete(teams::remove_channel_member),
        )
        .route("/conversations/{id}/posts", get(posts::posts))
        .route(
            "/conversations/{id}/posts/{message_id}/replies",
            get(posts::replies),
        )
        .route("/channels/{id}/note", get(posts::note).put(posts::put_note))
        .route(
            "/channels/{id}/links",
            get(posts::links).post(posts::add_link),
        )
        .route("/channels/{id}/links/{link_id}", delete(posts::delete_link))
        .route("/meetings", get(meetings::list).post(meetings::create))
        .route(
            "/meetings/{code}",
            get(meetings::get)
                .patch(meetings::update)
                .delete(meetings::cancel),
        )
        .route("/meetings/{code}/join", post(meetings::join))
        .route("/meetings/{code}/leave", post(meetings::leave))
        .route("/meetings/{code}/participants", get(meetings::participants))
        .route(
            "/meetings/{code}/participants/{id}",
            patch(meetings::set_role).delete(meetings::remove),
        )
        .route(
            "/meetings/{code}/participants/{id}/admit",
            post(meetings::admit),
        )
        .route(
            "/meetings/{code}/participants/{id}/deny",
            post(meetings::deny),
        )
        .route("/meetings/{code}/hand", put(meetings::engagement::set_hand))
        .route(
            "/meetings/{code}/participants/{id}/hand",
            delete(meetings::engagement::lower_hand),
        )
        .route(
            "/meetings/{code}/reactions",
            post(meetings::engagement::react),
        )
        .route(
            "/meetings/{code}/attendance.csv",
            get(meetings::attendance::export),
        )
        .route("/meetings/{code}/recording", put(meetings::recording::set))
        .route(
            "/calls",
            get(meetings::calls::history).post(meetings::calls::place),
        )
        .route("/calls/{id}/accept", post(meetings::calls::accept))
        .route("/calls/{id}/decline", post(meetings::calls::decline))
        .route("/calls/{id}/end", post(meetings::calls::end))
        .route("/speed-dial", get(meetings::calls::speed_dial))
        .route(
            "/speed-dial/{user_id}",
            put(meetings::calls::add_speed_dial).delete(meetings::calls::remove_speed_dial),
        )
        .route("/ws", get(socket::upgrade))
}

struct Body<T>(T);

impl<T: DeserializeOwned> FromRequest<App> for Body<T> {
    type Rejection = Error;

    async fn from_request(request: Request, app: &App) -> Result<Self, Error> {
        Json::<T>::from_request(request, app)
            .await
            .map(|Json(value)| Self(value))
            .map_err(|error| match error.status() {
                StatusCode::PAYLOAD_TOO_LARGE => {
                    Error(StatusCode::PAYLOAD_TOO_LARGE, codes::PAYLOAD_TOO_LARGE)
                }
                _ => Error::INVALID_REQUEST,
            })
    }
}

struct Params<T>(T);

impl<T: DeserializeOwned + Send> FromRequestParts<App> for Params<T> {
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self, Error> {
        axum::extract::Query::<T>::from_request_parts(parts, app)
            .await
            .map(|axum::extract::Query(value)| Self(value))
            .map_err(|_: QueryRejection| Error::INVALID_REQUEST)
    }
}

fn parse_id(id: &str, error: Error) -> Result<Uuid, Error> {
    Uuid::parse_str(id).map_err(|_| error)
}

fn limit(value: Option<u32>) -> i64 {
    value.unwrap_or(50).min(200).into()
}

fn cursor(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

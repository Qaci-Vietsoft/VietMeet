//! M16 fixture: sign-in with F-Eco stub codes (`FecoIdentity::stub_code`).
use vietmeet_core::v1::*;

use super::FakeV1Client;
use crate::{Result, http::error};

impl FakeV1Client {
    pub(super) fn feco_sign_in(&self, request: FecoExchange) -> Result<Session> {
        if !request.is_valid() {
            return Err(error(codes::INVALID_REQUEST));
        }
        let identity = FecoIdentity::from_stub_code(request.code())
            .ok_or_else(|| error(codes::INVALID_GRANT))?;
        let checked = identity
            .checked()
            .ok_or_else(|| error(codes::INVALID_GRANT))?;
        let key = (checked.org_id.to_owned(), checked.sub.to_owned());
        let mut state = self.0.lock().unwrap();
        // Like F-Eco, a code works once.
        if !state.used_codes.insert(request.code().to_owned()) {
            return Err(error(codes::INVALID_GRANT));
        }
        let known = state.feco_users.get(&key).cloned();
        let id = match known {
            Some(id) => id,
            None => {
                if state.users.values().any(|user| user.email == checked.email) {
                    return Err(error(codes::ALREADY_EXISTS));
                }
                let id = state.add_user(checked.name, &checked.email).id;
                state.feco_users.insert(key, id.clone());
                id
            }
        };
        let user = state.users.get_mut(&id).expect("mapped user");
        user.display_name = checked.name.to_owned();
        user.email = checked.email;
        user.is_admin = identity.admin;
        let user = user.clone();
        let token = state.next_id();
        state.sessions.insert(token.clone(), id);
        Ok(Session { token, user })
    }
}

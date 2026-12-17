//! F-Eco sign-in on screen (M16): the launch code from F-Launcher, the browser sign-in, resuming
//! the session kept in the OS credential store, and which sign-in methods the server offers.
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use vietmeet_client::ApiError;
use vietmeet_client::v1::{AuthConfig, FecoExchange, Session, User, codes};

use crate::account::{self, CallbackError, Pkce};
use crate::app::{App, AuthState, Msg, v1_error_text};
use crate::local_store::LocalStore;
use crate::sync::{BackoffConfig, SyncSession};

/// How long the browser sign-in may take.
const BROWSER_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Debug)]
pub enum AccountMsg {
    Config(Result<AuthConfig, ApiError>),
    /// The stored token, checked with `GET /me`.
    Resumed(String, Result<User, ApiError>),
    /// The browser came back (code, verifier, redirect) or failed.
    Browser(Result<(String, String, String), CallbackError>),
    Exchanged(Flow, Result<Session, ApiError>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    Launch,
    Browser,
}

#[derive(Default)]
pub struct AccountState {
    /// What the server offers; unknown until `GET /auth/config` answers.
    pub config: Option<AuthConfig>,
    pub notice: Option<String>,
    /// Set while the browser sign-in waits; flipping it cancels the wait.
    pub browser: Option<Arc<AtomicBool>>,
    pub resuming: bool,
    /// Resuming failed because the server could not be reached: offer a retry.
    pub retry_resume: bool,
    pub exchanging: bool,
}

impl AccountState {
    /// Whether the name-and-email form shows. A release build shows only what the server lists.
    pub fn dev_form(&self, fake: bool) -> bool {
        match &self.config {
            Some(config) => config.dev_sign_in,
            None => cfg!(debug_assertions) || fake,
        }
    }

    pub fn browser_available(&self) -> bool {
        self.config
            .as_ref()
            .and_then(|c| c.feco.as_ref())
            .is_some_and(|f| f.authorize_url.is_some() && f.client_id.is_some())
    }
}

impl App {
    /// At start: learn the sign-in methods, then use the launch code or the stored session.
    pub fn start_account(&mut self, launch_code: Option<String>) {
        let v1 = self.v1_client();
        self.spawn(async move { Msg::Account(AccountMsg::Config(v1.auth_config().await)) });
        match launch_code {
            Some(code) => self.sign_in_with_launch_code(code),
            None => self.resume_session(),
        }
    }

    /// Sign in with the stored session, if there is one.
    pub fn resume_session(&mut self) {
        let Some(token) = self.session_store.load() else {
            return;
        };
        self.account.resuming = true;
        self.account.retry_resume = false;
        self.account.notice = None;
        let v1 = self.v1_client();
        self.spawn(async move {
            let user = v1.me(&token).await;
            Msg::Account(AccountMsg::Resumed(token, user))
        });
    }

    pub fn sign_in_with_launch_code(&mut self, code: String) {
        self.account.exchanging = true;
        self.account.notice = None;
        self.exchange(Flow::Launch, FecoExchange::LaunchCode { launch_code: code });
    }

    fn exchange(&self, flow: Flow, request: FecoExchange) {
        let v1 = self.v1_client();
        self.spawn(async move {
            Msg::Account(AccountMsg::Exchanged(flow, v1.feco_exchange(request).await))
        });
    }

    /// Open the browser sign-in and wait for it to come back to a loopback port.
    pub fn begin_browser_sign_in(&mut self) {
        let Some(feco) = self
            .account
            .config
            .as_ref()
            .and_then(|c| c.feco.clone())
            .filter(|f| f.authorize_url.is_some() && f.client_id.is_some())
        else {
            self.account.notice = Some("Máy chủ chưa bật đăng nhập F-Eco.".into());
            return;
        };
        let (Some(base), Some(client_id)) = (feco.authorize_url, feco.client_id) else {
            return;
        };
        let Ok((listener, redirect)) = account::bind_loopback() else {
            self.account.notice =
                Some("Không mở được cổng cục bộ để nhận kết quả đăng nhập.".into());
            return;
        };
        let pkce = Pkce::new();
        let state = uuid::Uuid::new_v4().simple().to_string();
        let url = account::authorize_url(&base, &client_id, &redirect, &pkce.challenge, &state);
        if !account::open_in_browser(&url) {
            self.account.notice = Some("Không mở được trình duyệt.".into());
            return;
        }
        self.account.notice = None;
        let stop = Arc::new(AtomicBool::new(false));
        self.account.browser = Some(stop.clone());
        let (outbox, repaint, generation) = self.channel();
        std::thread::spawn(move || {
            let result = account::wait_for_code(&listener, &state, BROWSER_TIMEOUT, &|| {
                stop.load(Ordering::Relaxed)
            })
            .map(|code| (code, pkce.verifier, redirect));
            let _ = outbox.send((generation, Msg::Account(AccountMsg::Browser(result))));
            repaint();
        });
    }

    pub fn cancel_browser_sign_in(&mut self) {
        if let Some(stop) = self.account.browser.take() {
            stop.store(true, Ordering::Relaxed);
        }
    }

    pub(crate) fn apply_account_msg(&mut self, msg: AccountMsg) {
        match msg {
            AccountMsg::Config(result) => {
                if let Ok(config) = result {
                    self.account.config = Some(config);
                }
            }
            AccountMsg::Resumed(token, result) => {
                self.account.resuming = false;
                match result {
                    Ok(user) => self.apply_signed_in(Ok(Session { token, user })),
                    Err(e) if e.code == codes::INVALID_TOKEN => {
                        // Revoked or expired: sign in again, the cache on this machine stays.
                        self.session_store.clear();
                        self.account.notice = Some(
                            "Phiên đăng nhập đã hết hạn. Hãy đăng nhập lại; dữ liệu trên máy được giữ nguyên."
                                .into(),
                        );
                    }
                    Err(e) => {
                        self.account.retry_resume = true;
                        self.account.notice = Some(v1_error_text(&e).into());
                    }
                }
            }
            AccountMsg::Browser(result) => {
                self.account.browser = None;
                match result {
                    Ok((code, code_verifier, redirect_uri)) => {
                        self.account.exchanging = true;
                        self.exchange(
                            Flow::Browser,
                            FecoExchange::AuthorizationCode {
                                code,
                                code_verifier,
                                redirect_uri,
                            },
                        );
                    }
                    Err(_) => {
                        self.account.notice =
                            Some("Đăng nhập bằng trình duyệt chưa hoàn tất.".into());
                    }
                }
            }
            AccountMsg::Exchanged(flow, result) => {
                self.account.exchanging = false;
                match result {
                    Ok(session) => self.apply_signed_in(Ok(session)),
                    Err(e) if e.code == codes::INVALID_GRANT && flow == Flow::Launch => {
                        self.account.notice = Some(
                            "Mã khởi chạy đã hết hạn hoặc đã được dùng. Hãy đăng nhập bằng trình duyệt."
                                .into(),
                        );
                    }
                    Err(e) if e.code == codes::INVALID_GRANT => {
                        self.account.notice =
                            Some("F-Eco không chấp nhận đăng nhập này. Hãy thử lại.".into());
                    }
                    Err(e) if e.code == codes::ALREADY_EXISTS => {
                        self.account.notice =
                            Some("Email này đã thuộc một tài khoản khác trong tổ chức.".into());
                    }
                    Err(e) => self.account.notice = Some(v1_error_text(&e).into()),
                }
            }
        }
    }

    /// A session exists: open the account's own data folder, start syncing, remember the secret.
    pub(crate) fn apply_signed_in(&mut self, result: Result<Session, ApiError>) {
        self.signing_in = false;
        match result {
            Ok(session) => {
                if let Err(e) = self.session_store.save(&session.token) {
                    // The session still works for this run; it just will not survive a restart.
                    log::warn!("could not keep the session in the credential store: {e}");
                }
                self.settings.name = session.user.display_name.clone();
                self.settings.email = session.user.email.clone();
                let local_store = LocalStore::open(&self.config.data_dir, &session.user.id)
                    .map_err(|e| log::warn!("failed to open local cache.db: {e}"))
                    .ok();
                let sync = SyncSession::start_full(
                    self.runtime().handle(),
                    self.v1_client(),
                    session.token.clone(),
                    session.user.clone(),
                    self.repaint.clone(),
                    BackoffConfig::default(),
                    local_store.clone(),
                );
                self.local_store = local_store;
                self.auth = Some(AuthState {
                    token: session.token,
                    user: session.user,
                });
                self.sync = Some(sync);
                self.tab = crate::app::AppTab::Chat;
                self.account.notice = None;
            }
            Err(e) => {
                self.signin_error = Some(v1_error_text(&e));
            }
        }
    }
}

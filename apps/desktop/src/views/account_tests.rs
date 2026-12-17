//! M16 on screen: signing in with a launch code or the browser's code, keeping the session in
//! the credential store between runs, and one data folder per account.
use std::sync::Arc;

use eframe::egui;
use egui_kittest::kittest::Queryable;
use vietmeet_client::v1::{AuthConfig, FecoConfig, FecoIdentity};

use super::account::AccountMsg;
use super::account::Flow;
use super::calls_tests::{World, config, show, wait};
use crate::account::{MemoryStore, SessionStore};
use crate::app::App;

fn identity(sub: &str, name: &str, email: &str) -> FecoIdentity {
    FecoIdentity {
        org_id: "org-1".into(),
        org_name: Some("VietSoft".into()),
        sub: sub.into(),
        name: name.into(),
        email: email.into(),
        admin: false,
        nonce: Some(uuid::Uuid::new_v4().to_string()),
    }
}

/// A fresh app on the world's server, sharing `store` (the OS credential store) and `config`.
fn app_with(world: &World, store: &MemoryStore, config: crate::config::Config) -> App {
    let mut app = App::with_v1_client(&egui::Context::default(), config, world.v1.clone()).unwrap();
    app.session_store = Arc::new(store.clone());
    app
}

fn signed_in(app: &App) -> bool {
    app.auth.is_some() && app.sync.is_some()
}

#[test]
fn a_launch_code_signs_in_without_any_prompt_and_is_kept_for_the_next_start() {
    let world = World::new();
    let store = MemoryStore::default();
    let cfg = config();
    let mut app = app_with(&world, &store, cfg.clone());
    let code = identity("sub-ha", "Hà", "ha@example.test").stub_code();

    app.start_account(Some(code));
    wait(&mut [&mut app], |a| signed_in(a[0]));
    assert_eq!(app.auth.as_ref().unwrap().user.display_name, "Hà");
    assert!(app.account.notice.is_none());
    let secret = store.load().expect("the secret is kept");
    assert_eq!(secret, app.token());

    // The next start resumes without a prompt, as the same person.
    let mut again = app_with(&world, &store, cfg);
    again.start_account(None);
    wait(&mut [&mut again], |a| signed_in(a[0]));
    assert_eq!(
        again.auth.as_ref().unwrap().user.id,
        app.auth.as_ref().unwrap().user.id
    );
}

#[test]
fn an_expired_or_used_launch_code_offers_browser_sign_in() {
    let world = World::new();
    let store = MemoryStore::default();
    let code = identity("sub-ha", "Hà", "ha@example.test").stub_code();
    let mut first = app_with(&world, &store, config());
    first.sign_in_with_launch_code(code.clone());
    wait(&mut [&mut first], |a| signed_in(a[0]));

    // F-Eco accepts a code once.
    let mut second = app_with(&world, &MemoryStore::default(), config());
    second.sign_in_with_launch_code(code);
    wait(&mut [&mut second], |a| a[0].account.notice.is_some());
    assert!(second.auth.is_none());
    assert!(
        second
            .account
            .notice
            .as_deref()
            .unwrap()
            .contains("trình duyệt")
    );
    // And a garbage code is refused the same way.
    let mut third = app_with(&world, &MemoryStore::default(), config());
    third.sign_in_with_launch_code("not-a-code".into());
    wait(&mut [&mut third], |a| a[0].account.notice.is_some());
    assert!(third.auth.is_none());
}

#[test]
fn the_browser_code_is_exchanged_with_its_verifier() {
    let world = World::new();
    let store = MemoryStore::default();
    let mut app = app_with(&world, &store, config());
    let code = identity("sub-linh", "Linh", "linh.moi@example.test").stub_code();
    app.apply_account_msg(AccountMsg::Browser(Ok((
        code,
        "verifier".into(),
        "http://127.0.0.1:5000/callback".into(),
    ))));
    assert!(app.account.exchanging);
    wait(&mut [&mut app], |a| signed_in(a[0]));
    assert_eq!(app.auth.as_ref().unwrap().user.display_name, "Linh");
    assert!(store.load().is_some());

    // A browser that came back with nothing says so.
    let mut other = app_with(&world, &MemoryStore::default(), config());
    other.apply_account_msg(AccountMsg::Browser(Err(
        crate::account::CallbackError::Denied,
    )));
    assert!(
        other
            .account
            .notice
            .as_deref()
            .unwrap()
            .contains("chưa hoàn tất")
    );
    let _ = Flow::Browser;
}

#[test]
fn signing_out_removes_the_secret_and_the_next_start_asks_for_sign_in() {
    let world = World::new();
    let store = MemoryStore::default();
    let mut app = app_with(&world, &store, config());
    app.sign_in_with_launch_code(identity("s", "Hà", "ha@example.test").stub_code());
    wait(&mut [&mut app], |a| signed_in(a[0]));
    assert!(store.load().is_some());

    app.sign_out();
    assert!(store.load().is_none());
    let mut again = app_with(&world, &store, config());
    again.start_account(None);
    assert!(again.auth.is_none() && !again.account.resuming);
}

#[test]
fn a_revoked_session_asks_again_and_keeps_the_cached_data() {
    let world = World::new();
    let store = MemoryStore::default();
    let cfg = config();
    let mut app = app_with(&world, &store, cfg.clone());
    app.sign_in_with_launch_code(identity("s", "Hà", "ha@example.test").stub_code());
    wait(&mut [&mut app], |a| signed_in(a[0]));
    let token = app.token();
    let folders = || {
        std::fs::read_dir(&cfg.data_dir)
            .map(|d| d.flatten().filter(|e| e.path().is_dir()).count())
            .unwrap_or(0)
    };
    let before = folders();
    assert!(before >= 1, "the account has its own folder");
    // The server revokes it.
    let v1 = world.v1.clone();
    use vietmeet_client::v1::V1Client;
    app.runtime().block_on(v1.logout(&token)).unwrap();
    drop(app);

    let mut again = app_with(&world, &store, cfg.clone());
    again.start_account(None);
    wait(&mut [&mut again], |a| a[0].account.notice.is_some());
    assert!(again.auth.is_none());
    assert!(
        again
            .account
            .notice
            .as_deref()
            .unwrap()
            .contains("đăng nhập lại")
    );
    assert!(store.load().is_none(), "the dead secret is dropped");
    assert_eq!(folders(), before, "cached data is kept");
}

#[test]
fn two_accounts_keep_their_data_in_separate_folders() {
    let world = World::new();
    let cfg = config();
    let mut ha = app_with(&world, &MemoryStore::default(), cfg.clone());
    let mut linh = app_with(&world, &MemoryStore::default(), cfg.clone());
    ha.sign_in_with_launch_code(identity("a", "Hà", "ha@example.test").stub_code());
    linh.sign_in_with_launch_code(identity("b", "Linh", "linh.moi@example.test").stub_code());
    wait(&mut [&mut ha, &mut linh], |a| {
        signed_in(a[0]) && signed_in(a[1])
    });
    let dirs: Vec<_> = std::fs::read_dir(&cfg.data_dir)
        .unwrap()
        .flatten()
        .filter(|e| e.path().is_dir())
        .collect();
    assert_eq!(dirs.len(), 2, "one folder per account");
    for dir in dirs {
        assert!(dir.path().join("cache.db").exists());
    }
}

fn sign_in_page(config: Option<AuthConfig>) -> egui_kittest::Harness<'static, App> {
    let world = World::new();
    let mut app = app_with(&world, &MemoryStore::default(), self::config());
    app.account.config = config;
    show(app, |app, ui| app.signin_screen(ui))
}

fn feco(dev: bool, browser: bool) -> AuthConfig {
    AuthConfig {
        dev_sign_in: dev,
        feco: Some(FecoConfig {
            authorize_url: browser.then(|| "https://id.example/authorize".into()),
            client_id: browser.then(|| "vietmeet".into()),
        }),
    }
}

#[test]
fn the_sign_in_screen_shows_only_the_methods_the_server_lists() {
    // Release-like server: F-Eco only, no name-and-email form.
    let page = sign_in_page(Some(feco(false, true)));
    assert!(
        page.query_by_label_contains("Đăng nhập bằng F-Eco")
            .is_some()
    );
    assert!(page.query_by_label("Tên hiển thị").is_none());

    // Development server with both.
    let page = sign_in_page(Some(feco(true, true)));
    assert!(
        page.query_by_label_contains("Đăng nhập bằng F-Eco")
            .is_some()
    );
    assert!(page.query_by_label("Tên hiển thị").is_some());

    // Development only.
    let page = sign_in_page(Some(feco(true, false)));
    assert!(
        page.query_by_label_contains("Đăng nhập bằng F-Eco")
            .is_none()
    );
    assert!(page.query_by_label("Tên hiển thị").is_some());

    // Nothing offered: tell the user to start from F-Launcher.
    let page = sign_in_page(Some(feco(false, false)));
    assert!(page.query_by_label_contains("F-Launcher").is_some());
    assert!(page.query_by_label("Tên hiển thị").is_none());
}

#[test]
fn the_sign_in_screen_shows_why_a_launch_failed() {
    let world = World::new();
    let mut app = app_with(&world, &MemoryStore::default(), config());
    app.account.config = Some(feco(false, true));
    app.account.notice =
        Some("Mã khởi chạy đã hết hạn hoặc đã được dùng. Hãy đăng nhập bằng trình duyệt.".into());
    let page = show(app, |app, ui| app.signin_screen(ui));
    assert!(
        page.query_by_label_contains("Mã khởi chạy đã hết hạn")
            .is_some()
    );
    assert!(
        page.query_by_label_contains("Đăng nhập bằng F-Eco")
            .is_some()
    );
}

/// Against a running stack started with `VIETMEET_FECO_STUB=1` and `VIETMEET_DEV_AUTH=1`.
#[test]
#[ignore = "needs a running stack with the F-Eco stub issuer"]
fn feco_sign_in_against_a_real_server() {
    use vietmeet_client::v1::HttpV1Client;
    let url = std::env::var("VIETMEET_API_URL").expect("VIETMEET_API_URL");
    let v1 = Arc::new(HttpV1Client::new(&url).unwrap());
    let run = uuid::Uuid::new_v4().simple().to_string();
    let store = MemoryStore::default();
    let make = |store: &MemoryStore| {
        let mut app = App::with_v1_client(&egui::Context::default(), config(), v1.clone()).unwrap();
        app.session_store = Arc::new(store.clone());
        app
    };
    let mut app = make(&store);
    app.start_account(Some(
        identity(
            &format!("sub-{run}"),
            "Hà",
            &format!("ha-{run}@example.test"),
        )
        .stub_code(),
    ));
    wait(&mut [&mut app], |a| {
        a[0].auth.is_some() || a[0].account.notice.is_some()
    });
    assert!(app.auth.is_some(), "{:?}", app.account.notice);
    assert!(
        app.account
            .config
            .as_ref()
            .is_some_and(|c| c.feco.is_some())
    );

    // The stored session resumes in a new window; after the server forgets it, it does not.
    let mut again = make(&store);
    again.start_account(None);
    wait(&mut [&mut again], |a| a[0].auth.is_some());
    let token = again.token();
    again.sign_out();
    assert!(store.load().is_none());
    // The log-out request goes out in the background.
    std::thread::sleep(std::time::Duration::from_millis(500));
    store.save(&token).unwrap();
    let mut revoked = make(&store);
    revoked.start_account(None);
    wait(&mut [&mut revoked], |a| a[0].account.notice.is_some());
    assert!(revoked.auth.is_none() && store.load().is_none());
}

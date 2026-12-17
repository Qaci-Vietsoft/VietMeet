//! M17 on screen: the organisation policies page for administrators.
use std::sync::Arc;

use eframe::egui;
use egui_kittest::kittest::Queryable;
use vietmeet_client::v1::{FecoIdentity, LobbyMode, Policies, V1Client};

use super::admin::PolicyForm;
use super::calls_tests::{World, config, show, wait};
use crate::account::MemoryStore;
use crate::app::App;

fn signed_in_as(world: &World, admin: bool, email: &str) -> App {
    let mut app =
        App::with_v1_client(&egui::Context::default(), config(), world.v1.clone()).unwrap();
    app.session_store = Arc::new(MemoryStore::default());
    let identity = FecoIdentity {
        org_id: "org-1".into(),
        org_name: None,
        sub: email.into(),
        name: "Quản trị".into(),
        email: email.into(),
        admin,
        nonce: Some(uuid::Uuid::new_v4().to_string()),
    };
    app.sign_in_with_launch_code(identity.stub_code());
    wait(&mut [&mut app], |a| a[0].auth.is_some());
    app
}

fn server_policies(app: &App, world: &World) -> Policies {
    app.runtime()
        .block_on(world.v1.policies(&app.token()))
        .unwrap()
}

#[test]
fn a_user_who_is_not_an_administrator_sees_no_policies_and_cannot_change_them() {
    let world = World::new();
    let app = signed_in_as(&world, false, "thuong@example.test");
    assert!(!app.is_admin());
    let refused = app
        .runtime()
        .block_on(world.v1.set_policies(&app.token(), Policies::default()))
        .unwrap_err();
    assert_eq!(refused.code, "forbidden");
    let harness = show(app, |app, ui| app.admin_section(ui));
    assert!(harness.query_by_label("Quản trị tổ chức").is_none());
}

#[test]
fn an_administrator_changes_the_policies_and_the_server_keeps_them() {
    let world = World::new();
    let mut app = signed_in_as(&world, true, "quantri@example.test");
    assert!(app.is_admin());
    app.load_policies();
    wait(&mut [&mut app], |a| a[0].admin.form.is_some());
    assert_eq!(app.admin.form, Some(Policies::default().into()));
    assert!(!app.admin.dirty(), "nothing to save yet");

    let form = app.admin.form.as_mut().unwrap();
    form.lobby = LobbyMode::Everyone;
    form.recording = false;
    form.max_file_mb = "10".into();
    form.quota_gb = "2,5".into();
    assert!(app.admin.dirty());
    app.save_policies();
    wait(&mut [&mut app], |a| {
        !a[0].admin.saving && a[0].admin.notice.is_some()
    });
    let saved = server_policies(&app, &world);
    assert_eq!(saved.lobby_default, LobbyMode::Everyone);
    assert!(!saved.recording_allowed);
    assert_eq!((saved.max_file_mb, saved.quota_gb), (10, 2.5));
    assert!(!app.admin.dirty());

    let harness = show(app, |app, ui| app.admin_section(ui));
    assert!(harness.query_by_label("Đã lưu chính sách.").is_some());
    assert!(
        harness
            .query_by_label("Mọi người chờ ở phòng chờ")
            .is_some()
    );
}

#[test]
fn a_negative_quota_is_not_saved_and_the_field_shows_the_error() {
    let world = World::new();
    let mut app = signed_in_as(&world, true, "quantri@example.test");
    app.load_policies();
    wait(&mut [&mut app], |a| a[0].admin.form.is_some());
    app.admin.form.as_mut().unwrap().quota_gb = "-1".into();
    app.save_policies();
    assert!(!app.admin.saving, "nothing is sent");
    assert_eq!(server_policies(&app, &world), Policies::default());
    let harness = show(app, |app, ui| app.admin_section(ui));
    assert!(
        harness
            .query_by_label("Dung lượng không được âm.")
            .is_some()
    );
}

#[test]
fn the_form_checks_every_value_the_way_the_server_does() {
    let ok = PolicyForm::from(Policies::default());
    assert_eq!(ok.check(), Ok(Policies::default()));
    for (file, quota, bad_file, bad_quota) in [
        ("0", "1", true, false),
        ("26", "1", true, false),
        ("abc", "1", true, false),
        ("1.5", "1", true, false),
        ("5", "5.1", false, true),
        ("5", "-0.5", false, true),
        ("5", "x", false, true),
        ("5", "NaN", false, true),
        ("1", "0", false, false),
        ("25", "5", false, false),
    ] {
        let form = PolicyForm {
            max_file_mb: file.into(),
            quota_gb: quota.into(),
            ..ok.clone()
        };
        match form.check() {
            Ok(_) => assert!(!bad_file && !bad_quota, "{file} {quota}"),
            Err(e) => {
                assert_eq!(e.max_file_mb.is_some(), bad_file, "{file} {quota}");
                assert_eq!(e.quota_gb.is_some(), bad_quota, "{file} {quota}");
            }
        }
    }
}

/// Against a running stack with `VIETMEET_FECO_STUB=1` and `VIETMEET_DEV_AUTH=1`.
#[test]
#[ignore = "needs a running stack with the F-Eco stub issuer"]
fn policies_against_a_real_server() {
    use vietmeet_client::v1::HttpV1Client;
    let url = std::env::var("VIETMEET_API_URL").expect("VIETMEET_API_URL");
    let v1 = Arc::new(HttpV1Client::new(&url).unwrap());
    let run = uuid::Uuid::new_v4().simple().to_string();
    let make = |admin: bool, who: &str| {
        let mut app = App::with_v1_client(&egui::Context::default(), config(), v1.clone()).unwrap();
        app.session_store = Arc::new(MemoryStore::default());
        let org = format!("org-{run}");
        let identity = FecoIdentity {
            org_id: org,
            org_name: Some("Thử nghiệm".into()),
            sub: format!("{who}-{run}"),
            name: who.into(),
            email: format!("{who}-{run}@example.test"),
            admin,
            nonce: Some(uuid::Uuid::new_v4().to_string()),
        };
        app.sign_in_with_launch_code(identity.stub_code());
        wait(&mut [&mut app], |a| {
            a[0].auth.is_some() || a[0].account.notice.is_some()
        });
        assert!(app.auth.is_some(), "{:?}", app.account.notice);
        app
    };
    let mut admin = make(true, "quantri");
    let user = make(false, "thuong");
    admin.load_policies();
    wait(&mut [&mut admin], |a| a[0].admin.form.is_some());
    let form = admin.admin.form.as_mut().unwrap();
    form.lobby = LobbyMode::OrgBypass;
    form.max_file_mb = "10".into();
    form.quota_gb = "1".into();
    admin.save_policies();
    wait(&mut [&mut admin], |a| {
        !a[0].admin.saving && a[0].admin.notice.is_some()
    });
    assert_eq!(admin.admin.saved.unwrap().max_file_mb, 10);
    // A negative quota never leaves the window; a non-administrator is refused by the server.
    admin.admin.form.as_mut().unwrap().quota_gb = "-1".into();
    admin.save_policies();
    assert!(!admin.admin.saving);
    let refused = user
        .runtime()
        .block_on(v1.set_policies(&user.token(), Policies::default()))
        .unwrap_err();
    assert_eq!(refused.code, "forbidden");
}

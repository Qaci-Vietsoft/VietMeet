//! M17 organisation policies and F-Eco lifecycle webhooks.
use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use hmac::{Hmac, Mac};
use serde_json::json;
use sha2::{Digest, Sha256};
use vietmeet_client::{FakeV1Client, HttpV1Client, V1Client};
use vietmeet_core::v1::*;

fn url() -> String {
    std::env::var("VIETMEET_API_URL").expect("Compose API URL")
}

fn secret() -> String {
    std::env::var("VIETMEET_FECO_WEBHOOK_SECRET")
        .unwrap_or_else(|_| "compose-test-feco-webhook".into())
}

/// A fresh F-Eco organisation with an administrator and a member.
struct Org {
    id: String,
    suffix: String,
    admin: Session,
    member: Session,
    admin_sub: String,
    member_sub: String,
}

async fn org(client: &dyn V1Client) -> Org {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let suffix = format!(
        "{}-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    );
    let id = format!("org-{suffix}");
    // V-Eco webhooks carry only the `sub`, so it must be unique across the organisations that the
    // tests of a shared stack create in parallel; otherwise one test revokes another's member.
    let sign_in = async |sub: &str, name: &str, admin: bool| {
        let sub = format!("{sub}-{suffix}");
        let identity = FecoIdentity {
            org_id: id.clone(),
            org_name: Some(format!("Công ty {suffix}")),
            sub: sub.clone(),
            name: name.into(),
            email: format!("{sub}@example.test"),
            admin,
            nonce: Some(SEQUENCE.fetch_add(1, Ordering::Relaxed).to_string()),
        };
        client
            .feco_exchange(FecoExchange::LaunchCode {
                launch_code: identity.stub_code(),
            })
            .await
            .unwrap()
    };
    Org {
        admin: sign_in("admin", "Quản trị", true).await,
        member: sign_in("member", "Thành viên", false).await,
        admin_sub: format!("admin-{suffix}"),
        member_sub: format!("member-{suffix}"),
        id,
        suffix,
    }
}

async fn meeting(client: &dyn V1Client, token: &str, lobby: Option<LobbyMode>) -> MeetingDetail {
    client
        .create_meeting(
            token,
            CreateMeeting {
                kind: MeetingKind::Instant,
                title: None,
                starts_at: None,
                ends_at: None,
                time_zone: None,
                invitee_ids: vec![],
                lobby,
            },
        )
        .await
        .unwrap()
}

async fn conversation(client: &dyn V1Client, org: &Org) -> String {
    let third = client
        .feco_exchange(FecoExchange::LaunchCode {
            launch_code: FecoIdentity {
                org_id: org.id.clone(),
                org_name: None,
                sub: format!("third-{}", org.suffix),
                name: "Thứ ba".into(),
                email: format!("third-{}@example.test", org.suffix),
                admin: false,
                nonce: None,
            }
            .stub_code(),
        })
        .await
        .unwrap();
    client
        .create_conversation(
            &org.admin.token,
            CreateConversation {
                kind: ConversationKind::Group,
                member_ids: vec![org.member.user.id.clone(), third.user.id],
                title: Some("Policies".into()),
            },
        )
        .await
        .unwrap()
        .summary
        .id
}

async fn begin_upload(
    client: &dyn V1Client,
    token: &str,
    conversation: &str,
    name: &str,
    bytes: &[u8],
) -> Result<FileUpload, vietmeet_client::ApiError> {
    client
        .begin_file_upload(
            token,
            BeginFileUpload {
                conversation_id: conversation.into(),
                name: name.into(),
                size: bytes.len() as u64,
                mime: "application/pdf".into(),
                sha256: format!("{:x}", Sha256::digest(bytes)),
            },
        )
        .await
}

async fn policies(client: &dyn V1Client, with_files: bool) {
    let org = org(client).await;
    // Only administrators read or change them; a new organisation starts with the defaults.
    for token in [&org.member.token] {
        assert_eq!(
            client.policies(token).await.unwrap_err().code,
            codes::FORBIDDEN
        );
        assert_eq!(
            client
                .set_policies(token, Policies::default())
                .await
                .unwrap_err()
                .code,
            codes::FORBIDDEN
        );
    }
    assert_eq!(
        client.policies("").await.unwrap_err().code,
        codes::INVALID_TOKEN
    );
    assert_eq!(
        client.policies(&org.admin.token).await.unwrap(),
        Policies::default()
    );

    // Invalid values are not saved.
    let valid = Policies::default();
    for bad in [
        Policies {
            quota_gb: -1.0,
            ..valid
        },
        Policies {
            quota_gb: f64::NAN,
            ..valid
        },
        Policies {
            quota_gb: MAX_QUOTA_GB + 0.1,
            ..valid
        },
        Policies {
            max_file_mb: 0,
            ..valid
        },
        Policies {
            max_file_mb: MAX_FILE_MB + 1,
            ..valid
        },
    ] {
        let result = client.set_policies(&org.admin.token, bad).await;
        assert_eq!(result.unwrap_err().code, codes::INVALID_REQUEST, "{bad:?}");
    }
    assert_eq!(client.policies(&org.admin.token).await.unwrap(), valid);

    // Lobby default: new meetings follow it, existing ones and explicit choices do not.
    let before = meeting(client, &org.admin.token, None).await;
    assert_eq!(before.lobby, LobbyMode::InviteesBypass);
    let saved = client
        .set_policies(
            &org.admin.token,
            Policies {
                lobby_default: LobbyMode::Everyone,
                ..valid
            },
        )
        .await
        .unwrap();
    assert_eq!(saved.lobby_default, LobbyMode::Everyone);
    assert_eq!(client.policies(&org.admin.token).await.unwrap(), saved);
    assert_eq!(
        meeting(client, &org.member.token, None).await.lobby,
        LobbyMode::Everyone
    );
    assert_eq!(
        meeting(client, &org.admin.token, Some(LobbyMode::OrgBypass))
            .await
            .lobby,
        LobbyMode::OrgBypass
    );
    assert_eq!(
        client
            .meeting(&org.admin.token, &before.code)
            .await
            .unwrap()
            .lobby,
        LobbyMode::InviteesBypass
    );

    // Recording can be switched off for the whole organisation.
    let room = meeting(client, &org.admin.token, Some(LobbyMode::OrgBypass)).await;
    client
        .join_meeting(&org.admin.token, &room.code)
        .await
        .unwrap();
    let JoinResult::Admitted(joined) = client
        .join_meeting(&org.member.token, &room.code)
        .await
        .unwrap()
    else {
        panic!("org bypass admits");
    };
    client
        .set_participant_role(
            &org.admin.token,
            &room.code,
            &joined.participant_id,
            MeetingRole::Presenter,
        )
        .await
        .unwrap();
    client
        .set_policies(
            &org.admin.token,
            Policies {
                recording_allowed: false,
                ..saved
            },
        )
        .await
        .unwrap();
    assert_eq!(
        client
            .set_recording(&org.member.token, &room.code, true)
            .await
            .unwrap_err()
            .code,
        codes::RECORDING_DISABLED
    );
    client.set_policies(&org.admin.token, saved).await.unwrap();
    client
        .set_recording(&org.member.token, &room.code, true)
        .await
        .unwrap();
    client
        .set_recording(&org.member.token, &room.code, false)
        .await
        .unwrap();

    // The per-file limit and the organisation quota are enforced when an upload starts.
    let chat = conversation(client, &org).await;
    let tight = Policies {
        max_file_mb: 1,
        quota_gb: 0.00002,
        ..saved
    };
    client.set_policies(&org.admin.token, tight).await.unwrap();
    assert_eq!(
        begin_upload(
            client,
            &org.member.token,
            &chat,
            "big.pdf",
            &vec![1; 1_000_001]
        )
        .await
        .unwrap_err()
        .code,
        codes::PAYLOAD_TOO_LARGE
    );
    begin_upload(
        client,
        &org.member.token,
        &chat,
        "one.pdf",
        &vec![2; 12_000],
    )
    .await
    .unwrap();
    if with_files {
        // 20,000 bytes of quota: the second 12,000-byte file does not fit, whoever sends it.
        assert_eq!(
            begin_upload(client, &org.admin.token, &chat, "two.pdf", &vec![3; 12_000])
                .await
                .unwrap_err()
                .code,
            codes::QUOTA_EXCEEDED
        );
        begin_upload(
            client,
            &org.admin.token,
            &chat,
            "small.pdf",
            &vec![4; 5_000],
        )
        .await
        .unwrap();
        // Another organisation is untouched.
        let other = self::org(client).await;
        let theirs = conversation(client, &other).await;
        begin_upload(
            client,
            &other.member.token,
            &theirs,
            "free.pdf",
            &vec![5; 12_000],
        )
        .await
        .unwrap();
    }
}

#[tokio::test]
async fn fixture_policies() {
    policies(&FakeV1Client::default(), false).await;
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn api_policies() {
    policies(&HttpV1Client::new(&url()).unwrap(), true).await;
}

async fn send(body: &serde_json::Value, signature: Option<String>) -> reqwest::Response {
    let bytes = serde_json::to_vec(body).unwrap();
    let mut request = reqwest::Client::new()
        .post(format!("{}/api/v1/webhooks/feco", url()))
        .header("content-type", "application/json")
        .body(bytes.clone());
    if let Some(signature) = signature {
        request = request.header("v-eco-signature", signature);
    }
    request.send().await.unwrap()
}

fn sign(body: &serde_json::Value, secret: &str) -> String {
    let t = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(format!("{t}.").as_bytes());
    mac.update(&serde_json::to_vec(body).unwrap());
    let hex: String = mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("t={t},v1={hex}")
}

async fn deliver(body: &serde_json::Value) -> reqwest::Response {
    send(body, Some(sign(body, &secret()))).await
}

fn event(id: &str, kind: &str, _org: &Org, sub: &str) -> serde_json::Value {
    json!({"event": kind, "client_id": null, "sub": sub, "occurred_at": id})
}

async fn again(client: &dyn V1Client, org: &Org, sub: &str, name: &str) -> Session {
    let identity = FecoIdentity {
        org_id: org.id.clone(),
        org_name: None,
        sub: sub.into(),
        name: name.into(),
        email: format!("{sub}@example.test"),
        admin: false,
        nonce: Some(format!(
            "again-{}",
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        )),
    };
    client
        .feco_exchange(FecoExchange::LaunchCode {
            launch_code: identity.stub_code(),
        })
        .await
        .unwrap()
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn api_webhooks_are_signed_idempotent_and_act_on_users() {
    let client = HttpV1Client::new(&url()).unwrap();
    let org = org(&client).await;
    let tag = org.suffix.clone();

    // Unsigned, wrongly signed and malformed events change nothing.
    let revoke = event(
        &format!("revoke-{tag}"),
        "consent.revoked",
        &org,
        &org.member_sub,
    );
    assert_eq!(send(&revoke, None).await.status(), 401);
    assert_eq!(
        send(&revoke, Some(sign(&revoke, "wrong"))).await.status(),
        401
    );
    assert_eq!(send(&revoke, Some("sha256=zz".into())).await.status(), 401);
    assert_eq!(send(&revoke, Some("nonsense".into())).await.status(), 401);
    client.me(&org.member.token).await.unwrap();
    let broken = json!({"type": "consent.revoked"});
    assert_eq!(deliver(&broken).await.status(), 400);

    // Consent revoked: the user's sessions end and their open sockets close.
    let mut socket = client.socket(&org.member.token).await.unwrap();
    socket.recv().await.unwrap();
    let ack: WebhookAck = deliver(&revoke).await.json().await.unwrap();
    assert!(!ack.duplicate);
    assert_eq!(
        client.me(&org.member.token).await.unwrap_err().code,
        codes::INVALID_TOKEN
    );
    let closed = tokio::time::timeout(Duration::from_secs(3), socket.recv())
        .await
        .expect("socket closes");
    assert!(matches!(closed, Ok(None) | Err(_)));
    client.me(&org.admin.token).await.unwrap();

    // The same event id again: success, and nothing changes (a new session survives it).
    let back = again(&client, &org, &org.member_sub, "Thành viên").await;
    let ack: WebhookAck = deliver(&revoke).await.json().await.unwrap();
    assert!(ack.duplicate);
    client.me(&back.token).await.unwrap();

    // User deleted: the profile is anonymised and gone from the directory; messages keep a
    // placeholder author. A second delivery changes nothing.
    let chat = conversation(&client, &org).await;
    let sent = client
        .send_message(&back.token, &chat, SendMessage::new("bye", "Tạm biệt"))
        .await
        .unwrap();
    let delete = event(
        &format!("delete-{tag}"),
        "user.deleted",
        &org,
        &org.member_sub,
    );
    assert_eq!(deliver(&delete).await.status(), 200);
    assert_eq!(
        client.me(&back.token).await.unwrap_err().code,
        codes::INVALID_TOKEN
    );
    let shown = client
        .messages(&org.admin.token, &chat, None, None)
        .await
        .unwrap();
    let author = &shown.iter().find(|m| m.id == sent.id).unwrap().author;
    assert_eq!(author.display_name, DELETED_USER_NAME);
    assert!(
        client
            .users(&org.admin.token, &tag, None)
            .await
            .unwrap()
            .iter()
            .all(|u| u.id != back.user.id)
    );
    assert_eq!(
        client
            .user(&org.admin.token, &back.user.id)
            .await
            .unwrap_err()
            .code,
        codes::USER_NOT_FOUND
    );
    let ack: WebhookAck = deliver(&delete).await.json().await.unwrap();
    assert!(ack.duplicate);
    // The deleted user cannot come back with the same F-Eco account.
    let identity = FecoIdentity {
        org_id: org.id.clone(),
        org_name: None,
        sub: org.member_sub.clone(),
        name: "Trở lại".into(),
        email: format!("back-{tag}@example.test"),
        admin: false,
        nonce: Some("return".into()),
    };
    assert_eq!(
        client
            .feco_exchange(FecoExchange::LaunchCode {
                launch_code: identity.stub_code()
            })
            .await
            .unwrap_err()
            .code,
        codes::FORBIDDEN
    );

    // Events for people VietMeet never saw and for other types are recorded and ignored.
    let unknown = event(&format!("unknown-{tag}"), "consent.revoked", &org, "nobody");
    assert!(
        !deliver(&unknown)
            .await
            .json::<WebhookAck>()
            .await
            .unwrap()
            .duplicate
    );
    let other = event(
        &format!("other-{tag}"),
        "something.else",
        &org,
        &org.admin_sub,
    );
    assert_eq!(deliver(&other).await.status(), 200);
    client.me(&org.admin.token).await.unwrap();
}

use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use hmac::{Hmac, Mac};
use serde_json::json;
use sha2::{Digest, Sha256};
use vietmeet_client::{HttpV1Client, V1Client};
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
    let sign_in = async |sub: &str, name: &str, admin: bool| {
        let identity = FecoIdentity {
            org_id: id.clone(),
            org_name: Some(format!("Công ty {suffix}")),
            sub: sub.into(),
            name: name.into(),
            email: format!("{sub}-{suffix}@example.test"),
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
    let member_sub = format!("member-{suffix}");
    Org {
        admin: sign_in("admin", "Quản trị", true).await,
        member: sign_in(&member_sub, "Thành viên", false).await,
        member_sub,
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
        email: format!("{sub}-{}@example.test", org.suffix),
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
async fn non_administrator() {
    let client = &HttpV1Client::new(&url()).unwrap();
    let org = org(client).await;

    let before = client.policies(&org.admin.token).await.unwrap();
    assert_eq!(
        client
            .set_policies(
                &org.member.token,
                Policies {
                    lobby_default: LobbyMode::Everyone,
                    ..before
                }
            )
            .await
            .unwrap_err()
            .code,
        codes::FORBIDDEN
    );
    assert_eq!(client.policies(&org.admin.token).await.unwrap(), before);
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn invalid_value() {
    let client = &HttpV1Client::new(&url()).unwrap();
    let org = org(client).await;

    let before = client.policies(&org.admin.token).await.unwrap();
    assert_eq!(
        client
            .set_policies(
                &org.admin.token,
                Policies {
                    quota_gb: -1.0,
                    ..before
                }
            )
            .await
            .unwrap_err()
            .code,
        codes::INVALID_REQUEST
    );
    assert_eq!(client.policies(&org.admin.token).await.unwrap(), before);
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn change_the_lobby_default() {
    let client = &HttpV1Client::new(&url()).unwrap();
    let org = org(client).await;
    let valid = client.policies(&org.admin.token).await.unwrap();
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
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn policy_forbids_recording() {
    let client = &HttpV1Client::new(&url()).unwrap();
    let org = org(client).await;
    let saved = client.policies(&org.admin.token).await.unwrap();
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
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn quota_reached() {
    let client = &HttpV1Client::new(&url()).unwrap();
    let org = org(client).await;

    let chat = conversation(client, &org).await;
    let saved = client.policies(&org.admin.token).await.unwrap();
    client
        .set_policies(
            &org.admin.token,
            Policies {
                quota_gb: 0.00002,
                ..saved
            },
        )
        .await
        .unwrap();
    begin_upload(client, &org.member.token, &chat, "one.pdf", &[1; 12_000])
        .await
        .unwrap();
    assert_eq!(
        begin_upload(client, &org.admin.token, &chat, "two.pdf", &[2; 12_000])
            .await
            .unwrap_err()
            .code,
        codes::QUOTA_EXCEEDED
    );
    begin_upload(client, &org.admin.token, &chat, "small.pdf", &[3; 5_000])
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn bad_signature() {
    let client = &HttpV1Client::new(&url()).unwrap();
    let org = org(client).await;
    let tag = org.suffix.clone();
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
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn consent_revoked() {
    let client = &HttpV1Client::new(&url()).unwrap();
    let org = org(client).await;
    let tag = org.suffix.clone();
    let revoke = event(
        &format!("revoke-{tag}"),
        "consent.revoked",
        &org,
        &org.member_sub,
    );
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
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn same_event_delivered_twice() {
    let client = &HttpV1Client::new(&url()).unwrap();
    let org = org(client).await;
    let tag = org.suffix.clone();
    let revoke = event(
        &format!("revoke-{tag}"),
        "consent.revoked",
        &org,
        &org.member_sub,
    );

    let ack: WebhookAck = deliver(&revoke)
        .await
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(!ack.duplicate);
    let back = again(client, &org, &org.member_sub, "Thành viên").await;
    let ack: WebhookAck = deliver(&revoke).await.json().await.unwrap();
    assert!(ack.duplicate);
    client.me(&back.token).await.unwrap();
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn user_deleted() {
    let client = &HttpV1Client::new(&url()).unwrap();
    let org = org(client).await;
    let tag = org.suffix.clone();
    let back = &org.member;
    let chat = conversation(client, &org).await;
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
}

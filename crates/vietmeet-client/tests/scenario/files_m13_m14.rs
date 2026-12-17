use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use sha2::{Digest, Sha256};
use vietmeet_client::{HttpV1Client, V1Client};
use vietmeet_core::v1::*;

fn http() -> HttpV1Client {
    HttpV1Client::new(&std::env::var("VIETMEET_API_URL").expect("Compose API URL")).unwrap()
}

async fn person(client: &dyn V1Client) -> Session {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let seq = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    client
        .dev_sign_in(DevSignIn {
            display_name: "Files tester".into(),
            email: format!("m13-{now}-{seq}@example.test"),
        })
        .await
        .unwrap()
}

async fn group(client: &dyn V1Client, owner: &Session, guest: &Session) -> String {
    let second_guest = person(client).await;
    client
        .create_conversation(
            &owner.token,
            CreateConversation {
                kind: ConversationKind::Group,
                member_ids: vec![guest.user.id.clone(), second_guest.user.id],
                title: Some("Files".into()),
            },
        )
        .await
        .unwrap()
        .summary
        .id
}

fn metadata(conversation: &str, name: &str, bytes: &[u8]) -> BeginFileUpload {
    BeginFileUpload {
        conversation_id: conversation.into(),
        name: name.into(),
        size: bytes.len() as u64,
        mime: "application/pdf".into(),
        sha256: format!("{:x}", Sha256::digest(bytes)),
    }
}

async fn uploaded(
    client: &dyn V1Client,
    token: &str,
    conversation: &str,
    name: &str,
    bytes: &[u8],
) -> FileUpload {
    let upload = client
        .begin_file_upload(token, metadata(conversation, name, bytes))
        .await
        .unwrap();
    client
        .put_file(token, &upload, bytes.to_vec())
        .await
        .unwrap();
    upload
}

async fn share(
    client: &dyn V1Client,
    token: &str,
    conversation: &str,
    upload: &FileUpload,
) -> Message {
    let mut message = SendMessage::new(format!("{}-{}", upload.file_id, upload.version), "");
    message.attachments.push(AttachmentRef {
        file_id: upload.file_id.clone(),
        version: upload.version,
    });
    let sent = client
        .send_message(token, conversation, message.clone())
        .await
        .unwrap();
    assert_eq!(
        client
            .send_message(token, conversation, message)
            .await
            .unwrap(),
        sent
    );
    sent
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn send_a_pdf_in_chat() {
    let client = &http();
    let owner = person(client).await;
    let member = person(client).await;
    let id = group(client, &owner, &member).await;
    let bytes = b"%PDF-1.7\0\xffVietMeet";
    let upload = uploaded(client, &owner.token, &id, "bao-cao.pdf", bytes).await;
    client
        .complete_file_upload(&owner.token, &upload.file_id, 1)
        .await
        .unwrap();
    let sent = share(client, &owner.token, &id, &upload).await;

    assert_eq!(sent.attachments[0].name, "bao-cao.pdf");
    assert_eq!(sent.attachments[0].size, bytes.len() as u64);
    assert_eq!(
        client
            .messages(&member.token, &id, None, None)
            .await
            .unwrap()[0]
            .attachments,
        sent.attachments
    );
    let link = client
        .file_download(&member.token, &upload.file_id, None)
        .await
        .unwrap();
    assert_eq!(client.get_file(&member.token, &link).await.unwrap(), bytes);
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn not_a_member() {
    let client = &http();
    let owner = person(client).await;
    let member = person(client).await;
    let id = group(client, &owner, &member).await;
    let bytes = b"%PDF-1.7\0\xffVietMeet";
    let upload = uploaded(client, &owner.token, &id, "bao-cao.pdf", bytes).await;
    client
        .complete_file_upload(&owner.token, &upload.file_id, 1)
        .await
        .unwrap();
    share(client, &owner.token, &id, &upload).await;

    let outsider = person(client).await;
    assert_eq!(
        client
            .file_download(&outsider.token, &upload.file_id, None)
            .await
            .unwrap_err()
            .code,
        codes::FILE_NOT_FOUND
    );
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn message_with_the_file_deleted() {
    let client = &http();
    let owner = person(client).await;
    let member = person(client).await;
    let id = group(client, &owner, &member).await;
    let bytes = b"%PDF-1.7\0\xffVietMeet";
    let upload = uploaded(client, &owner.token, &id, "bao-cao.pdf", bytes).await;
    client
        .complete_file_upload(&owner.token, &upload.file_id, 1)
        .await
        .unwrap();
    let sent = share(client, &owner.token, &id, &upload).await;

    assert_eq!(client.files(&member.token, &id).await.unwrap().len(), 1);
    client.delete_message(&owner.token, &sent.id).await.unwrap();
    assert!(client.files(&member.token, &id).await.unwrap().is_empty());
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn upload_interrupted() {
    let client = &http();
    let owner = person(client).await;
    let member = person(client).await;
    let id = group(client, &owner, &member).await;

    let bytes = b"report";
    let abandoned = client
        .begin_file_upload(&owner.token, metadata(&id, "bao-cao.pdf", bytes))
        .await
        .unwrap();
    assert_eq!(
        client
            .complete_file_upload(&owner.token, &abandoned.file_id, 1)
            .await
            .unwrap_err()
            .code,
        codes::UPLOAD_INCOMPLETE
    );
    assert!(client.files(&member.token, &id).await.unwrap().is_empty());
    assert!(
        client
            .messages(&member.token, &id, None, None)
            .await
            .unwrap()
            .is_empty()
    );
    client
        .abort_file_upload(&owner.token, &abandoned.file_id, 1)
        .await
        .unwrap();
    let upload = uploaded(client, &owner.token, &id, "bao-cao.pdf", bytes).await;
    client
        .complete_file_upload(&owner.token, &upload.file_id, 1)
        .await
        .unwrap();
    share(client, &owner.token, &id, &upload).await;
    assert_eq!(client.files(&member.token, &id).await.unwrap().len(), 1);
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn comment_on_a_file() {
    let client = &http();
    let owner = person(client).await;
    let member = person(client).await;
    let id = group(client, &owner, &member).await;
    let bytes = b"%PDF-1.7\0\xffVietMeet";
    let upload = uploaded(client, &owner.token, &id, "bao-cao.pdf", bytes).await;
    client
        .complete_file_upload(&owner.token, &upload.file_id, 1)
        .await
        .unwrap();
    share(client, &owner.token, &id, &upload).await;

    let comment = client
        .add_file_comment(
            &member.token,
            &upload.file_id,
            AddFileComment {
                body: "Trang 3 sai số".into(),
            },
        )
        .await
        .unwrap();
    assert_eq!(comment.body, "Trang 3 sai số");
    assert_eq!(comment.author.id, member.user.id);
    assert_eq!(
        client
            .file_comments(&owner.token, &upload.file_id)
            .await
            .unwrap(),
        vec![comment]
    );
    let feed = client
        .activity(&owner.token, ActivityQuery::default())
        .await
        .unwrap();
    assert!(
        feed.iter()
            .any(|item| item.kind == ActivityKind::FileComment
                && item.file_id.as_deref() == Some(upload.file_id.as_str())
                && item.actor.id == member.user.id)
    );
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn file_removed() {
    let client = &http();
    let owner = person(client).await;
    let member = person(client).await;
    let id = group(client, &owner, &member).await;
    let bytes = b"%PDF-1.7\0\xffVietMeet";
    let upload = uploaded(client, &owner.token, &id, "bao-cao.pdf", bytes).await;
    client
        .complete_file_upload(&owner.token, &upload.file_id, 1)
        .await
        .unwrap();
    let sent = share(client, &owner.token, &id, &upload).await;

    client.delete_message(&owner.token, &sent.id).await.unwrap();
    assert_eq!(
        client
            .add_file_comment(
                &member.token,
                &upload.file_id,
                AddFileComment {
                    body: "Trang 3 sai số".into()
                }
            )
            .await
            .unwrap_err()
            .code,
        codes::FILE_DELETED
    );
}

async fn channel(client: &dyn V1Client, token: &str) -> (String, String) {
    let team = client
        .create_team(
            token,
            CreateTeam {
                name: "File versions".into(),
                description: None,
            },
        )
        .await
        .unwrap();
    let channel = client
        .create_channel(
            token,
            &team.team.id,
            CreateChannel {
                name: "files".into(),
                private: true,
                member_ids: Vec::new(),
            },
        )
        .await
        .unwrap();
    (team.team.id, channel.id)
}
async fn post_file(
    client: &dyn V1Client,
    token: &str,
    channel: &str,
    name: &str,
    bytes: &[u8],
) -> FileUpload {
    let upload = uploaded(client, token, channel, name, bytes).await;
    client
        .complete_file_upload(token, &upload.file_id, upload.version)
        .await
        .unwrap();
    share(client, token, channel, &upload).await;
    upload
}
#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn channel_files_tab() {
    let client = &http();
    let user = person(client).await;
    let token = &user.token;

    let (_, id) = channel(client, token).await;
    for name in ["Plan.pdf", "Draft.pdf", "Budget.pdf"] {
        post_file(client, token, &id, name, b"pdf").await;
    }
    let files = client.files(token, &id).await.unwrap();
    assert!(files.iter().all(|file| file.uploaded_by.id == user.user.id
        && file.size == 3
        && !file.updated_at.is_empty()));
    assert_eq!(
        files
            .iter()
            .map(|file| file.name.as_str())
            .collect::<Vec<_>>(),
        ["Budget.pdf", "Draft.pdf", "Plan.pdf"]
    );
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn second_upload_with_the_same_name() {
    let client = &http();
    let user = person(client).await;
    let token = &user.token;

    let (_, id) = channel(client, token).await;
    let first = post_file(client, token, &id, "ke-hoach.xlsx", b"first").await;
    let second = post_file(client, token, &id, "ke-hoach.xlsx", b"second").await;
    assert_eq!(first.file_id, second.file_id);
    let files = client.files(token, &id).await.unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].current_version, 2);
    let old = client
        .file_download(token, &first.file_id, Some(1))
        .await
        .unwrap();
    assert_eq!(client.get_file(token, &old).await.unwrap(), b"first");
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn same_name_in_another_channel() {
    let client = &http();
    let user = person(client).await;
    let token = &user.token;

    let (team, id) = channel(client, token).await;
    let first = post_file(client, token, &id, "ke-hoach.xlsx", b"first").await;
    let other = client
        .create_channel(
            token,
            &team,
            CreateChannel {
                name: "other files".into(),
                private: true,
                member_ids: vec![],
            },
        )
        .await
        .unwrap();
    let second = post_file(client, token, &other.id, "ke-hoach.xlsx", b"second").await;
    assert_ne!(first.file_id, second.file_id);
    let files = client.files(token, &other.id).await.unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].current_version, 1);
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn caps_enforced_file_over_the_limit() {
    let client = &http();
    let owner = person(client).await;
    let member = person(client).await;
    let id = group(client, &owner, &member).await;

    assert_eq!(
        client
            .begin_file_upload(&owner.token, metadata(&id, "large.pdf", &[1; 17]))
            .await
            .unwrap_err()
            .code,
        codes::PAYLOAD_TOO_LARGE
    );
    let upload = uploaded(client, &owner.token, &id, "fits.pdf", &[1; 16]).await;
    client
        .abort_file_upload(&owner.token, &upload.file_id, 1)
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn caps_enforced_per_user() {
    let client = &http();
    let owner = person(client).await;
    let member = person(client).await;
    let id = group(client, &owner, &member).await;

    let upload = uploaded(client, &owner.token, &id, "part.pdf", &[1; 16]).await;
    assert_eq!(
        client
            .begin_file_upload(&owner.token, metadata(&id, "next.pdf", &[2; 5]))
            .await
            .unwrap_err()
            .code,
        codes::QUOTA_EXCEEDED
    );
    let other = client
        .begin_file_upload(&member.token, metadata(&id, "next.pdf", &[2; 5]))
        .await
        .unwrap();
    client
        .abort_file_upload(&member.token, &other.file_id, 1)
        .await
        .unwrap();
    client
        .abort_file_upload(&owner.token, &upload.file_id, 1)
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn caps_enforced_global() {
    let client = &http();
    let owner = person(client).await;
    let member = person(client).await;
    let id = group(client, &owner, &member).await;

    let a = client
        .begin_file_upload(&owner.token, metadata(&id, "a.pdf", &[1; 16]))
        .await
        .unwrap();
    let b = client
        .begin_file_upload(&member.token, metadata(&id, "b.pdf", &[2; 14]))
        .await
        .unwrap();
    assert_eq!(
        client
            .begin_file_upload(&member.token, metadata(&id, "c.pdf", &[3]))
            .await
            .unwrap_err()
            .code,
        codes::QUOTA_EXCEEDED
    );
    client
        .abort_file_upload(&owner.token, &a.file_id, 1)
        .await
        .unwrap();
    let c = client
        .begin_file_upload(&member.token, metadata(&id, "c.pdf", &[3]))
        .await
        .unwrap();
    client
        .abort_file_upload(&member.token, &b.file_id, 1)
        .await
        .unwrap();
    client
        .abort_file_upload(&member.token, &c.file_id, 1)
        .await
        .unwrap();
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn caps_enforced_rate_limit() {
    let client = &http();
    let owner = person(client).await;
    let member = person(client).await;
    let id = group(client, &owner, &member).await;

    for name in ["a.pdf", "b.pdf", "c.pdf"] {
        let upload = client
            .begin_file_upload(&owner.token, metadata(&id, name, &[1]))
            .await
            .unwrap();
        client
            .abort_file_upload(&owner.token, &upload.file_id, 1)
            .await
            .unwrap();
    }
    assert_eq!(
        client
            .begin_file_upload(&owner.token, metadata(&id, "d.pdf", &[1]))
            .await
            .unwrap_err()
            .code,
        codes::RATE_LIMITED
    );
}

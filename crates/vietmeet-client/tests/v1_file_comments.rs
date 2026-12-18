//! M14 file versions and comments: the fixture and the API behave the same.
use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use sha2::{Digest, Sha256};
use vietmeet_client::{FakeV1Client, HttpV1Client, V1Client, V1Socket};
use vietmeet_core::v1::*;

async fn person(client: &dyn V1Client, name: &str) -> Session {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let seq = SEQUENCE.fetch_add(1, Ordering::Relaxed);
    client
        .dev_sign_in(DevSignIn {
            display_name: name.into(),
            email: format!("m14-{now}-{seq}@example.test"),
        })
        .await
        .unwrap()
}

async fn upload_and_share(
    client: &dyn V1Client,
    token: &str,
    conversation: &str,
    name: &str,
    bytes: &[u8],
) -> (FileUpload, Message) {
    let upload = client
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
        .unwrap();
    client
        .put_file(token, &upload, bytes.to_vec())
        .await
        .unwrap();
    client
        .complete_file_upload(token, &upload.file_id, upload.version)
        .await
        .unwrap();
    let mut message = SendMessage::new(format!("{}-{}", upload.file_id, upload.version), "");
    message.attachments.push(AttachmentRef {
        file_id: upload.file_id.clone(),
        version: upload.version,
    });
    let sent = client
        .send_message(token, conversation, message)
        .await
        .unwrap();
    (upload, sent)
}

async fn next_event(socket: &mut V1Socket) -> ServerEvent {
    loop {
        let event = tokio::time::timeout(Duration::from_secs(3), socket.recv())
            .await
            .expect("event in time")
            .unwrap()
            .expect("socket open");
        if matches!(
            event,
            ServerEvent::ConversationEvent {
                event: ConversationEvent::FileComment { .. },
                ..
            } | ServerEvent::ActivityCreated { .. }
        ) {
            return event;
        }
    }
}

async fn flow(client: &dyn V1Client) {
    let owner = person(client, "Uploader").await;
    let member = person(client, "Reviewer").await;
    let outsider = person(client, "Outsider").await;
    let team = client
        .create_team(
            &owner.token,
            CreateTeam {
                name: "File comments".into(),
                description: None,
            },
        )
        .await
        .unwrap();
    client
        .add_team_member(
            &owner.token,
            &team.team.id,
            AddTeamMember {
                user_id: member.user.id.clone(),
                role: TeamRole::Member,
            },
        )
        .await
        .unwrap();
    let channel = client
        .create_channel(
            &owner.token,
            &team.team.id,
            CreateChannel {
                name: "files".into(),
                private: true,
                member_ids: vec![member.user.id.clone()],
            },
        )
        .await
        .unwrap();
    let id = channel.id;

    let (first, first_message) =
        upload_and_share(client, &owner.token, &id, "Plan.pdf", b"one").await;
    let (second, _) = upload_and_share(client, &owner.token, &id, "plan.PDF", b"second").await;
    assert_eq!(
        (first.file_id.as_str(), second.version),
        (second.file_id.as_str(), 2)
    );
    let file = first.file_id;

    // Versions: newest first, v1 stays downloadable.
    let versions = client.file_versions(&member.token, &file).await.unwrap();
    assert_eq!(
        versions
            .iter()
            .map(|v| (v.version, v.size))
            .collect::<Vec<_>>(),
        [(2, 6), (1, 3)]
    );
    assert_eq!(versions[0].uploaded_by.id, owner.user.id);
    let old = client
        .file_download(&member.token, &file, Some(1))
        .await
        .unwrap();
    assert_eq!(client.get_file(&member.token, &old).await.unwrap(), b"one");

    // Outsiders cannot tell the file exists; unknown ids look the same.
    for token in [&outsider.token] {
        for code in [
            client.file_versions(token, &file).await.unwrap_err().code,
            client.file_comments(token, &file).await.unwrap_err().code,
            client
                .add_file_comment(token, &file, AddFileComment { body: "hi".into() })
                .await
                .unwrap_err()
                .code,
        ] {
            assert_eq!(code, codes::FILE_NOT_FOUND);
        }
    }

    // Comments: validation, order, event and an Activity item for the uploader.
    assert!(
        client
            .file_comments(&owner.token, &file)
            .await
            .unwrap()
            .is_empty()
    );
    let mut owner_socket = client.socket(&owner.token).await.unwrap();
    owner_socket.recv().await.unwrap();
    let mut member_socket = client.socket(&member.token).await.unwrap();
    member_socket.recv().await.unwrap();
    for body in ["", "   ", "a\0b"] {
        assert_eq!(
            client
                .add_file_comment(&member.token, &file, AddFileComment { body: body.into() })
                .await
                .unwrap_err()
                .code,
            codes::INVALID_REQUEST
        );
    }
    let too_long = "x".repeat(MAX_BODY_BYTES + 1);
    assert_eq!(
        client
            .add_file_comment(&member.token, &file, AddFileComment { body: too_long })
            .await
            .unwrap_err()
            .code,
        codes::INVALID_REQUEST
    );
    let comment = client
        .add_file_comment(
            &member.token,
            &file,
            AddFileComment {
                body: "  Looks good  ".into(),
            },
        )
        .await
        .unwrap();
    assert_eq!(comment.body, "Looks good");
    assert_eq!(comment.author.id, member.user.id);
    assert_eq!(comment.file_id, file);
    let reply = client
        .add_file_comment(
            &owner.token,
            &file,
            AddFileComment {
                body: "Thanks".into(),
            },
        )
        .await
        .unwrap();
    assert_eq!(
        client.file_comments(&owner.token, &file).await.unwrap(),
        vec![comment.clone(), reply.clone()]
    );

    // The uploader hears about the reviewer's comment in the feed and on the socket.
    let mut kinds = Vec::new();
    for _ in 0..2 {
        match next_event(&mut owner_socket).await {
            ServerEvent::ConversationEvent {
                event:
                    ConversationEvent::FileComment {
                        comment: c,
                        file_id,
                    },
                ..
            } => {
                assert_eq!(file_id, file);
                kinds.push(c.body);
            }
            ServerEvent::ActivityCreated { item } => {
                assert_eq!(item.kind, ActivityKind::FileComment);
                assert_eq!(item.file_id.as_deref(), Some(file.as_str()));
                assert_eq!(item.actor.id, member.user.id);
                assert_eq!(item.preview, "Looks good");
                kinds.push("activity".into());
            }
            other => panic!("unexpected {other:?}"),
        }
    }
    kinds.sort();
    assert_eq!(kinds, ["Looks good", "activity"]);
    let feed = client
        .activity(&owner.token, ActivityQuery::default())
        .await
        .unwrap();
    let items: Vec<_> = feed
        .iter()
        .filter(|item| item.kind == ActivityKind::FileComment)
        .collect();
    assert_eq!(items.len(), 1, "own comments never notify");
    assert_eq!(items[0].conversation_id.as_deref(), Some(id.as_str()));
    // The reviewer gets the event too but no Activity item.
    assert!(matches!(
        next_event(&mut member_socket).await,
        ServerEvent::ConversationEvent { .. }
    ));
    assert!(
        client
            .activity(&member.token, ActivityQuery::default())
            .await
            .unwrap()
            .iter()
            .all(|item| item.kind != ActivityKind::FileComment)
    );

    // Deleting the message that shared v1 hides only that version.
    client
        .delete_message(&owner.token, &first_message.id)
        .await
        .unwrap();
    let versions = client.file_versions(&member.token, &file).await.unwrap();
    assert_eq!(versions.iter().map(|v| v.version).collect::<Vec<_>>(), [2]);

    // Once nothing is shared any more the file is gone: 410 for everything but the download.
    let sent = client
        .messages(&owner.token, &id, None, None)
        .await
        .unwrap();
    for message in sent.iter().filter(|m| !m.attachments.is_empty()) {
        client
            .delete_message(&owner.token, &message.id)
            .await
            .unwrap();
    }
    for code in [
        client
            .file_versions(&member.token, &file)
            .await
            .unwrap_err()
            .code,
        client
            .file_comments(&member.token, &file)
            .await
            .unwrap_err()
            .code,
        client
            .add_file_comment(
                &member.token,
                &file,
                AddFileComment {
                    body: "late".into(),
                },
            )
            .await
            .unwrap_err()
            .code,
    ] {
        assert_eq!(code, codes::FILE_DELETED);
    }
}

#[tokio::test]
async fn fixture_file_comments() {
    flow(&FakeV1Client::default()).await;
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn api_file_comments() {
    let url = std::env::var("VIETMEET_API_URL").expect("Compose API URL");
    flow(&HttpV1Client::new(&url).unwrap()).await;
}

/// An upload that was never shared in a message is not commentable.
async fn unshared(client: &dyn V1Client) {
    let owner = person(client, "Uploader").await;
    let conversation = client
        .create_conversation(
            &owner.token,
            CreateConversation {
                kind: ConversationKind::Group,
                member_ids: vec![
                    person(client, "A").await.user.id,
                    person(client, "B").await.user.id,
                ],
                title: Some("Unshared".into()),
            },
        )
        .await
        .unwrap()
        .summary
        .id;
    let bytes = b"draft";
    let upload = client
        .begin_file_upload(
            &owner.token,
            BeginFileUpload {
                conversation_id: conversation,
                name: "draft.pdf".into(),
                size: bytes.len() as u64,
                mime: "application/pdf".into(),
                sha256: format!("{:x}", Sha256::digest(bytes)),
            },
        )
        .await
        .unwrap();
    for code in [
        client
            .file_versions(&owner.token, &upload.file_id)
            .await
            .unwrap_err()
            .code,
        client
            .add_file_comment(
                &owner.token,
                &upload.file_id,
                AddFileComment { body: "x".into() },
            )
            .await
            .unwrap_err()
            .code,
    ] {
        assert_eq!(code, codes::FILE_NOT_FOUND);
    }
}

#[tokio::test]
async fn fixture_unshared_file_has_no_comments() {
    unshared(&FakeV1Client::default()).await;
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn api_unshared_file_has_no_comments() {
    let url = std::env::var("VIETMEET_API_URL").expect("Compose API URL");
    unshared(&HttpV1Client::new(&url).unwrap()).await;
}

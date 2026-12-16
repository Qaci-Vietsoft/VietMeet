//! M13 Files API and storage accounting against Compose MinIO.
use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use sha2::{Digest, Sha256};
use vietmeet_client::{FakeV1Client, HttpV1Client, V1Client};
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

async fn flow(client: &dyn V1Client) {
    let owner = person(client).await;
    let member = person(client).await;
    let outsider = person(client).await;
    let id = group(client, &owner, &member).await;
    let bytes = b"%PDF-1.7\0\xffVietMeet";
    let upload = uploaded(client, &owner.token, &id, "Báo cáo.pdf", bytes).await;
    assert_eq!(
        client
            .complete_file_upload(&outsider.token, &upload.file_id, 1)
            .await
            .unwrap_err()
            .code,
        codes::FILE_NOT_FOUND
    );
    let before = client.files(&member.token, &id).await.unwrap();
    assert!(before.is_empty());
    let file = client
        .complete_file_upload(&owner.token, &upload.file_id, 1)
        .await
        .unwrap();
    assert_eq!(
        client
            .complete_file_upload(&owner.token, &upload.file_id, 1)
            .await
            .unwrap(),
        file
    );
    let sent = share(client, &owner.token, &id, &upload).await;
    assert_eq!(sent.attachments[0].name, "Báo cáo.pdf");
    assert_eq!(sent.attachments[0].size, bytes.len() as u64);
    assert_eq!(
        client.files(&member.token, &id).await.unwrap(),
        vec![file.clone()]
    );
    let query = SearchQuery {
        q: "bao cao".into(),
        kind: Some(SearchKind::Files),
        ..Default::default()
    };
    assert_eq!(
        client
            .search(&member.token, query.clone())
            .await
            .unwrap()
            .files,
        vec![file]
    );
    assert!(
        client
            .search(&outsider.token, query)
            .await
            .unwrap()
            .files
            .is_empty()
    );
    assert_eq!(
        client.files(&outsider.token, &id).await.unwrap_err().code,
        codes::CONVERSATION_NOT_FOUND
    );
    assert_eq!(
        client
            .file_download(&outsider.token, &upload.file_id, None)
            .await
            .unwrap_err()
            .code,
        codes::FILE_NOT_FOUND
    );
    let link = client
        .file_download(&member.token, &upload.file_id, None)
        .await
        .unwrap();
    assert_eq!(
        client
            .get_file(&outsider.token, &link)
            .await
            .unwrap_err()
            .code,
        codes::FILE_NOT_FOUND
    );
    assert_eq!(client.get_file(&member.token, &link).await.unwrap(), bytes);
    assert_eq!(
        client.get_file("", &link).await.unwrap_err().code,
        codes::INVALID_TOKEN
    );
    let other = group(client, &owner, &outsider).await;
    let mut cross_chat = SendMessage::new("cross-chat", "");
    cross_chat.attachments.push(AttachmentRef {
        file_id: upload.file_id,
        version: 1,
    });
    assert_eq!(
        client
            .send_message(&owner.token, &other, cross_chat)
            .await
            .unwrap_err()
            .code,
        codes::FILE_NOT_FOUND
    );
    client.delete_message(&owner.token, &sent.id).await.unwrap();
    assert!(client.files(&member.token, &id).await.unwrap().is_empty());
    client
        .remove_member(&owner.token, &id, &member.user.id)
        .await
        .unwrap();
    assert_eq!(
        client
            .get_file(&member.token, &link)
            .await
            .unwrap_err()
            .code,
        codes::FILE_NOT_FOUND
    );
}

async fn channel_flow(client: &dyn V1Client) {
    let user = person(client).await;
    let token = &user.token;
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
    let first = uploaded(client, token, &channel.id, "Plan.pdf", b"first").await;
    client
        .complete_file_upload(token, &first.file_id, 1)
        .await
        .unwrap();
    share(client, token, &channel.id, &first).await;
    let second = uploaded(client, token, &channel.id, "PLAN.PDF", b"second").await;
    assert_eq!(first.file_id, second.file_id);
    assert_eq!(second.version, 2);
    let current = client
        .complete_file_upload(token, &second.file_id, 2)
        .await
        .unwrap();
    let sent = share(client, token, &channel.id, &second).await;
    assert_eq!(
        client.files(token, &channel.id).await.unwrap(),
        vec![current]
    );
    let old = client
        .file_download(token, &first.file_id, Some(1))
        .await
        .unwrap();
    assert_eq!(client.get_file(token, &old).await.unwrap(), b"first");
    client.delete_message(token, &sent.id).await.unwrap();
    assert_eq!(
        client.files(token, &channel.id).await.unwrap()[0].current_version,
        1
    );
    for name in ["Draft.pdf", "Budget.pdf"] {
        let upload = uploaded(client, token, &channel.id, name, b"pdf").await;
        client
            .complete_file_upload(token, &upload.file_id, 1)
            .await
            .unwrap();
        share(client, token, &channel.id, &upload).await;
    }
    let files = client.files(token, &channel.id).await.unwrap();
    assert_eq!(
        files
            .iter()
            .map(|file| file.name.as_str())
            .collect::<Vec<_>>(),
        ["Budget.pdf", "Draft.pdf", "Plan.pdf"]
    );
    let separate_channel = client
        .create_channel(
            token,
            &team.team.id,
            CreateChannel {
                name: "other files".into(),
                private: true,
                member_ids: Vec::new(),
            },
        )
        .await
        .unwrap();
    let independent = uploaded(client, token, &separate_channel.id, "Plan.pdf", b"other").await;
    assert_ne!(independent.file_id, first.file_id);
    assert_eq!(independent.version, 1);
}

#[tokio::test]
async fn fixture_files() {
    let client = FakeV1Client::default();
    flow(&client).await;
    channel_flow(&client).await;
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn api_files_round_trip() {
    let client = http();
    flow(&client).await;
    channel_flow(&client).await;
}

#[tokio::test]
#[ignore = "requires the isolated Files caps Compose API"]
async fn caps_enforced() {
    let client = http();
    let owner = person(&client).await;
    let other = person(&client).await;
    let third = person(&client).await;
    let fourth = person(&client).await;
    let id = group(&client, &owner, &other).await;
    client
        .add_members(
            &owner.token,
            &id,
            AddMembers {
                user_ids: vec![third.user.id.clone(), fourth.user.id.clone()],
            },
        )
        .await
        .unwrap();
    let begin = |user: &Session, bytes: &[u8]| {
        let token = user.token.clone();
        let input = metadata(&id, "cap.pdf", bytes);
        let client = &client;
        async move { client.begin_file_upload(&token, input).await }
    };
    assert_eq!(
        begin(&owner, &[1; 17]).await.unwrap_err().code,
        codes::PAYLOAD_TOO_LARGE
    );
    let first = begin(&owner, &[1; 16]).await.unwrap();
    assert_eq!(
        client
            .complete_file_upload(&owner.token, &first.file_id, 1)
            .await
            .unwrap_err()
            .code,
        codes::UPLOAD_INCOMPLETE
    );
    assert_eq!(
        client
            .put_file(&owner.token, &first, vec![1; 17])
            .await
            .unwrap_err()
            .code,
        codes::PAYLOAD_TOO_LARGE
    );
    assert_eq!(
        client
            .put_file(&owner.token, &first, vec![2; 16])
            .await
            .unwrap_err()
            .code,
        codes::INVALID_REQUEST
    );
    client
        .put_file(&owner.token, &first, vec![1; 16])
        .await
        .unwrap();
    client
        .put_file(&owner.token, &first, vec![1; 16])
        .await
        .unwrap();
    assert_eq!(
        begin(&owner, &[1; 5]).await.unwrap_err().code,
        codes::QUOTA_EXCEEDED
    );
    let (left, right) = tokio::join!(begin(&other, &[2; 14]), begin(&third, &[2; 14]));
    let (winner, pending) = match (left, right) {
        (Ok(upload), Err(error)) => {
            assert_eq!(error.code, codes::QUOTA_EXCEEDED);
            (&other, upload)
        }
        (Err(error), Ok(upload)) => {
            assert_eq!(error.code, codes::QUOTA_EXCEEDED);
            (&third, upload)
        }
        results => panic!("one reservation must fit: {results:?}"),
    };
    assert_eq!(
        begin(&fourth, &[3]).await.unwrap_err().code,
        codes::QUOTA_EXCEEDED
    );
    client
        .put_file(&winner.token, &pending, vec![2; 14])
        .await
        .unwrap();
    client
        .abort_file_upload(&winner.token, &pending.file_id, 1)
        .await
        .unwrap();
    assert_eq!(
        client
            .complete_file_upload(&winner.token, &pending.file_id, 1)
            .await
            .unwrap_err()
            .code,
        codes::FILE_NOT_FOUND
    );

    let a = begin(&fourth, &[3]).await.unwrap();
    let b = begin(&fourth, &[3]).await.unwrap();
    let c = begin(&fourth, &[3]).await.unwrap();
    assert_eq!(
        begin(&fourth, &[3]).await.unwrap_err().code,
        codes::RATE_LIMITED
    );
    client
        .complete_file_upload(&owner.token, &first.file_id, 1)
        .await
        .unwrap();
    // Each reserved PUT still fits once the last Class A slot has been booked.
    client.put_file(&fourth.token, &b, vec![3]).await.unwrap();
    client.put_file(&fourth.token, &c, vec![3]).await.unwrap();
    let uploaded = b;
    assert_eq!(
        begin(&owner, &[1]).await.unwrap_err().code,
        codes::QUOTA_EXCEEDED
    );
    client
        .abort_file_upload(&fourth.token, &a.file_id, 1)
        .await
        .unwrap();
    let (reservation, reservation_token, denied) =
        match tokio::join!(begin(&owner, &[1]), begin(&third, &[1])) {
            (Ok(upload), Err(error)) => (upload, &owner.token, error),
            (Err(error), Ok(upload)) => (upload, &third.token, error),
            results => panic!("one Class A reservation must fit: {results:?}"),
        };
    assert_eq!(denied.code, codes::QUOTA_EXCEEDED);
    share(&client, &owner.token, &id, &first).await;
    let link = client
        .file_download(&owner.token, &first.file_id, None)
        .await
        .unwrap();
    let (one, two, three, four) = tokio::join!(
        client.get_file(&owner.token, &link),
        client.get_file(&owner.token, &link),
        client.get_file(&owner.token, &link),
        client.get_file(&owner.token, &link),
    );
    let results = [one, two, three, four];
    assert_eq!(
        results
            .iter()
            .filter(|result| result.as_ref().is_ok_and(|bytes| bytes == &[1; 16]))
            .count(),
        3
    );
    assert_eq!(
        results
            .iter()
            .filter(|result| result
                .as_ref()
                .is_err_and(|error| error.code == codes::QUOTA_EXCEEDED))
            .count(),
        1
    );
    assert_eq!(
        client
            .complete_file_upload(&fourth.token, &uploaded.file_id, 1)
            .await
            .unwrap_err()
            .code,
        codes::QUOTA_EXCEEDED
    );
    tokio::time::sleep(Duration::from_secs(6)).await;
    assert_eq!(
        client.get_file(&owner.token, &link).await.unwrap_err().code,
        codes::FILE_NOT_FOUND
    );
    assert_eq!(
        client
            .put_file(reservation_token, &reservation, vec![1])
            .await
            .unwrap_err()
            .code,
        codes::FILE_NOT_FOUND
    );
    // The expired, unused ticket frees its reserved PUT slot once cleanup confirms deletion.
    tokio::time::timeout(Duration::from_secs(25), async {
        loop {
            match begin(&other, &[4]).await {
                Ok(_) => break,
                Err(error) => assert_eq!(error.code, codes::QUOTA_EXCEEDED),
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    })
    .await
    .expect("sweeper released an expired reservation");
}

async fn minio(
    method: reqwest::Method,
    key: &str,
    query: &str,
    body: &[u8],
    authenticated: bool,
) -> reqwest::Response {
    use chrono::{DateTime, Utc};
    use hmac::{Hmac, Mac};

    fn sign(key: &[u8], value: &str) -> Vec<u8> {
        let mut mac = Hmac::<Sha256>::new_from_slice(key).unwrap();
        mac.update(value.as_bytes());
        mac.finalize().into_bytes().to_vec()
    }

    // The test port identifies a local, disposable endpoint. The bucket has fixture credentials.
    let port: u16 = std::env::var("VIETMEET_MINIO_TEST_PORT")
        .expect("local MinIO test port")
        .parse()
        .unwrap();
    let authority = format!("127.0.0.1:{port}");
    let path = format!("/vietmeet-files{key}");
    let mut url = reqwest::Url::parse(&format!("http://{authority}{path}")).unwrap();
    if !query.is_empty() {
        url.set_query(Some(query));
    }
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    let mut request = client.request(method.clone(), url);
    if authenticated {
        let now = DateTime::<Utc>::from(SystemTime::now());
        let day = now.format("%Y%m%d");
        let timestamp = now.format("%Y%m%dT%H%M%SZ");
        let scope = format!("{day}/us-east-1/s3/aws4_request");
        let digest = format!("{:x}", Sha256::digest(body));
        let headers = "host;x-amz-content-sha256;x-amz-date";
        let canonical = format!(
            "{method}\n{path}\n{query}\nhost:{authority}\nx-amz-content-sha256:{digest}\nx-amz-date:{timestamp}\n\n{headers}\n{digest}"
        );
        let input = format!(
            "AWS4-HMAC-SHA256\n{timestamp}\n{scope}\n{:x}",
            Sha256::digest(canonical)
        );
        let mut key = b"AWS4vietmeet-local-storage".to_vec();
        for part in [&day.to_string(), "us-east-1", "s3", "aws4_request"] {
            key = sign(&key, part);
        }
        let signature: String = sign(&key, &input)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        request = request
            .header("x-amz-content-sha256", digest)
            .header("x-amz-date", timestamp.to_string())
            .header("Authorization", format!("AWS4-HMAC-SHA256 Credential=vietmeetlocal/{scope},SignedHeaders={headers},Signature={signature}"));
    }
    request.body(body.to_vec()).send().await.unwrap()
}

#[tokio::test]
#[ignore = "requires local Compose MinIO"]
async fn api_rechecks_size_and_deletes_rejected_objects() {
    use reqwest::{Method, StatusCode};

    let client = http();
    let owner = person(&client).await;
    let member = person(&client).await;
    let id = group(&client, &owner, &member).await;
    let upload = uploaded(&client, &owner.token, &id, "oversize.pdf", b"10").await;
    let listing = minio(Method::GET, "", "list-type=2", b"", true)
        .await
        .error_for_status()
        .unwrap()
        .text()
        .await
        .unwrap();
    let key = listing
        .split("<Key>")
        .filter_map(|row| row.split_once("</Key>"))
        .map(|(key, _)| key)
        .find(|key| key.ends_with(&format!("/file/{}/v1", upload.file_id)))
        .unwrap();
    let path = format!("/{key}");
    assert_eq!(
        minio(Method::GET, &path, "", b"", false).await.status(),
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        minio(Method::PUT, &path, "", b"too large", true)
            .await
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        client
            .complete_file_upload(&owner.token, &upload.file_id, 1)
            .await
            .unwrap_err()
            .code,
        codes::PAYLOAD_TOO_LARGE
    );
    assert_eq!(
        minio(Method::GET, &path, "", b"", true).await.status(),
        StatusCode::NOT_FOUND
    );
    assert!(client.files(&member.token, &id).await.unwrap().is_empty());
}

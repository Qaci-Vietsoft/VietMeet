use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures_util::{SinkExt, StreamExt};
use reqwest::{Client, StatusCode};
use serde_json::json;
use tokio::time::timeout;
use tokio_tungstenite::{
    connect_async,
    tungstenite::{Message as Frame, client::IntoClientRequest, http::HeaderValue},
};
use vietmeet_client::{ApiError, FakeV1Client, HttpV1Client, V1Client, V1Socket};
use vietmeet_core::v1::*;

struct Stack {
    url: String,
    client: HttpV1Client,
    http: Client,
    run: u128,
}

impl Stack {
    fn new() -> Self {
        let url =
            std::env::var("VIETMEET_API_URL").unwrap_or_else(|_| "http://127.0.0.1:18080".into());
        Self {
            client: HttpV1Client::new(&url).unwrap(),
            http: Client::new(),
            url,
            run: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}/api/v1{path}", self.url.trim_end_matches('/'))
    }

    async fn sign_in(&self, key: &str, name: &str) -> Session {
        sign_in(&self.client, &format!("{key}-{}", self.run), name).await
    }
}

async fn sign_in(client: &dyn V1Client, key: &str, name: &str) -> Session {
    client
        .dev_sign_in(DevSignIn {
            display_name: name.into(),
            email: format!("{key}@example.test"),
        })
        .await
        .unwrap()
}

async fn expect_error(response: reqwest::Response, status: StatusCode, code: &str) {
    assert_eq!(response.status(), status);
    assert_eq!(response.json::<ApiError>().await.unwrap().code, code);
}

async fn next(socket: &mut V1Socket) -> ServerEvent {
    timeout(Duration::from_secs(5), socket.recv())
        .await
        .expect("socket event timed out")
        .unwrap()
        .expect("socket closed")
}

async fn find(socket: &mut V1Socket, predicate: impl Fn(&ServerEvent) -> bool) -> ServerEvent {
    timeout(Duration::from_secs(5), async {
        loop {
            let event = next(socket).await;
            if predicate(&event) {
                return event;
            }
        }
    })
    .await
    .expect("matching event timed out")
}

fn direct(other: &Session) -> CreateConversation {
    CreateConversation {
        kind: ConversationKind::Direct,
        member_ids: vec![other.user.id.clone()],
        title: None,
    }
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn identity_directory_and_revocation() {
    let stack = Stack::new();
    let c = &stack.client;
    expect_error(
        stack.http.get(stack.url("/me")).send().await.unwrap(),
        StatusCode::UNAUTHORIZED,
        codes::INVALID_TOKEN,
    )
    .await;
    expect_error(
        stack
            .http
            .post(stack.url("/auth/dev"))
            .json(&json!({
                "display_name": " ", "email": "bad"
            }))
            .send()
            .await
            .unwrap(),
        StatusCode::BAD_REQUEST,
        codes::INVALID_REQUEST,
    )
    .await;
    let bob = stack
        .sign_in("bob", &format!("Đức Trần {}", stack.run))
        .await;
    let another = stack.sign_in("bob", &bob.user.display_name).await;
    assert_eq!(bob.user, another.user);
    assert_ne!(bob.token, another.token);
    assert_eq!(c.me(&bob.token).await.unwrap(), bob.user);
    assert_eq!(c.user(&bob.token, &bob.user.id).await.unwrap(), bob.user);
    assert_eq!(
        c.users(&bob.token, &format!("duc tran {}", stack.run), Some(1))
            .await
            .unwrap(),
        std::slice::from_ref(&bob.user)
    );
    assert_eq!(
        c.user(&bob.token, "missing").await.unwrap_err().code,
        codes::USER_NOT_FOUND
    );

    let mut socket = c.socket(&bob.token).await.unwrap();
    let mut other_socket = c.socket(&another.token).await.unwrap();
    for socket in [&mut socket, &mut other_socket] {
        assert_eq!(
            next(socket).await,
            ServerEvent::Hello {
                user: bob.user.clone()
            }
        );
    }
    c.logout(&bob.token).await.unwrap();
    assert!(
        timeout(Duration::from_secs(5), socket.recv())
            .await
            .unwrap()
            .unwrap()
            .is_none()
    );
    assert_eq!(socket.close_code(), Some(CLOSE_SESSION_REVOKED));
    assert_eq!(
        c.me(&bob.token).await.unwrap_err().code,
        codes::INVALID_TOKEN
    );
    match c.socket(&bob.token).await {
        Ok(_) => panic!("revoked socket was accepted"),
        Err(error) => assert_eq!(error.code, codes::INVALID_TOKEN),
    }
    assert_eq!(c.me(&another.token).await.unwrap(), bob.user);
    let alice = stack.sign_in("alice", "Alice").await;
    c.create_conversation(&alice.token, direct(&another))
        .await
        .unwrap();
    assert!(matches!(
        next(&mut other_socket).await,
        ServerEvent::ConversationUpserted { .. }
    ));
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn direct_and_message_retries_live_delivery_and_catch_up() {
    let stack = Stack::new();
    let c = &stack.client;
    let alice = stack.sign_in("alice", "Alice").await;
    let bob = stack.sign_in("bob", "Bob").await;
    let bob_phone = stack.sign_in("bob", "Bob").await;
    let outsider = stack.sign_in("outsider", "Outsider").await;
    let mut laptop = c.socket(&bob.token).await.unwrap();
    let mut phone = c.socket(&bob_phone.token).await.unwrap();
    assert!(matches!(next(&mut laptop).await, ServerEvent::Hello { .. }));
    assert!(matches!(next(&mut phone).await, ServerEvent::Hello { .. }));

    let create = |token, request| {
        stack
            .http
            .post(stack.url("/conversations"))
            .bearer_auth(token)
            .json(&request)
            .send()
    };
    let (first, second) = tokio::join!(
        create(&alice.token, direct(&bob)),
        create(&bob.token, direct(&alice))
    );
    let (first, second) = (first.unwrap(), second.unwrap());
    assert!([first.status(), second.status()].contains(&StatusCode::CREATED));
    assert!([first.status(), second.status()].contains(&StatusCode::OK));
    let created: Conversation = first.json().await.unwrap();
    let other: Conversation = second.json().await.unwrap();
    let id = &created.summary.id;
    assert_eq!(&other.summary.id, id);
    assert_eq!(
        c.conversation(&bob.token, id).await.unwrap().members.len(),
        2
    );
    assert_eq!(c.conversations(&bob.token, None).await.unwrap()[0].id, *id);

    let path = format!("/conversations/{id}/messages");
    expect_error(
        stack
            .http
            .get(stack.url(&path))
            .bearer_auth(&outsider.token)
            .send()
            .await
            .unwrap(),
        StatusCode::NOT_FOUND,
        codes::CONVERSATION_NOT_FOUND,
    )
    .await;
    expect_error(
        stack
            .http
            .post(stack.url(&path))
            .bearer_auth(&outsider.token)
            .json(&SendMessage::new("outside", "refuse"))
            .send()
            .await
            .unwrap(),
        StatusCode::NOT_FOUND,
        codes::CONVERSATION_NOT_FOUND,
    )
    .await;
    for request in [
        SendMessage::new("nul", "a\0b"),
        SendMessage::new("a\0b", "hello"),
        SendMessage::new("x".repeat(MAX_CLIENT_ID_BYTES + 1), "hello"),
        SendMessage::new("big", "đ".repeat(MAX_BODY_BYTES / 2 + 1)),
        SendMessage::new("white", "   "),
    ] {
        expect_error(
            stack
                .http
                .post(stack.url(&path))
                .bearer_auth(&alice.token)
                .json(&request)
                .send()
                .await
                .unwrap(),
            StatusCode::BAD_REQUEST,
            codes::INVALID_REQUEST,
        )
        .await;
    }
    let request = SendMessage::new("repeat", "Chào buổi sáng");
    let send = || {
        stack
            .http
            .post(stack.url(&path))
            .bearer_auth(&alice.token)
            .json(&request)
            .send()
    };
    let (first, second) = tokio::join!(send(), send());
    let (first, second) = (first.unwrap(), second.unwrap());
    assert!([first.status(), second.status()].contains(&StatusCode::CREATED));
    assert!([first.status(), second.status()].contains(&StatusCode::OK));
    let message: Message = first.json().await.unwrap();
    assert_eq!(message, second.json::<Message>().await.unwrap());
    assert_eq!(message.seq, created.summary.last_seq + 1);
    for socket in [&mut laptop, &mut phone] {
        let event = find(socket, |event| {
            matches!(
                event,
                ServerEvent::ConversationEvent {
                    event: ConversationEvent::MessageCreated { .. },
                    ..
                }
            )
        })
        .await;
        assert_eq!(
            event,
            ServerEvent::ConversationEvent {
                conversation_id: id.clone(),
                seq: message.seq,
                event: ConversationEvent::MessageCreated {
                    message: Box::new(message.clone())
                },
            }
        );
    }
    drop(laptop);
    let (a, b) = tokio::join!(
        c.send_message(
            &alice.token,
            id,
            SendMessage::new("a", "first concurrent message")
        ),
        c.send_message(
            &bob.token,
            id,
            SendMessage::new("b", "second concurrent message")
        ),
    );
    let mut sent = [a.unwrap(), b.unwrap()];
    sent.sort_by_key(|m| m.seq);
    for item in &sent {
        assert_eq!(
            next(&mut phone).await,
            ServerEvent::ConversationEvent {
                conversation_id: id.clone(),
                seq: item.seq,
                event: ConversationEvent::MessageCreated {
                    message: Box::new(item.clone())
                },
            }
        );
    }
    let mut reconnected = c.socket(&bob.token).await.unwrap();
    assert!(matches!(
        next(&mut reconnected).await,
        ServerEvent::Hello { .. }
    ));
    let mut cursor = message.seq;
    for item in &sent {
        let page = c.events(&bob.token, id, cursor, Some(1)).await.unwrap();
        assert_eq!(
            page,
            [Event {
                seq: item.seq,
                event: ConversationEvent::MessageCreated {
                    message: Box::new(item.clone())
                }
            }]
        );
        assert_eq!(item.seq, cursor + 1);
        cursor = item.seq;
    }
    assert!(
        c.events(&bob.token, id, cursor, None)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        c.messages(&bob.token, id, None, Some(1)).await.unwrap(),
        [sent[1].clone()]
    );
    assert_eq!(
        c.messages(&bob.token, id, Some(sent[0].seq), None)
            .await
            .unwrap(),
        [message]
    );
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn group_membership_title_and_read_updates() {
    let stack = Stack::new();
    let c = &stack.client;
    let alice = stack.sign_in("alice", "Alice").await;
    let bob = stack.sign_in("bob", "Bob").await;
    let cam = stack.sign_in("cam", "Cam").await;
    let den = stack.sign_in("den", "Đen").await;
    let mut den_socket = c.socket(&den.token).await.unwrap();
    assert!(matches!(
        next(&mut den_socket).await,
        ServerEvent::Hello { .. }
    ));
    let create = |member_ids| CreateConversation {
        kind: ConversationKind::Group,
        member_ids,
        title: Some("Dự án Sen".into()),
    };
    assert_eq!(
        c.create_conversation(
            &alice.token,
            create(vec![
                bob.user.id.clone(),
                "00000000-0000-4000-8000-000000000000".into()
            ])
        )
        .await
        .unwrap_err()
        .code,
        codes::USER_NOT_FOUND
    );
    let group = c
        .create_conversation(
            &alice.token,
            create(vec![bob.user.id.clone(), cam.user.id.clone()]),
        )
        .await
        .unwrap();
    let id = &group.summary.id;
    let renamed = c
        .update_conversation(
            &alice.token,
            id,
            UpdateConversation {
                title: "Dự án Mai".into(),
            },
        )
        .await
        .unwrap();
    assert_eq!(renamed.summary.title.as_deref(), Some("Dự án Mai"));
    let title = c
        .events(&bob.token, id, group.summary.last_seq, None)
        .await
        .unwrap();
    assert_eq!(
        title,
        [Event {
            seq: group.summary.last_seq + 1,
            event: ConversationEvent::TitleUpdated {
                title: "Dự án Mai".into()
            }
        }]
    );
    c.add_members(
        &alice.token,
        id,
        AddMembers {
            user_ids: vec![den.user.id.clone()],
        },
    )
    .await
    .unwrap();
    let ServerEvent::ConversationUpserted { conversation } = next(&mut den_socket).await else {
        panic!("expected group upsert")
    };
    assert_eq!(conversation.member_count, 4);
    assert_eq!(conversation.id, *id);
    let message = c
        .send_message(&alice.token, id, SendMessage::new("read", "Nội dung"))
        .await
        .unwrap();
    assert_eq!(
        find(&mut den_socket, |event| matches!(
            event,
            ServerEvent::ConversationEvent {
                event: ConversationEvent::MessageCreated { .. },
                ..
            }
        ))
        .await,
        ServerEvent::ConversationEvent {
            conversation_id: id.clone(),
            seq: message.seq,
            event: ConversationEvent::MessageCreated {
                message: Box::new(message.clone())
            },
        }
    );
    let den_phone = stack.sign_in("den", "Đen").await;
    c.read(&den_phone.token, id, ReadCursor { seq: message.seq })
        .await
        .unwrap();
    assert_eq!(
        next(&mut den_socket).await,
        ServerEvent::ReadUpdated {
            conversation_id: id.clone(),
            read_seq: message.seq
        }
    );
    c.read(&den_phone.token, id, ReadCursor { seq: 0 })
        .await
        .unwrap();
    assert_eq!(
        c.conversation(&den.token, id)
            .await
            .unwrap()
            .summary
            .read_seq,
        message.seq
    );
    assert_eq!(
        c.conversation(&bob.token, id)
            .await
            .unwrap()
            .summary
            .read_seq,
        0
    );

    c.remove_member(&alice.token, id, &den.user.id)
        .await
        .unwrap();
    assert_eq!(
        next(&mut den_socket).await,
        ServerEvent::ConversationRemoved {
            conversation_id: id.clone()
        }
    );
    assert_eq!(
        c.events(&den.token, id, 0, None).await.unwrap_err().code,
        codes::CONVERSATION_NOT_FOUND
    );
    assert!(c.conversations(&den.token, None).await.unwrap().is_empty());
    assert!(
        matches!(&c.events(&bob.token, id, message.seq, None).await.unwrap()[0].event,
        ConversationEvent::MemberRemoved { user_id } if *user_id == den.user.id)
    );
    c.remove_member(&bob.token, id, "me").await.unwrap();
    assert_eq!(
        c.conversation(&bob.token, id).await.unwrap_err().code,
        codes::CONVERSATION_NOT_FOUND
    );
}

#[tokio::test]
async fn fake_implements_the_same_transport_and_catch_up_surface() {
    let c = FakeV1Client::default();
    let alice = sign_in(&c, "alice", "Alice").await;
    let bob = sign_in(&c, "bob", "Bob").await;
    assert_eq!(
        c.users(&alice.token, "duc tran", None).await.unwrap().len(),
        1
    );
    let mut socket = c.socket(&bob.token).await.unwrap();
    assert!(matches!(next(&mut socket).await, ServerEvent::Hello { .. }));
    let conv = c
        .create_conversation(&alice.token, direct(&bob))
        .await
        .unwrap();
    let id = &conv.summary.id;
    let request = SendMessage::new("repeat", "Xin chào");
    let message = c
        .send_message(&alice.token, id, request.clone())
        .await
        .unwrap();
    assert_eq!(
        c.send_message(&alice.token, id, request).await.unwrap(),
        message
    );
    let pushed = find(&mut socket, |event| {
        matches!(
            event,
            ServerEvent::ConversationEvent {
                event: ConversationEvent::MessageCreated { .. },
                ..
            }
        )
    })
    .await;
    assert_eq!(
        pushed,
        ServerEvent::ConversationEvent {
            conversation_id: id.clone(),
            seq: message.seq,
            event: ConversationEvent::MessageCreated {
                message: Box::new(message.clone())
            },
        }
    );
    assert_eq!(
        c.events(&bob.token, id, conv.summary.last_seq, None)
            .await
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        c.messages(&bob.token, id, None, None).await.unwrap(),
        [message]
    );
    c.logout(&bob.token).await.unwrap();
    assert!(socket.recv().await.unwrap().is_none());
    assert_eq!(socket.close_code(), Some(CLOSE_SESSION_REVOKED));
}

#[tokio::test]
#[ignore = "requires the VietMeet Compose stack"]
async fn socket_refuses_app_frames_and_expires_without_pongs() {
    let stack = Stack::new();
    let alice = stack.sign_in("alice", "Alice").await;
    let mut url = reqwest::Url::parse(&stack.url("/ws")).unwrap();
    url.set_scheme(if url.scheme() == "https" { "wss" } else { "ws" })
        .unwrap();
    let mut request = url.as_str().into_client_request().unwrap();
    let mut auth = HeaderValue::from_str(&format!("Bearer {}", alice.token)).unwrap();
    auth.set_sensitive(true);
    request.headers_mut().insert("authorization", auth);
    let (mut socket, _) = connect_async(request).await.unwrap();
    socket.send(Frame::Text("unexpected".into())).await.unwrap();
    timeout(Duration::from_secs(5), async {
        loop {
            let frame = socket.next().await.unwrap().unwrap();
            if let Frame::Text(text) = frame
                && serde_json::from_str::<ServerEvent>(&text).unwrap()
                    == (ServerEvent::Error {
                        code: codes::INVALID_REQUEST.into(),
                    })
            {
                break;
            }
        }
    })
    .await
    .unwrap();

    // Tungstenite sends automatic pongs while driven. Leave it idle long
    // enough for the server to close, then look for the timed-out close frame.
    tokio::time::sleep(Duration::from_secs(31)).await;
    let close = timeout(Duration::from_secs(5), async {
        loop {
            if let Frame::Close(Some(frame)) = socket.next().await.unwrap().unwrap() {
                return frame;
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(close.reason, "pong_timeout");
}

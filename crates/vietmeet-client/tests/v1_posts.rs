//! M7 API tests (design.md §3.7): posts and replies, announcements, reply lock, channel
//! Notes and pinned links. The `*_fake` tests run the same flows against the in-memory fixture.
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::time::timeout;
use vietmeet_client::{FakeV1Client, HttpV1Client, V1Client, V1Socket};
use vietmeet_core::v1::*;

fn run_id() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

async fn sign_in(client: &dyn V1Client, key: &str, name: &str) -> Session {
    client
        .dev_sign_in(DevSignIn {
            display_name: name.into(),
            email: format!("{key}-{}@example.test", run_id()),
        })
        .await
        .unwrap()
}

/// Hà (team owner), Linh and Minh (members) in one team with its general channel.
struct Team {
    id: String,
    channel: String,
    ha: Session,
    linh: Session,
    minh: Session,
}

async fn team(client: &dyn V1Client) -> Team {
    let ha = sign_in(client, "ha", "Hà").await;
    let linh = sign_in(client, "linh", "Linh").await;
    let minh = sign_in(client, "minh", "Minh").await;
    let id = client
        .create_team(
            &ha.token,
            CreateTeam {
                name: "Phòng Kế toán".into(),
                description: None,
            },
        )
        .await
        .unwrap()
        .team
        .id;
    for user in [&linh, &minh] {
        client
            .add_team_member(
                &ha.token,
                &id,
                AddTeamMember {
                    user_id: user.user.id.clone(),
                    role: TeamRole::Member,
                },
            )
            .await
            .unwrap();
    }
    let channel = client.team_channels(&ha.token, &id).await.unwrap()[0]
        .id
        .clone();
    Team {
        id,
        channel,
        ha,
        linh,
        minh,
    }
}

fn text(body: &str) -> SendMessage {
    SendMessage::new(format!("c-{}", run_id()), body)
}

fn reply(root: &Message, body: &str) -> SendMessage {
    let mut request = text(body);
    request.thread_root_id = Some(root.id.clone());
    request
}

async fn say(client: &dyn V1Client, t: &Team, user: &Session, request: SendMessage) -> Message {
    client
        .send_message(&user.token, &t.channel, request)
        .await
        .unwrap()
}

async fn posts(client: &dyn V1Client, t: &Team, user: &Session) -> Vec<Post> {
    client
        .posts(&user.token, &t.channel, None, None)
        .await
        .unwrap()
}

fn code<T: std::fmt::Debug>(result: vietmeet_client::Result<T>) -> String {
    result.unwrap_err().code
}

/// Conversation events of `kind` that arrive on the socket within a moment.
async fn events(socket: &mut V1Socket) -> Vec<ConversationEvent> {
    let mut found = Vec::new();
    while let Ok(Ok(Some(event))) = timeout(Duration::from_millis(400), socket.recv()).await {
        if let ServerEvent::ConversationEvent { event, .. } = event {
            found.push(event);
        }
    }
    found
}

async fn thread_flow(client: &dyn V1Client) {
    let t = team(client).await;
    let first = say(client, &t, &t.ha, text("Họp tuần này")).await;
    let second = say(client, &t, &t.ha, text("Báo cáo quý")).await;
    assert!(first.thread_root_id.is_none() && !first.replies_locked);
    // Posts are ordered by last activity, newest first.
    let listed = posts(client, &t, &t.ha).await;
    assert_eq!(
        listed.iter().map(|p| p.root.id.clone()).collect::<Vec<_>>(),
        [second.id.clone(), first.id.clone()]
    );
    assert!(
        listed
            .iter()
            .all(|p| p.reply_count == 0 && p.last_replies.is_empty())
    );

    let r1 = say(client, &t, &t.linh, reply(&first, "Mấy giờ vậy?")).await;
    assert_eq!(r1.thread_root_id.as_deref(), Some(first.id.as_str()));
    // The reply moves its post to the front.
    let listed = posts(client, &t, &t.ha).await;
    assert_eq!(listed[0].root.id, first.id);
    assert_eq!(listed[0].reply_count, 1);
    assert_eq!(listed[0].last_replies, std::slice::from_ref(&r1));
    assert_eq!(listed[0].last_activity_seq, r1.seq);
    assert_eq!(listed[1].last_activity_seq, second.seq);
    // Replies stay out of the list of posts.
    assert_eq!(listed.len(), 2);

    // A reply to a reply joins the same thread and quotes the reply, with or without the root.
    let mut nested = reply(&first, "9 giờ");
    nested.reply_to_id = Some(r1.id.clone());
    let r2 = say(client, &t, &t.ha, nested).await;
    assert_eq!(r2.thread_root_id.as_deref(), Some(first.id.as_str()));
    assert_eq!(r2.reply_to.as_ref().unwrap().message_id, r1.id);
    let mut quoted_only = text("Cảm ơn");
    quoted_only.reply_to_id = Some(r2.id.clone());
    let r3 = say(client, &t, &t.linh, quoted_only).await;
    assert_eq!(r3.thread_root_id.as_deref(), Some(first.id.as_str()));
    let mut through_reply = text("Ok");
    through_reply.thread_root_id = Some(r1.id.clone());
    let r4 = say(client, &t, &t.minh, through_reply).await;
    assert_eq!(r4.thread_root_id.as_deref(), Some(first.id.as_str()));

    let listed = posts(client, &t, &t.minh).await;
    assert_eq!(listed[0].reply_count, 4);
    // Only the latest two, oldest first.
    assert_eq!(
        listed[0]
            .last_replies
            .iter()
            .map(|m| m.id.clone())
            .collect::<Vec<_>>(),
        [r3.id.clone(), r4.id.clone()]
    );
    let all = client
        .post_replies(&t.minh.token, &t.channel, &first.id, None, None)
        .await
        .unwrap();
    assert_eq!(
        all.iter().map(|m| m.id.clone()).collect::<Vec<_>>(),
        [r1.id.clone(), r2.id.clone(), r3.id.clone(), r4.id.clone()]
    );
    let page = client
        .post_replies(&t.minh.token, &t.channel, &first.id, Some(r2.seq), Some(1))
        .await
        .unwrap();
    assert_eq!(page.len(), 1);
    assert_eq!(page[0].id, r3.id);
    assert!(
        client
            .post_replies(&t.minh.token, &t.channel, &second.id, None, None)
            .await
            .unwrap()
            .is_empty()
    );
    // A reply is not a post.
    assert_eq!(
        code(
            client
                .post_replies(&t.minh.token, &t.channel, &r1.id, None, None)
                .await
        ),
        codes::MESSAGE_NOT_FOUND
    );

    // Paging by last activity: `before` is the last seq of the previous page.
    let page = client
        .posts(
            &t.ha.token,
            &t.channel,
            Some(listed[0].last_activity_seq),
            None,
        )
        .await
        .unwrap();
    assert_eq!(page.len(), 1);
    assert_eq!(page[0].root.id, second.id);
    let page = client
        .posts(&t.ha.token, &t.channel, None, Some(1))
        .await
        .unwrap();
    assert_eq!(page.len(), 1);

    // Deleted replies leave the count; a deleted post without replies leaves the list.
    client.delete_message(&t.linh.token, &r3.id).await.unwrap();
    let listed = posts(client, &t, &t.ha).await;
    assert_eq!(listed[0].reply_count, 3);
    assert_eq!(
        listed[0]
            .last_replies
            .iter()
            .map(|m| m.id.clone())
            .collect::<Vec<_>>(),
        [r2.id.clone(), r4.id.clone()]
    );
    client
        .delete_message(&t.ha.token, &second.id)
        .await
        .unwrap();
    let listed = posts(client, &t, &t.ha).await;
    assert_eq!(listed.len(), 1);
    // A deleted post with replies stays, scrubbed.
    client.delete_message(&t.ha.token, &first.id).await.unwrap();
    let listed = posts(client, &t, &t.ha).await;
    assert_eq!(listed.len(), 1);
    assert!(listed[0].root.deleted && listed[0].root.body.is_empty());
    assert_eq!(listed[0].reply_count, 3);
    // No new replies to a deleted post.
    assert_eq!(
        code(
            client
                .send_message(&t.linh.token, &t.channel, reply(&first, "muộn"))
                .await
        ),
        codes::INVALID_REQUEST
    );

    // Threads belong to channels of this conversation only.
    let other = client
        .create_channel(
            &t.ha.token,
            &t.id,
            CreateChannel {
                name: "Khác".into(),
                private: false,
                member_ids: Vec::new(),
            },
        )
        .await
        .unwrap();
    let post = say(client, &t, &t.ha, text("bài mới")).await;
    assert_eq!(
        code(
            client
                .send_message(&t.ha.token, &other.id, reply(&post, "lạc"))
                .await
        ),
        codes::INVALID_REQUEST
    );
    let mut bad = text("không có");
    bad.thread_root_id = Some("not-an-id".into());
    assert_eq!(
        code(client.send_message(&t.ha.token, &t.channel, bad).await),
        codes::INVALID_REQUEST
    );
    let group = client
        .create_conversation(
            &t.ha.token,
            CreateConversation {
                kind: ConversationKind::Group,
                member_ids: vec![t.linh.user.id.clone(), t.minh.user.id.clone()],
                title: None,
            },
        )
        .await
        .unwrap()
        .summary
        .id;
    let in_group = client
        .send_message(&t.ha.token, &group, text("chat nhóm"))
        .await
        .unwrap();
    assert_eq!(
        code(
            client
                .send_message(&t.ha.token, &group, reply(&in_group, "chuỗi"))
                .await
        ),
        codes::INVALID_REQUEST
    );
    assert_eq!(
        code(client.posts(&t.ha.token, &group, None, None).await),
        codes::FORBIDDEN
    );
    // Not a member of the channel: nothing to see.
    let outsider = sign_in(client, "out", "Ngoài").await;
    assert_eq!(
        code(client.posts(&outsider.token, &t.channel, None, None).await),
        codes::CONVERSATION_NOT_FOUND
    );
    assert_eq!(
        code(
            client
                .post_replies(&outsider.token, &t.channel, &post.id, None, None)
                .await
        ),
        codes::CONVERSATION_NOT_FOUND
    );
    // Catch-up and message history carry the thread.
    let history = client
        .messages(&t.ha.token, &t.channel, None, Some(200))
        .await
        .unwrap();
    assert!(
        history
            .iter()
            .any(|m| m.id == r4.id && m.thread_root_id.as_deref() == Some(first.id.as_str()))
    );
}

async fn announcement_flow(client: &dyn V1Client) {
    let t = team(client).await;
    let mut request = text("Công ty nghỉ từ 28/1 đến hết mùng 6");
    request.announcement_headline = Some("  Nghỉ Tết ".into());
    let post = say(client, &t, &t.linh, request).await;
    assert_eq!(post.announcement_headline.as_deref(), Some("Nghỉ Tết"));
    let listed = posts(client, &t, &t.ha).await;
    assert_eq!(
        listed[0].root.announcement_headline.as_deref(),
        Some("Nghỉ Tết")
    );
    let events = client
        .events(&t.ha.token, &t.channel, 0, None)
        .await
        .unwrap();
    assert!(events.iter().any(|e| matches!(
        &e.event,
        ConversationEvent::MessageCreated { message }
            if message.announcement_headline.as_deref() == Some("Nghỉ Tết")
    )));
    // An empty or too long headline publishes nothing.
    for headline in ["", "   ", "a\0b", &"x".repeat(MAX_HEADLINE_CHARS + 1)] {
        let mut request = text("nội dung");
        request.announcement_headline = Some(headline.into());
        assert_eq!(
            code(
                client
                    .send_message(&t.linh.token, &t.channel, request)
                    .await
            ),
            codes::INVALID_REQUEST,
            "{headline:?}"
        );
    }
    assert_eq!(posts(client, &t, &t.ha).await.len(), 1);
    // A reply cannot be an announcement.
    let mut nested = reply(&post, "trả lời");
    nested.announcement_headline = Some("Tiêu đề".into());
    assert_eq!(
        code(client.send_message(&t.ha.token, &t.channel, nested).await),
        codes::INVALID_REQUEST
    );
    // Chats have no announcements.
    let direct = client
        .create_conversation(
            &t.ha.token,
            CreateConversation {
                kind: ConversationKind::Direct,
                member_ids: vec![t.linh.user.id.clone()],
                title: None,
            },
        )
        .await
        .unwrap()
        .summary
        .id;
    let mut request = text("thông báo");
    request.announcement_headline = Some("Tiêu đề".into());
    assert_eq!(
        code(client.send_message(&t.ha.token, &direct, request).await),
        codes::INVALID_REQUEST
    );
    // Deleting it removes the headline from the stored event as well.
    client
        .delete_message(&t.linh.token, &post.id)
        .await
        .unwrap();
    let events = client
        .events(&t.ha.token, &t.channel, 0, None)
        .await
        .unwrap();
    assert!(!events.iter().any(|e| matches!(
        &e.event,
        ConversationEvent::MessageCreated { message } if message.announcement_headline.is_some()
    )));
}

async fn lock_flow(client: &dyn V1Client) {
    let t = team(client).await;
    let post = say(client, &t, &t.linh, text("Ý kiến về lịch họp?")).await;
    let mut socket = client.socket(&t.minh.token).await.unwrap();
    // The author locks her own post; members who are not team owners can no longer reply.
    let locked = client
        .lock_replies(&t.linh.token, &post.id, true)
        .await
        .unwrap();
    assert!(locked.replies_locked);
    for user in [&t.minh, &t.linh] {
        assert_eq!(
            code(
                client
                    .send_message(&user.token, &t.channel, reply(&post, "ý kiến"))
                    .await
            ),
            codes::REPLIES_LOCKED
        );
    }
    let owner_reply = say(client, &t, &t.ha, reply(&post, "Ghi nhận")).await;
    assert_eq!(
        owner_reply.thread_root_id.as_deref(),
        Some(post.id.as_str())
    );
    // Quoting a reply does not get around the lock.
    let mut quoted = text("trả lời");
    quoted.reply_to_id = Some(owner_reply.id.clone());
    assert_eq!(
        code(client.send_message(&t.minh.token, &t.channel, quoted).await),
        codes::REPLIES_LOCKED
    );
    let listed = posts(client, &t, &t.minh).await;
    assert!(listed[0].root.replies_locked);
    // Locking again changes nothing and sends nothing.
    client
        .lock_replies(&t.linh.token, &post.id, true)
        .await
        .unwrap();
    let seen = events(&mut socket).await;
    assert_eq!(
        seen.iter()
            .filter(|e| matches!(e, ConversationEvent::PostUpdated { .. }))
            .count(),
        1
    );
    assert!(seen.iter().any(|e| matches!(
        e,
        ConversationEvent::PostUpdated { message_id, replies_locked: true } if *message_id == post.id
    )));
    // Others cannot lock or unlock; a team owner can.
    assert_eq!(
        code(client.lock_replies(&t.minh.token, &post.id, false).await),
        codes::FORBIDDEN
    );
    let other = say(client, &t, &t.minh, text("Bài của Minh")).await;
    assert_eq!(
        code(client.lock_replies(&t.linh.token, &other.id, true).await),
        codes::FORBIDDEN
    );
    assert!(
        client
            .lock_replies(&t.ha.token, &other.id, true)
            .await
            .unwrap()
            .replies_locked
    );
    // Unlocking lets replies through again.
    let open = client
        .lock_replies(&t.linh.token, &post.id, false)
        .await
        .unwrap();
    assert!(!open.replies_locked);
    say(client, &t, &t.minh, reply(&post, "Em đồng ý")).await;
    // Only posts of channels can be locked; deleted posts cannot.
    let r = say(client, &t, &t.minh, reply(&post, "trả lời")).await;
    assert_eq!(
        code(client.lock_replies(&t.minh.token, &r.id, true).await),
        codes::INVALID_REQUEST
    );
    client
        .delete_message(&t.minh.token, &other.id)
        .await
        .unwrap();
    assert_eq!(
        code(client.lock_replies(&t.ha.token, &other.id, false).await),
        codes::VERSION_CONFLICT
    );
    let direct = client
        .create_conversation(
            &t.ha.token,
            CreateConversation {
                kind: ConversationKind::Direct,
                member_ids: vec![t.linh.user.id.clone()],
                title: None,
            },
        )
        .await
        .unwrap()
        .summary
        .id;
    let chat = client
        .send_message(&t.ha.token, &direct, text("riêng"))
        .await
        .unwrap();
    assert_eq!(
        code(client.lock_replies(&t.ha.token, &chat.id, true).await),
        codes::INVALID_REQUEST
    );
    // Outsiders and unknown ids see nothing.
    let outsider = sign_in(client, "out", "Ngoài").await;
    assert_eq!(
        code(client.lock_replies(&outsider.token, &post.id, true).await),
        codes::MESSAGE_NOT_FOUND
    );
    // The lock follows the post into a catch-up through events.
    let history = client
        .events(&t.ha.token, &t.channel, 0, None)
        .await
        .unwrap();
    assert_eq!(
        history
            .iter()
            .filter(|e| matches!(e.event, ConversationEvent::PostUpdated { .. }))
            .count(),
        3
    );
}

async fn note_flow(client: &dyn V1Client) {
    let t = team(client).await;
    let empty = client.note(&t.ha.token, &t.channel).await.unwrap();
    assert_eq!(empty.version, 0);
    assert!(empty.body.is_empty() && empty.updated_by.is_none() && empty.updated_at.is_none());
    let mut socket = client.socket(&t.minh.token).await.unwrap();
    let saved = client
        .put_note(
            &t.linh.token,
            &t.channel,
            PutNote {
                body: "# Quy trình\n- Nộp trước thứ Sáu".into(),
                base_version: 0,
            },
        )
        .await
        .unwrap();
    assert_eq!(saved.version, 1);
    assert_eq!(saved.updated_by.as_ref().unwrap().id, t.linh.user.id);
    assert!(saved.updated_at.is_some());
    assert_eq!(client.note(&t.ha.token, &t.channel).await.unwrap(), saved);
    let seen = events(&mut socket).await;
    assert!(seen.iter().any(|e| matches!(
        e,
        ConversationEvent::NoteUpdated { version: 1, updated_by } if *updated_by == t.linh.user.id
    )));

    // Two members start from version 1; the second save is refused, not merged.
    let theirs = client
        .put_note(
            &t.ha.token,
            &t.channel,
            PutNote {
                body: "Bản của Hà".into(),
                base_version: 1,
            },
        )
        .await
        .unwrap();
    assert_eq!(theirs.version, 2);
    let mine = PutNote {
        body: "Bản của Minh".into(),
        base_version: 1,
    };
    assert_eq!(
        code(
            client
                .put_note(&t.minh.token, &t.channel, mine.clone())
                .await
        ),
        codes::VERSION_CONFLICT
    );
    assert_eq!(
        client.note(&t.minh.token, &t.channel).await.unwrap(),
        theirs
    );
    // Version 0 on a note that exists conflicts too.
    assert_eq!(
        code(
            client
                .put_note(
                    &t.minh.token,
                    &t.channel,
                    PutNote {
                        body: "x".into(),
                        base_version: 0
                    }
                )
                .await
        ),
        codes::VERSION_CONFLICT
    );
    // Reloaded, the save goes through; the same text again is not a new version.
    let again = client
        .put_note(
            &t.minh.token,
            &t.channel,
            PutNote {
                base_version: 2,
                ..mine.clone()
            },
        )
        .await
        .unwrap();
    assert_eq!(again.version, 3);
    let same = client
        .put_note(
            &t.minh.token,
            &t.channel,
            PutNote {
                base_version: 3,
                ..mine
            },
        )
        .await
        .unwrap();
    assert_eq!(same, again);
    // An empty note is allowed; too large or NUL is not.
    let cleared = client
        .put_note(
            &t.ha.token,
            &t.channel,
            PutNote {
                body: String::new(),
                base_version: 3,
            },
        )
        .await
        .unwrap();
    assert_eq!(cleared.version, 4);
    for body in ["a\0".to_owned(), "x".repeat(MAX_NOTE_BYTES + 1)] {
        assert_eq!(
            code(
                client
                    .put_note(
                        &t.ha.token,
                        &t.channel,
                        PutNote {
                            body,
                            base_version: 4
                        }
                    )
                    .await
            ),
            codes::INVALID_REQUEST
        );
    }
    // Only members of the channel; not for chats.
    let outsider = sign_in(client, "out", "Ngoài").await;
    assert_eq!(
        code(client.note(&outsider.token, &t.channel).await),
        codes::CHANNEL_NOT_FOUND
    );
    assert_eq!(
        code(
            client
                .put_note(
                    &outsider.token,
                    &t.channel,
                    PutNote {
                        body: "x".into(),
                        base_version: 4
                    }
                )
                .await
        ),
        codes::CHANNEL_NOT_FOUND
    );
    let secret = client
        .create_channel(
            &t.ha.token,
            &t.id,
            CreateChannel {
                name: "Kín".into(),
                private: true,
                member_ids: vec![t.linh.user.id.clone()],
            },
        )
        .await
        .unwrap();
    client
        .put_note(
            &t.ha.token,
            &secret.id,
            PutNote {
                body: "bí mật".into(),
                base_version: 0,
            },
        )
        .await
        .unwrap();
    assert_eq!(
        code(client.note(&t.minh.token, &secret.id).await),
        codes::CHANNEL_NOT_FOUND
    );
    let group = client
        .create_conversation(
            &t.ha.token,
            CreateConversation {
                kind: ConversationKind::Group,
                member_ids: vec![t.linh.user.id.clone(), t.minh.user.id.clone()],
                title: None,
            },
        )
        .await
        .unwrap()
        .summary
        .id;
    assert_eq!(
        code(client.note(&t.ha.token, &group).await),
        codes::CHANNEL_NOT_FOUND
    );
    assert_eq!(
        code(client.note(&t.ha.token, "not-an-id").await),
        codes::CHANNEL_NOT_FOUND
    );
}

async fn links_flow(client: &dyn V1Client) {
    let t = team(client).await;
    assert!(
        client
            .links(&t.ha.token, &t.channel)
            .await
            .unwrap()
            .is_empty()
    );
    let mut socket = client.socket(&t.minh.token).await.unwrap();
    let link = client
        .add_link(
            &t.linh.token,
            &t.channel,
            AddLink {
                title: " Báo cáo ".into(),
                url: "https://example.vn/bao-cao?q=1#top".into(),
            },
        )
        .await
        .unwrap();
    assert_eq!(link.title, "Báo cáo");
    assert_eq!(link.url, "https://example.vn/bao-cao?q=1#top");
    assert_eq!(link.created_by.id, t.linh.user.id);
    let second = client
        .add_link(
            &t.ha.token,
            &t.channel,
            AddLink {
                title: "Lịch".into(),
                url: "HTTPS://calendar.example.vn".into(),
            },
        )
        .await
        .unwrap();
    assert_eq!(
        client.links(&t.minh.token, &t.channel).await.unwrap(),
        [link.clone(), second.clone()]
    );
    let seen = events(&mut socket).await;
    assert_eq!(
        seen.iter()
            .filter(|e| matches!(e, ConversationEvent::LinksChanged))
            .count(),
        2
    );
    // Only https links with a host.
    for url in [
        "http://example.vn",
        "file:///etc/passwd",
        "ftp://example.vn",
        "javascript:alert(1)",
        "https://",
        "https:///path",
        "https://user@",
        "example.vn",
        "//example.vn",
        "https://exa mple.vn",
        "https://exam\nple.vn/",
        "",
    ] {
        assert_eq!(
            code(
                client
                    .add_link(
                        &t.linh.token,
                        &t.channel,
                        AddLink {
                            title: "X".into(),
                            url: url.into()
                        }
                    )
                    .await
            ),
            codes::INVALID_REQUEST,
            "{url:?}"
        );
    }
    assert_eq!(
        code(
            client
                .add_link(
                    &t.linh.token,
                    &t.channel,
                    AddLink {
                        title: " ".into(),
                        url: "https://example.vn".into()
                    }
                )
                .await
        ),
        codes::INVALID_REQUEST
    );
    assert_eq!(
        client.links(&t.ha.token, &t.channel).await.unwrap().len(),
        2
    );
    // Remove; an unknown or repeated id is not found.
    client
        .delete_link(&t.minh.token, &t.channel, &link.id)
        .await
        .unwrap();
    assert_eq!(
        client.links(&t.ha.token, &t.channel).await.unwrap(),
        std::slice::from_ref(&second)
    );
    assert_eq!(
        code(
            client
                .delete_link(&t.minh.token, &t.channel, &link.id)
                .await
        ),
        codes::NOT_FOUND
    );
    assert_eq!(
        code(
            client
                .delete_link(&t.minh.token, &t.channel, "not-an-id")
                .await
        ),
        codes::NOT_FOUND
    );
    // Links of other channels are not reachable by id.
    let other = client
        .create_channel(
            &t.ha.token,
            &t.id,
            CreateChannel {
                name: "Khác".into(),
                private: false,
                member_ids: Vec::new(),
            },
        )
        .await
        .unwrap();
    assert_eq!(
        code(client.delete_link(&t.ha.token, &other.id, &second.id).await),
        codes::NOT_FOUND
    );
    // Not a member: not found, for reading and writing.
    let outsider = sign_in(client, "out", "Ngoài").await;
    assert_eq!(
        code(client.links(&outsider.token, &t.channel).await),
        codes::CHANNEL_NOT_FOUND
    );
    assert_eq!(
        code(
            client
                .add_link(
                    &outsider.token,
                    &t.channel,
                    AddLink {
                        title: "X".into(),
                        url: "https://example.vn".into()
                    }
                )
                .await
        ),
        codes::CHANNEL_NOT_FOUND
    );
    assert_eq!(
        code(client.links("bad-token", &t.channel).await),
        codes::INVALID_TOKEN
    );
}

fn http() -> HttpV1Client {
    let url = std::env::var("VIETMEET_API_URL").unwrap_or_else(|_| "http://127.0.0.1:18080".into());
    HttpV1Client::new(&url).unwrap()
}

macro_rules! both {
    ($flow:ident, $fake:ident, $api:ident) => {
        #[tokio::test]
        async fn $fake() {
            $flow(&FakeV1Client::default()).await;
        }

        #[tokio::test]
        #[ignore = "requires the VietMeet Compose stack"]
        async fn $api() {
            $flow(&http()).await;
        }
    };
}

both!(thread_flow, thread_fake, thread_api);
both!(announcement_flow, announcement_fake, announcement_api);
both!(lock_flow, lock_fake, lock_api);
both!(note_flow, note_fake, note_api);
both!(links_flow, links_fake, links_api);

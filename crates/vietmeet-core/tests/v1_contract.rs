//! JSON fixtures for the M1 contract (design.md §3.1, §3.2). Both the API and the
//! desktop depend on these shapes; change them only together with design.md.
use serde_json::{Value, json};
use vietmeet_core::v1::*;

#[test]
fn file_transfer_json() {
    let input: BeginFileUpload = serde_json::from_value(json!({
        "conversation_id": "room", "name": "Báo cáo.pdf", "size": 10,
        "mime": "application/pdf", "sha256": "abcdef"
    }))
    .unwrap();
    assert_eq!(input.name, "Báo cáo.pdf");
    let upload = FileUpload {
        file_id: "file".into(),
        version: 2,
        upload_url: "/api/v1/files/file/versions/2/upload?expires=1&signature=sig".into(),
        expires_at: "2026-01-01T00:00:00Z".into(),
    };
    assert_eq!(
        serde_json::to_value(upload).unwrap(),
        json!({
            "file_id": "file", "version": 2,
            "upload_url": "/api/v1/files/file/versions/2/upload?expires=1&signature=sig",
            "expires_at": "2026-01-01T00:00:00Z"
        })
    );
    let download = FileDownload {
        url: "/api/v1/files/file/versions/2/content".into(),
        expires_at: "2026-01-01T00:00:00Z".into(),
    };
    assert_eq!(
        serde_json::to_value(download).unwrap(),
        json!({
            "url": "/api/v1/files/file/versions/2/content", "expires_at": "2026-01-01T00:00:00Z"
        })
    );
    let mut send = SendMessage::new("client-id", "");
    assert!(!send.is_valid());
    send.attachments.push(AttachmentRef {
        file_id: "file".into(),
        version: 2,
    });
    assert!(send.is_valid());
    assert_eq!(
        serde_json::to_value(send).unwrap(),
        json!({
            "client_id": "client-id", "body": "", "attachments": [{"file_id": "file", "version": 2}]
        })
    );
}

fn user() -> User {
    User {
        id: "6f1c3c1e-0000-4000-8000-000000000001".into(),
        display_name: "Trần Thị Linh".into(),
        email: "linh@example.vn".into(),
        is_admin: false,
    }
}

fn author() -> UserRef {
    UserRef {
        id: "6f1c3c1e-0000-4000-8000-000000000002".into(),
        display_name: "Nguyễn Văn Hà".into(),
    }
}

fn message() -> Message {
    Message {
        id: "0a0b0c0d-0000-4000-8000-000000000010".into(),
        conversation_id: "0a0b0c0d-0000-4000-8000-000000000020".into(),
        seq: 7,
        client_id: "c-1".into(),
        author: author(),
        body: "**Hạn chót** thứ Sáu".into(),
        reply_to: None,
        thread_root_id: None,
        mentions: vec![],
        reactions: vec![],
        pinned: false,
        attachments: vec![],
        announcement_headline: None,
        replies_locked: false,
        edited_at: None,
        deleted: false,
        created_at: "2026-12-16T02:00:00Z".into(),
    }
}

fn message_json() -> Value {
    json!({
        "id": "0a0b0c0d-0000-4000-8000-000000000010",
        "conversation_id": "0a0b0c0d-0000-4000-8000-000000000020",
        "seq": 7,
        "client_id": "c-1",
        "author": {"id": "6f1c3c1e-0000-4000-8000-000000000002", "display_name": "Nguyễn Văn Hà"},
        "body": "**Hạn chót** thứ Sáu",
        "reply_to": null,
        "thread_root_id": null,
        "mentions": [],
        "reactions": [],
        "pinned": false,
        "attachments": [],
        "announcement_headline": null,
        "replies_locked": false,
        "edited_at": null,
        "deleted": false,
        "created_at": "2026-12-16T02:00:00Z"
    })
}

fn assert_wire<T>(value: &T, expected: Value)
where
    T: serde::Serialize + serde::de::DeserializeOwned + PartialEq + std::fmt::Debug,
{
    assert_eq!(serde_json::to_value(value).unwrap(), expected);
    assert_eq!(&serde_json::from_value::<T>(expected).unwrap(), value);
}

#[test]
fn session_and_dev_sign_in() {
    let session = Session {
        token: "secret".into(),
        user: user(),
    };
    assert_eq!(
        serde_json::to_value(&session).unwrap(),
        json!({"token": "secret", "user": {
            "id": "6f1c3c1e-0000-4000-8000-000000000001",
            "display_name": "Trần Thị Linh",
            "email": "linh@example.vn",
            "is_admin": false
        }})
    );
    assert!(!format!("{session:?}").contains("secret"));
    assert_wire(
        &DevSignIn {
            display_name: "Linh".into(),
            email: "linh@example.vn".into(),
        },
        json!({"display_name": "Linh", "email": "linh@example.vn"}),
    );
}

#[test]
fn create_conversation_title_is_optional() {
    let parsed: CreateConversation =
        serde_json::from_value(json!({"kind": "direct", "member_ids": ["u2"]})).unwrap();
    assert_eq!(parsed.kind, ConversationKind::Direct);
    assert_eq!(parsed.title, None);
    assert_wire(
        &CreateConversation {
            kind: ConversationKind::Group,
            member_ids: vec!["u2".into(), "u3".into()],
            title: Some("Dự án Sen".into()),
        },
        json!({"kind": "group", "member_ids": ["u2", "u3"], "title": "Dự án Sen"}),
    );
}

#[test]
fn conversation_flattens_summary() {
    let conversation = Conversation {
        summary: ConversationSummary {
            id: "c1".into(),
            kind: ConversationKind::Direct,
            title: None,
            member_count: 2,
            last_seq: 7,
            read_seq: 6,
            last_message: Some(MessagePreview {
                message_id: "m1".into(),
                author: author(),
                excerpt: "Chào buổi sáng".into(),
                deleted: false,
                created_at: "2026-12-16T02:00:00Z".into(),
            }),
            muted: false,
        },
        members: vec![user()],
    };
    let value = serde_json::to_value(&conversation).unwrap();
    assert_eq!(value["kind"], "direct");
    assert_eq!(value["title"], Value::Null);
    assert_eq!(value["last_seq"], 7);
    assert_eq!(value["members"][0]["email"], "linh@example.vn");
    assert_eq!(
        serde_json::from_value::<Conversation>(value).unwrap(),
        conversation
    );
}

#[test]
fn send_message_omits_unused_fields() {
    assert_wire(
        &SendMessage::new("c-1", "Chào"),
        json!({"client_id": "c-1", "body": "Chào"}),
    );
}

#[test]
fn send_message_validation() {
    assert!(SendMessage::new("c-1", "Tiếng Việt").is_valid());
    assert!(!SendMessage::new("c-1", "  \n").is_valid());
    assert!(!SendMessage::new(" ", "x").is_valid());
    assert!(!SendMessage::new("c\0", "x").is_valid());
    assert!(!SendMessage::new("c-1", "a\0b").is_valid());
    assert!(!SendMessage::new("x".repeat(MAX_CLIENT_ID_BYTES + 1), "x").is_valid());
    assert!(SendMessage::new("c-1", "x".repeat(MAX_BODY_BYTES)).is_valid());
    assert!(!SendMessage::new("c-1", "x".repeat(MAX_BODY_BYTES + 1)).is_valid());
}

#[test]
fn message_shape() {
    assert_wire(&message(), message_json());
}

#[test]
fn events_page_item() {
    assert_wire(
        &Event {
            seq: 8,
            event: ConversationEvent::MessageDeleted {
                message_id: "m1".into(),
            },
        },
        json!({"seq": 8, "event": {"kind": "message_deleted", "message_id": "m1"}}),
    );
    assert_wire(
        &Event {
            seq: 9,
            event: ConversationEvent::TitleUpdated {
                title: "Dự án Mai".into(),
            },
        },
        json!({"seq": 9, "event": {"kind": "title_updated", "title": "Dự án Mai"}}),
    );
}

#[test]
fn socket_frames() {
    assert_wire(
        &ServerEvent::ConversationEvent {
            conversation_id: "c1".into(),
            seq: 7,
            event: ConversationEvent::MessageCreated {
                message: Box::new(message()),
            },
        },
        json!({
            "type": "conversation_event",
            "conversation_id": "c1",
            "seq": 7,
            "event": {"kind": "message_created", "message": message_json()}
        }),
    );
    assert_wire(
        &ServerEvent::ConversationEvent {
            conversation_id: "c1".into(),
            seq: 9,
            event: ConversationEvent::MessageEdited {
                message_id: "m1".into(),
                body: "10 giờ".into(),
                edited_at: "2026-12-16T02:05:00Z".into(),
            },
        },
        json!({
            "type": "conversation_event",
            "conversation_id": "c1",
            "seq": 9,
            "event": {"kind": "message_edited", "message_id": "m1", "body": "10 giờ",
                      "edited_at": "2026-12-16T02:05:00Z"}
        }),
    );
    assert_wire(
        &ServerEvent::ReadUpdated {
            conversation_id: "c1".into(),
            read_seq: 9,
        },
        json!({"type": "read_updated", "conversation_id": "c1", "read_seq": 9}),
    );
    assert_wire(
        &ServerEvent::ConversationRemoved {
            conversation_id: "c1".into(),
        },
        json!({"type": "conversation_removed", "conversation_id": "c1"}),
    );
    assert_wire(
        &ServerEvent::Error {
            code: codes::INVALID_TOKEN.into(),
        },
        json!({"type": "error", "code": "invalid_token"}),
    );
    let hello: ServerEvent = serde_json::from_value(json!({"type": "hello", "user": {
        "id": "u1", "display_name": "Hà", "email": "ha@example.vn", "is_admin": true
    }}))
    .unwrap();
    assert!(matches!(hello, ServerEvent::Hello { user } if user.is_admin));
}

#[test]
fn rich_message_shape() {
    let mut value = message_json();
    value["reply_to"] = json!({
        "message_id": "0a0b0c0d-0000-4000-8000-000000000009",
        "author": {"id": "6f1c3c1e-0000-4000-8000-000000000002", "display_name": "Nguyễn Văn Hà"},
        "excerpt": "Họp lúc 9 giờ?",
        "deleted": false
    });
    value["mentions"] = json!(["6f1c3c1e-0000-4000-8000-000000000001"]);
    value["reactions"] = json!([{"emoji": "👍", "count": 2, "mine": true}]);
    value["pinned"] = json!(true);
    let mut rich = message();
    rich.reply_to = Some(MessageQuote {
        message_id: "0a0b0c0d-0000-4000-8000-000000000009".into(),
        author: author(),
        excerpt: "Họp lúc 9 giờ?".into(),
        deleted: false,
    });
    rich.mentions = vec!["6f1c3c1e-0000-4000-8000-000000000001".into()];
    rich.reactions = vec![ReactionCount {
        emoji: "👍".into(),
        count: 2,
        mine: true,
    }];
    rich.pinned = true;
    assert_wire(&rich, value);
}

#[test]
fn rich_chat_events() {
    assert_wire(
        &ConversationEvent::ReactionChanged {
            message_id: "m1".into(),
            emoji: "👍".into(),
            user_id: "u1".into(),
            added: true,
        },
        json!({"kind": "reaction_changed", "message_id": "m1", "emoji": "👍", "user_id": "u1", "added": true}),
    );
    assert_wire(
        &ConversationEvent::PinChanged {
            message_id: "m1".into(),
            pinned: false,
            by: "u1".into(),
        },
        json!({"kind": "pin_changed", "message_id": "m1", "pinned": false, "by": "u1"}),
    );
}

#[test]
fn reaction_emoji_allowed_set() {
    assert!(is_reaction_emoji("👍"));
    assert!(is_reaction_emoji("❤️"));
    assert!(!is_reaction_emoji("👍👍"));
    assert!(!is_reaction_emoji("x"));
    assert!(!is_reaction_emoji(""));
    assert_eq!(MAX_PINS, 20);
}

#[test]
fn edit_message_and_events() {
    assert_wire(
        &EditMessage {
            body: "10 giờ".into(),
        },
        json!({"body": "10 giờ"}),
    );
    assert!(EditMessage { body: "x".into() }.is_valid());
    assert!(!EditMessage { body: " \n".into() }.is_valid());
    assert!(!EditMessage { body: "a\0".into() }.is_valid());
    assert!(
        !EditMessage {
            body: "x".repeat(MAX_BODY_BYTES + 1)
        }
        .is_valid()
    );
    assert_wire(
        &ConversationEvent::MessageEdited {
            message_id: "m1".into(),
            body: "10 giờ".into(),
            edited_at: "2026-12-16T02:00:00Z".into(),
        },
        json!({"kind": "message_edited", "message_id": "m1", "body": "10 giờ", "edited_at": "2026-12-16T02:00:00Z"}),
    );
    assert_wire(
        &ConversationEvent::MessageDeleted {
            message_id: "m1".into(),
        },
        json!({"kind": "message_deleted", "message_id": "m1"}),
    );
}

fn team() -> Team {
    Team {
        id: "t1".into(),
        name: "Phòng Kế toán".into(),
        description: None,
        role: TeamRole::Owner,
        member_count: 2,
        created_at: "2026-12-16T02:00:00Z".into(),
    }
}

fn team_json() -> Value {
    json!({
        "id": "t1", "name": "Phòng Kế toán", "description": null, "role": "owner",
        "member_count": 2, "created_at": "2026-12-16T02:00:00Z"
    })
}

#[test]
fn teams_and_channels() {
    assert_wire(&team(), team_json());
    let mut flat = team_json();
    flat["members"] = json!([{
        "user": {"id": "6f1c3c1e-0000-4000-8000-000000000001", "display_name": "Trần Thị Linh",
                 "email": "linh@example.vn", "is_admin": false},
        "role": "member"
    }]);
    assert_wire(
        &TeamDetail {
            team: team(),
            members: vec![TeamMember {
                user: user(),
                role: TeamRole::Member,
            }],
        },
        flat,
    );
    assert_wire(
        &CreateTeam {
            name: "Kế toán".into(),
            description: None,
        },
        json!({"name": "Kế toán"}),
    );
    assert_wire(&UpdateTeam::default(), json!({}));
    assert_wire(
        &AddTeamMember {
            user_id: "u1".into(),
            role: TeamRole::Owner,
        },
        json!({"user_id": "u1", "role": "owner"}),
    );
    assert_wire(
        &UpdateTeamMember {
            role: TeamRole::Member,
        },
        json!({"role": "member"}),
    );
    assert_wire(
        &Channel {
            id: "c1".into(),
            team_id: "t1".into(),
            name: "Chung".into(),
            private: false,
            is_general: true,
        },
        json!({"id": "c1", "team_id": "t1", "name": "Chung", "private": false, "is_general": true}),
    );
    // `private` and `member_ids` may be left out of the request.
    let request: CreateChannel = serde_json::from_value(json!({"name": "Báo cáo"})).unwrap();
    assert!(!request.private && request.member_ids.is_empty());
    assert_wire(
        &CreateChannel {
            name: "Lương".into(),
            private: true,
            member_ids: vec!["u1".into()],
        },
        json!({"name": "Lương", "private": true, "member_ids": ["u1"]}),
    );
    assert_wire(
        &UpdateChannel {
            name: "Khác".into(),
        },
        json!({"name": "Khác"}),
    );
    assert_eq!(clean_name("  Chung "), Some("Chung"));
    assert_eq!(clean_name(" \n"), None);
    assert_eq!(clean_name("a\0"), None);
    assert!(clean_name(&"x".repeat(MAX_NAME_CHARS)).is_some());
    assert!(clean_name(&"x".repeat(MAX_NAME_CHARS + 1)).is_none());
    assert_eq!(GENERAL_CHANNEL, "Chung");
}

#[test]
fn team_socket_frames() {
    assert_wire(
        &ServerEvent::TeamUpserted {
            team: Box::new(team()),
        },
        json!({"type": "team_upserted", "team": team_json()}),
    );
    assert_wire(
        &ServerEvent::TeamRemoved {
            team_id: "t1".into(),
        },
        json!({"type": "team_removed", "team_id": "t1"}),
    );
}

#[test]
fn posts_notes_and_links() {
    assert_wire(
        &ConversationEvent::PostUpdated {
            message_id: "m1".into(),
            replies_locked: true,
        },
        json!({"kind": "post_updated", "message_id": "m1", "replies_locked": true}),
    );
    assert_wire(
        &ConversationEvent::NoteUpdated {
            version: 3,
            updated_by: "u1".into(),
        },
        json!({"kind": "note_updated", "version": 3, "updated_by": "u1"}),
    );
    assert_wire(
        &ConversationEvent::LinksChanged,
        json!({"kind": "links_changed"}),
    );
    assert_wire(
        &ConversationEvent::FileComment {
            file_id: "f1".into(),
            comment: Box::new(FileComment {
                id: "c1".into(),
                file_id: "f1".into(),
                author: UserRef {
                    id: "u1".into(),
                    display_name: "Hà".into(),
                },
                body: "Looks good".into(),
                created_at: "2026-01-01T00:00:00Z".into(),
            }),
        },
        json!({"kind": "file_comment", "file_id": "f1", "comment": {
            "id": "c1", "file_id": "f1",
            "author": {"id": "u1", "display_name": "Hà"},
            "body": "Looks good", "created_at": "2026-01-01T00:00:00Z"}}),
    );
    assert_eq!(
        AddFileComment {
            body: "  hi ".into()
        }
        .cleaned(),
        Some("hi")
    );
    assert_eq!(AddFileComment { body: "  ".into() }.cleaned(), None);
    assert_eq!(
        AddFileComment {
            body: "x".repeat(MAX_BODY_BYTES + 1)
        }
        .cleaned(),
        None
    );
    assert_wire(
        &FileVersionInfo {
            version: 2,
            size: 10,
            mime: "application/pdf".into(),
            uploaded_by: UserRef {
                id: "u1".into(),
                display_name: "Hà".into(),
            },
            created_at: "2026-01-01T00:00:00Z".into(),
        },
        json!({"version": 2, "size": 10, "mime": "application/pdf",
            "uploaded_by": {"id": "u1", "display_name": "Hà"},
            "created_at": "2026-01-01T00:00:00Z"}),
    );
    assert_wire(
        &LockReplies {
            replies_locked: false,
        },
        json!({"replies_locked": false}),
    );
    assert_wire(
        &Post {
            root: message(),
            reply_count: 1,
            last_replies: vec![message()],
            last_activity_seq: 9,
            last_activity_at: "2026-12-16T02:00:00Z".into(),
        },
        json!({
            "root": message_json(), "reply_count": 1, "last_replies": [message_json()],
            "last_activity_seq": 9, "last_activity_at": "2026-12-16T02:00:00Z"
        }),
    );
    assert_wire(
        &Note {
            body: "# Quy trình".into(),
            version: 2,
            updated_by: Some(author()),
            updated_at: Some("2026-12-16T02:00:00Z".into()),
        },
        json!({
            "body": "# Quy trình", "version": 2,
            "updated_by": {"id": "6f1c3c1e-0000-4000-8000-000000000002", "display_name": "Nguyễn Văn Hà"},
            "updated_at": "2026-12-16T02:00:00Z"
        }),
    );
    assert_wire(
        &Note {
            body: String::new(),
            version: 0,
            updated_by: None,
            updated_at: None,
        },
        json!({"body": "", "version": 0, "updated_by": null, "updated_at": null}),
    );
    assert_wire(
        &PutNote {
            body: "x".into(),
            base_version: 1,
        },
        json!({"body": "x", "base_version": 1}),
    );
    assert!(
        PutNote {
            body: String::new(),
            base_version: 0
        }
        .is_valid()
    );
    assert!(
        !PutNote {
            body: "a\0".into(),
            base_version: 0
        }
        .is_valid()
    );
    assert!(
        !PutNote {
            body: "x".repeat(MAX_NOTE_BYTES + 1),
            base_version: 0
        }
        .is_valid()
    );
    assert_wire(
        &ChannelLink {
            id: "l1".into(),
            title: "Báo cáo".into(),
            url: "https://example.vn/bao-cao".into(),
            created_by: author(),
            created_at: "2026-12-16T02:00:00Z".into(),
        },
        json!({
            "id": "l1", "title": "Báo cáo", "url": "https://example.vn/bao-cao",
            "created_by": {"id": "6f1c3c1e-0000-4000-8000-000000000002", "display_name": "Nguyễn Văn Hà"},
            "created_at": "2026-12-16T02:00:00Z"
        }),
    );
    assert_wire(
        &AddLink {
            title: "Báo cáo".into(),
            url: "https://example.vn".into(),
        },
        json!({"title": "Báo cáo", "url": "https://example.vn"}),
    );
}

#[test]
fn https_links_and_headlines() {
    for ok in [
        "https://example.vn",
        "https://example.vn/bao-cao?q=1#top",
        "HTTPS://Example.vn",
        "https://user@example.vn:8443/x",
        "https://127.0.0.1:3000",
    ] {
        assert!(is_https_url(ok), "{ok}");
    }
    for bad in [
        "http://example.vn",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "https://",
        "https:///x",
        "https://user@/x",
        "https://:80",
        "https://a b",
        "https://a\tb",
        "example.vn",
        "",
        "https",
    ] {
        assert!(!is_https_url(bad), "{bad}");
    }
    assert!(!is_https_url(&format!(
        "https://e.vn/{}",
        "a".repeat(MAX_URL_BYTES)
    )));
    let link = AddLink {
        title: " Báo cáo ".into(),
        url: " https://example.vn ".into(),
    };
    assert_eq!(link.cleaned(), Some(("Báo cáo", "https://example.vn")));
    assert_eq!(
        AddLink {
            title: " ".into(),
            url: "https://example.vn".into()
        }
        .cleaned(),
        None
    );
    assert_eq!(clean_headline(" Nghỉ Tết "), Some("Nghỉ Tết"));
    assert_eq!(clean_headline("  "), None);
    assert_eq!(clean_headline(&"x".repeat(MAX_HEADLINE_CHARS + 1)), None);
    let mut request = SendMessage::new("c1", "Nội dung");
    request.announcement_headline = Some(" ".into());
    assert!(!request.is_valid());
    request.announcement_headline = Some("Nghỉ Tết".into());
    assert!(request.is_valid());
}

#[test]
fn in_meeting_wire_shapes() {
    assert_wire(&SetHand { raised: true }, json!({"raised": true}));
    assert_wire(
        &SendMeetingReaction {
            emoji: "❤️".into()
        },
        json!({"emoji": "❤️"}),
    );
    assert_wire(
        &ServerEvent::MeetingReaction {
            code: "meeting".into(),
            participant_id: "person".into(),
            emoji: "❤️".into(),
        },
        json!({"type": "meeting_reaction", "code": "meeting", "participant_id": "person", "emoji": "❤️"}),
    );
}

#[test]
fn recording_wire_shapes() {
    assert_wire(&SetRecording { active: true }, json!({"active": true}));
    assert_wire(
        &ServerEvent::RecordingChanged {
            code: "room".into(),
            by: None,
        },
        json!({"type": "recording_changed", "code": "room", "by": null}),
    );
}

#[test]
fn calling_wire_shapes() {
    assert_wire(
        &PlaceCall {
            user_ids: Some(vec!["user-id".into()]),
            conversation_id: None,
            video: true,
        },
        json!({"user_ids": ["user-id"], "video": true}),
    );
    let call = Call {
        id: "call-id".into(),
        meeting_code: "room".into(),
        caller: author(),
        parties: vec![CallParty {
            user: UserRef {
                id: "user-id".into(),
                display_name: "Linh".into(),
            },
            outcome: None,
            left_at: None,
        }],
        video: true,
        state: CallState::Ringing,
        end_reason: None,
        started_at: "2026-12-17T09:00:00Z".into(),
        answered_at: None,
        ended_at: None,
    };
    let view = json!({
        "id": "call-id", "meeting_code": "room", "caller": author(),
        "parties": [{"user": {"id": "user-id", "display_name": "Linh"}, "outcome": null}],
        "video": true, "state": "ringing", "end_reason": null,
        "started_at": "2026-12-17T09:00:00Z", "answered_at": null, "ended_at": null,
    });
    assert_wire(
        &ServerEvent::CallRinging { call: call.clone() },
        json!({"type": "call_ringing", "call": view}),
    );
    assert_wire(
        &ServerEvent::CallUpdated { call },
        json!({"type": "call_updated", "call": view}),
    );
}

#[test]
fn presence_wire_shapes() {
    assert_wire(
        &ServerEvent::PresenceChanged {
            user_id: "u1".into(),
            presence: Presence {
                status: PresenceStatus::Dnd,
                message: Some("Đang họp".into()),
                message_expires_at: Some("2099-01-01T00:00:00Z".into()),
            },
        },
        json!({"type": "presence_changed", "user_id": "u1", "presence": {
            "status": "dnd", "message": "Đang họp", "message_expires_at": "2099-01-01T00:00:00Z"}}),
    );
    assert_wire(
        &Presence {
            status: PresenceStatus::Offline,
            message: None,
            message_expires_at: None,
        },
        json!({"status": "offline"}),
    );
    assert_wire(
        &SetPresence {
            status: None,
            message: None,
            message_expires_at: None,
        },
        json!({"status": null, "message": null, "message_expires_at": null}),
    );
    assert_wire(&SetIdle { idle: true }, json!({"idle": true}));
    assert_wire(&SetMuted { muted: false }, json!({"muted": false}));
    let ok = |status, message: Option<&str>, expires: Option<&str>| SetPresence {
        status,
        message: message.map(Into::into),
        message_expires_at: expires.map(Into::into),
    };
    assert_eq!(ok(None, Some("  hi "), None).cleaned(), Some(Some("hi")));
    assert_eq!(ok(None, Some("  "), None).cleaned(), Some(None));
    assert_eq!(ok(None, None, Some("2099-01-01T00:00:00Z")).cleaned(), None);
    assert_eq!(
        ok(Some(PresenceStatus::Offline), None, None).cleaned(),
        None
    );
    assert_eq!(
        ok(None, Some(&"x".repeat(MAX_STATUS_MESSAGE_CHARS)), None)
            .cleaned()
            .map(|message| message.map(str::len)),
        Some(Some(MAX_STATUS_MESSAGE_CHARS))
    );
    assert_eq!(
        ok(None, Some(&"x".repeat(MAX_STATUS_MESSAGE_CHARS + 1)), None).cleaned(),
        None
    );
}

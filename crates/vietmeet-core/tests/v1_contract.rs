//! JSON fixtures for the M1 contract (design.md §3.1, §3.2). Both the API and the
//! desktop depend on these shapes; change them only together with design.md.
use serde_json::{Value, json};
use vietmeet_core::v1::*;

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

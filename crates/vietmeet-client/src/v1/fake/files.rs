use std::collections::{HashMap, HashSet};

use vietmeet_core::v1::*;

use super::{FakeV1Client, Fixture, FixturePush};
use crate::{Result, http::error};

pub(super) struct FixtureFile {
    pub conversation: String,
    pub versions: Vec<FixtureVersion>,
}

pub(super) struct FixtureVersion {
    pub summary: FileSummary,
    pub sha256: String,
    pub body: Option<Vec<u8>>,
    pub ready: bool,
}

pub(super) type DownloadGrants = HashMap<String, (String, String, u32)>;

impl Fixture {
    pub(super) fn file(&self, user: &str, id: &str) -> Result<&FixtureFile> {
        let file = self
            .files
            .get(id)
            .ok_or_else(|| error(codes::FILE_NOT_FOUND))?;
        self.room(user, &file.conversation)
            .map_err(|_| error(codes::FILE_NOT_FOUND))?;
        Ok(file)
    }

    pub(super) fn attach(
        &self,
        user: &str,
        conversation: &str,
        refs: &[AttachmentRef],
    ) -> Result<Vec<Attachment>> {
        let mut seen = HashSet::new();
        refs.iter()
            .map(|reference| {
                if !seen.insert((&reference.file_id, reference.version)) {
                    return Err(error(codes::INVALID_REQUEST));
                }
                let file = self.file(user, &reference.file_id)?;
                let version = file
                    .versions
                    .iter()
                    .find(|v| v.ready && v.summary.current_version == reference.version)
                    .filter(|_| file.conversation == conversation)
                    .ok_or_else(|| error(codes::FILE_NOT_FOUND))?;
                let summary = &version.summary;
                Ok(Attachment {
                    file_id: summary.id.clone(),
                    version: summary.current_version,
                    name: summary.name.clone(),
                    size: summary.size,
                    mime: summary.mime.clone(),
                })
            })
            .collect()
    }

    pub(super) fn shared_files(&self, user: &str, conversation: Option<&str>) -> Vec<FileSummary> {
        let mut matches: Vec<_> = self
            .files
            .iter()
            .filter_map(|(id, file)| {
                if conversation.is_some_and(|conversation| file.conversation != conversation) {
                    return None;
                }
                let room = self.room(user, &file.conversation).ok()?;
                file.versions
                    .iter()
                    .rev()
                    .find(|version| {
                        version.ready
                            && room.messages.iter().any(|message| {
                                !message.deleted
                                    && message.attachments.iter().any(|attachment| {
                                        &attachment.file_id == id
                                            && attachment.version == version.summary.current_version
                                    })
                            })
                    })
                    .map(|version| version.summary.clone())
            })
            .collect();
        matches.sort_by(|a, b| (&b.updated_at, &b.id).cmp(&(&a.updated_at, &a.id)));
        matches
    }
}

impl Fixture {
    /// The file for versions and comments: `404` if the caller cannot see it or it was never
    /// shared, `410` once every shared version is gone.
    fn commentable(&self, user: &str, id: &str) -> Result<&FixtureFile> {
        let file = self.file(user, id)?;
        if self
            .shared_files(user, Some(&file.conversation))
            .iter()
            .any(|summary| summary.id == id)
        {
            return Ok(file);
        }
        let shared = self.shared_once.contains(id);
        Err(error(if shared {
            codes::FILE_DELETED
        } else {
            codes::FILE_NOT_FOUND
        }))
    }
}

impl FakeV1Client {
    pub(super) fn versions_of(&self, token: &str, id: &str) -> Result<Vec<FileVersionInfo>> {
        let state = self.0.lock().unwrap();
        let user = state.signed_in(token)?;
        let file = state.commentable(user, id)?;
        let room = state.room(user, &file.conversation)?;
        Ok(file
            .versions
            .iter()
            .rev()
            .filter(|version| {
                version.ready
                    && room.messages.iter().any(|message| {
                        !message.deleted
                            && message.attachments.iter().any(|attachment| {
                                attachment.file_id == id
                                    && attachment.version == version.summary.current_version
                            })
                    })
            })
            .map(|version| FileVersionInfo {
                version: version.summary.current_version,
                size: version.summary.size,
                mime: version.summary.mime.clone(),
                uploaded_by: version.summary.uploaded_by.clone(),
                created_at: version.summary.updated_at.clone(),
            })
            .collect())
    }

    pub(super) fn comments_of(&self, token: &str, id: &str) -> Result<Vec<FileComment>> {
        let state = self.0.lock().unwrap();
        let user = state.signed_in(token)?;
        state.commentable(user, id)?;
        Ok(state
            .file_comments
            .iter()
            .filter(|comment| comment.file_id == id)
            .cloned()
            .collect())
    }

    pub(super) fn comment_on(
        &self,
        token: &str,
        id: &str,
        request: AddFileComment,
    ) -> Result<FileComment> {
        let mut state = self.0.lock().unwrap();
        let user = state.signed_in(token)?.to_owned();
        let body = request
            .cleaned()
            .ok_or_else(|| error(codes::INVALID_REQUEST))?
            .to_owned();
        let file = state.commentable(&user, id)?;
        let conversation = file.conversation.clone();
        let uploader = file
            .versions
            .iter()
            .rev()
            .find(|version| version.ready)
            .map(|version| version.summary.uploaded_by.id.clone());
        let author = state.user(&user)?.clone();
        let comment = FileComment {
            id: state.next_id(),
            file_id: id.to_owned(),
            author: UserRef {
                id: author.id,
                display_name: author.display_name,
            },
            body,
            created_at: "2026-01-01T00:00:00Z".into(),
        };
        state.file_comments.push(comment.clone());
        let room = state.room_mut(&user, &conversation)?;
        let after = room.events.len();
        let activity = room.activity;
        room.add(
            activity,
            ConversationEvent::FileComment {
                file_id: id.to_owned(),
                comment: Box::new(comment.clone()),
            },
        );
        let notify =
            uploader.filter(|uploader| *uploader != user && room.members.contains_key(uploader));
        state.publish_events(&conversation, after, false);
        if let Some(uploader) = notify {
            let item = ActivityItem {
                id: state.next_id(),
                kind: ActivityKind::FileComment,
                actor: comment.author.clone(),
                conversation_id: Some(conversation),
                message_id: None,
                file_id: Some(id.to_owned()),
                call_id: None,
                meeting_code: None,
                emoji: None,
                preview: comment.body.chars().take(160).collect(),
                read: false,
                created_at: "2026-01-01T00:00:00Z".into(),
            };
            state.activity.push((uploader.clone(), item.clone()));
            state.publish(
                &uploader,
                FixturePush::Event(ServerEvent::ActivityCreated {
                    item: Box::new(item),
                }),
            );
        }
        Ok(comment)
    }
}

use std::collections::{HashMap, HashSet};

use vietmeet_core::v1::*;

use super::Fixture;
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

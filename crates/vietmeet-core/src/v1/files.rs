use serde::{Deserialize, Serialize};

pub const MAX_FILE_ATTACHMENTS: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BeginFileUpload {
    pub conversation_id: String,
    pub name: String,
    pub size: u64,
    pub mime: String,
    /// Hex SHA-256 of the upload body.
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileUpload {
    pub file_id: String,
    pub version: u32,
    /// API-relative URL. PUT raw bytes with the caller's bearer token.
    pub upload_url: String,
    pub expires_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileDownload {
    /// API-relative URL. GET with the caller's bearer token.
    pub url: String,
    pub expires_at: String,
}

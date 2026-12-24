use thiserror::Error;

/// Errors from the sync engine.
#[derive(Debug, Error)]
pub enum SyncError {
    #[error("Invalid path '{path}': {reason}")]
    InvalidPath { path: String, reason: String },

    #[error("Invalid filter rule '{rule}': {reason}")]
    InvalidFilter { rule: String, reason: String },

    #[error("Local file system error: {0}")]
    Io(#[from] std::io::Error),

    #[error("Sync state database error: {0}")]
    Database(#[from] rusqlite::Error),

    #[error(
        "The sync state database has schema version {found}, but this version of nut only \
         understands up to {supported}. Update nut, or remove the database to start over."
    )]
    UnsupportedSchema { found: i64, supported: i64 },

    #[error(
        "The {side} folder '{path}' is missing. It is not treated as empty, because that \
         would delete everything on the other side; restore or reconnect it, or remove the \
         folder pair."
    )]
    RootMissing { side: &'static str, path: String },

    #[error("Folder pair '{0}' does not exist")]
    UnknownPair(String),

    #[error("Invalid folder pair configuration: {0}")]
    Json(#[from] serde_json::Error),

    #[error(transparent)]
    Client(#[from] nextcloud_client::NextcloudError),
}

pub type Result<T> = std::result::Result<T, SyncError>;

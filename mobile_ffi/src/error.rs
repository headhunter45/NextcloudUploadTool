use nextcloud_client::NextcloudError;
use nextcloud_sync::{FailureKind, RunFailure, SyncError};

/// What went wrong, by the kind of reaction it needs. The message is meant for people.
#[derive(Debug, thiserror::Error, uniffi::Error)]
#[uniffi(flat_error)]
pub enum NutError {
    /// The server rejected the username or app password: the user must log in again.
    #[error("{0}")]
    Unauthorized(String),
    /// The server could not be reached, or the connection broke. Worth retrying.
    #[error("{0}")]
    Network(String),
    /// The server answered with an error, or with something that is not Nextcloud's.
    #[error("{0}")]
    Server(String),
    /// The remote file or folder does not exist.
    #[error("{0}")]
    NotFound(String),
    /// The user did not approve the login in time.
    #[error("The login was not approved in time")]
    LoginTimedOut,
    #[error("Account '{0}' does not exist")]
    UnknownAccount(String),
    #[error("Folder pair '{0}' does not exist")]
    UnknownPair(String),
    /// The pair is being synced, so it cannot be synced again, changed or deleted yet.
    #[error("Folder pair '{0}' is being synced")]
    SyncInProgress(String),
    /// A pair's local or remote folder is gone, although it was synced before.
    #[error("{0}")]
    RootMissing(String),
    /// A URL, path, filter rule or setting is not valid.
    #[error("{0}")]
    InvalidInput(String),
    /// Reading or writing files on the device failed.
    #[error("{0}")]
    LocalStorage(String),
    /// The app's [`SecretStore`](crate::SecretStore) failed, or has no password for the
    /// account.
    #[error("{0}")]
    SecretStore(String),
    /// Anything else, including bugs.
    #[error("{0}")]
    Internal(String),
}

pub(crate) type Result<T> = std::result::Result<T, NutError>;

impl From<NextcloudError> for NutError {
    fn from(e: NextcloudError) -> Self {
        let message = e.to_string();
        match e {
            NextcloudError::AuthenticationFailed { .. } => Self::Unauthorized(message),
            NextcloudError::Http(e) => match e.status().map(|s| s.as_u16()) {
                Some(401) => Self::Unauthorized(message),
                Some(404) => Self::NotFound(message),
                Some(_) => Self::Server(message),
                None if e.is_decode() => Self::Server(message),
                None if e.is_builder() => Self::InvalidInput(message),
                None => Self::Network(message),
            },
            NextcloudError::ServerError { status: 401, .. } => Self::Unauthorized(message),
            NextcloudError::ServerError { .. }
            | NextcloudError::NotNextcloud { .. }
            | NextcloudError::OcsApiError { .. }
            | NextcloudError::PreconditionFailed { .. }
            | NextcloudError::AlreadyExists { .. } => Self::Server(message),
            NextcloudError::UploadStalled { .. } | NextcloudError::DownloadStalled { .. } => {
                Self::Network(message)
            }
            NextcloudError::NotFound { .. } => Self::NotFound(message),
            NextcloudError::InvalidUrl(_) | NextcloudError::InvalidPath { .. } => {
                Self::InvalidInput(message)
            }
            NextcloudError::Io(_) => Self::LocalStorage(message),
            NextcloudError::Json(_) | NextcloudError::Other(_) => Self::Internal(message),
        }
    }
}

impl From<SyncError> for NutError {
    fn from(e: SyncError) -> Self {
        let message = e.to_string();
        match e {
            SyncError::Client(e) => e.into(),
            SyncError::InvalidPath { .. } | SyncError::InvalidFilter { .. } => {
                Self::InvalidInput(message)
            }
            SyncError::Io(_) => Self::LocalStorage(message),
            SyncError::RootMissing { .. } => Self::RootMissing(message),
            SyncError::UnknownPair(id) => Self::UnknownPair(id),
            SyncError::Database(_) | SyncError::UnsupportedSchema { .. } | SyncError::Json(_) => {
                Self::Internal(message)
            }
        }
    }
}

impl From<&NutError> for RunFailure {
    fn from(e: &NutError) -> Self {
        let kind = match e {
            NutError::Unauthorized(_) | NutError::SecretStore(_) | NutError::UnknownAccount(_) => {
                FailureKind::LoginNeeded
            }
            NutError::Network(_) => FailureKind::Network,
            NutError::Server(_) | NutError::NotFound(_) => FailureKind::Server,
            NutError::RootMissing(_) => FailureKind::FolderMissing,
            NutError::LocalStorage(_) => FailureKind::LocalStorage,
            _ => FailureKind::Other,
        };
        Self {
            kind,
            message: e.to_string(),
        }
    }
}

/// The message of an unexpected exception from the app, without the stack trace after it.
pub(crate) fn first_line(reason: &str) -> String {
    reason.lines().next().unwrap_or_default().trim().to_string()
}

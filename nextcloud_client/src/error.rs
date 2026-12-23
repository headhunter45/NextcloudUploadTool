use thiserror::Error;

/// The central error type for all operations in the Nextcloud client library.
#[derive(Debug, Error)]
pub enum NextcloudError {
    #[error("Invalid URL: {0}")]
    InvalidUrl(#[from] url::ParseError),

    #[error("HTTP request failed: {}", describe_error_chain(.0))]
    Http(#[from] reqwest::Error),

    #[error("Upload of '{path}' stalled: no progress for {} seconds", .stall.as_secs())]
    UploadStalled {
        path: String,
        stall: std::time::Duration,
    },

    #[error("Download of '{path}' stalled: no data for {} seconds", .stall.as_secs())]
    DownloadStalled {
        path: String,
        stall: std::time::Duration,
    },

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON serialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("Authentication failed for user '{username}': {message}")]
    AuthenticationFailed { username: String, message: String },

    #[error("Resource not found at '{path}'")]
    NotFound { path: String },

    #[error("'{path}' changed on the server (the upload's precondition failed)")]
    PreconditionFailed { path: String },

    #[error("'{path}' already exists")]
    AlreadyExists { path: String },

    #[error("Invalid file path '{path}': {reason}")]
    InvalidPath { path: String, reason: String },

    #[error("Nextcloud server error (HTTP {status}): {message}")]
    ServerError { status: u16, message: String },

    #[error("Nextcloud OCS API error (Code {status_code}): {message}")]
    OcsApiError { status_code: i32, message: String },

    #[error("No Nextcloud server was found at '{address}'")]
    NotNextcloud { address: String },

    #[error("{0}")]
    Other(String),
}

/// Render an error followed by its chain of underlying causes, e.g.
/// `error sending request for url (...): operation timed out`.
fn describe_error_chain(err: &(dyn std::error::Error + 'static)) -> String {
    let mut out = err.to_string();
    let mut source = err.source();
    while let Some(cause) = source {
        let text = cause.to_string();
        if !out.contains(&text) {
            out.push_str(": ");
            out.push_str(&text);
        }
        source = cause.source();
    }
    out
}

/// Convenience type alias for `Result<T, NextcloudError>`.
pub type Result<T> = std::result::Result<T, NextcloudError>;

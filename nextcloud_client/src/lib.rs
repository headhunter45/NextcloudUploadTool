//! # Nextcloud Client Library
//!
//! A high-performance, asynchronous Rust library for interacting with Nextcloud's
//! WebDAV file transfer APIs, OCS Sharing API, and credential storage.
//!
//! ## Features
//!
//! - `desktop` (default): OS keyring secrets ([`secrets::KeyringSecretStore`]), the user's
//!   config directory ([`CredentialStore`]), and opening the browser for login
//!   ([`interactive_browser_login`]). Turn it off for mobile targets and use
//!   [`AccountStore`] with your own directory and [`SecretStore`].
//! - `native-tls` (default): TLS through the platform library, with OpenSSL vendored where
//!   one is needed.
//! - `rustls`: pure-Rust TLS with bundled Mozilla root certificates, for targets where
//!   OpenSSL is hard to cross-compile (Android, iOS). Build mobile targets with
//!   `--no-default-features --features rustls`.

#[cfg(not(any(feature = "native-tls", feature = "rustls")))]
compile_error!("nextcloud_client needs a TLS backend: enable the `native-tls` or `rustls` feature.");

pub mod accounts;
pub mod auth;
pub mod checksum;
pub mod client;
pub mod config;
#[cfg(feature = "desktop")]
pub mod credentials;
pub mod discovery;
pub mod download;
pub mod error;
pub mod fetch;
pub mod listing;
pub mod models;
pub mod operations;
pub mod progress;
pub mod secrets;
pub mod sharing;
pub mod webdav;

// Convenient top-level re-exports
pub use accounts::{AccountStore, StoredAccount};
#[cfg(feature = "desktop")]
pub use auth::interactive_browser_login;
pub use auth::{
    initiate_login_flow, poll_login_flow, wait_for_login_flow, LoginFlowInitResponse,
    LoginFlowPollInfo, LoginFlowPollSuccess,
};
pub use checksum::{Sha1Hasher, find_sha1, normalize_checksums, oc_checksum, sha1_hex};
pub use client::{NextcloudClient, ServerStatus};
pub use config::{AccountCredentials, ClientConfig, DEFAULT_USER_AGENT, VERSION, VERSION_MARKER};
#[cfg(feature = "desktop")]
pub use credentials::{CredentialStore, KEYRING_SERVICE_NAME};
#[cfg(feature = "desktop")]
pub use secrets::KeyringSecretStore;
pub use secrets::{MemorySecretStore, SecretStore};
pub use discovery::{discover_server, DiscoveredServer};
pub use download::{
    build_direct_download_url, build_subfile_download_url, validate_share_token,
    MAX_SHARE_TOKEN_LENGTH, MIN_SHARE_TOKEN_LENGTH,
};
pub use error::{NextcloudError, Result};
pub use fetch::{DownloadOptions, DownloadResult, PARTIAL_FILE_PREFIX};
pub use listing::{normalize_remote_path, RemoteEntry, RemoteEntryKind};
pub use models::{UploadOptions, UploadResult};
pub use progress::{ProgressCallback, ProgressEvent};
pub use sharing::{CreateShareParams, ShareInfo, ShareType};
pub use webdav::{UploadParams, UploadPrecondition};

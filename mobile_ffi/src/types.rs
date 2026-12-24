//! The data types of the API.
//!
//! `#[uniffi::remote]` items describe a type of the client or sync crate to UniFFI; the
//! compiler checks that they match the original.

use nextcloud_client::StoredAccount;
pub use nextcloud_client::{RemoteEntry, RemoteEntryKind};
pub use nextcloud_sync::{
    Action, ActionOutcome, ConflictChoice, ConflictKind, ConflictPolicy, ConflictReport,
    DeletePolicy, EntryKind, FailureKind, FileVersion, FilterAction, FilterRule, FolderPair,
    LocalEntry, OpenConflict, PathMessage, Resolution, RunFailure, SyncMode, SyncRun,
};

use crate::error::first_line;

// --- Accounts ---

/// A connected Nextcloud account.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Account {
    /// `username@host`; what other calls take as `account_id`.
    pub id: String,
    pub label: Option<String>,
    pub username: String,
    pub server_url: String,
    pub is_default: bool,
}

impl From<StoredAccount> for Account {
    fn from(a: StoredAccount) -> Self {
        Self {
            id: a.id,
            label: a.label,
            username: a.username,
            server_url: a.server_url,
            is_default: a.is_default,
        }
    }
}

/// What a server says about itself.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ServerInfo {
    /// For example `35.0.4`.
    pub version: String,
    /// The name of the installation, usually `Nextcloud`.
    pub product_name: Option<String>,
    /// The server is in maintenance mode and will refuse most requests.
    pub maintenance: bool,
}

impl From<nextcloud_client::ServerStatus> for ServerInfo {
    fn from(s: nextcloud_client::ServerStatus) -> Self {
        Self {
            version: s.version_string,
            product_name: s.product_name,
            maintenance: s.maintenance,
        }
    }
}

/// A server found by `find_server`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct FoundServer {
    /// Its base URL, to log in to.
    pub url: String,
    pub info: ServerInfo,
}

/// A login waiting for the user's approval in a browser. It can be saved and passed to
/// `wait_for_login` again if the app is restarted meanwhile; treat it as a secret.
#[derive(Clone, uniffi::Record)]
pub struct PendingLogin {
    /// The page to open for the user.
    pub login_url: String,
    pub poll_endpoint: String,
    pub poll_token: String,
}

// --- Remote files ---

#[uniffi::remote(Enum)]
pub enum RemoteEntryKind {
    File,
    Folder,
}

/// A file or folder on the server.
#[uniffi::remote(Record)]
pub struct RemoteEntry {
    /// Path from the user's files root, with a leading `/`.
    pub path: String,
    pub kind: RemoteEntryKind,
    /// Size in bytes; for a folder, of everything in it.
    pub size: u64,
    /// Seconds since the Unix epoch.
    pub mtime: Option<i64>,
    pub etag: Option<String>,
    pub file_id: Option<u64>,
    /// Nextcloud permission letters, such as `RGDNVCK`.
    pub permissions: Option<String>,
    /// Checksums the uploader supplied, such as `SHA1:…`.
    pub checksums: Option<String>,
}

// --- Local files ---

#[uniffi::remote(Enum)]
pub enum EntryKind {
    File,
    Folder,
}

/// A file or folder on the device.
#[uniffi::remote(Record)]
pub struct LocalEntry {
    /// Path relative to the pair's folder (`a/b.txt`).
    pub path: String,
    pub kind: EntryKind,
    /// Size in bytes (0 for folders).
    pub size: u64,
    /// Modification time in whole seconds since the Unix epoch, if known.
    pub mtime: Option<i64>,
}

// --- Folder pairs ---

/// Which direction changes flow in.
#[uniffi::remote(Enum)]
pub enum SyncMode {
    /// Local changes are uploaded; remote changes are ignored.
    UploadOnly,
    /// Remote changes are downloaded; local changes are ignored.
    DownloadOnly,
    /// Changes on either side are copied to the other.
    TwoWay,
    /// The remote folder is made identical to the local one.
    UploadMirror,
    /// The local folder is made identical to the remote one.
    DownloadMirror,
}

/// Whether deleting a file on one side deletes it on the other.
#[uniffi::remote(Enum)]
pub enum DeletePolicy {
    /// The file is copied back instead.
    Never,
    /// The file is deleted on the other side too, in the directions the mode allows.
    Propagate,
}

/// What to do when a file changed on both sides since the last sync.
#[uniffi::remote(Enum)]
pub enum ConflictPolicy {
    /// Keep both: one version is saved as a conflict copy.
    KeepBoth,
    PreferLocal,
    PreferRemote,
    /// The later modification time wins; if that is unclear, both are kept.
    NewestWins,
    /// Leave the file alone and report the conflict.
    Defer,
}

#[uniffi::remote(Enum)]
pub enum FilterAction {
    Include,
    Exclude,
}

/// An rsync-style include or exclude rule. The first matching rule decides.
#[uniffi::remote(Record)]
pub struct FilterRule {
    pub action: FilterAction,
    pub pattern: String,
}

/// A device folder kept in sync with a Nextcloud folder.
#[uniffi::remote(Record)]
pub struct FolderPair {
    /// Chosen by the app, for example a UUID.
    pub id: String,
    pub account_id: String,
    /// The device folder; only the app interprets it (for example a `content://` URI).
    pub local_root: String,
    /// The Nextcloud folder, from the user's files root (`/Photos/Phone`).
    pub remote_root: String,
    pub mode: SyncMode,
    pub delete_policy: DeletePolicy,
    pub conflict_policy: ConflictPolicy,
    /// Checked in order, before the default rules.
    pub filters: Vec<FilterRule>,
    /// Whether the built-in rules (temporary and partial files) apply too.
    pub use_default_filters: bool,
    /// Whether to sync automatically. This and the settings below are for the app's
    /// scheduler; `sync_pair` ignores them.
    pub enabled: bool,
    /// How long to wait between automatic syncs.
    pub interval_minutes: u32,
    /// Also sync soon after files on the device change, not only every `interval_minutes`.
    pub instant: bool,
    /// Sync automatically only on Wi-Fi (or another unmetered network).
    pub wifi_only: bool,
    /// Sync automatically only while charging.
    pub charging_only: bool,
}

// --- Syncing ---

/// Options for `sync_pair`.
#[derive(Debug, Clone, Default, PartialEq, Eq, uniffi::Record)]
pub struct SyncOptions {
    /// Change nothing; the summary's `planned` lists what a sync would do.
    #[uniffi(default = false)]
    pub dry_run: bool,
    /// How many files to transfer at the same time.
    #[uniffi(default = 4)]
    pub concurrency: u32,
    /// The user's decisions about conflicts listed by `pair_status`.
    #[uniffi(default = [])]
    pub choices: Vec<ConflictChoice>,
}

/// Receives progress while a pair syncs.
#[uniffi::export(with_foreign)]
pub trait SyncListener: Send + Sync {
    /// Called on background threads, often: `Transfer` arrives for every block of data. The
    /// sync waits for it to return, so hand the event over and return quickly. Exceptions
    /// are ignored.
    fn on_event(&self, event: SyncEvent) -> Result<(), ListenerError>;
}

/// What a [`SyncListener`] may throw; it has no effect on the sync.
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum ListenerError {
    #[error("{reason}")]
    Failed { reason: String },
}

impl From<uniffi::UnexpectedUniFFICallbackError> for ListenerError {
    fn from(e: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::Failed {
            reason: first_line(&e.reason),
        }
    }
}

/// How much a sync is going to do.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PlanCounts {
    pub create_folders: u64,
    pub uploads: u64,
    pub upload_bytes: u64,
    pub downloads: u64,
    pub download_bytes: u64,
    pub delete_local: u64,
    pub delete_remote: u64,
    pub conflicts: u64,
}

impl From<nextcloud_sync::PlanCounts> for PlanCounts {
    fn from(c: nextcloud_sync::PlanCounts) -> Self {
        Self {
            create_folders: c.create_folders as u64,
            uploads: c.uploads as u64,
            upload_bytes: c.upload_bytes,
            downloads: c.downloads as u64,
            download_bytes: c.download_bytes,
            delete_local: c.delete_local as u64,
            delete_remote: c.delete_remote as u64,
            conflicts: c.conflicts as u64,
        }
    }
}

/// Progress of a sync.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum SyncEvent {
    /// Both sides were compared; the work is about to start.
    Planned {
        counts: PlanCounts,
    },
    ActionStarted {
        action: Action,
    },
    /// Bytes transferred so far for one file.
    Transfer {
        path: String,
        bytes: u64,
        total: Option<u64>,
    },
    ActionFinished {
        action: Action,
        outcome: ActionOutcome,
    },
    Finished {
        cancelled: bool,
        errors: u64,
        conflicts: u64,
    },
}

impl From<nextcloud_sync::SyncEvent> for SyncEvent {
    fn from(e: nextcloud_sync::SyncEvent) -> Self {
        use nextcloud_sync::SyncEvent as E;
        match e {
            E::Planned { counts } => Self::Planned {
                counts: counts.into(),
            },
            E::ActionStarted { action } => Self::ActionStarted { action },
            E::Transfer { path, bytes, total } => Self::Transfer { path, bytes, total },
            E::ActionFinished { action, outcome } => Self::ActionFinished { action, outcome },
            E::Finished {
                cancelled,
                errors,
                conflicts,
            } => Self::Finished {
                cancelled,
                errors: errors as u64,
                conflicts: conflicts as u64,
            },
        }
    }
}

/// One step of a sync.
#[uniffi::remote(Enum)]
pub enum Action {
    CreateLocalFolder {
        path: String,
    },
    CreateRemoteFolder {
        path: String,
    },
    Upload {
        path: String,
        size: u64,
    },
    Download {
        path: String,
        size: u64,
    },
    DeleteLocal {
        path: String,
        kind: EntryKind,
    },
    DeleteRemote {
        path: String,
        kind: EntryKind,
    },
    /// Both sides already match; only remembered.
    RecordState {
        path: String,
        kind: EntryKind,
    },
    /// Gone from both sides; only forgotten.
    ForgetState {
        path: String,
    },
    Conflict {
        path: String,
        kind: ConflictKind,
        resolution: Resolution,
    },
}

/// How an action ended.
#[uniffi::remote(Enum)]
pub enum ActionOutcome {
    Done,
    /// Something changed after planning; the next sync handles it.
    Skipped {
        reason: String,
    },
    /// A conflict left for the user.
    Deferred,
    Failed {
        error: String,
    },
}

#[uniffi::remote(Enum)]
pub enum ConflictKind {
    BothCreated,
    BothModified,
    LocalModifiedRemoteDeleted,
    LocalDeletedRemoteModified,
    /// A file on one side and a folder on the other.
    TypeMismatch,
}

/// How a conflict is settled.
#[uniffi::remote(Enum)]
pub enum Resolution {
    KeepBoth,
    UseLocal,
    UseRemote,
    Defer,
}

/// What happened to one conflict.
#[uniffi::remote(Record)]
pub struct ConflictReport {
    pub path: String,
    pub kind: ConflictKind,
    pub resolution: Resolution,
    pub outcome: ActionOutcome,
    /// The path of the conflict copy, if one was made.
    pub conflict_copy: Option<String>,
}

/// The size and modification time of one side of a conflict.
#[uniffi::remote(Record)]
pub struct FileVersion {
    pub size: u64,
    /// Seconds since the Unix epoch.
    pub mtime: Option<i64>,
}

/// A conflict that waits for the user's decision.
#[uniffi::remote(Record)]
pub struct OpenConflict {
    pub path: String,
    pub kind: ConflictKind,
    /// Null if it was deleted on the device.
    pub local: Option<FileVersion>,
    /// Null if it was deleted on the server.
    pub remote: Option<FileVersion>,
}

/// The user's decision about a conflict. It is ignored if either side changed since, so
/// nobody decides about a version they have not seen.
#[uniffi::remote(Record)]
pub struct ConflictChoice {
    pub conflict: OpenConflict,
    pub resolution: Resolution,
}

/// A file and what happened to it.
#[uniffi::remote(Record)]
pub struct PathMessage {
    pub path: String,
    pub message: String,
}

/// The result of a sync.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct SyncSummary {
    pub dry_run: bool,
    pub cancelled: bool,
    /// Everything was done: nothing failed, was skipped, deferred or left out.
    pub complete: bool,
    /// What a dry run would do; empty for a real sync.
    pub planned: Vec<Action>,
    pub uploaded: u64,
    pub upload_bytes: u64,
    pub downloaded: u64,
    pub download_bytes: u64,
    pub folders_created: u64,
    pub deleted_local: u64,
    pub deleted_remote: u64,
    pub conflicts: Vec<ConflictReport>,
    /// Files that changed during the sync; the next one handles them.
    pub skipped: Vec<PathMessage>,
    pub errors: Vec<PathMessage>,
    /// Steps left out because the sync was cancelled.
    pub not_started: u64,
}

impl From<nextcloud_sync::RunSummary> for SyncSummary {
    fn from(s: nextcloud_sync::RunSummary) -> Self {
        Self {
            dry_run: s.dry_run,
            cancelled: s.cancelled,
            complete: s.is_complete(),
            planned: if s.dry_run {
                s.plan.actions
            } else {
                Vec::new()
            },
            uploaded: s.uploaded as u64,
            upload_bytes: s.upload_bytes,
            downloaded: s.downloaded as u64,
            download_bytes: s.download_bytes,
            folders_created: s.folders_created as u64,
            deleted_local: s.deleted_local as u64,
            deleted_remote: s.deleted_remote as u64,
            conflicts: s.conflicts,
            skipped: s.skipped,
            errors: s.errors,
            not_started: s.not_started as u64,
        }
    }
}

// --- History ---

/// Why a sync could not be carried out.
#[uniffi::remote(Enum)]
pub enum FailureKind {
    /// The user has to log in again.
    LoginNeeded,
    /// The server could not be reached.
    Network,
    /// The server reported an error.
    Server,
    /// The local or remote folder is gone.
    FolderMissing,
    /// Files on the device could not be read or written.
    LocalStorage,
    Other,
}

#[uniffi::remote(Record)]
pub struct RunFailure {
    pub kind: FailureKind,
    pub message: String,
}

/// One past sync.
#[uniffi::remote(Record)]
pub struct SyncRun {
    /// Later runs have higher ids.
    pub id: i64,
    /// Seconds since the Unix epoch.
    pub started_at: i64,
    /// Seconds since the Unix epoch.
    pub finished_at: i64,
    /// Set if the sync could not be carried out; everything below is empty then.
    pub failure: Option<RunFailure>,
    pub cancelled: bool,
    pub uploaded: u64,
    pub upload_bytes: u64,
    pub downloaded: u64,
    pub download_bytes: u64,
    pub folders_created: u64,
    pub deleted_local: u64,
    pub deleted_remote: u64,
    /// Conflicts settled in this run.
    pub conflicts_resolved: u64,
    /// Conflicts left for the user.
    pub conflicts_open: u64,
    /// The conflict copies that were made.
    pub conflict_copies: Vec<String>,
    /// Files that changed during the sync. Long lists are cut off, here and in `errors`.
    pub skipped: Vec<PathMessage>,
    pub errors: Vec<PathMessage>,
    /// The number of errors, including those cut off.
    pub error_count: u64,
}

/// How a pair is doing.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PairStatus {
    /// Null if it was never synced.
    pub last_run: Option<SyncRun>,
    /// The conflicts waiting for the user, by path.
    pub open_conflicts: Vec<OpenConflict>,
}

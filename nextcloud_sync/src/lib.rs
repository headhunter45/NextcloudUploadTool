//! # Nextcloud Sync Engine
//!
//! Folder sync between a local folder and a Nextcloud folder, shared by the `nut sync`
//! command and the mobile apps.
//!
//! - [`sync_pair`]: syncs one pair. It scans both sides, plans with [`plan`] (a three-way
//!   comparison against the last-synced state), and executes the plan, returning a
//!   [`RunSummary`]. See the [`executor`] module for its safety rules and conflict handling.
//! - [`FolderPair`]: a local folder mapped to a remote folder, with its [`SyncMode`],
//!   [`DeletePolicy`], [`ConflictPolicy`] and filter rules.
//! - [`LocalFs`]: the local side, abstracted so Android can use Storage Access Framework
//!   URIs; [`StdFs`] implements it with `std::fs`.
//! - [`Remote`]: the server side, implemented by `NextcloudClient`.
//! - [`StateDb`]: the SQLite database holding the pairs and what each path looked like at
//!   the last sync.
//! - [`SyncRun`] and [`OpenConflict`]: the history of runs, and conflicts waiting for a
//!   decision, for apps that show them.
//! - [`FilterSet`]: rsync-style ordered include/exclude rules with sensible defaults.
//!
//! Every path inside a pair is pair-relative (see [`path`]).
//!
//! ## Features
//!
//! `native-tls` (default) or `rustls` selects the TLS backend of `nextcloud_client`. Mobile
//! builds use `--no-default-features --features rustls`.

pub mod error;
pub mod executor;
pub mod filter;
pub mod history;
pub mod local_fs;
pub mod pair;
pub mod path;
pub mod planner;
pub mod remote;
pub mod state;

pub use error::{Result, SyncError};
pub use executor::{
    ActionOutcome, CancelFlag, ConflictReport, EventCallback, PathMessage, RunSummary, SyncEvent,
    SyncOptions, has_changes_to_send, sync_pair,
};
pub use filter::{DEFAULT_EXCLUDES, FilterAction, FilterRule, FilterSet};
pub use history::{ConflictChoice, FailureKind, FileVersion, OpenConflict, RunFailure, SyncRun};
pub use local_fs::{EntryKind, LocalEntry, LocalFs, StdFs, TEMP_FILE_PREFIX};
pub use pair::{ConflictPolicy, DeletePolicy, FolderPair, SyncMode};
pub use planner::{
    Action, Change, ConflictKind, Plan, PlanCounts, RemoteItem, Resolution, plan, plan_with_hashes,
};
pub use remote::{Remote, UploadBody};
pub use state::{SCHEMA_VERSION, StateDb, SyncedEntry};

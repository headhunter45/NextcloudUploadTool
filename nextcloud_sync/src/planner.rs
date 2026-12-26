//! The sync planner: a three-way comparison that turns two snapshots and the last-synced
//! state into an explicit list of actions.
//!
//! For every path the planner works out what happened on each side since the last sync,
//! using the [`StateDb`](crate::StateDb) record as the common ancestor:
//!
//! - locally, a file is unchanged when its size and modification time match the record
//!   (rsync's "quick check"); a file whose modification time changed but whose size and
//!   content hash still match the record is unchanged too (it was only touched);
//! - remotely, a file is unchanged when its ETag, size and checksums all match the record.
//!   Nextcloud can keep a file's ETag when it is overwritten within the same second, so
//!   the ETag alone is not enough. Checksums are compared only with the checksums recorded
//!   for the server (a file downloaded without any stays unchanged while it still has
//!   none), never with the local hash.
//!
//! The pair's [`SyncMode`] and [`DeletePolicy`] then decide what to do. When both sides
//! changed in ways that cannot both be kept automatically, the planner emits a
//! [`Action::Conflict`] carrying the [`Resolution`] chosen by the pair's
//! [`ConflictPolicy`], instead of silently picking a side.
//!
//! The planner only plans: apart from the local content hashes it asks for through a
//! callback ([`plan_with_hashes`]), it performs no I/O, so it is fully testable and its
//! output can be shown as a dry run ([`Plan::summary`]).
//!
//! ## Decisions for files
//!
//! States: `-` absent (never synced, not there), `C` created, `U` unchanged, `M` modified,
//! `D` deleted. Each cell gives the action for delete policy *propagate* / *never*.
//!
//! | local, remote | two-way | upload-only | download-only | upload-mirror | download-mirror |
//! |---|---|---|---|---|---|
//! | `C`, `-` | upload | upload | – | upload | delete local / – |
//! | `-`, `C` | download | – | download | delete remote / – | download |
//! | `C`, `C` | conflict | conflict | conflict | upload | download |
//! | `M`, `U` | upload | upload | – | upload | download |
//! | `U`, `M` | download | – | download | upload | download |
//! | `M`, `M` | conflict | conflict | conflict | upload | download |
//! | `D`, `U` | delete remote / download | delete remote / – | – | delete remote / – | download |
//! | `U`, `D` | delete local / upload | – | delete local / – | upload | delete local / – |
//! | `D`, `D` | forget | forget | forget | forget | forget |
//! | `M`, `D` | conflict / upload | upload | conflict / – | upload | delete local / – |
//! | `D`, `M` | conflict / download | conflict / – | download | delete remote / – | download |
//!
//! `C`,`C` and `M`,`M` are not conflicts when both files are identical; then only the state
//! is recorded. They are identical when they have the same size and the local file's SHA1
//! matches the server's `SHA1:` checksum. Without a server SHA1 the contents cannot be
//! compared without downloading: `M`,`M` is then a conflict, and `C`,`C` (typically the
//! first sync of folders that were copied to both sides) falls back to the same size and
//! modification time.
//! A path that is a file on one side and a folder on the other is always a conflict.
//!
//! ## Folders
//!
//! Folders follow the same table, with "upload"/"download" meaning "create the folder"
//! (folders are never "modified"). Two extra rules keep folders consistent:
//!
//! - a folder is deleted on a side only if everything inside it on that side is deleted
//!   too, and nothing is about to be created inside it; otherwise the deletion is dropped;
//! - before anything is created on a side, any missing parent folders are created.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use nextcloud_client::{RemoteEntry, RemoteEntryKind, find_sha1};
use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::local_fs::{EntryKind, LocalEntry};
use crate::pair::{ConflictPolicy, DeletePolicy, FolderPair, SyncMode};
use crate::path;
use crate::state::SyncedEntry;

/// A remote entry with a pair-relative path, as the planner needs it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteItem {
    /// Pair-relative path.
    pub path: String,
    pub kind: EntryKind,
    pub size: u64,
    pub mtime: Option<i64>,
    pub etag: Option<String>,
    pub file_id: Option<u64>,
    /// The server's checksums, normalized (see [`RemoteEntry::checksums`]); `None` if the
    /// file has none.
    #[serde(default)]
    pub checksums: Option<String>,
}

impl RemoteItem {
    /// The server's SHA1 checksum (lowercase hex), if it has one.
    pub fn sha1(&self) -> Option<String> {
        self.checksums.as_deref().and_then(find_sha1)
    }

    /// Converts a listing entry to a pair-relative item. Returns `None` for the pair's
    /// remote root itself and for entries outside it.
    pub fn from_entry(pair: &FolderPair, entry: &RemoteEntry) -> Option<Self> {
        let relative = pair.relative_remote_path(&entry.path)?;
        if relative.is_empty() {
            return None;
        }
        Some(Self {
            path: relative.to_string(),
            kind: match entry.kind {
                RemoteEntryKind::File => EntryKind::File,
                RemoteEntryKind::Folder => EntryKind::Folder,
            },
            size: entry.size,
            mtime: entry.mtime,
            etag: entry.etag.clone(),
            file_id: entry.file_id,
            checksums: entry.checksums.clone(),
        })
    }
}

/// What happened to a path on one side since the last sync.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    /// Not there, and never synced.
    Absent,
    /// There, but never synced.
    Created,
    /// Same as at the last sync.
    Unchanged,
    /// Different from the last sync.
    Modified,
    /// Gone since the last sync.
    Deleted,
}

/// Why a path is in conflict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConflictKind {
    /// Created independently on both sides, with different content.
    BothCreated,
    /// Changed on both sides since the last sync.
    BothModified,
    /// Changed locally, deleted on the server.
    LocalModifiedRemoteDeleted,
    /// Deleted locally, changed on the server.
    LocalDeletedRemoteModified,
    /// A file on one side and a folder on the other.
    TypeMismatch,
}

impl ConflictKind {
    fn describe(self) -> &'static str {
        match self {
            Self::BothCreated => "created on both sides",
            Self::BothModified => "changed on both sides",
            Self::LocalModifiedRemoteDeleted => "changed locally, deleted on the server",
            Self::LocalDeletedRemoteModified => "deleted locally, changed on the server",
            Self::TypeMismatch => "a file on one side, a folder on the other",
        }
    }
}

/// How the executor should settle a conflict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Resolution {
    /// Keep both versions: one keeps the name and the other is saved as a conflicted copy.
    /// When one side deleted the file, the changed version is restored.
    KeepBoth,
    /// Make both sides match the local version (which may mean deleting the remote one).
    UseLocal,
    /// Make both sides match the remote version (which may mean deleting the local one).
    UseRemote,
    /// Leave both sides untouched and report the conflict.
    Defer,
}

impl Resolution {
    fn describe(self) -> &'static str {
        match self {
            Self::KeepBoth => "keep both",
            Self::UseLocal => "use local",
            Self::UseRemote => "use remote",
            Self::Defer => "deferred",
        }
    }
}

/// One step of a sync plan. Paths are pair-relative.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    /// Create a local folder.
    CreateLocalFolder { path: String },
    /// Create a remote folder.
    CreateRemoteFolder { path: String },
    /// Copy a local file to the server.
    Upload { path: String, size: u64 },
    /// Copy a remote file to the local folder.
    Download { path: String, size: u64 },
    /// Delete a local file or folder (folders only once empty).
    DeleteLocal { path: String, kind: EntryKind },
    /// Delete a remote file or folder.
    DeleteRemote { path: String, kind: EntryKind },
    /// Both sides already match: record the current state without transferring anything.
    RecordState { path: String, kind: EntryKind },
    /// The path is gone from both sides: remove its record (and its descendants').
    ForgetState { path: String },
    /// Both sides changed incompatibly.
    Conflict {
        path: String,
        kind: ConflictKind,
        resolution: Resolution,
    },
}

impl Action {
    pub fn path(&self) -> &str {
        match self {
            Self::CreateLocalFolder { path }
            | Self::CreateRemoteFolder { path }
            | Self::Upload { path, .. }
            | Self::Download { path, .. }
            | Self::DeleteLocal { path, .. }
            | Self::DeleteRemote { path, .. }
            | Self::RecordState { path, .. }
            | Self::ForgetState { path }
            | Self::Conflict { path, .. } => path,
        }
    }

    /// Execution order: folders are created first (parents before children), then files
    /// are transferred and conflicts settled, then deletions run (children before parents),
    /// and finally state-only updates.
    fn phase(&self) -> u8 {
        match self {
            Self::CreateLocalFolder { .. } | Self::CreateRemoteFolder { .. } => 0,
            Self::Upload { .. } | Self::Download { .. } => 1,
            Self::Conflict { .. } => 2,
            Self::DeleteLocal { .. } | Self::DeleteRemote { .. } => 3,
            Self::RecordState { .. } | Self::ForgetState { .. } => 4,
        }
    }
}

impl fmt::Display for Action {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let folder = |kind: &EntryKind| if *kind == EntryKind::Folder { "/" } else { "" };
        match self {
            Self::CreateLocalFolder { path } => write!(f, "+ mkdir local   {path}/"),
            Self::CreateRemoteFolder { path } => write!(f, "+ mkdir remote  {path}/"),
            Self::Upload { path, size } => {
                write!(f, "> upload        {path} ({})", human_size(*size))
            }
            Self::Download { path, size } => {
                write!(f, "< download      {path} ({})", human_size(*size))
            }
            Self::DeleteLocal { path, kind } => write!(f, "- delete local  {path}{}", folder(kind)),
            Self::DeleteRemote { path, kind } => {
                write!(f, "- delete remote {path}{}", folder(kind))
            }
            Self::RecordState { path, kind } => write!(f, "= in sync       {path}{}", folder(kind)),
            Self::ForgetState { path } => write!(f, "= forget        {path}"),
            Self::Conflict {
                path,
                kind,
                resolution,
            } => write!(
                f,
                "! conflict      {path}: {} ({})",
                kind.describe(),
                resolution.describe()
            ),
        }
    }
}

/// How many actions of each kind a plan has.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanCounts {
    pub create_folders: usize,
    pub uploads: usize,
    pub upload_bytes: u64,
    pub downloads: usize,
    pub download_bytes: u64,
    pub delete_local: usize,
    pub delete_remote: usize,
    pub conflicts: usize,
    pub state_only: usize,
}

/// The ordered actions that bring a pair in sync.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    pub actions: Vec<Action>,
}

impl Plan {
    /// True when nothing needs to change, not even the recorded state.
    pub fn is_empty(&self) -> bool {
        self.actions.is_empty()
    }

    pub fn counts(&self) -> PlanCounts {
        let mut c = PlanCounts::default();
        for action in &self.actions {
            match action {
                Action::CreateLocalFolder { .. } | Action::CreateRemoteFolder { .. } => {
                    c.create_folders += 1
                }
                Action::Upload { size, .. } => {
                    c.uploads += 1;
                    c.upload_bytes += size;
                }
                Action::Download { size, .. } => {
                    c.downloads += 1;
                    c.download_bytes += size;
                }
                Action::DeleteLocal { .. } => c.delete_local += 1,
                Action::DeleteRemote { .. } => c.delete_remote += 1,
                Action::Conflict { .. } => c.conflicts += 1,
                Action::RecordState { .. } | Action::ForgetState { .. } => c.state_only += 1,
            }
        }
        c
    }

    /// An itemized, human-readable listing of the plan (one action per line) followed by a
    /// totals line, for dry runs. State-only actions are left out unless `verbose`.
    pub fn summary(&self, verbose: bool) -> String {
        let mut out = String::new();
        for action in &self.actions {
            let state_only = matches!(
                action,
                Action::RecordState { .. } | Action::ForgetState { .. }
            );
            if verbose || !state_only {
                out.push_str(&action.to_string());
                out.push('\n');
            }
        }
        let c = self.counts();
        if c == PlanCounts::default() {
            out.push_str("Everything is in sync.\n");
        } else {
            out.push_str(&format!(
                "{} upload(s) ({}), {} download(s) ({}), {} folder(s) to create, {} local and {} remote deletion(s), {} conflict(s)\n",
                c.uploads,
                human_size(c.upload_bytes),
                c.downloads,
                human_size(c.download_bytes),
                c.create_folders,
                c.delete_local,
                c.delete_remote,
                c.conflicts,
            ));
        }
        out
    }
}

/// Plans the actions that bring `pair` in sync.
///
/// `local` and `remote` are complete snapshots of everything below the pair's roots (with
/// pair-relative paths, the roots themselves excluded); `base` is the pair's records from
/// the [`StateDb`](crate::StateDb). Paths the pair's filters exclude are ignored on every
/// side.
pub fn plan(
    pair: &FolderPair,
    local: &[LocalEntry],
    remote: &[RemoteItem],
    base: &[SyncedEntry],
) -> Result<Plan> {
    plan_with_hashes(pair, local, remote, base, &mut |_| None)
}

/// Like [`plan`], with `hash` giving the SHA1 (lowercase hex) of a local file's content,
/// or `None` if it cannot be read or changed while it was read. It is called only when a
/// hash decides the outcome: a file whose modification time changed but whose size did
/// not, and a file that changed on both sides with the same size where the server has a
/// SHA1.
pub fn plan_with_hashes(
    pair: &FolderPair,
    local: &[LocalEntry],
    remote: &[RemoteItem],
    base: &[SyncedEntry],
    hash: &mut dyn FnMut(&LocalEntry) -> Option<String>,
) -> Result<Plan> {
    let filters = pair.filter_set()?;

    let local: BTreeMap<&str, &LocalEntry> = local.iter().map(|e| (e.path.as_str(), e)).collect();
    let remote: BTreeMap<&str, &RemoteItem> = remote.iter().map(|e| (e.path.as_str(), e)).collect();
    let base: BTreeMap<&str, &SyncedEntry> = base.iter().map(|e| (e.path.as_str(), e)).collect();

    let paths: BTreeSet<&str> = local
        .keys()
        .chain(remote.keys())
        .chain(base.keys())
        .copied()
        .collect();

    let mut actions = Vec::new();
    for p in paths {
        if p.is_empty() {
            continue;
        }
        let l = local.get(p).copied();
        let r = remote.get(p).copied();
        let b = base.get(p).copied();
        // A path counts as a folder for filtering if any side says so.
        let is_dir = [l.map(|e| e.kind), r.map(|e| e.kind), b.map(|e| e.kind)]
            .contains(&Some(EntryKind::Folder));
        if !filters.allows(p, is_dir) {
            continue;
        }
        if let Some(action) = decide(pair, p, l, r, b, hash) {
            actions.push(action);
        }
    }

    keep_nonempty_folders(&mut actions, &local, &remote);
    create_missing_parents(&mut actions, &local, &remote);

    actions.sort_by(|a, b| {
        a.phase().cmp(&b.phase()).then_with(|| {
            if a.phase() == 3 {
                b.path().cmp(a.path()) // deletions: children before parents
            } else {
                a.path().cmp(b.path())
            }
        })
    });

    Ok(Plan { actions })
}

fn local_change(l: Option<&LocalEntry>, b: Option<&SyncedEntry>) -> Change {
    match (l, b) {
        (None, None) => Change::Absent,
        (Some(_), None) => Change::Created,
        (None, Some(_)) => Change::Deleted,
        (Some(l), Some(b)) => {
            if l.kind != b.kind {
                Change::Modified
            } else if l.kind == EntryKind::Folder
                || (b.local_size == Some(l.size) && l.mtime.is_some() && b.local_mtime == l.mtime)
            {
                Change::Unchanged
            } else {
                Change::Modified
            }
        }
    }
}

fn remote_change(r: Option<&RemoteItem>, b: Option<&SyncedEntry>) -> Change {
    match (r, b) {
        (None, None) => Change::Absent,
        (Some(_), None) => Change::Created,
        (None, Some(_)) => Change::Deleted,
        (Some(r), Some(b)) => {
            if r.kind != b.kind {
                Change::Modified
            } else if r.kind == EntryKind::Folder {
                Change::Unchanged
            } else {
                // Unknown recorded values (records from before they were tracked) do not
                // count as changes.
                let etag = r.etag.is_some() && r.etag == b.remote_etag;
                let size = b.remote_size.is_none_or(|s| s == r.size);
                let checksums = b
                    .remote_checksums
                    .as_deref()
                    .is_none_or(|c| c == r.checksums.as_deref().unwrap_or(""));
                if etag && size && checksums {
                    Change::Unchanged
                } else {
                    Change::Modified
                }
            }
        }
    }
}

/// The outcome of the decision table for one path, before it becomes an [`Action`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Nothing,
    /// Make the remote side match the local side (upload, create or delete remotely).
    PushLocal,
    /// Make the local side match the remote side (download, create or delete locally).
    PullRemote,
    Record,
    Forget,
    Conflict(ConflictKind),
}

/// The decision table from the module documentation.
fn outcome(mode: SyncMode, delete: DeletePolicy, l: Change, r: Change, identical: bool) -> Outcome {
    use Change::*;
    use Outcome::*;
    use SyncMode::*;

    let propagate = delete == DeletePolicy::Propagate;
    let up = matches!(mode, TwoWay | UploadOnly | UploadMirror);
    let down = matches!(mode, TwoWay | DownloadOnly | DownloadMirror);

    match (l, r) {
        (Absent, Absent) | (Unchanged, Unchanged) => Nothing,
        (Deleted, Deleted) => Forget,

        // New or changed on one side only.
        (Created, Absent) | (Modified, Unchanged) => {
            if up {
                PushLocal
            } else if mode == DownloadMirror && (l == Modified || propagate) {
                // Put the remote version back, or delete the local-only file.
                PullRemote
            } else {
                Nothing
            }
        }
        (Absent, Created) | (Unchanged, Modified) => {
            if down {
                PullRemote
            } else if mode == UploadMirror {
                if r == Modified || propagate {
                    PushLocal
                } else {
                    Nothing
                }
            } else {
                Nothing
            }
        }

        // Changed on both sides.
        (Created, Created) | (Modified, Modified) => {
            if identical {
                Record
            } else if mode == UploadMirror {
                PushLocal
            } else if mode == DownloadMirror {
                PullRemote
            } else if l == Created {
                Conflict(ConflictKind::BothCreated)
            } else {
                Conflict(ConflictKind::BothModified)
            }
        }

        // Deleted on one side, untouched on the other.
        (Deleted, Unchanged) => match mode {
            DownloadMirror => PullRemote,
            TwoWay if !propagate => PullRemote,
            TwoWay | UploadOnly | UploadMirror if propagate => PushLocal,
            _ => Nothing,
        },
        (Unchanged, Deleted) => match mode {
            UploadMirror => PushLocal,
            TwoWay if !propagate => PushLocal,
            TwoWay | DownloadOnly | DownloadMirror if propagate => PullRemote,
            _ => Nothing,
        },

        // Changed on one side, deleted on the other.
        (Modified, Deleted) => match mode {
            UploadOnly | UploadMirror => PushLocal,
            DownloadMirror if propagate => PullRemote,
            TwoWay if propagate => Conflict(ConflictKind::LocalModifiedRemoteDeleted),
            TwoWay => PushLocal,
            DownloadOnly if propagate => Conflict(ConflictKind::LocalModifiedRemoteDeleted),
            _ => Nothing,
        },
        (Deleted, Modified) => match mode {
            DownloadOnly | DownloadMirror => PullRemote,
            UploadMirror if propagate => PushLocal,
            TwoWay if propagate => Conflict(ConflictKind::LocalDeletedRemoteModified),
            TwoWay => PullRemote,
            UploadOnly if propagate => Conflict(ConflictKind::LocalDeletedRemoteModified),
            _ => Nothing,
        },

        // Absent on one side means no record, so the other side cannot be
        // unchanged/modified/deleted; these combinations cannot occur.
        _ => Nothing,
    }
}

fn decide(
    pair: &FolderPair,
    path: &str,
    l: Option<&LocalEntry>,
    r: Option<&RemoteItem>,
    b: Option<&SyncedEntry>,
    hash: &mut dyn FnMut(&LocalEntry) -> Option<String>,
) -> Option<Action> {
    let path = path.to_string();

    if let (Some(l), Some(r)) = (l, r)
        && l.kind != r.kind
    {
        return Some(conflict(
            pair,
            path,
            ConflictKind::TypeMismatch,
            Some(l),
            Some(r),
        ));
    }

    let mut lc = local_change(l, b);
    let rc = remote_change(r, b);

    // Only touched: the modification time changed, but the size and content did not.
    let mut touched = false;
    if lc == Change::Modified
        && let (Some(l), Some(b)) = (l, b)
        && l.kind == EntryKind::File
        && b.kind == EntryKind::File
        && b.local_size == Some(l.size)
        && let Some(known) = b.local_sha1.as_deref()
        && hash(l).as_deref() == Some(known)
    {
        lc = Change::Unchanged;
        touched = true;
    }

    let both_changed = matches!(
        (lc, rc),
        (Change::Created, Change::Created) | (Change::Modified, Change::Modified)
    );
    let identical = match (l, r) {
        _ if !both_changed => false,
        (Some(l), Some(r)) if l.kind == EntryKind::Folder => r.kind == EntryKind::Folder,
        (Some(l), Some(r)) if l.size != r.size => false,
        (Some(l), Some(r)) => match r.sha1() {
            Some(server) => hash(l).as_deref() == Some(server.as_str()),
            None => lc == Change::Created && l.mtime.is_some() && l.mtime == r.mtime,
        },
        _ => false,
    };

    match outcome(pair.mode, pair.delete_policy, lc, rc, identical) {
        // A touched file needs its new modification time recorded.
        Outcome::Nothing if touched => Some(Action::RecordState {
            path,
            kind: EntryKind::File,
        }),
        Outcome::Nothing => None,
        Outcome::Forget => Some(Action::ForgetState { path }),
        Outcome::Record => {
            let kind = l.map_or(EntryKind::File, |l| l.kind);
            Some(Action::RecordState { path, kind })
        }
        Outcome::PushLocal => Some(match l {
            Some(l) if l.kind == EntryKind::Folder => Action::CreateRemoteFolder { path },
            Some(l) => Action::Upload { path, size: l.size },
            None => Action::DeleteRemote {
                path,
                kind: r
                    .map(|r| r.kind)
                    .or(b.map(|b| b.kind))
                    .unwrap_or(EntryKind::File),
            },
        })
        .filter(|a| !matches!(a, Action::DeleteRemote { .. }) || r.is_some()),
        Outcome::PullRemote => Some(match r {
            Some(r) if r.kind == EntryKind::Folder => Action::CreateLocalFolder { path },
            Some(r) => Action::Download { path, size: r.size },
            None => Action::DeleteLocal {
                path,
                kind: l
                    .map(|l| l.kind)
                    .or(b.map(|b| b.kind))
                    .unwrap_or(EntryKind::File),
            },
        })
        .filter(|a| !matches!(a, Action::DeleteLocal { .. }) || l.is_some()),
        Outcome::Conflict(kind) => Some(conflict(pair, path, kind, l, r)),
    }
    .map(|action| match action {
        // Creating a folder that already exists on the target only needs the state recorded.
        Action::CreateRemoteFolder { path } if r.is_some_and(|r| r.kind == EntryKind::Folder) => {
            Action::RecordState {
                path,
                kind: EntryKind::Folder,
            }
        }
        Action::CreateLocalFolder { path } if l.is_some_and(|l| l.kind == EntryKind::Folder) => {
            Action::RecordState {
                path,
                kind: EntryKind::Folder,
            }
        }
        other => other,
    })
}

fn conflict(
    pair: &FolderPair,
    path: String,
    kind: ConflictKind,
    l: Option<&LocalEntry>,
    r: Option<&RemoteItem>,
) -> Action {
    let resolution = match pair.conflict_policy {
        ConflictPolicy::KeepBoth => Resolution::KeepBoth,
        ConflictPolicy::PreferLocal => Resolution::UseLocal,
        ConflictPolicy::PreferRemote => Resolution::UseRemote,
        ConflictPolicy::Defer => Resolution::Defer,
        ConflictPolicy::NewestWins => match (l.and_then(|l| l.mtime), r.and_then(|r| r.mtime)) {
            (Some(lt), Some(rt)) if lt > rt => Resolution::UseLocal,
            (Some(lt), Some(rt)) if rt > lt => Resolution::UseRemote,
            // A deletion has no time to compare; keeping both restores the changed file.
            _ => Resolution::KeepBoth,
        },
    };
    Action::Conflict {
        path,
        kind,
        resolution,
    }
}

/// Drops folder deletions that would remove something that should stay: a folder is
/// deleted on a side only if every entry below it on that side is deleted too and nothing
/// is created below it there.
fn keep_nonempty_folders(
    actions: &mut Vec<Action>,
    local: &BTreeMap<&str, &LocalEntry>,
    remote: &BTreeMap<&str, &RemoteItem>,
) {
    let deleted_local: BTreeSet<String> = actions
        .iter()
        .filter_map(|a| match a {
            Action::DeleteLocal { path, .. } => Some(path.clone()),
            _ => None,
        })
        .collect();
    let deleted_remote: BTreeSet<String> = actions
        .iter()
        .filter_map(|a| match a {
            Action::DeleteRemote { path, .. } => Some(path.clone()),
            _ => None,
        })
        .collect();
    let created_local: Vec<String> = actions
        .iter()
        .filter_map(|a| match a {
            Action::Download { path, .. } | Action::CreateLocalFolder { path } => {
                Some(path.clone())
            }
            Action::Conflict { path, .. } => Some(path.clone()),
            _ => None,
        })
        .collect();
    let created_remote: Vec<String> = actions
        .iter()
        .filter_map(|a| match a {
            Action::Upload { path, .. } | Action::CreateRemoteFolder { path } => Some(path.clone()),
            Action::Conflict { path, .. } => Some(path.clone()),
            _ => None,
        })
        .collect();

    let below = |folder: &str, p: &str| {
        p.len() > folder.len() + 1 && p.starts_with(folder) && p.as_bytes()[folder.len()] == b'/'
    };

    actions.retain(|a| match a {
        Action::DeleteLocal {
            path,
            kind: EntryKind::Folder,
        } => {
            let keeps_content = local
                .keys()
                .any(|p| below(path, p) && !deleted_local.contains(*p));
            let gains_content = created_local.iter().any(|p| below(path, p));
            !(keeps_content || gains_content)
        }
        Action::DeleteRemote {
            path,
            kind: EntryKind::Folder,
        } => {
            let keeps_content = remote
                .keys()
                .any(|p| below(path, p) && !deleted_remote.contains(*p));
            let gains_content = created_remote.iter().any(|p| below(path, p));
            !(keeps_content || gains_content)
        }
        _ => true,
    });
}

/// Adds folder creations for missing parents of everything created on a side.
fn create_missing_parents(
    actions: &mut Vec<Action>,
    local: &BTreeMap<&str, &LocalEntry>,
    remote: &BTreeMap<&str, &RemoteItem>,
) {
    let mut local_folders: BTreeSet<String> = actions
        .iter()
        .filter_map(|a| match a {
            Action::CreateLocalFolder { path } => Some(path.clone()),
            _ => None,
        })
        .collect();
    let mut remote_folders: BTreeSet<String> = actions
        .iter()
        .filter_map(|a| match a {
            Action::CreateRemoteFolder { path } => Some(path.clone()),
            _ => None,
        })
        .collect();

    let mut extra = Vec::new();
    for action in actions.iter() {
        let (target_local, p) = match action {
            Action::Download { path, .. } | Action::CreateLocalFolder { path } => (true, path),
            Action::Upload { path, .. } | Action::CreateRemoteFolder { path } => (false, path),
            _ => continue,
        };
        let mut parent = path::parent(p);
        while !parent.is_empty() {
            let exists = if target_local {
                local
                    .get(parent)
                    .is_some_and(|e| e.kind == EntryKind::Folder)
            } else {
                remote
                    .get(parent)
                    .is_some_and(|e| e.kind == EntryKind::Folder)
            };
            let planned = if target_local {
                &mut local_folders
            } else {
                &mut remote_folders
            };
            if exists || planned.contains(parent) {
                break;
            }
            planned.insert(parent.to_string());
            extra.push(if target_local {
                Action::CreateLocalFolder {
                    path: parent.to_string(),
                }
            } else {
                Action::CreateRemoteFolder {
                    path: parent.to_string(),
                }
            });
            parent = path::parent(parent);
        }
    }
    actions.extend(extra);
}

pub(crate) fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1000.0 && unit < UNITS.len() - 1 {
        value /= 1000.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::filter::FilterRule;

    const ALL_MODES: [SyncMode; 5] = [
        SyncMode::TwoWay,
        SyncMode::UploadOnly,
        SyncMode::DownloadOnly,
        SyncMode::UploadMirror,
        SyncMode::DownloadMirror,
    ];

    fn pair(mode: SyncMode, delete: DeletePolicy) -> FolderPair {
        let mut p = FolderPair::new("p", "a", "/local", "/Remote");
        p.mode = mode;
        p.delete_policy = delete;
        p
    }

    fn local_file(path: &str, size: u64, mtime: i64) -> LocalEntry {
        LocalEntry {
            path: path.into(),
            kind: EntryKind::File,
            size,
            mtime: Some(mtime),
        }
    }

    fn local_dir(path: &str) -> LocalEntry {
        LocalEntry {
            path: path.into(),
            kind: EntryKind::Folder,
            size: 0,
            mtime: Some(1),
        }
    }

    fn remote_file(path: &str, size: u64, mtime: i64, etag: &str) -> RemoteItem {
        RemoteItem {
            path: path.into(),
            kind: EntryKind::File,
            size,
            mtime: Some(mtime),
            etag: Some(etag.into()),
            file_id: Some(1),
            checksums: None,
        }
    }

    fn remote_dir(path: &str) -> RemoteItem {
        RemoteItem {
            path: path.into(),
            kind: EntryKind::Folder,
            size: 0,
            mtime: Some(1),
            etag: Some(format!("dir-{path}")),
            file_id: Some(2),
            checksums: None,
        }
    }

    fn base_file(path: &str) -> SyncedEntry {
        SyncedEntry {
            local_size: Some(10),
            local_mtime: Some(100),
            remote_etag: Some("e0".into()),
            remote_file_id: Some(1),
            ..SyncedEntry::new(path, EntryKind::File)
        }
    }

    fn base_dir(path: &str) -> SyncedEntry {
        SyncedEntry::new(path, EntryKind::Folder)
    }

    /// Builds the snapshots for one file in the given local/remote states, plans it, and
    /// returns a short code for the single resulting action.
    fn code_for(mode: SyncMode, delete: DeletePolicy, l: char, r: char) -> String {
        let has_base = "UMD".contains(l) || "UMD".contains(r);
        let local: Vec<LocalEntry> = match l {
            'C' => vec![local_file("f", 20, 200)],
            'U' => vec![local_file("f", 10, 100)],
            'M' => vec![local_file("f", 11, 150)],
            _ => vec![],
        };
        let remote: Vec<RemoteItem> = match r {
            'C' => vec![remote_file("f", 30, 300, "e1")],
            'U' => vec![remote_file("f", 10, 100, "e0")],
            'M' => vec![remote_file("f", 12, 160, "e2")],
            _ => vec![],
        };
        let base = if has_base {
            vec![base_file("f")]
        } else {
            vec![]
        };

        let plan = plan(&pair(mode, delete), &local, &remote, &base).unwrap();
        assert!(plan.actions.len() <= 1, "{:?}", plan.actions);
        match plan.actions.first() {
            None => "-".into(),
            Some(Action::Upload { .. }) => "up".into(),
            Some(Action::Download { .. }) => "down".into(),
            Some(Action::DeleteLocal { .. }) => "del-local".into(),
            Some(Action::DeleteRemote { .. }) => "del-remote".into(),
            Some(Action::ForgetState { .. }) => "forget".into(),
            Some(Action::RecordState { .. }) => "record".into(),
            Some(Action::Conflict { kind, .. }) => match kind {
                ConflictKind::BothCreated => "c-both-created",
                ConflictKind::BothModified => "c-both-modified",
                ConflictKind::LocalModifiedRemoteDeleted => "c-mod-del",
                ConflictKind::LocalDeletedRemoteModified => "c-del-mod",
                ConflictKind::TypeMismatch => "c-type",
            }
            .into(),
            Some(other) => format!("unexpected {other:?}"),
        }
    }

    /// Every mode x delete policy x change combination for a file. Columns are
    /// (propagate, never) for two-way, upload-only, download-only, upload-mirror and
    /// download-mirror, matching the table in the module documentation.
    #[rustfmt::skip]
    const FILE_TABLE: &[(&str, [&str; 10])] = &[
        // l r      two-way                         upload-only                 download-only               upload-mirror            download-mirror
        ("C-", ["up", "up",                         "up", "up",                 "-", "-",                   "up", "up",              "del-local", "-"]),
        ("-C", ["down", "down",                     "-", "-",                   "down", "down",             "del-remote", "-",       "down", "down"]),
        ("CC", ["c-both-created", "c-both-created", "c-both-created", "c-both-created", "c-both-created", "c-both-created", "up", "up", "down", "down"]),
        ("UU", ["-", "-",                           "-", "-",                   "-", "-",                   "-", "-",                "-", "-"]),
        ("MU", ["up", "up",                         "up", "up",                 "-", "-",                   "up", "up",              "down", "down"]),
        ("UM", ["down", "down",                     "-", "-",                   "down", "down",             "up", "up",              "down", "down"]),
        ("MM", ["c-both-modified", "c-both-modified", "c-both-modified", "c-both-modified", "c-both-modified", "c-both-modified", "up", "up", "down", "down"]),
        ("DU", ["del-remote", "down",               "del-remote", "-",          "-", "-",                   "del-remote", "-",       "down", "down"]),
        ("UD", ["del-local", "up",                  "-", "-",                   "del-local", "-",           "up", "up",              "del-local", "-"]),
        ("DD", ["forget", "forget",                 "forget", "forget",         "forget", "forget",         "forget", "forget",      "forget", "forget"]),
        ("MD", ["c-mod-del", "up",                  "up", "up",                 "c-mod-del", "-",           "up", "up",              "del-local", "-"]),
        ("DM", ["c-del-mod", "down",                "c-del-mod", "-",           "down", "down",             "del-remote", "-",       "down", "down"]),
    ];

    #[test]
    fn every_mode_and_change_combination_for_files() {
        let mut failures = Vec::new();
        for (change, expected) in FILE_TABLE {
            let mut chars = change.chars();
            let (l, r) = (chars.next().unwrap(), chars.next().unwrap());
            for (m, mode) in ALL_MODES.iter().enumerate() {
                for (d, delete) in [DeletePolicy::Propagate, DeletePolicy::Never]
                    .iter()
                    .enumerate()
                {
                    let want = expected[m * 2 + d];
                    let got = code_for(*mode, *delete, l, r);
                    if got != want {
                        failures.push(format!(
                            "{change} {mode:?} {delete:?}: expected {want}, got {got}"
                        ));
                    }
                }
            }
        }
        assert!(failures.is_empty(), "\n{}", failures.join("\n"));
        assert_eq!(
            FILE_TABLE.len(),
            12,
            "all reachable local x remote combinations"
        );
    }

    #[test]
    fn server_files_change_with_their_etag_size_or_checksums() {
        let p = pair(SyncMode::TwoWay, DeletePolicy::Propagate);
        let local = [local_file("f", 10, 100)];
        let recorded = |size: Option<u64>, checksums: Option<&str>| SyncedEntry {
            remote_size: size,
            remote_checksums: checksums.map(str::to_string),
            ..base_file("f")
        };
        let server = |size: u64, checksums: Option<&str>| RemoteItem {
            checksums: checksums.map(str::to_string),
            ..remote_file("f", size, 100, "e0")
        };
        let sha = format!("SHA1:{}", "a".repeat(40));
        let never_hash = &mut |_: &LocalEntry| -> Option<String> {
            panic!("the local file is unchanged; nothing needs hashing")
        };
        let mut check = |b: SyncedEntry, r: RemoteItem, downloads: bool| {
            let plan = plan_with_hashes(
                &p,
                &local,
                std::slice::from_ref(&r),
                std::slice::from_ref(&b),
                never_hash,
            )
            .unwrap();
            assert_eq!(
                matches!(plan.actions[..], [Action::Download { .. }]),
                downloads,
                "record {b:?}, server {r:?}: {:?}",
                plan.actions
            );
        };

        // Same ETag (as after a same-second overwrite) but another size.
        check(recorded(Some(10), Some("")), server(12, None), true);
        // Same ETag and size, but our checksum is gone or replaced.
        check(recorded(Some(10), Some(&sha)), server(10, None), true);
        check(
            recorded(Some(10), Some(&sha)),
            server(10, Some("MD5:01")),
            true,
        );
        // Downloaded without a checksum, and still without one: unchanged.
        check(recorded(Some(10), Some("")), server(10, None), false);
        // ... until one appears.
        check(recorded(Some(10), Some("")), server(10, Some(&sha)), true);
        // Unknown recorded values (records from before they were tracked) are not changes.
        check(recorded(None, None), server(12, Some(&sha)), false);
        // Everything as recorded.
        check(
            recorded(Some(10), Some(&sha)),
            server(10, Some(&sha)),
            false,
        );
    }

    #[test]
    fn a_touched_file_is_only_recorded() {
        let p = pair(SyncMode::TwoWay, DeletePolicy::Propagate);
        let b = SyncedEntry {
            local_sha1: Some("a".repeat(40)),
            ..base_file("f")
        };
        let r = [remote_file("f", 10, 100, "e0")];
        let touched = [local_file("f", 10, 999)];

        let same = plan_with_hashes(&p, &touched, &r, std::slice::from_ref(&b), &mut |_| {
            Some("a".repeat(40))
        })
        .unwrap();
        assert_eq!(
            same.actions,
            [Action::RecordState {
                path: "f".into(),
                kind: EntryKind::File
            }]
        );
        let edited = plan_with_hashes(&p, &touched, &r, std::slice::from_ref(&b), &mut |_| {
            Some("b".repeat(40))
        })
        .unwrap();
        assert!(matches!(edited.actions[..], [Action::Upload { .. }]));
        // A size change is a change without hashing anything.
        let grown = plan_with_hashes(&p, &[local_file("f", 11, 999)], &r, &[b], &mut |_| {
            panic!("the size already shows the change")
        })
        .unwrap();
        assert!(matches!(grown.actions[..], [Action::Upload { .. }]));
    }

    #[test]
    fn identical_files_are_recorded_not_conflicted() {
        let p = pair(SyncMode::TwoWay, DeletePolicy::Propagate);
        // Created on both sides with the same size and mtime (e.g. the first sync of two
        // copies of the same folder).
        let plan1 = plan(
            &p,
            &[local_file("f", 5, 50)],
            &[remote_file("f", 5, 50, "e")],
            &[],
        )
        .unwrap();
        assert_eq!(
            plan1.actions,
            [Action::RecordState {
                path: "f".into(),
                kind: EntryKind::File
            }]
        );

        // Modified on both sides to the same content: the local hash matches the server's
        // SHA1.
        let server = RemoteItem {
            checksums: Some(format!("MD5:00 SHA1:{}", "a".repeat(40))),
            ..remote_file("f", 7, 70, "e9")
        };
        let plan2 = plan_with_hashes(
            &p,
            &[local_file("f", 7, 70)],
            std::slice::from_ref(&server),
            &[base_file("f")],
            &mut |_| Some("a".repeat(40)),
        )
        .unwrap();
        assert!(matches!(plan2.actions[..], [Action::RecordState { .. }]));

        // A different hash, or no server SHA1, is a conflict even with the same size and
        // mtime (two edits in the same second, NUT-052).
        let plan2b = plan_with_hashes(
            &p,
            &[local_file("f", 7, 70)],
            &[server],
            &[base_file("f")],
            &mut |_| Some("b".repeat(40)),
        )
        .unwrap();
        assert!(matches!(plan2b.actions[..], [Action::Conflict { .. }]));
        let plan2c = plan_with_hashes(
            &p,
            &[local_file("f", 7, 70)],
            &[remote_file("f", 7, 70, "e9")],
            &[base_file("f")],
            &mut |_| panic!("nothing to compare the hash with"),
        )
        .unwrap();
        assert!(matches!(plan2c.actions[..], [Action::Conflict { .. }]));

        // Same size, different mtime: not identical.
        let plan3 = plan(
            &p,
            &[local_file("f", 5, 50)],
            &[remote_file("f", 5, 51, "e")],
            &[],
        )
        .unwrap();
        assert!(matches!(plan3.actions[..], [Action::Conflict { .. }]));
    }

    #[test]
    fn unknown_times_and_etags_count_as_changes() {
        let p = pair(SyncMode::TwoWay, DeletePolicy::Propagate);
        let mut l = local_file("f", 10, 100);
        l.mtime = None;
        let r = remote_file("f", 10, 100, "e0");
        let actions = plan(&p, &[l], std::slice::from_ref(&r), &[base_file("f")])
            .unwrap()
            .actions;
        assert!(
            matches!(actions[..], [Action::Upload { .. }]),
            "{actions:?}"
        );

        let mut r2 = r;
        r2.etag = None;
        let actions = plan(&p, &[local_file("f", 10, 100)], &[r2], &[base_file("f")])
            .unwrap()
            .actions;
        assert!(
            matches!(actions[..], [Action::Download { .. }]),
            "{actions:?}"
        );
    }

    #[test]
    fn file_versus_folder_is_a_conflict_in_every_mode() {
        for mode in ALL_MODES {
            let actions = plan(
                &pair(mode, DeletePolicy::Propagate),
                &[local_file("x", 1, 1)],
                &[remote_dir("x")],
                &[],
            )
            .unwrap()
            .actions;
            assert!(
                matches!(
                    &actions[..],
                    [Action::Conflict {
                        kind: ConflictKind::TypeMismatch,
                        ..
                    }]
                ),
                "{mode:?}: {actions:?}"
            );
        }
    }

    #[test]
    fn conflict_policy_sets_the_resolution() {
        let resolve = |policy: ConflictPolicy, local_mtime: i64, remote_mtime: i64| {
            let mut p = pair(SyncMode::TwoWay, DeletePolicy::Propagate);
            p.conflict_policy = policy;
            let actions = plan(
                &p,
                &[local_file("f", 1, local_mtime)],
                &[remote_file("f", 2, remote_mtime, "e1")],
                &[],
            )
            .unwrap()
            .actions;
            match &actions[..] {
                [Action::Conflict { resolution, .. }] => *resolution,
                other => panic!("{other:?}"),
            }
        };
        assert_eq!(
            resolve(ConflictPolicy::KeepBoth, 1, 2),
            Resolution::KeepBoth
        );
        assert_eq!(
            resolve(ConflictPolicy::PreferLocal, 1, 2),
            Resolution::UseLocal
        );
        assert_eq!(
            resolve(ConflictPolicy::PreferRemote, 2, 1),
            Resolution::UseRemote
        );
        assert_eq!(resolve(ConflictPolicy::Defer, 1, 2), Resolution::Defer);
        assert_eq!(
            resolve(ConflictPolicy::NewestWins, 5, 2),
            Resolution::UseLocal
        );
        assert_eq!(
            resolve(ConflictPolicy::NewestWins, 2, 5),
            Resolution::UseRemote
        );
        assert_eq!(
            resolve(ConflictPolicy::NewestWins, 3, 3),
            Resolution::KeepBoth
        );

        // A modify/delete conflict has nothing to compare: newest-wins keeps the change.
        let mut p = pair(SyncMode::TwoWay, DeletePolicy::Propagate);
        p.conflict_policy = ConflictPolicy::NewestWins;
        let actions = plan(&p, &[local_file("f", 11, 150)], &[], &[base_file("f")])
            .unwrap()
            .actions;
        assert!(matches!(
            actions[..],
            [Action::Conflict {
                kind: ConflictKind::LocalModifiedRemoteDeleted,
                resolution: Resolution::KeepBoth,
                ..
            }]
        ));
    }

    #[test]
    fn filtered_paths_are_ignored_on_every_side() {
        let mut p = pair(SyncMode::TwoWay, DeletePolicy::Propagate);
        p.filters = vec![
            FilterRule::exclude("private/"),
            FilterRule::exclude("*.mp4"),
        ];
        let local = [
            local_file("photo.jpg.part", 1, 1),
            local_file("video.mp4", 1, 1),
            local_dir("private"),
            local_file("private/secret.txt", 1, 1),
            local_file("keep.txt", 1, 1),
        ];
        // A record for a now-excluded path must not turn into a remote deletion either.
        let base = [base_file("old.mp4")];
        let actions = plan(&p, &local, &[], &base).unwrap().actions;
        let paths: Vec<_> = actions.iter().map(Action::path).collect();
        assert_eq!(paths, ["keep.txt"]);
    }

    #[test]
    fn new_local_tree_creates_folders_before_uploading() {
        let p = pair(SyncMode::TwoWay, DeletePolicy::Propagate);
        let local = [
            local_dir("a"),
            local_dir("a/b"),
            local_file("a/b/f.txt", 3, 1),
            local_file("z.txt", 1, 1),
        ];
        let actions = plan(&p, &local, &[], &[]).unwrap().actions;
        assert_eq!(
            actions,
            [
                Action::CreateRemoteFolder { path: "a".into() },
                Action::CreateRemoteFolder { path: "a/b".into() },
                Action::Upload {
                    path: "a/b/f.txt".into(),
                    size: 3
                },
                Action::Upload {
                    path: "z.txt".into(),
                    size: 1
                },
            ]
        );
    }

    #[test]
    fn missing_parents_are_created_even_without_folder_entries() {
        // Download-mirror into a folder that exists remotely but not locally, where the
        // remote listing only contains the file (e.g. a partial snapshot).
        let p = pair(SyncMode::DownloadOnly, DeletePolicy::Propagate);
        let actions = plan(&p, &[], &[remote_file("x/y/f.txt", 1, 1, "e")], &[])
            .unwrap()
            .actions;
        assert_eq!(
            actions,
            [
                Action::CreateLocalFolder { path: "x".into() },
                Action::CreateLocalFolder { path: "x/y".into() },
                Action::Download {
                    path: "x/y/f.txt".into(),
                    size: 1
                },
            ]
        );
    }

    #[test]
    fn deleting_a_folder_deletes_its_contents_first() {
        let p = pair(SyncMode::TwoWay, DeletePolicy::Propagate);
        let remote = [
            remote_dir("d"),
            remote_file("d/a.txt", 10, 100, "e0"),
            remote_dir("d/sub"),
            remote_file("d/sub/b.txt", 10, 100, "e0"),
        ];
        let base = [
            base_dir("d"),
            base_file("d/a.txt"),
            base_dir("d/sub"),
            base_file("d/sub/b.txt"),
        ];
        let actions = plan(&p, &[], &remote, &base).unwrap().actions;
        let order: Vec<_> = actions.iter().map(|a| a.to_string()).collect();
        assert_eq!(
            order,
            [
                "- delete remote d/sub/b.txt",
                "- delete remote d/sub/",
                "- delete remote d/a.txt",
                "- delete remote d/",
            ]
        );
    }

    #[test]
    fn folder_deletion_is_dropped_when_new_content_appears_inside() {
        let p = pair(SyncMode::TwoWay, DeletePolicy::Propagate);
        // Deleted locally, but someone added a file to it on the server meanwhile.
        let remote = [
            remote_dir("d"),
            remote_file("d/a.txt", 10, 100, "e0"),
            remote_file("d/new.txt", 5, 50, "n"),
        ];
        let base = [base_dir("d"), base_file("d/a.txt")];
        let actions = plan(&p, &[], &remote, &base).unwrap().actions;
        assert_eq!(
            actions,
            [
                Action::CreateLocalFolder { path: "d".into() },
                Action::Download {
                    path: "d/new.txt".into(),
                    size: 5
                },
                Action::DeleteRemote {
                    path: "d/a.txt".into(),
                    kind: EntryKind::File
                },
            ]
        );
    }

    #[test]
    fn folder_created_on_both_sides_is_recorded() {
        let p = pair(SyncMode::TwoWay, DeletePolicy::Propagate);
        let actions = plan(&p, &[local_dir("d")], &[remote_dir("d")], &[])
            .unwrap()
            .actions;
        assert_eq!(
            actions,
            [Action::RecordState {
                path: "d".into(),
                kind: EntryKind::Folder
            }]
        );

        let actions = plan(&p, &[local_dir("d")], &[remote_dir("d")], &[base_dir("d")])
            .unwrap()
            .actions;
        assert!(
            actions.is_empty(),
            "an unchanged folder needs nothing: {actions:?}"
        );
    }

    #[test]
    fn remote_items_are_made_pair_relative() {
        let p = pair(SyncMode::TwoWay, DeletePolicy::Propagate);
        let entry = |path: &str, kind| RemoteEntry {
            path: path.into(),
            kind,
            size: 3,
            mtime: Some(9),
            etag: Some("e".into()),
            file_id: Some(4),
            permissions: None,
            checksums: None,
        };
        let item =
            RemoteItem::from_entry(&p, &entry("/Remote/a/b.txt", RemoteEntryKind::File)).unwrap();
        assert_eq!(item.path, "a/b.txt");
        assert_eq!(item.kind, EntryKind::File);
        assert_eq!((item.size, item.mtime, item.file_id), (3, Some(9), Some(4)));
        assert_eq!(
            RemoteItem::from_entry(&p, &entry("/Remote", RemoteEntryKind::Folder)),
            None
        );
        assert_eq!(
            RemoteItem::from_entry(&p, &entry("/Other/x", RemoteEntryKind::File)),
            None
        );
    }

    #[test]
    fn summary_lists_actions_and_totals() {
        let p = pair(SyncMode::TwoWay, DeletePolicy::Propagate);
        let local = [
            local_file("new.txt", 1_500, 1),
            local_file("same.txt", 5, 5),
        ];
        let remote = [
            remote_file("same.txt", 5, 5, "s"),
            remote_file("down.bin", 2_500_000, 1, "d"),
        ];
        let plan = plan(&p, &local, &remote, &[]).unwrap();
        assert_eq!(
            plan.summary(false),
            "< download      down.bin (2.5 MB)\n\
             > upload        new.txt (1.5 KB)\n\
             1 upload(s) (1.5 KB), 1 download(s) (2.5 MB), 0 folder(s) to create, 0 local and 0 remote deletion(s), 0 conflict(s)\n"
        );
        assert!(plan.summary(true).contains("= in sync       same.txt\n"));
        assert_eq!(Plan::default().summary(false), "Everything is in sync.\n");

        let c = plan.counts();
        assert_eq!(
            (c.uploads, c.upload_bytes, c.downloads, c.state_only),
            (1, 1_500, 1, 1)
        );
    }
}

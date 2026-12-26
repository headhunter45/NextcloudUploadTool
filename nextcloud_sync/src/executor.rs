//! The sync executor: carries out a [`Plan`] against the server and the local folder.
//!
//! [`sync_pair`] is the entry point: it scans both sides, plans with
//! [`plan`](crate::planner::plan), and executes the plan.
//!
//! ## Safety
//!
//! - **State is recorded only after an action succeeds**, one path at a time. An
//!   interrupted run leaves unfinished paths unrecorded, and the next run plans them again.
//! - **One failing file never aborts the run.** Failures are collected in the
//!   [`RunSummary`]; the path stays unrecorded and is retried next time.
//! - **Changes made after planning are never lost.** Uploads carry an ETag precondition
//!   (or "must not exist"), so a server-side change since the scan fails the upload instead
//!   of overwriting it. Local files are re-checked against the scan before they are
//!   replaced or deleted, and a remote file's ETag is re-checked before it is deleted. Such
//!   actions are *skipped* and reported; the next run sees the new state and plans again.
//! - **A missing root is an error, not "everything was deleted".** If either root folder
//!   is missing while the pair has recorded state, the run stops before planning.
//! - **Scans are all-or-nothing.** Any listing error stops the run, so a partial listing is
//!   never mistaken for deletions.
//!
//! ## Conflicts
//!
//! Each [`Action::Conflict`] is settled by its [`Resolution`]:
//!
//! - *keep both*: the losing version is renamed to `name (conflict YYYY-MM-DD HHMMSS).ext`
//!   (UTC) and the winner takes the original name. The local copy loses, except in
//!   upload-only mode, where the remote copy does. When one side deleted the file, the
//!   changed version is restored instead. The conflict copy is an ordinary new file to the
//!   next run (in two-way mode it is synced to the other side).
//! - *use local* / *use remote*: the chosen version overwrites (or deletes) the other.
//! - *defer*: nothing changes; the conflict is reported on every run until it is resolved.
//!
//! A file on one side and a folder on the other is always settled by renaming the file to
//! a conflict copy (except when deferred), so no folder is ever deleted to resolve one.

use std::collections::HashMap;
use std::io::{self, Read};
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll, ready};
use std::time::SystemTime;

use bytes::Bytes;
use futures_util::StreamExt;
use nextcloud_client::{
    DownloadOptions, NextcloudError, ProgressCallback, ProgressEvent, Sha1Hasher, UploadParams,
    UploadPrecondition, find_sha1, normalize_checksums,
};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncRead, ReadBuf};
use tokio::sync::mpsc;

use crate::error::{Result, SyncError};
use crate::filter::FilterSet;
use crate::history::{ConflictChoice, FileVersion, OpenConflict};
use crate::local_fs::{EntryKind, LocalEntry, LocalFs, to_unix_seconds};
use crate::pair::{FolderPair, SyncMode};
use crate::path;
use crate::planner::{self, Action, ConflictKind, Plan, PlanCounts, RemoteItem, Resolution};
use crate::remote::{Remote, UploadBody};
use crate::state::{StateDb, SyncedEntry};

/// Receives [`SyncEvent`]s while a pair syncs.
pub type EventCallback = Arc<dyn Fn(SyncEvent) + Send + Sync>;

/// A flag for stopping a running sync. Cancelling is cooperative: no new action starts, and
/// actions already running finish (so nothing is left half-done).
#[derive(Debug, Clone, Default)]
pub struct CancelFlag(Arc<AtomicBool>);

impl CancelFlag {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        self.0.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::SeqCst)
    }
}

/// Options for [`sync_pair`].
#[derive(Clone)]
pub struct SyncOptions {
    /// Plan only: change nothing, and return the plan in the summary.
    pub dry_run: bool,
    /// How many transfers run at the same time (at least 1). Defaults to 4.
    pub concurrency: usize,
    /// Receives progress events.
    pub events: Option<EventCallback>,
    /// Stops the run when cancelled.
    pub cancel: CancelFlag,
    /// Where downloads are staged when the local side has no native file paths (see
    /// [`LocalFs::native_path`]). Defaults to the system temporary folder; Android apps
    /// should pass their cache directory.
    pub staging_dir: Option<PathBuf>,
    /// The user's decisions about conflicts that an earlier run left open.
    pub choices: Vec<ConflictChoice>,
}

impl Default for SyncOptions {
    fn default() -> Self {
        Self {
            dry_run: false,
            concurrency: 4,
            events: None,
            cancel: CancelFlag::new(),
            staging_dir: None,
            choices: Vec::new(),
        }
    }
}

impl std::fmt::Debug for SyncOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SyncOptions")
            .field("dry_run", &self.dry_run)
            .field("concurrency", &self.concurrency)
            .field("events", &self.events.as_ref().map(|_| "<callback>"))
            .field("cancel", &self.cancel)
            .field("staging_dir", &self.staging_dir)
            .field("choices", &self.choices)
            .finish()
    }
}

/// Progress of a sync run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum SyncEvent {
    /// Both sides were scanned and the plan is ready.
    Planned { counts: PlanCounts },
    /// An action is starting.
    ActionStarted { action: Action },
    /// Bytes transferred so far for an upload or download.
    Transfer {
        path: String,
        bytes: u64,
        total: Option<u64>,
    },
    /// An action finished.
    ActionFinished {
        action: Action,
        outcome: ActionOutcome,
    },
    /// The run is over.
    Finished {
        cancelled: bool,
        errors: usize,
        conflicts: usize,
    },
}

/// How an action ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum ActionOutcome {
    Done,
    /// Not done because something changed after planning; the next run plans it again.
    Skipped {
        reason: String,
    },
    /// A conflict left for the user to resolve.
    Deferred,
    Failed {
        error: String,
    },
}

/// A path and a message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PathMessage {
    pub path: String,
    pub message: String,
}

/// What happened to one conflict.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConflictReport {
    pub path: String,
    pub kind: ConflictKind,
    pub resolution: Resolution,
    pub outcome: ActionOutcome,
    /// The pair-relative path of the conflict copy, if one was made.
    pub conflict_copy: Option<String>,
}

/// The result of a sync run.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunSummary {
    pub dry_run: bool,
    /// The run was cancelled before every action started.
    pub cancelled: bool,
    /// The plan that was executed (or, for a dry run, would be).
    pub plan: Plan,
    pub uploaded: usize,
    pub upload_bytes: u64,
    pub downloaded: usize,
    pub download_bytes: u64,
    pub folders_created: usize,
    pub deleted_local: usize,
    pub deleted_remote: usize,
    /// State-only actions (paths found in sync, records forgotten).
    pub state_updates: usize,
    pub conflicts: Vec<ConflictReport>,
    /// The conflicts that still need the user's decision.
    pub open_conflicts: Vec<OpenConflict>,
    /// Actions skipped because something changed after planning.
    pub skipped: Vec<PathMessage>,
    pub errors: Vec<PathMessage>,
    /// Actions not started because the run was cancelled.
    pub not_started: usize,
}

impl RunSummary {
    /// True when every action was done (nothing failed, skipped, deferred or left out).
    pub fn is_complete(&self) -> bool {
        self.errors.is_empty()
            && self.skipped.is_empty()
            && self.not_started == 0
            && self
                .conflicts
                .iter()
                .all(|c| c.outcome == ActionOutcome::Done)
    }

    /// A short human-readable account of the run.
    pub fn report(&self) -> String {
        if self.dry_run {
            return self.plan.summary(false);
        }
        let mut out = format!(
            "{} uploaded ({}), {} downloaded ({}), {} folder(s) created, {} local and {} remote deletion(s), {} conflict(s)\n",
            self.uploaded,
            planner::human_size(self.upload_bytes),
            self.downloaded,
            planner::human_size(self.download_bytes),
            self.folders_created,
            self.deleted_local,
            self.deleted_remote,
            self.conflicts.len(),
        );
        for c in &self.conflicts {
            let what = match (&c.outcome, &c.conflict_copy) {
                (ActionOutcome::Deferred, _) => "left for you to resolve".to_string(),
                (ActionOutcome::Done, Some(copy)) => format!("other version saved as {copy}"),
                (ActionOutcome::Done, None) => "resolved".to_string(),
                (ActionOutcome::Skipped { reason }, _) => format!("skipped: {reason}"),
                (ActionOutcome::Failed { error }, _) => format!("failed: {error}"),
            };
            out.push_str(&format!("! conflict {}: {what}\n", c.path));
        }
        for s in &self.skipped {
            out.push_str(&format!("~ skipped {}: {}\n", s.path, s.message));
        }
        for e in &self.errors {
            out.push_str(&format!("x failed {}: {}\n", e.path, e.message));
        }
        if self.cancelled {
            out.push_str(&format!(
                "Cancelled; {} action(s) not started.\n",
                self.not_started
            ));
        }
        out
    }
}

/// Syncs one folder pair: scans the local folder and the server, plans against the state
/// recorded by the last run, and (unless [`SyncOptions::dry_run`]) executes the plan.
///
/// The pair must have been saved in `db` with [`StateDb::save_pair`]. Errors that stop the
/// whole run (a scan failure, a missing root folder, a database error) are returned as
/// `Err`; per-file failures are reported in the [`RunSummary`].
pub async fn sync_pair<R: Remote>(
    remote: &R,
    local: Arc<dyn LocalFs>,
    db: &StateDb,
    pair: &FolderPair,
    options: &SyncOptions,
) -> Result<RunSummary> {
    if db.pair(&pair.id)?.is_none() {
        return Err(SyncError::UnknownPair(pair.id.clone()));
    }
    let filters = pair.filter_set()?;
    let base = db.entries(&pair.id)?;

    let local_entries =
        scan_local(&local, pair, &filters, !base.is_empty(), options.dry_run).await?;
    let remote_entries = scan_remote(remote, pair, !base.is_empty(), options.dry_run).await?;

    let (mut plan, local_entries, remote_entries, base, hashes) = {
        let (fs, pair) = (local.clone(), pair.clone());
        blocking(move || {
            // Local files are hashed only when the planner needs a hash to decide.
            let mut hashes: HashMap<String, String> = HashMap::new();
            let plan = planner::plan_with_hashes(
                &pair,
                &local_entries,
                &remote_entries,
                &base,
                &mut |entry| {
                    if let Some(known) = hashes.get(&entry.path) {
                        return Some(known.clone());
                    }
                    let sha1 = hash_local_file(&*fs, entry)?;
                    hashes.insert(entry.path.clone(), sha1.clone());
                    Some(sha1)
                },
            )?;
            Ok((plan, local_entries, remote_entries, base, hashes))
        })
        .await?
    };
    let mut open_conflicts = open_conflicts(&plan, &local_entries, &remote_entries);
    apply_choices(&mut plan, &open_conflicts, &options.choices);

    let events = options.events.clone();
    emit(
        &events,
        SyncEvent::Planned {
            counts: plan.counts(),
        },
    );

    let mut summary = RunSummary {
        dry_run: options.dry_run,
        ..Default::default()
    };
    if !options.dry_run {
        backfill_remote_state(db, pair, &plan, &base, &remote_entries)?;
        let exec = Executor {
            remote,
            local,
            db,
            pair,
            base: base.into_iter().map(|e| (e.path.clone(), e)).collect(),
            hashes,
            local_snapshot: local_entries
                .into_iter()
                .map(|e| (e.path.clone(), e))
                .collect(),
            remote_snapshot: remote_entries
                .into_iter()
                .map(|e| (e.path.clone(), e))
                .collect(),
            events: events.clone(),
            staging_dir: options
                .staging_dir
                .clone()
                .unwrap_or_else(std::env::temp_dir)
                .join("nut-sync-staging"),
        };
        exec.run(&plan, options, &mut summary).await;
    }
    open_conflicts.retain(|open| {
        !summary
            .conflicts
            .iter()
            .any(|c| c.path == open.path && c.outcome == ActionOutcome::Done)
    });
    summary.open_conflicts = open_conflicts;
    summary.plan = plan;
    emit(
        &events,
        SyncEvent::Finished {
            cancelled: summary.cancelled,
            errors: summary.errors.len(),
            conflicts: summary.conflicts.len(),
        },
    );
    Ok(summary)
}

/// Whether the local folder has changes that a sync would send to the server, going by what
/// the last sync recorded. This does not contact the server. Changes that already wait for
/// the user as an open conflict do not count.
pub async fn has_changes_to_send(
    local: Arc<dyn LocalFs>,
    db: &StateDb,
    pair: &FolderPair,
) -> Result<bool> {
    let filters = pair.filter_set()?;
    let local_entries = scan_local(&local, pair, &filters, true, true).await?;
    let mut base = db.entries(&pair.id)?;
    // Plan as if nothing had changed on the server. An unknown ETag would count as a change.
    for entry in &mut base {
        entry.remote_etag.get_or_insert_default();
    }
    let remote: Vec<RemoteItem> = base
        .iter()
        .map(|b| RemoteItem {
            path: b.path.clone(),
            kind: b.kind,
            size: b.remote_size.unwrap_or(0),
            mtime: None,
            etag: b.remote_etag.clone(),
            file_id: b.remote_file_id,
            checksums: b.remote_checksums.clone(),
        })
        .collect();
    let plan = planner::plan(pair, &local_entries, &remote, &base)?;

    let versions: HashMap<&str, FileVersion> = local_entries
        .iter()
        .map(|l| {
            let version = FileVersion {
                size: l.size,
                mtime: l.mtime,
            };
            (l.path.as_str(), version)
        })
        .collect();
    let open: HashMap<String, OpenConflict> = db
        .open_conflicts(&pair.id)?
        .into_iter()
        .map(|c| (c.path.clone(), c))
        .collect();
    Ok(plan.actions.iter().any(|action| {
        let sends = matches!(
            action,
            Action::Upload { .. }
                | Action::CreateRemoteFolder { .. }
                | Action::DeleteRemote { .. }
                | Action::Conflict { .. }
        );
        let known = open
            .get(action.path())
            .is_some_and(|c| c.local.as_ref() == versions.get(action.path()));
        sends && !known
    }))
}

/// The conflicts in the plan that are left to the user, with what each side looks like.
fn open_conflicts(plan: &Plan, local: &[LocalEntry], remote: &[RemoteItem]) -> Vec<OpenConflict> {
    let deferred: Vec<_> = plan
        .actions
        .iter()
        .filter_map(|action| match action {
            Action::Conflict {
                path,
                kind,
                resolution: Resolution::Defer,
            } => Some((path, *kind)),
            _ => None,
        })
        .collect();
    if deferred.is_empty() {
        return Vec::new();
    }
    let local: HashMap<&str, &LocalEntry> = local.iter().map(|l| (l.path.as_str(), l)).collect();
    let remote: HashMap<&str, &RemoteItem> = remote.iter().map(|r| (r.path.as_str(), r)).collect();
    deferred
        .into_iter()
        .map(|(path, kind)| OpenConflict {
            path: path.clone(),
            kind,
            local: local.get(path.as_str()).map(|l| FileVersion {
                size: l.size,
                mtime: l.mtime,
            }),
            remote: remote.get(path.as_str()).map(|r| FileVersion {
                size: r.size,
                mtime: r.mtime,
            }),
        })
        .collect()
}

/// Settles the open conflicts the user has decided about, unless a side changed since.
fn apply_choices(plan: &mut Plan, open: &[OpenConflict], choices: &[ConflictChoice]) {
    for action in &mut plan.actions {
        if let Action::Conflict {
            path, resolution, ..
        } = action
            && let Some(choice) = choices.iter().find(|c| c.conflict.path == *path)
            && open.contains(&choice.conflict)
        {
            *resolution = choice.resolution;
        }
    }
}

fn emit(events: &Option<EventCallback>, event: SyncEvent) {
    if let Some(events) = events {
        events(event);
    }
}

fn can_upload(mode: SyncMode) -> bool {
    matches!(
        mode,
        SyncMode::TwoWay | SyncMode::UploadOnly | SyncMode::UploadMirror
    )
}

fn can_download(mode: SyncMode) -> bool {
    matches!(
        mode,
        SyncMode::TwoWay | SyncMode::DownloadOnly | SyncMode::DownloadMirror
    )
}

/// Lists everything below the local root (skipping excluded folders entirely).
async fn scan_local(
    local: &Arc<dyn LocalFs>,
    pair: &FolderPair,
    filters: &FilterSet,
    has_state: bool,
    dry_run: bool,
) -> Result<Vec<LocalEntry>> {
    let fs = local.clone();
    let filters = filters.clone();
    let root_missing = |root: &str| SyncError::RootMissing {
        side: "local",
        path: root.to_string(),
    };
    let root = pair.local_root.clone();
    // A new pair that downloads may start without its local folder.
    let may_create = !has_state && can_download(pair.mode);
    blocking(move || {
        match fs.stat("")? {
            Some(e) if e.is_folder() => {}
            None if may_create && dry_run => return Ok(Vec::new()),
            None if may_create => fs.mkdir("")?,
            _ => return Err(root_missing(&root)),
        }
        let mut out = Vec::new();
        let mut folders = vec![String::new()];
        while let Some(folder) = folders.pop() {
            for entry in fs.list(&folder)? {
                if !filters.allows(&entry.path, entry.is_folder()) {
                    continue;
                }
                if entry.is_folder() {
                    folders.push(entry.path.clone());
                }
                out.push(entry);
            }
        }
        Ok(out)
    })
    .await
}

/// Lists everything below the remote root as pair-relative items.
async fn scan_remote<R: Remote>(
    remote: &R,
    pair: &FolderPair,
    has_state: bool,
    dry_run: bool,
) -> Result<Vec<RemoteItem>> {
    let root = pair.remote_path("");
    match remote.list_tree(&root).await {
        Ok(entries) => Ok(entries
            .iter()
            .filter_map(|e| RemoteItem::from_entry(pair, e))
            .collect()),
        Err(NextcloudError::NotFound { .. }) if !has_state && can_upload(pair.mode) => {
            if !dry_run {
                remote.create_folder_all(&root).await?;
            }
            Ok(Vec::new())
        }
        Err(NextcloudError::NotFound { .. }) => Err(SyncError::RootMissing {
            side: "remote",
            path: root,
        }),
        Err(e) => Err(e.into()),
    }
}

/// The SHA1 of a local file's content, or `None` if it cannot be read or no longer matches
/// `entry` (its size or modification time changed) once read.
fn hash_local_file(fs: &dyn LocalFs, entry: &LocalEntry) -> Option<String> {
    let mut reader = fs.open_read(&entry.path).ok()?;
    let mut hasher = Sha1Hasher::new();
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        match reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(n) => hasher.update(&buffer[..n]),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        }
    }
    (fs.stat(&entry.path).ok()?.as_ref() == Some(entry)).then(|| hasher.finish())
}

/// The recorded form of the server's checksums: normalized, and `""` for none.
fn recorded_checksums(checksums: Option<&str>) -> String {
    checksums.map(normalize_checksums).unwrap_or_default()
}

/// Fills in the server size and checksums of records written before they were tracked,
/// for files the plan leaves alone whose ETag still matches, so that later changes to
/// them are noticed without this counting as a change.
fn backfill_remote_state(
    db: &StateDb,
    pair: &FolderPair,
    plan: &Plan,
    base: &[SyncedEntry],
    remote: &[RemoteItem],
) -> Result<()> {
    let planned: std::collections::HashSet<&str> = plan.actions.iter().map(Action::path).collect();
    let remote: HashMap<&str, &RemoteItem> = remote.iter().map(|r| (r.path.as_str(), r)).collect();
    let updates: Vec<SyncedEntry> = base
        .iter()
        .filter(|b| b.kind == EntryKind::File && !planned.contains(b.path.as_str()))
        .filter(|b| b.remote_size.is_none() || b.remote_checksums.is_none())
        .filter_map(|b| {
            let r = remote.get(b.path.as_str())?;
            (r.kind == EntryKind::File && r.etag.is_some() && r.etag == b.remote_etag).then(|| {
                SyncedEntry {
                    remote_size: Some(r.size),
                    remote_checksums: Some(recorded_checksums(r.checksums.as_deref())),
                    ..b.clone()
                }
            })
        })
        .collect();
    if !updates.is_empty() {
        db.record_all(&pair.id, &updates)?;
    }
    Ok(())
}

/// Runs blocking local file system work off the async threads.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|e| SyncError::Io(io::Error::other(format!("local file task failed: {e}"))))?
}

/// Why an action was not done.
enum NotDone {
    Skipped(String),
    Failed(String),
}

impl From<SyncError> for NotDone {
    fn from(e: SyncError) -> Self {
        match e {
            SyncError::Client(e) => e.into(),
            other => NotDone::Failed(other.to_string()),
        }
    }
}

impl From<NextcloudError> for NotDone {
    fn from(e: NextcloudError) -> Self {
        match e {
            NextcloudError::PreconditionFailed { .. } => {
                NotDone::Skipped("changed on the server since the scan".into())
            }
            other => NotDone::Failed(other.to_string()),
        }
    }
}

impl From<io::Error> for NotDone {
    fn from(e: io::Error) -> Self {
        NotDone::Failed(e.to_string())
    }
}

type ActionResult<T> = std::result::Result<T, NotDone>;

/// What a successful action did, for the summary.
enum Done {
    Uploaded(u64),
    Downloaded(u64),
    FolderCreated,
    DeletedLocal,
    DeletedRemote,
    State,
    Conflict {
        copy: Option<String>,
        deferred: bool,
        bytes_up: u64,
        bytes_down: u64,
    },
}

struct Executor<'a, R: Remote> {
    remote: &'a R,
    local: Arc<dyn LocalFs>,
    db: &'a StateDb,
    pair: &'a FolderPair,
    /// The records the plan was made against.
    base: HashMap<String, SyncedEntry>,
    /// Local content hashes computed while planning, valid for the local snapshot.
    hashes: HashMap<String, String>,
    /// What the scans saw; the plan is based on these.
    local_snapshot: HashMap<String, LocalEntry>,
    remote_snapshot: HashMap<String, RemoteItem>,
    events: Option<EventCallback>,
    staging_dir: PathBuf,
}

impl<R: Remote> Executor<'_, R> {
    async fn run(&self, plan: &Plan, options: &SyncOptions, summary: &mut RunSummary) {
        let cancel = &options.cancel;
        let concurrency = options.concurrency.max(1);
        let actions = &plan.actions;
        // Folder creations (parents first) run one at a time, transfers and conflicts run
        // concurrently, then deletions (children first) and state updates one at a time.
        let phase = |a: &Action| match a {
            Action::CreateLocalFolder { .. } | Action::CreateRemoteFolder { .. } => 0,
            Action::Upload { .. } | Action::Download { .. } | Action::Conflict { .. } => 1,
            _ => 2,
        };
        let mut index = 0;
        while index < actions.len() {
            let current = phase(&actions[index]);
            let end = actions[index..]
                .iter()
                .position(|a| phase(a) != current)
                .map_or(actions.len(), |n| index + n);
            let group = &actions[index..end];
            index = end;

            if current == 1 {
                // Collected first: a lazily mapped stream would make the whole sync future
                // fail to be `Send` (a known limitation with higher-ranked lifetimes).
                let pending: Vec<_> = group
                    .iter()
                    .map(|action| self.execute_unless_cancelled(action, cancel))
                    .collect();
                let mut results = futures_util::stream::iter(pending).buffer_unordered(concurrency);
                while let Some((action, result)) = results.next().await {
                    self.finish(action, result, summary);
                }
            } else {
                for action in group {
                    let result = if cancel.is_cancelled() {
                        None
                    } else {
                        Some(self.execute(action).await)
                    };
                    self.finish(action, result, summary);
                }
            }
        }
        summary.cancelled = summary.not_started > 0;
    }

    async fn execute_unless_cancelled<'b>(
        &self,
        action: &'b Action,
        cancel: &CancelFlag,
    ) -> (&'b Action, Option<ActionResult<Done>>) {
        if cancel.is_cancelled() {
            return (action, None);
        }
        (action, Some(self.execute(action).await))
    }

    async fn execute(&self, action: &Action) -> ActionResult<Done> {
        emit(
            &self.events,
            SyncEvent::ActionStarted {
                action: action.clone(),
            },
        );
        match action {
            Action::CreateLocalFolder { path } => self.create_local_folder(path).await,
            Action::CreateRemoteFolder { path } => self.create_remote_folder(path).await,
            Action::Upload { path, .. } => {
                let precondition = self.precondition_from_scan(path);
                self.upload(path, precondition).await.map(Done::Uploaded)
            }
            Action::Download { path, .. } => {
                let expected = self.local_snapshot.get(path).cloned();
                self.download(path, expected).await.map(Done::Downloaded)
            }
            Action::DeleteLocal { path, kind } => self
                .delete_local(path, *kind)
                .await
                .map(|_| Done::DeletedLocal),
            Action::DeleteRemote { path, kind } => self
                .delete_remote(path, *kind)
                .await
                .map(|_| Done::DeletedRemote),
            Action::RecordState { path, kind } => {
                self.record_state(path, *kind).map(|_| Done::State)
            }
            Action::ForgetState { path } => {
                self.db.forget(&self.pair.id, path)?;
                Ok(Done::State)
            }
            Action::Conflict {
                path,
                kind,
                resolution,
            } => self.conflict(path, *kind, *resolution).await,
        }
    }

    fn finish(
        &self,
        action: &Action,
        result: Option<ActionResult<Done>>,
        summary: &mut RunSummary,
    ) {
        let Some(result) = result else {
            summary.not_started += 1;
            return;
        };
        let path = action.path().to_string();
        let outcome = match &result {
            Ok(Done::Conflict { deferred: true, .. }) => ActionOutcome::Deferred,
            Ok(_) => ActionOutcome::Done,
            Err(NotDone::Skipped(reason)) => ActionOutcome::Skipped {
                reason: reason.clone(),
            },
            Err(NotDone::Failed(error)) => ActionOutcome::Failed {
                error: error.clone(),
            },
        };
        match &result {
            Ok(Done::Uploaded(bytes)) => {
                summary.uploaded += 1;
                summary.upload_bytes += bytes;
            }
            Ok(Done::Downloaded(bytes)) => {
                summary.downloaded += 1;
                summary.download_bytes += bytes;
            }
            Ok(Done::FolderCreated) => summary.folders_created += 1,
            Ok(Done::DeletedLocal) => summary.deleted_local += 1,
            Ok(Done::DeletedRemote) => summary.deleted_remote += 1,
            Ok(Done::State) => summary.state_updates += 1,
            Ok(Done::Conflict {
                bytes_up,
                bytes_down,
                ..
            }) => {
                summary.upload_bytes += bytes_up;
                summary.download_bytes += bytes_down;
            }
            Err(NotDone::Skipped(reason)) if !matches!(action, Action::Conflict { .. }) => {
                summary.skipped.push(PathMessage {
                    path: path.clone(),
                    message: reason.clone(),
                })
            }
            Err(NotDone::Failed(error)) if !matches!(action, Action::Conflict { .. }) => {
                summary.errors.push(PathMessage {
                    path: path.clone(),
                    message: error.clone(),
                })
            }
            Err(_) => {}
        }
        if let Action::Conflict {
            kind, resolution, ..
        } = action
        {
            let copy = match &result {
                Ok(Done::Conflict { copy, .. }) => copy.clone(),
                _ => None,
            };
            if let ActionOutcome::Failed { error } = &outcome {
                summary.errors.push(PathMessage {
                    path: path.clone(),
                    message: error.clone(),
                });
            }
            if let ActionOutcome::Skipped { reason } = &outcome {
                summary.skipped.push(PathMessage {
                    path: path.clone(),
                    message: reason.clone(),
                });
            }
            summary.conflicts.push(ConflictReport {
                path,
                kind: *kind,
                resolution: *resolution,
                outcome: outcome.clone(),
                conflict_copy: copy,
            });
        }
        emit(
            &self.events,
            SyncEvent::ActionFinished {
                action: action.clone(),
                outcome,
            },
        );
    }

    // --- Actions ---

    async fn create_local_folder(&self, path: &str) -> ActionResult<Done> {
        let fs = self.local.clone();
        let p = path.to_string();
        blocking(move || Ok(fs.mkdir(&p)?)).await?;
        self.record_folder(path)?;
        Ok(Done::FolderCreated)
    }

    async fn create_remote_folder(&self, path: &str) -> ActionResult<Done> {
        self.remote
            .create_folder(&self.pair.remote_path(path))
            .await?;
        self.record_folder(path)?;
        Ok(Done::FolderCreated)
    }

    fn record_folder(&self, path: &str) -> Result<()> {
        let mut entry = SyncedEntry::new(path, EntryKind::Folder);
        if let Some(r) = self.remote_snapshot.get(path) {
            entry.remote_etag = r.etag.clone();
            entry.remote_file_id = r.file_id;
        }
        self.db.record(&self.pair.id, &entry)
    }

    /// The upload precondition matching the scan: the remote file must still have the ETag
    /// seen then, or still not exist.
    fn precondition_from_scan(&self, path: &str) -> UploadPrecondition {
        match self.remote_snapshot.get(path) {
            Some(r) => match &r.etag {
                Some(etag) => UploadPrecondition::IfMatch(etag.clone()),
                None => UploadPrecondition::None,
            },
            None => UploadPrecondition::IfAbsent,
        }
    }

    /// Uploads the local file at `path` and records it. Returns the bytes uploaded.
    async fn upload(&self, path: &str, precondition: UploadPrecondition) -> ActionResult<u64> {
        let current = self.local_stat(path).await?;
        let Some(current) = current.filter(LocalEntry::is_file) else {
            return Err(NotDone::Skipped("no longer a file locally".into()));
        };
        let params = UploadParams {
            callback: self.transfer_callback(path),
            precondition,
            mtime: current.mtime,
        };
        let body = read_body(self.local.clone(), path.to_string(), current.size);
        let result = self
            .remote
            .upload(&self.pair.remote_path(path), body, current.size, params)
            .await?;
        let mut entry = SyncedEntry::new(path, EntryKind::File);
        entry.local_size = Some(current.size);
        entry.local_mtime = current.mtime;
        entry.remote_etag = result.etag;
        entry.remote_file_id = result.file_id;
        entry.remote_size = Some(current.size);
        entry.remote_checksums = Some(recorded_checksums(result.checksum.as_deref()));
        // The checksum is of the bytes sent; it describes the local file only if that did
        // not change during the upload.
        if self.local_stat(path).await?.as_ref() == Some(&current) {
            entry.local_sha1 = result.checksum.as_deref().and_then(find_sha1);
        }
        self.db.record(&self.pair.id, &entry)?;
        Ok(current.size)
    }

    /// Downloads the remote file at `path` over the local one, which must still be as
    /// `expected` (`None`: absent). Records it and returns the bytes downloaded.
    async fn download(&self, path: &str, expected: Option<LocalEntry>) -> ActionResult<u64> {
        let current = self.local_stat(path).await?;
        if current != expected {
            return Err(NotDone::Skipped("changed locally since the scan".into()));
        }
        let remote_path = self.pair.remote_path(path);
        let options = DownloadOptions {
            callback: self.transfer_callback(path),
            ..Default::default()
        };
        let result = match self.local.native_path(path) {
            Some(native) => {
                self.remote
                    .download_file(&remote_path, &native, &options)
                    .await?
            }
            None => {
                // Stage the download (resumable), then hand it to the local file system.
                let staging = self.staging_path(path);
                tokio::fs::create_dir_all(&self.staging_dir).await?;
                let result = self
                    .remote
                    .download_file(&remote_path, &staging, &options)
                    .await?;
                let (fs, p, mtime) = (self.local.clone(), path.to_string(), result.mtime);
                blocking(move || {
                    let mut file = std::fs::File::open(&staging)?;
                    fs.write(&p, &mut file, mtime)?;
                    std::fs::remove_file(&staging)?;
                    Ok(())
                })
                .await?;
                result
            }
        };
        let written = self
            .local_stat(path)
            .await?
            .ok_or_else(|| NotDone::Failed("downloaded file disappeared".into()))?;
        let scanned = self.remote_snapshot.get(path);
        // Prefer the listing's checksums when the download is the version that was listed;
        // otherwise use what the download response said.
        let checksums = match scanned {
            Some(r) if r.etag.is_some() && r.etag == result.etag => r.checksums.clone(),
            _ => result.checksums.clone(),
        };
        let mut entry = SyncedEntry::new(path, EntryKind::File);
        entry.local_size = Some(written.size);
        entry.local_mtime = written.mtime;
        entry.remote_etag = result.etag;
        entry.remote_file_id = scanned.and_then(|r| r.file_id);
        entry.remote_size = Some(result.size);
        entry.remote_checksums = Some(recorded_checksums(checksums.as_deref()));
        if written.size == result.size {
            entry.local_sha1 = result.sha1.clone();
        }
        self.db.record(&self.pair.id, &entry)?;
        Ok(result.size)
    }

    /// A stable staging file name for `path` (so an interrupted download can resume).
    fn staging_path(&self, path: &str) -> PathBuf {
        // FNV-1a over the pair id and path.
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        for byte in self.pair.id.bytes().chain([0]).chain(path.bytes()) {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        self.staging_dir.join(format!("{hash:016x}"))
    }

    async fn delete_local(&self, path: &str, kind: EntryKind) -> ActionResult<()> {
        let current = self.local_stat(path).await?;
        if kind == EntryKind::File && current.as_ref() != self.local_snapshot.get(path) {
            return Err(NotDone::Skipped("changed locally since the scan".into()));
        }
        let (fs, p) = (self.local.clone(), path.to_string());
        blocking(move || Ok(fs.delete(&p)?)).await?;
        self.db.forget(&self.pair.id, path)?;
        Ok(())
    }

    async fn delete_remote(&self, path: &str, kind: EntryKind) -> ActionResult<()> {
        let remote_path = self.pair.remote_path(path);
        let unchanged =
            |item: Option<RemoteItem>, scanned: Option<&RemoteItem>| match (item, scanned) {
                (None, _) => true,
                (Some(now), Some(then)) => {
                    now.kind == then.kind
                        && (now.kind == EntryKind::Folder || now.etag == then.etag)
                }
                (Some(_), None) => false,
            };
        if kind == EntryKind::File {
            let now = self.remote.stat(&remote_path).await?;
            let now = now.and_then(|e| RemoteItem::from_entry(self.pair, &e));
            if !unchanged(now, self.remote_snapshot.get(path)) {
                return Err(NotDone::Skipped(
                    "changed on the server since the scan".into(),
                ));
            }
        } else {
            // Deleting a remote folder deletes everything in it, so make sure it holds
            // nothing the scan did not see.
            let entries = match self.remote.list_tree(&remote_path).await {
                Ok(entries) => entries,
                Err(NextcloudError::NotFound { .. }) => Vec::new(),
                Err(e) => return Err(e.into()),
            };
            for entry in entries {
                let item = RemoteItem::from_entry(self.pair, &entry);
                let scanned = item
                    .as_ref()
                    .and_then(|i| self.remote_snapshot.get(&i.path));
                if item.is_none() || !unchanged(item.clone(), scanned) {
                    return Err(NotDone::Skipped(
                        "the server folder has new or changed content".into(),
                    ));
                }
            }
        }
        self.remote.delete(&remote_path).await?;
        self.db.forget(&self.pair.id, path)?;
        Ok(())
    }

    fn record_state(&self, path: &str, kind: EntryKind) -> ActionResult<()> {
        let mut entry = SyncedEntry::new(path, kind);
        if let Some(l) = self.local_snapshot.get(path)
            && kind == EntryKind::File
        {
            entry.local_size = Some(l.size);
            entry.local_mtime = l.mtime;
            entry.local_sha1 = self.hashes.get(path).cloned().or_else(|| {
                // Keep a known hash while the file is as it was recorded.
                self.base
                    .get(path)
                    .filter(|b| b.local_size == Some(l.size) && b.local_mtime == l.mtime)
                    .and_then(|b| b.local_sha1.clone())
            });
        }
        if let Some(r) = self.remote_snapshot.get(path) {
            entry.remote_etag = r.etag.clone();
            entry.remote_file_id = r.file_id;
            if kind == EntryKind::File {
                entry.remote_size = Some(r.size);
                entry.remote_checksums = Some(recorded_checksums(r.checksums.as_deref()));
            }
        }
        self.db.record(&self.pair.id, &entry)?;
        Ok(())
    }

    async fn conflict(
        &self,
        path: &str,
        kind: ConflictKind,
        resolution: Resolution,
    ) -> ActionResult<Done> {
        let done = |copy, up, down| Done::Conflict {
            copy,
            deferred: false,
            bytes_up: up,
            bytes_down: down,
        };
        if resolution == Resolution::Defer {
            return Ok(Done::Conflict {
                copy: None,
                deferred: true,
                bytes_up: 0,
                bytes_down: 0,
            });
        }
        let local_scan = self.local_snapshot.get(path).cloned();

        match (kind, resolution) {
            (ConflictKind::TypeMismatch, _) => {
                let copy = if local_scan.as_ref().is_some_and(LocalEntry::is_file) {
                    self.rename_local_to_conflict_copy(path).await?
                } else {
                    self.rename_remote_to_conflict_copy(path).await?
                };
                Ok(done(Some(copy), 0, 0))
            }

            (ConflictKind::BothCreated | ConflictKind::BothModified, Resolution::UseLocal) => {
                let up = self.upload(path, self.precondition_from_scan(path)).await?;
                Ok(done(None, up, 0))
            }
            (ConflictKind::BothCreated | ConflictKind::BothModified, Resolution::UseRemote) => {
                let down = self.download(path, local_scan).await?;
                Ok(done(None, 0, down))
            }
            (ConflictKind::BothCreated | ConflictKind::BothModified, _) => {
                if self.pair.mode == SyncMode::UploadOnly {
                    let copy = self.rename_remote_to_conflict_copy(path).await?;
                    let up = self.upload(path, UploadPrecondition::IfAbsent).await?;
                    Ok(done(Some(copy), up, 0))
                } else {
                    let copy = self.rename_local_to_conflict_copy(path).await?;
                    let down = self.download(path, None).await?;
                    Ok(done(Some(copy), 0, down))
                }
            }

            (ConflictKind::LocalModifiedRemoteDeleted, Resolution::UseRemote) => {
                self.delete_local(path, EntryKind::File).await?;
                Ok(done(None, 0, 0))
            }
            (ConflictKind::LocalModifiedRemoteDeleted, _) => {
                let up = self.upload(path, UploadPrecondition::IfAbsent).await?;
                Ok(done(None, up, 0))
            }

            (ConflictKind::LocalDeletedRemoteModified, Resolution::UseLocal) => {
                self.delete_remote(path, EntryKind::File).await?;
                Ok(done(None, 0, 0))
            }
            (ConflictKind::LocalDeletedRemoteModified, _) => {
                let down = self.download(path, None).await?;
                Ok(done(None, 0, down))
            }
        }
    }

    /// Renames the local file at `path` (which must be as scanned) to a free conflict-copy
    /// name and returns that name.
    async fn rename_local_to_conflict_copy(&self, path: &str) -> ActionResult<String> {
        let current = self.local_stat(path).await?;
        if current.as_ref() != self.local_snapshot.get(path) {
            return Err(NotDone::Skipped("changed locally since the scan".into()));
        }
        let now = SystemTime::now();
        for attempt in 1..=100 {
            let copy = conflict_copy_name(path, now, attempt);
            let (fs, from, to) = (self.local.clone(), path.to_string(), copy.clone());
            match blocking(move || Ok(fs.rename(&from, &to)?)).await {
                Ok(()) => return Ok(copy),
                Err(SyncError::Io(e)) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e.into()),
            }
        }
        Err(NotDone::Failed("no free conflict-copy name".into()))
    }

    /// Moves the remote item at `path` to a free conflict-copy name and returns that name.
    async fn rename_remote_to_conflict_copy(&self, path: &str) -> ActionResult<String> {
        let now = SystemTime::now();
        let from = self.pair.remote_path(path);
        for attempt in 1..=100 {
            let copy = conflict_copy_name(path, now, attempt);
            match self
                .remote
                .move_item(&from, &self.pair.remote_path(&copy), false)
                .await
            {
                Ok(()) => return Ok(copy),
                Err(NextcloudError::AlreadyExists { .. }) => continue,
                Err(e) => return Err(e.into()),
            }
        }
        Err(NotDone::Failed("no free conflict-copy name".into()))
    }

    async fn local_stat(&self, path: &str) -> ActionResult<Option<LocalEntry>> {
        let (fs, p) = (self.local.clone(), path.to_string());
        Ok(blocking(move || Ok(fs.stat(&p)?)).await?)
    }

    fn transfer_callback(&self, path: &str) -> Option<ProgressCallback> {
        let events = self.events.clone()?;
        let path = path.to_string();
        Some(Arc::new(move |event| {
            if let ProgressEvent::Progress {
                bytes_transferred,
                total_bytes,
            } = event
            {
                events(SyncEvent::Transfer {
                    path: path.clone(),
                    bytes: bytes_transferred,
                    total: total_bytes,
                });
            }
        }))
    }
}

/// `dir/name (conflict 2026-12-20 153045).ext`, with ` 2`, ` 3`… appended inside the
/// parentheses for later attempts.
pub fn conflict_copy_name(path: &str, time: SystemTime, attempt: u32) -> String {
    let secs = to_unix_seconds(time).unwrap_or(0);
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let (y, m, d) = civil_from_days(days);
    let stamp = format!(
        "{y:04}-{m:02}-{d:02} {:02}{:02}{:02}",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    );
    let suffix = if attempt > 1 {
        format!("conflict {stamp} {attempt}")
    } else {
        format!("conflict {stamp}")
    };
    let name = path::file_name(path);
    // A leading dot starts a hidden name, not an extension.
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    path::join(path::parent(path), &format!("{stem} ({suffix}){ext}"))
}

/// Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

/// An upload body streaming `size` bytes of a local file, read on a blocking thread.
fn read_body(local: Arc<dyn LocalFs>, path: String, size: u64) -> UploadBody {
    let (tx, rx) = mpsc::channel::<io::Result<Bytes>>(4);
    tokio::task::spawn_blocking(move || {
        let reader = match local.open_read(&path) {
            Ok(reader) => reader,
            Err(e) => {
                let _ = tx.blocking_send(Err(e));
                return;
            }
        };
        let mut reader = reader.take(size);
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            match reader.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => {
                    if tx
                        .blocking_send(Ok(Bytes::copy_from_slice(&buf[..n])))
                        .is_err()
                    {
                        break; // the upload was dropped
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => {
                    let _ = tx.blocking_send(Err(e));
                    break;
                }
            }
        }
    });
    Box::pin(ChannelBody {
        rx,
        buf: Bytes::new(),
    })
}

/// [`AsyncRead`] over chunks sent through a channel.
struct ChannelBody {
    rx: mpsc::Receiver<io::Result<Bytes>>,
    buf: Bytes,
}

impl AsyncRead for ChannelBody {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        out: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        loop {
            if !this.buf.is_empty() {
                let n = out.remaining().min(this.buf.len());
                out.put_slice(&this.buf.split_to(n));
                return Poll::Ready(Ok(()));
            }
            match ready!(this.rx.poll_recv(cx)) {
                Some(Ok(chunk)) => this.buf = chunk,
                Some(Err(e)) => return Poll::Ready(Err(e)),
                None => return Poll::Ready(Ok(())),
            }
        }
    }
}

#[cfg(test)]
#[path = "executor_tests.rs"]
mod tests;

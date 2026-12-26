//! What past sync runs did, and the conflicts they left for the user.
//!
//! [`sync_pair`](crate::sync_pair) does not record anything here by itself: an app that
//! wants a history passes each result to [`StateDb::record_run`].

use rusqlite::params;
use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::executor::{ActionOutcome, PathMessage, RunSummary};
use crate::planner::{ConflictKind, Resolution};
use crate::state::StateDb;

/// How many runs are kept for each pair.
pub const MAX_RUNS: u32 = 100;

/// How many messages of each kind are kept for a run.
const MAX_MESSAGES: usize = 200;

/// The size and modification time of one side of a conflict.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileVersion {
    pub size: u64,
    /// Seconds since the Unix epoch.
    pub mtime: Option<i64>,
}

/// A conflict that waits for the user's decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenConflict {
    /// Pair-relative path.
    pub path: String,
    pub kind: ConflictKind,
    /// `None` if it was deleted on this side.
    pub local: Option<FileVersion>,
    /// `None` if it was deleted on this side.
    pub remote: Option<FileVersion>,
}

/// The user's decision about an [`OpenConflict`]. It applies only while both sides are still
/// as the conflict says, so nobody decides about a version they have not seen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConflictChoice {
    pub conflict: OpenConflict,
    pub resolution: Resolution,
}

/// Why a run could not be carried out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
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

/// See [`FailureKind`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunFailure {
    pub kind: FailureKind,
    pub message: String,
}

/// One past sync run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncRun {
    /// Later runs have higher ids. Set by [`StateDb::record_run`].
    #[serde(skip)]
    pub id: i64,
    /// Seconds since the Unix epoch.
    pub started_at: i64,
    /// Seconds since the Unix epoch.
    pub finished_at: i64,
    /// Set if the run could not be carried out; everything below is empty then.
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
    /// Files that changed during the run. Long lists are cut off, here and in `errors`.
    pub skipped: Vec<PathMessage>,
    pub errors: Vec<PathMessage>,
    /// The number of errors, including those cut off.
    pub error_count: u64,
}

impl SyncRun {
    /// The record of a run that ended with `summary`.
    pub fn finished(started_at: i64, finished_at: i64, summary: &RunSummary) -> Self {
        let first =
            |messages: &[PathMessage]| messages.iter().take(MAX_MESSAGES).cloned().collect();
        let resolved = summary
            .conflicts
            .iter()
            .filter(|c| c.outcome == ActionOutcome::Done);
        Self {
            id: 0,
            started_at,
            finished_at,
            failure: None,
            cancelled: summary.cancelled,
            uploaded: summary.uploaded as u64,
            upload_bytes: summary.upload_bytes,
            downloaded: summary.downloaded as u64,
            download_bytes: summary.download_bytes,
            folders_created: summary.folders_created as u64,
            deleted_local: summary.deleted_local as u64,
            deleted_remote: summary.deleted_remote as u64,
            conflicts_resolved: resolved.clone().count() as u64,
            conflicts_open: summary.open_conflicts.len() as u64,
            conflict_copies: resolved
                .filter_map(|c| c.conflict_copy.clone())
                .take(MAX_MESSAGES)
                .collect(),
            skipped: first(&summary.skipped),
            errors: first(&summary.errors),
            error_count: summary.errors.len() as u64,
        }
    }

    /// The record of a run that could not be carried out.
    pub fn failed(started_at: i64, finished_at: i64, failure: RunFailure) -> Self {
        Self {
            failure: Some(failure),
            ..Self::finished(started_at, finished_at, &RunSummary::default())
        }
    }
}

impl StateDb {
    /// Adds a run to the pair's history, dropping the oldest beyond [`MAX_RUNS`]. If
    /// `open_conflicts` is given, it replaces the pair's list; leave it out for a run that
    /// failed before it knew them.
    pub fn record_run(
        &self,
        pair_id: &str,
        run: &SyncRun,
        open_conflicts: Option<&[OpenConflict]>,
    ) -> Result<()> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        tx.execute(
            "INSERT INTO sync_runs (pair_id, run) VALUES (?1, ?2)",
            params![pair_id, serde_json::to_string(run)?],
        )?;
        tx.execute(
            "DELETE FROM sync_runs WHERE pair_id = ?1 AND id NOT IN
             (SELECT id FROM sync_runs WHERE pair_id = ?1 ORDER BY id DESC LIMIT ?2)",
            params![pair_id, MAX_RUNS],
        )?;
        if let Some(conflicts) = open_conflicts {
            tx.execute("DELETE FROM open_conflicts WHERE pair_id = ?1", [pair_id])?;
            for conflict in conflicts {
                tx.execute(
                    "INSERT INTO open_conflicts (pair_id, path, conflict) VALUES (?1, ?2, ?3)",
                    params![pair_id, conflict.path, serde_json::to_string(conflict)?],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// The pair's most recent runs, latest first.
    pub fn runs(&self, pair_id: &str, limit: u32) -> Result<Vec<SyncRun>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id, run FROM sync_runs WHERE pair_id = ?1 ORDER BY id DESC LIMIT ?2",
        )?;
        let rows = stmt
            .query_map(params![pair_id, limit], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.into_iter()
            .map(|(id, run)| {
                Ok(SyncRun {
                    id,
                    ..serde_json::from_str(&run)?
                })
            })
            .collect()
    }

    /// The conflicts the pair's last run left for the user, ordered by path.
    pub fn open_conflicts(&self, pair_id: &str) -> Result<Vec<OpenConflict>> {
        let conn = self.conn();
        let mut stmt =
            conn.prepare("SELECT conflict FROM open_conflicts WHERE pair_id = ?1 ORDER BY path")?;
        let rows = stmt
            .query_map([pair_id], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        rows.iter().map(|c| Ok(serde_json::from_str(c)?)).collect()
    }

    /// Forgets the pair's open conflicts, for when they no longer mean anything because the
    /// pair now has another folder.
    pub fn clear_open_conflicts(&self, pair_id: &str) -> Result<()> {
        self.conn()
            .execute("DELETE FROM open_conflicts WHERE pair_id = ?1", [pair_id])?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pair::FolderPair;

    fn conflict(path: &str) -> OpenConflict {
        OpenConflict {
            path: path.into(),
            kind: ConflictKind::LocalDeletedRemoteModified,
            local: None,
            remote: Some(FileVersion {
                size: 3,
                mtime: Some(5),
            }),
        }
    }

    #[test]
    fn keeps_recent_runs_and_the_latest_conflicts() {
        let db = StateDb::open_in_memory().unwrap();
        for id in ["p", "q"] {
            db.save_pair(&FolderPair::new(id, "a", "/l", "/r")).unwrap();
        }
        let summary = RunSummary {
            uploaded: 2,
            errors: vec![
                PathMessage {
                    path: "x".into(),
                    message: "no".into()
                };
                MAX_MESSAGES + 5
            ],
            ..Default::default()
        };
        let conflicts = [conflict("b"), conflict("a")];
        for n in 0..i64::from(MAX_RUNS) + 3 {
            db.record_run(
                "p",
                &SyncRun::finished(n, n + 1, &summary),
                Some(&conflicts),
            )
            .unwrap();
        }
        let runs = db.runs("p", 1000).unwrap();
        assert_eq!(runs.len(), MAX_RUNS as usize);
        assert_eq!(runs[0].started_at, i64::from(MAX_RUNS) + 2);
        assert!(runs[0].id > runs[1].id);
        assert_eq!(runs[0].errors.len(), MAX_MESSAGES);
        assert_eq!(runs[0].error_count, MAX_MESSAGES as u64 + 5);
        assert_eq!(db.runs("p", 1).unwrap(), runs[..1]);
        assert!(db.runs("q", 10).unwrap().is_empty());
        assert_eq!(
            db.open_conflicts("p").unwrap(),
            [conflict("a"), conflict("b")]
        );

        // A run that failed early says nothing about the conflicts.
        let failure = RunFailure {
            kind: FailureKind::Network,
            message: "offline".into(),
        };
        let failed = SyncRun::failed(7, 8, failure.clone());
        db.record_run("p", &failed, None).unwrap();
        assert_eq!(db.runs("p", 1).unwrap()[0].failure, Some(failure));
        assert_eq!(db.open_conflicts("p").unwrap().len(), 2);

        db.clear_open_conflicts("p").unwrap();
        assert!(db.open_conflicts("p").unwrap().is_empty());

        db.record_run("p", &failed, Some(&conflicts)).unwrap();
        db.delete_pair("p").unwrap();
        assert!(db.runs("p", 10).unwrap().is_empty());
        assert!(db.open_conflicts("p").unwrap().is_empty());
    }
}

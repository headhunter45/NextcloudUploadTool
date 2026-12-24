//! The persisted sync state: folder pairs and, per pair and path, what both sides looked
//! like the last time they were in sync.
//!
//! The planner compares each side against this record (the common ancestor) to tell a
//! local edit from a remote edit, and a deletion from a file that was never synced. It is
//! a SQLite database (bundled, so it works the same on desktop, Android and iOS) whose
//! schema is versioned with `PRAGMA user_version` and upgraded by [`StateDb::open`].

use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::SystemTime;

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};

use crate::error::{Result, SyncError};
use crate::local_fs::{EntryKind, to_unix_seconds};
use crate::pair::FolderPair;

/// Schema migrations, applied in order. Entry `n` upgrades the schema from version `n` to
/// version `n + 1`. Never edit a released migration: add a new one.
const MIGRATIONS: &[&str] = &[
    // Version 1.
    r#"
    CREATE TABLE folder_pairs (
        id     TEXT PRIMARY KEY NOT NULL,
        config TEXT NOT NULL            -- FolderPair as JSON
    );

    CREATE TABLE sync_entries (
        pair_id        TEXT NOT NULL REFERENCES folder_pairs(id) ON DELETE CASCADE,
        path           TEXT NOT NULL,   -- pair-relative, '' is the root
        kind           TEXT NOT NULL CHECK (kind IN ('file', 'folder')),
        local_size     INTEGER,
        local_mtime    INTEGER,         -- seconds since the Unix epoch
        remote_etag    TEXT,
        remote_file_id INTEGER,
        synced_at      INTEGER NOT NULL, -- seconds since the Unix epoch
        PRIMARY KEY (pair_id, path)
    ) WITHOUT ROWID;
    "#,
    // Version 2: the server's size and checksums, and the local content hash (NUT-052).
    r#"
    ALTER TABLE sync_entries ADD COLUMN remote_size INTEGER;
    -- NULL: not known yet (records from version 1); '': the server had none.
    ALTER TABLE sync_entries ADD COLUMN remote_checksums TEXT;
    ALTER TABLE sync_entries ADD COLUMN local_sha1 TEXT;
    "#,
    // Version 3: the history of runs, and conflicts waiting for the user (NUT-043).
    r#"
    CREATE TABLE sync_runs (
        id      INTEGER PRIMARY KEY AUTOINCREMENT,
        pair_id TEXT NOT NULL REFERENCES folder_pairs(id) ON DELETE CASCADE,
        run     TEXT NOT NULL           -- SyncRun as JSON
    );
    CREATE INDEX sync_runs_by_pair ON sync_runs (pair_id, id);

    CREATE TABLE open_conflicts (
        pair_id  TEXT NOT NULL REFERENCES folder_pairs(id) ON DELETE CASCADE,
        path     TEXT NOT NULL,         -- pair-relative
        conflict TEXT NOT NULL,         -- OpenConflict as JSON
        PRIMARY KEY (pair_id, path)
    ) WITHOUT ROWID;
    "#,
];

/// The newest schema version this code understands.
pub const SCHEMA_VERSION: i64 = MIGRATIONS.len() as i64;

/// What one path looked like on both sides when it was last in sync.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncedEntry {
    /// Pair-relative path.
    pub path: String,
    pub kind: EntryKind,
    /// Local size in bytes at the last sync (files only).
    pub local_size: Option<u64>,
    /// Local modification time at the last sync, in seconds since the Unix epoch.
    pub local_mtime: Option<i64>,
    /// Remote ETag at the last sync, without quotes.
    pub remote_etag: Option<String>,
    /// Remote `oc:fileid` at the last sync.
    pub remote_file_id: Option<u64>,
    /// Remote size in bytes at the last sync (files only). `None` if not known.
    #[serde(default)]
    pub remote_size: Option<u64>,
    /// The server's checksums at the last sync, exactly as listed (normalized with
    /// [`normalize_checksums`](nextcloud_client::normalize_checksums)), whatever algorithms
    /// they use: `Some("")` if the server had none, `None` if not known (records written
    /// before checksums were tracked). Compared only with the server's current checksums,
    /// never with [`local_sha1`](Self::local_sha1).
    #[serde(default)]
    pub remote_checksums: Option<String>,
    /// SHA1 (lowercase hex) of the local file's content when it had
    /// [`local_size`](Self::local_size) and [`local_mtime`](Self::local_mtime), if known.
    #[serde(default)]
    pub local_sha1: Option<String>,
    /// When this record was written, in seconds since the Unix epoch.
    pub synced_at: i64,
}

impl SyncedEntry {
    /// A record for `path` stamped with the current time; fill in the rest.
    pub fn new(path: impl Into<String>, kind: EntryKind) -> Self {
        Self {
            path: path.into(),
            kind,
            local_size: None,
            local_mtime: None,
            remote_etag: None,
            remote_file_id: None,
            remote_size: None,
            remote_checksums: None,
            local_sha1: None,
            synced_at: to_unix_seconds(SystemTime::now()).unwrap_or(0),
        }
    }
}

/// The sync state database.
///
/// A `StateDb` wraps one SQLite connection behind a mutex, so it can be shared between
/// threads and tasks (each call holds the lock briefly). Several connections to the same
/// file are also safe (the database uses WAL mode and waits up to five seconds for a
/// lock).
#[derive(Debug)]
pub struct StateDb {
    conn: Mutex<Connection>,
}

impl StateDb {
    /// Opens (creating if needed) the database at `path` and upgrades its schema.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        Self::init(conn)
    }

    /// Opens a private in-memory database (for tests and dry runs).
    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.pragma_update(None, "foreign_keys", true)?;
        let mut db = Self {
            conn: Mutex::new(conn),
        };
        db.migrate()?;
        Ok(db)
    }

    /// The schema version of the open database.
    pub fn schema_version(&self) -> Result<i64> {
        Ok(self
            .conn()
            .query_row("PRAGMA user_version", [], |row| row.get(0))?)
    }

    /// The connection, for one call. A panic while holding the lock cannot leave the
    /// connection in a bad state (SQLite rolls back unfinished transactions), so a poisoned
    /// lock is simply taken over.
    pub(crate) fn conn(&self) -> MutexGuard<'_, Connection> {
        self.conn
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn migrate(&mut self) -> Result<()> {
        let current = self.schema_version()?;
        if current > SCHEMA_VERSION {
            return Err(SyncError::UnsupportedSchema {
                found: current,
                supported: SCHEMA_VERSION,
            });
        }
        let mut conn = self.conn();
        for (index, sql) in MIGRATIONS.iter().enumerate().skip(current as usize) {
            let tx = conn.transaction()?;
            tx.execute_batch(sql)?;
            tx.pragma_update(None, "user_version", index as i64 + 1)?;
            tx.commit()?;
        }
        Ok(())
    }

    // --- Folder pairs ---

    /// Saves a folder pair, replacing any pair with the same id (its sync state is kept).
    pub fn save_pair(&self, pair: &FolderPair) -> Result<()> {
        self.conn().execute(
            "INSERT INTO folder_pairs (id, config) VALUES (?1, ?2)
             ON CONFLICT (id) DO UPDATE SET config = excluded.config",
            params![pair.id, serde_json::to_string(pair)?],
        )?;
        Ok(())
    }

    /// Returns the folder pair with `id`, if any.
    pub fn pair(&self, id: &str) -> Result<Option<FolderPair>> {
        let config: Option<String> = self
            .conn()
            .query_row(
                "SELECT config FROM folder_pairs WHERE id = ?1",
                [id],
                |row| row.get(0),
            )
            .optional()?;
        config.map(|c| Ok(serde_json::from_str(&c)?)).transpose()
    }

    /// Returns every folder pair, ordered by id.
    pub fn pairs(&self) -> Result<Vec<FolderPair>> {
        let conn = self.conn();
        let mut stmt = conn.prepare("SELECT config FROM folder_pairs ORDER BY id")?;
        let configs = stmt
            .query_map([], |row| row.get::<_, String>(0))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        configs
            .iter()
            .map(|c| Ok(serde_json::from_str(c)?))
            .collect()
    }

    /// Deletes a folder pair and all of its sync state. Deleting an unknown pair succeeds.
    pub fn delete_pair(&self, id: &str) -> Result<()> {
        self.conn()
            .execute("DELETE FROM folder_pairs WHERE id = ?1", [id])?;
        Ok(())
    }

    // --- Sync entries ---

    /// Returns the sync record for `path` in pair `pair_id`, if any.
    pub fn entry(&self, pair_id: &str, path: &str) -> Result<Option<SyncedEntry>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT path, kind, local_size, local_mtime, remote_etag, remote_file_id, synced_at,
                        remote_size, remote_checksums, local_sha1
                 FROM sync_entries WHERE pair_id = ?1 AND path = ?2",
                params![pair_id, path],
                read_entry,
            )
            .optional()?)
    }

    /// Returns every sync record of a pair, ordered by path (so a folder comes before its
    /// contents).
    pub fn entries(&self, pair_id: &str) -> Result<Vec<SyncedEntry>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT path, kind, local_size, local_mtime, remote_etag, remote_file_id, synced_at,
                        remote_size, remote_checksums, local_sha1
             FROM sync_entries WHERE pair_id = ?1 ORDER BY path",
        )?;
        Ok(stmt
            .query_map([pair_id], read_entry)?
            .collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Records (inserts or replaces) the sync state of one path. The pair must have been
    /// saved with [`save_pair`](Self::save_pair).
    pub fn record(&self, pair_id: &str, entry: &SyncedEntry) -> Result<()> {
        self.record_all(pair_id, std::slice::from_ref(entry))
    }

    /// Records several paths in one transaction: either all are written or none.
    pub fn record_all(&self, pair_id: &str, entries: &[SyncedEntry]) -> Result<()> {
        let conn = self.conn();
        let tx = conn.unchecked_transaction()?;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT INTO sync_entries
                    (pair_id, path, kind, local_size, local_mtime, remote_etag, remote_file_id, synced_at,
                     remote_size, remote_checksums, local_sha1)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                 ON CONFLICT (pair_id, path) DO UPDATE SET
                    kind = excluded.kind,
                    local_size = excluded.local_size,
                    local_mtime = excluded.local_mtime,
                    remote_etag = excluded.remote_etag,
                    remote_file_id = excluded.remote_file_id,
                    synced_at = excluded.synced_at,
                    remote_size = excluded.remote_size,
                    remote_checksums = excluded.remote_checksums,
                    local_sha1 = excluded.local_sha1",
            )?;
            for e in entries {
                stmt.execute(params![
                    pair_id,
                    e.path,
                    kind_to_sql(e.kind),
                    e.local_size.map(to_sql_int).transpose()?,
                    e.local_mtime,
                    e.remote_etag,
                    e.remote_file_id.map(to_sql_int).transpose()?,
                    e.synced_at,
                    e.remote_size.map(to_sql_int).transpose()?,
                    e.remote_checksums,
                    e.local_sha1,
                ])
                .map_err(|err| map_missing_pair(err, pair_id))?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Removes the record for `path` and every record below it (for a folder). `""`
    /// removes all of the pair's records.
    pub fn forget(&self, pair_id: &str, path: &str) -> Result<()> {
        if path.is_empty() {
            self.conn()
                .execute("DELETE FROM sync_entries WHERE pair_id = ?1", [pair_id])?;
        } else {
            // Paths below `p` sort between "p/" and "p0" ('0' follows '/' in ASCII), which
            // avoids LIKE and its wildcard characters.
            self.conn().execute(
                "DELETE FROM sync_entries
                 WHERE pair_id = ?1 AND (path = ?2 OR (path >= ?2 || '/' AND path < ?2 || '0'))",
                params![pair_id, path],
            )?;
        }
        Ok(())
    }
}

fn kind_to_sql(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::File => "file",
        EntryKind::Folder => "folder",
    }
}

fn to_sql_int(value: u64) -> Result<i64> {
    i64::try_from(value).map_err(|_| {
        SyncError::Database(rusqlite::Error::ToSqlConversionFailure(
            format!("{value} does not fit in a SQLite integer").into(),
        ))
    })
}

fn read_entry(row: &Row<'_>) -> rusqlite::Result<SyncedEntry> {
    let kind = match row.get_ref(1)?.as_str()? {
        "folder" => EntryKind::Folder,
        _ => EntryKind::File,
    };
    let unsigned = |idx: usize| -> rusqlite::Result<Option<u64>> {
        row.get::<_, Option<i64>>(idx)?
            .map(|v| {
                u64::try_from(v).map_err(|e| {
                    rusqlite::Error::FromSqlConversionFailure(
                        idx,
                        rusqlite::types::Type::Integer,
                        Box::new(e),
                    )
                })
            })
            .transpose()
    };
    Ok(SyncedEntry {
        path: row.get(0)?,
        kind,
        local_size: unsigned(2)?,
        local_mtime: row.get(3)?,
        remote_etag: row.get(4)?,
        remote_file_id: unsigned(5)?,
        synced_at: row.get(6)?,
        remote_size: unsigned(7)?,
        remote_checksums: row.get(8)?,
        local_sha1: row.get(9)?,
    })
}

fn map_missing_pair(err: rusqlite::Error, pair_id: &str) -> SyncError {
    match &err {
        rusqlite::Error::SqliteFailure(e, _)
            if e.extended_code.get() == rusqlite::ffi::SQLITE_CONSTRAINT_FOREIGNKEY =>
        {
            SyncError::UnknownPair(pair_id.to_string())
        }
        _ => SyncError::Database(err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pair::SyncMode;

    fn db_with_pair(id: &str) -> StateDb {
        let db = StateDb::open_in_memory().unwrap();
        db.save_pair(&FolderPair::new(id, "tom@cloud", "/local", "/Remote"))
            .unwrap();
        db
    }

    fn file(path: &str, size: u64, etag: &str) -> SyncedEntry {
        SyncedEntry {
            local_size: Some(size),
            local_mtime: Some(1_700_000_000),
            remote_etag: Some(etag.into()),
            remote_file_id: Some(42),
            remote_size: Some(size),
            remote_checksums: Some(String::new()),
            local_sha1: Some("da39a3ee5e6b4b0d3255bfef95601890afd80709".into()),
            ..SyncedEntry::new(path, EntryKind::File)
        }
    }

    #[test]
    fn new_database_is_at_the_latest_schema() {
        let db = StateDb::open_in_memory().unwrap();
        assert_eq!(db.schema_version().unwrap(), SCHEMA_VERSION);
    }

    #[test]
    fn reopening_a_file_database_keeps_data_and_version() {
        let path = std::env::temp_dir().join(format!("nut-sync-state-{}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        {
            let db = StateDb::open(&path).unwrap();
            db.save_pair(&FolderPair::new("p", "a", "/l", "/r"))
                .unwrap();
            db.record("p", &file("a.txt", 1, "e1")).unwrap();
        }
        let db = StateDb::open(&path).unwrap();
        assert_eq!(db.schema_version().unwrap(), SCHEMA_VERSION);
        assert_eq!(
            db.entry("p", "a.txt")
                .unwrap()
                .unwrap()
                .remote_etag
                .as_deref(),
            Some("e1")
        );
        drop(db);
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", path.display()));
        }
    }

    #[test]
    fn upgrades_a_version_1_database_and_keeps_its_records() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(MIGRATIONS[0]).unwrap();
        conn.pragma_update(None, "user_version", 1).unwrap();
        conn.execute_batch(
            "INSERT INTO folder_pairs VALUES ('p', '{}');
             INSERT INTO sync_entries
                (pair_id, path, kind, local_size, local_mtime, remote_etag, remote_file_id, synced_at)
             VALUES ('p', 'a.txt', 'file', 3, 100, 'e1', 7, 200);",
        )
        .unwrap();
        let db = StateDb::init(conn).unwrap();
        assert_eq!(db.schema_version().unwrap(), SCHEMA_VERSION);
        let entry = db.entry("p", "a.txt").unwrap().unwrap();
        assert_eq!(
            (
                entry.local_size,
                entry.remote_etag.as_deref(),
                entry.remote_file_id
            ),
            (Some(3), Some("e1"), Some(7))
        );
        assert_eq!(
            (entry.remote_size, entry.remote_checksums, entry.local_sha1),
            (None, None, None),
            "values from before checksums were tracked are unknown"
        );
    }

    #[test]
    fn refuses_a_newer_schema() {
        let conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "user_version", SCHEMA_VERSION + 1)
            .unwrap();
        let err = StateDb::init(conn).unwrap_err();
        assert!(matches!(err, SyncError::UnsupportedSchema { .. }), "{err}");
    }

    #[test]
    fn saves_lists_updates_and_deletes_pairs() {
        let db = StateDb::open_in_memory().unwrap();
        let mut pair = FolderPair::new("b", "a", "/l", "/r");
        db.save_pair(&pair).unwrap();
        db.save_pair(&FolderPair::new("a", "a", "/l2", "/r2"))
            .unwrap();
        assert_eq!(
            db.pairs()
                .unwrap()
                .iter()
                .map(|p| p.id.as_str())
                .collect::<Vec<_>>(),
            ["a", "b"]
        );

        pair.mode = SyncMode::DownloadOnly;
        db.save_pair(&pair).unwrap();
        assert_eq!(db.pair("b").unwrap().unwrap().mode, SyncMode::DownloadOnly);
        assert_eq!(db.pairs().unwrap().len(), 2);

        db.delete_pair("b").unwrap();
        assert_eq!(db.pair("b").unwrap(), None);
        db.delete_pair("b").unwrap();
    }

    #[test]
    fn records_and_replaces_entries() {
        let db = db_with_pair("p");
        db.record("p", &file("a.txt", 5, "e1")).unwrap();
        db.record("p", &file("a.txt", 7, "e2")).unwrap();
        let entry = db.entry("p", "a.txt").unwrap().unwrap();
        assert_eq!(entry, file("a.txt", 7, "e2"), "every field round-trips");
        assert_eq!(entry.local_size, Some(7));
        assert_eq!(entry.remote_etag.as_deref(), Some("e2"));
        assert_eq!(entry.remote_file_id, Some(42));
        assert_eq!(db.entry("p", "missing").unwrap(), None);
        assert_eq!(db.entry("other", "a.txt").unwrap(), None);
    }

    #[test]
    fn entries_are_ordered_and_scoped_to_the_pair() {
        let db = db_with_pair("p");
        db.save_pair(&FolderPair::new("q", "a", "/l", "/r"))
            .unwrap();
        db.record_all(
            "p",
            &[
                file("b/c.txt", 1, "x"),
                SyncedEntry::new("b", EntryKind::Folder),
                file("a.txt", 1, "y"),
            ],
        )
        .unwrap();
        db.record("q", &file("z.txt", 1, "z")).unwrap();

        let paths: Vec<_> = db
            .entries("p")
            .unwrap()
            .into_iter()
            .map(|e| e.path)
            .collect();
        assert_eq!(paths, ["a.txt", "b", "b/c.txt"]);
        assert_eq!(db.entries("q").unwrap().len(), 1);
    }

    #[test]
    fn record_all_is_all_or_nothing_and_requires_a_saved_pair() {
        let db = db_with_pair("p");
        assert!(matches!(
            db.record("nope", &file("a.txt", 1, "e")),
            Err(SyncError::UnknownPair(id)) if id == "nope"
        ));

        let too_big = SyncedEntry {
            local_size: Some(u64::MAX),
            ..file("big", 0, "e")
        };
        assert!(
            db.record_all("p", &[file("ok.txt", 1, "e"), too_big])
                .is_err()
        );
        assert!(
            db.entries("p").unwrap().is_empty(),
            "nothing from the failed batch is kept"
        );
    }

    #[test]
    fn forget_removes_a_path_and_everything_below_it() {
        let db = db_with_pair("p");
        db.record_all(
            "p",
            &[
                SyncedEntry::new("docs", EntryKind::Folder),
                file("docs/a.txt", 1, "e"),
                file("docs/sub/b.txt", 1, "e"),
                file("docs2.txt", 1, "e"),
                file("docs-old/c.txt", 1, "e"),
                file("docs%_/d.txt", 1, "e"),
            ],
        )
        .unwrap();

        db.forget("p", "docs").unwrap();
        let paths: Vec<_> = db
            .entries("p")
            .unwrap()
            .into_iter()
            .map(|e| e.path)
            .collect();
        assert_eq!(paths, ["docs%_/d.txt", "docs-old/c.txt", "docs2.txt"]);

        db.forget("p", "").unwrap();
        assert!(db.entries("p").unwrap().is_empty());
    }

    #[test]
    fn deleting_a_pair_deletes_its_state() {
        let db = db_with_pair("p");
        db.record("p", &file("a.txt", 1, "e")).unwrap();
        db.delete_pair("p").unwrap();
        db.save_pair(&FolderPair::new("p", "a", "/l", "/r"))
            .unwrap();
        assert!(db.entries("p").unwrap().is_empty());
    }

    #[test]
    fn saving_a_pair_again_keeps_its_state() {
        let db = db_with_pair("p");
        db.record("p", &file("a.txt", 1, "e")).unwrap();
        db.save_pair(&FolderPair::new("p", "a", "/elsewhere", "/r"))
            .unwrap();
        assert_eq!(db.entries("p").unwrap().len(), 1);
    }
}

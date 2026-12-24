//! Executor tests against an in-memory server and a real temporary folder.

use super::*;
use crate::local_fs::StdFs;
use crate::pair::{ConflictPolicy, DeletePolicy};
use nextcloud_client::{
    DownloadResult, RemoteEntry, RemoteEntryKind, UploadResult, oc_checksum, sha1_hex,
};
use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::AtomicUsize;
use tokio::io::{AsyncReadExt, AsyncWrite, AsyncWriteExt};

type ClientResult<T> = nextcloud_client::Result<T>;

// --- An in-memory server ---

#[derive(Debug, Clone)]
enum Item {
    Folder,
    File {
        data: Vec<u8>,
        etag: String,
        mtime: i64,
        file_id: u64,
        /// What the uploading client sent as `OC-Checksum` (normalized), if anything.
        checksums: Option<String>,
    },
}

#[derive(Default)]
struct FakeState {
    items: BTreeMap<String, Item>,
    next: u64,
    /// Remote paths whose transfers fail.
    fail: HashSet<String>,
    in_flight: usize,
    max_in_flight: usize,
}

impl FakeState {
    fn fresh(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    /// Stores a file as another client would, without a checksum (which clears any).
    fn put(&mut self, path: &str, data: &[u8], mtime: i64) {
        self.store(path, data, mtime, None, false);
    }

    /// Stores a file. Like Nextcloud, keeps the checksum sent (or none), and with
    /// `keep_etag` keeps the old ETag, as happens when a file is overwritten within the
    /// same second.
    fn store(
        &mut self,
        path: &str,
        data: &[u8],
        mtime: i64,
        checksums: Option<String>,
        keep_etag: bool,
    ) {
        let n = self.fresh();
        let (file_id, old_etag) = match self.items.get(path) {
            Some(Item::File { file_id, etag, .. }) => (*file_id, Some(etag.clone())),
            _ => (n, None),
        };
        let etag = match old_etag {
            Some(old) if keep_etag => old,
            _ => format!("etag{n}"),
        };
        self.items.insert(
            path.to_string(),
            Item::File {
                data: data.to_vec(),
                etag,
                mtime,
                file_id,
                checksums: checksums.map(|c| normalize_checksums(&c)),
            },
        );
    }

    fn entry(&self, path: &str, item: &Item) -> RemoteEntry {
        let (kind, size, mtime, etag, file_id, checksums) = match item {
            Item::Folder => (
                RemoteEntryKind::Folder,
                0,
                Some(1),
                Some(format!("d-{path}")),
                Some(1),
                None,
            ),
            Item::File {
                data,
                etag,
                mtime,
                file_id,
                checksums,
            } => (
                RemoteEntryKind::File,
                data.len() as u64,
                Some(*mtime),
                Some(etag.clone()),
                Some(*file_id),
                checksums.clone(),
            ),
        };
        RemoteEntry {
            path: path.to_string(),
            kind,
            size,
            mtime,
            etag,
            file_id,
            permissions: None,
            checksums,
        }
    }

    fn below<'a>(&'a self, root: &'a str) -> impl Iterator<Item = (&'a String, &'a Item)> {
        let prefix = format!("{root}/");
        self.items
            .iter()
            .filter(move |(p, _)| p.starts_with(&prefix))
    }

    fn parent_exists(&self, path: &str) -> bool {
        let parent = &path[..path.rfind('/').unwrap_or(0)];
        parent.is_empty() || matches!(self.items.get(parent), Some(Item::Folder))
    }
}

#[derive(Clone, Default)]
struct FakeRemote(Arc<Mutex<FakeState>>);

impl FakeRemote {
    fn state(&self) -> std::sync::MutexGuard<'_, FakeState> {
        self.0.lock().unwrap()
    }

    fn put(&self, path: &str, data: &[u8], mtime: i64) {
        self.state().put(path, data, mtime);
    }

    /// Overwrites a file in the same second as its last write, as another client that
    /// sends no checksum: Nextcloud keeps the ETag.
    fn overwrite_keeping_etag(&self, path: &str, data: &[u8], mtime: i64) {
        self.state().store(path, data, mtime, None, true);
    }

    /// Stores a file with the checksums another client sent.
    fn put_with_checksums(&self, path: &str, data: &[u8], mtime: i64, checksums: &str) {
        self.state()
            .store(path, data, mtime, Some(checksums.to_string()), false);
    }

    fn checksums(&self, path: &str) -> Option<String> {
        match self.state().items.get(path) {
            Some(Item::File { checksums, .. }) => checksums.clone(),
            _ => None,
        }
    }

    fn mkdir(&self, path: &str) {
        self.state().items.insert(path.to_string(), Item::Folder);
    }

    fn read(&self, path: &str) -> Option<Vec<u8>> {
        match self.state().items.get(path) {
            Some(Item::File { data, .. }) => Some(data.clone()),
            _ => None,
        }
    }

    fn mtime(&self, path: &str) -> Option<i64> {
        match self.state().items.get(path) {
            Some(Item::File { mtime, .. }) => Some(*mtime),
            _ => None,
        }
    }

    /// Paths below `/Remote`, relative, folders with a trailing slash.
    fn names(&self) -> Vec<String> {
        let state = self.state();
        state
            .below("/Remote")
            .map(|(p, item)| {
                let rel = p.strip_prefix("/Remote/").unwrap().to_string();
                if matches!(item, Item::Folder) {
                    rel + "/"
                } else {
                    rel
                }
            })
            .collect()
    }

    fn fail(&self, path: &str) {
        self.state().fail.insert(path.to_string());
    }

    async fn busy(&self, path: &str) -> ClientResult<()> {
        {
            let mut s = self.state();
            if s.fail.contains(path) {
                return Err(NextcloudError::ServerError {
                    status: 500,
                    message: "injected failure".into(),
                });
            }
            s.in_flight += 1;
            s.max_in_flight = s.max_in_flight.max(s.in_flight);
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        self.state().in_flight -= 1;
        Ok(())
    }
}

fn not_found(path: &str) -> NextcloudError {
    NextcloudError::NotFound {
        path: path.to_string(),
    }
}

impl Remote for FakeRemote {
    async fn list_tree(&self, root: &str) -> ClientResult<Vec<RemoteEntry>> {
        let s = self.state();
        if !matches!(s.items.get(root), Some(Item::Folder)) {
            return Err(not_found(root));
        }
        Ok(s.below(root).map(|(p, i)| s.entry(p, i)).collect())
    }

    async fn stat(&self, path: &str) -> ClientResult<Option<RemoteEntry>> {
        let s = self.state();
        Ok(s.items.get(path).map(|i| s.entry(path, i)))
    }

    async fn create_folder(&self, path: &str) -> ClientResult<()> {
        let mut s = self.state();
        match s.items.get(path) {
            Some(Item::Folder) => Ok(()),
            Some(_) => Err(NextcloudError::Other("a file is in the way".into())),
            None if s.parent_exists(path) => {
                s.items.insert(path.to_string(), Item::Folder);
                Ok(())
            }
            None => Err(NextcloudError::Other(format!("409: no parent for {path}"))),
        }
    }

    async fn create_folder_all(&self, path: &str) -> ClientResult<()> {
        let mut current = String::new();
        for segment in path.split('/').filter(|s| !s.is_empty()) {
            current = format!("{current}/{segment}");
            self.create_folder(&current).await?;
        }
        Ok(())
    }

    async fn upload(
        &self,
        path: &str,
        mut body: UploadBody,
        size: u64,
        params: UploadParams,
    ) -> ClientResult<UploadResult> {
        self.busy(path).await?;
        let mut data = Vec::new();
        body.read_to_end(&mut data).await?;
        assert_eq!(data.len() as u64, size, "body length for {path}");
        let mut s = self.state();
        if !s.parent_exists(path) {
            return Err(NextcloudError::Other(format!("409: no parent for {path}")));
        }
        let current = match s.items.get(path) {
            Some(Item::File { etag, .. }) => Some(etag.clone()),
            Some(Item::Folder) => return Err(NextcloudError::Other("folder in the way".into())),
            None => None,
        };
        let ok = match &params.precondition {
            UploadPrecondition::None => true,
            UploadPrecondition::IfMatch(e) => current.as_ref() == Some(e),
            UploadPrecondition::IfAbsent => current.is_none(),
        };
        if !ok {
            return Err(NextcloudError::PreconditionFailed {
                path: path.to_string(),
            });
        }
        // The real client sends the SHA1 of the bytes as `OC-Checksum`.
        let checksum = oc_checksum(&sha1_hex(&data));
        s.store(
            path,
            &data,
            params.mtime.unwrap_or(999),
            Some(checksum.clone()),
            false,
        );
        let Some(Item::File { etag, file_id, .. }) = s.items.get(path) else {
            unreachable!()
        };
        Ok(UploadResult {
            remote_path: path.to_string(),
            bytes_uploaded: size,
            share_url: None,
            direct_download_url: None,
            etag: Some(etag.clone()),
            file_id: Some(*file_id),
            checksum: Some(checksum),
        })
    }

    async fn download_to_writer(
        &self,
        path: &str,
        writer: &mut (dyn AsyncWrite + Send + Unpin),
        _callback: Option<ProgressCallback>,
    ) -> ClientResult<DownloadResult> {
        self.busy(path).await?;
        let (data, etag, mtime, checksums) = match self.state().items.get(path) {
            Some(Item::File {
                data,
                etag,
                mtime,
                checksums,
                ..
            }) => (data.clone(), etag.clone(), *mtime, checksums.clone()),
            _ => return Err(not_found(path)),
        };
        writer.write_all(&data).await?;
        Ok(DownloadResult {
            size: data.len() as u64,
            resumed_from: 0,
            etag: Some(etag),
            mtime: Some(mtime),
            sha1: Some(sha1_hex(&data)),
            checksums,
        })
    }

    async fn download_file(
        &self,
        path: &str,
        local: &Path,
        options: &DownloadOptions,
    ) -> ClientResult<DownloadResult> {
        let mut data = Vec::new();
        let result = self.download_to_writer(path, &mut data, None).await?;
        if let Some(cb) = &options.callback {
            cb(ProgressEvent::Progress {
                bytes_transferred: data.len() as u64,
                total_bytes: Some(data.len() as u64),
            });
        }
        std::fs::write(local, &data)?;
        let file = std::fs::File::options().write(true).open(local)?;
        file.set_modified(crate::local_fs::from_unix_seconds(result.mtime.unwrap()))?;
        Ok(result)
    }

    async fn delete(&self, path: &str) -> ClientResult<()> {
        let mut s = self.state();
        let prefix = format!("{path}/");
        s.items.retain(|p, _| p != path && !p.starts_with(&prefix));
        Ok(())
    }

    async fn move_item(&self, from: &str, to: &str, overwrite: bool) -> ClientResult<()> {
        let mut s = self.state();
        if !s.items.contains_key(from) {
            return Err(not_found(from));
        }
        if s.items.contains_key(to) && !overwrite {
            return Err(NextcloudError::AlreadyExists {
                path: to.to_string(),
            });
        }
        let prefix = format!("{from}/");
        let moved: Vec<(String, Item)> = s
            .items
            .iter()
            .filter(|(p, _)| *p == from || p.starts_with(&prefix))
            .map(|(p, i)| (format!("{to}{}", &p[from.len()..]), i.clone()))
            .collect();
        s.items.retain(|p, _| p != from && !p.starts_with(&prefix));
        s.items.extend(moved);
        Ok(())
    }
}

// --- Test environment ---

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "nut-exec-test-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Env {
    dir: TempDir,
    local: Arc<dyn LocalFs>,
    remote: FakeRemote,
    db: StateDb,
    pair: FolderPair,
}

impl Env {
    fn new(mode: SyncMode) -> Self {
        let dir = TempDir::new();
        let root = dir.0.join("local");
        std::fs::create_dir_all(&root).unwrap();
        let remote = FakeRemote::default();
        remote.mkdir("/Remote");
        let mut pair = FolderPair::new("p", "acct", root.to_string_lossy(), "/Remote");
        pair.mode = mode;
        let db = StateDb::open_in_memory().unwrap();
        db.save_pair(&pair).unwrap();
        Self {
            local: Arc::new(StdFs::new(&root)),
            dir,
            remote,
            db,
            pair,
        }
    }

    fn with_policy(mut self, policy: ConflictPolicy) -> Self {
        self.pair.conflict_policy = policy;
        self.db.save_pair(&self.pair).unwrap();
        self
    }

    fn root(&self) -> PathBuf {
        self.dir.0.join("local")
    }

    fn write(&self, path: &str, data: &[u8], mtime: i64) {
        if let Some(parent) = Path::new(path).parent() {
            std::fs::create_dir_all(self.root().join(parent)).unwrap();
        }
        self.local.write(path, &mut &data[..], Some(mtime)).unwrap();
    }

    fn read(&self, path: &str) -> Option<Vec<u8>> {
        std::fs::read(self.root().join(path)).ok()
    }

    /// Local paths, relative, folders with a trailing slash.
    fn names(&self) -> Vec<String> {
        fn walk(fs: &dyn LocalFs, dir: &str, out: &mut Vec<String>) {
            for e in fs.list(dir).unwrap() {
                if e.is_folder() {
                    out.push(format!("{}/", e.path));
                    walk(fs, &e.path, out);
                } else {
                    out.push(e.path);
                }
            }
        }
        let mut out = Vec::new();
        walk(self.local.as_ref(), "", &mut out);
        out.sort();
        out
    }

    async fn sync_with(&self, options: &SyncOptions) -> RunSummary {
        sync_pair(
            &self.remote,
            self.local.clone(),
            &self.db,
            &self.pair,
            options,
        )
        .await
        .unwrap()
    }

    async fn sync(&self) -> RunSummary {
        self.sync_with(&SyncOptions::default()).await
    }

    /// Syncs and asserts the run completed, then that a second run has nothing to do.
    async fn sync_clean(&self) -> RunSummary {
        let summary = self.sync().await;
        assert!(summary.is_complete(), "{}", summary.report());
        let again = self.sync().await;
        assert!(
            again.plan.is_empty(),
            "second run should be a no-op: {:?}",
            again.plan
        );
        summary
    }
}

fn is_conflict_copy(name: &str, stem: &str, ext: &str) -> bool {
    name.starts_with(&format!("{stem} (conflict ")) && name.ends_with(&format!("){ext}"))
}

// --- Tests ---

#[test]
fn sync_pair_future_is_send() {
    fn assert_send<T: Send>(_: &T) {}
    let env = Env::new(SyncMode::TwoWay);
    let options = SyncOptions::default();
    let future = sync_pair(&env.remote, env.local.clone(), &env.db, &env.pair, &options);
    assert_send(&future);
}

#[tokio::test]
async fn first_two_way_sync_merges_both_sides() {
    let env = Env::new(SyncMode::TwoWay);
    env.write("local.txt", b"from phone", 1_000);
    env.write("Photos/2026/img.jpg", b"jpeg", 1_100);
    env.write(".DS_Store", b"junk", 1_000);
    env.remote.mkdir("/Remote/Docs");
    env.remote
        .put("/Remote/Docs/remote.txt", b"from server", 2_000);

    let summary = env.sync_clean().await;
    assert_eq!((summary.uploaded, summary.downloaded), (2, 1));
    assert_eq!(summary.folders_created, 3); // Photos, Photos/2026 remotely; Docs locally
    assert_eq!(summary.upload_bytes, 14);

    assert_eq!(env.read("Docs/remote.txt").unwrap(), b"from server");
    assert_eq!(
        env.remote.read("/Remote/Photos/2026/img.jpg").unwrap(),
        b"jpeg"
    );
    assert_eq!(
        env.remote.mtime("/Remote/local.txt"),
        Some(1_000),
        "upload keeps the mtime"
    );
    let mtime = env.local.stat("Docs/remote.txt").unwrap().unwrap().mtime;
    assert_eq!(mtime, Some(2_000), "download keeps the mtime");
    assert!(
        !env.remote.names().contains(&".DS_Store".to_string()),
        "default filters apply"
    );
}

#[tokio::test]
async fn changes_and_deletions_propagate_both_ways() {
    let env = Env::new(SyncMode::TwoWay);
    env.write("edit-here.txt", b"v1", 1_000);
    env.write("edit-there.txt", b"v1", 1_000);
    env.write("delete-here.txt", b"x", 1_000);
    env.write("delete-there.txt", b"x", 1_000);
    env.write("Old/a.txt", b"a", 1_000);
    env.write("Old/Sub/b.txt", b"b", 1_000);
    env.sync_clean().await;

    env.write("edit-here.txt", b"v2 local", 1_500);
    env.remote
        .put("/Remote/edit-there.txt", b"v2 remote", 1_600);
    std::fs::remove_file(env.root().join("delete-here.txt")).unwrap();
    env.remote.delete("/Remote/delete-there.txt").await.unwrap();
    std::fs::remove_dir_all(env.root().join("Old")).unwrap();

    let summary = env.sync_clean().await;
    assert_eq!((summary.uploaded, summary.downloaded), (1, 1));
    assert_eq!((summary.deleted_local, summary.deleted_remote), (1, 5));
    assert_eq!(
        env.remote.read("/Remote/edit-here.txt").unwrap(),
        b"v2 local"
    );
    assert_eq!(env.read("edit-there.txt").unwrap(), b"v2 remote");
    assert_eq!(env.names(), ["edit-here.txt", "edit-there.txt"]);
    assert_eq!(env.remote.names(), ["edit-here.txt", "edit-there.txt"]);
}

#[tokio::test]
async fn keep_both_saves_the_local_version_as_a_conflict_copy() {
    let env = Env::new(SyncMode::TwoWay);
    env.write("notes.txt", b"base", 1_000);
    env.sync_clean().await;
    env.write("notes.txt", b"local edit", 1_100);
    env.remote.put("/Remote/notes.txt", b"remote edit", 1_200);

    let summary = env.sync().await;
    let [report] = &summary.conflicts[..] else {
        panic!("{:?}", summary.conflicts)
    };
    assert_eq!(
        (report.kind, report.resolution),
        (ConflictKind::BothModified, Resolution::KeepBoth)
    );
    assert_eq!(report.outcome, ActionOutcome::Done);
    let copy = report.conflict_copy.clone().unwrap();
    assert!(is_conflict_copy(&copy, "notes", ".txt"), "{copy}");
    assert_eq!(env.read("notes.txt").unwrap(), b"remote edit");
    assert_eq!(env.read(&copy).unwrap(), b"local edit");

    // The conflict copy is a new local file: the next run uploads it, then all is quiet.
    let next = env.sync_clean().await;
    assert_eq!(next.uploaded, 1);
    assert_eq!(
        env.remote.read(&format!("/Remote/{copy}")).unwrap(),
        b"local edit"
    );
}

#[tokio::test]
async fn keep_both_in_upload_only_mode_saves_the_remote_version_as_a_copy() {
    let env = Env::new(SyncMode::UploadOnly);
    env.write("a.txt", b"local", 1_000);
    env.remote.put("/Remote/a.txt", b"remote!", 2_000);

    let summary = env.sync().await;
    let copy = summary.conflicts[0].conflict_copy.clone().unwrap();
    assert!(is_conflict_copy(&copy, "a", ".txt"), "{copy}");
    assert_eq!(env.remote.read("/Remote/a.txt").unwrap(), b"local");
    assert_eq!(
        env.remote.read(&format!("/Remote/{copy}")).unwrap(),
        b"remote!"
    );
    assert_eq!(env.names(), ["a.txt"], "nothing new locally");
    assert!(env.sync().await.plan.is_empty());
}

/// (policy, local mtime, remote mtime, expected local content, expected remote content)
type PolicyCase = (ConflictPolicy, i64, i64, &'static [u8], &'static [u8]);

#[tokio::test]
async fn conflict_policies_pick_the_winner() {
    // (policy, local mtime, remote mtime, expected local, expected remote)
    let cases: [PolicyCase; 5] = [
        (
            ConflictPolicy::PreferLocal,
            1_100,
            1_200,
            b"local!",
            b"local!",
        ),
        (
            ConflictPolicy::PreferRemote,
            1_200,
            1_100,
            b"remote",
            b"remote",
        ),
        (
            ConflictPolicy::NewestWins,
            1_300,
            1_200,
            b"local!",
            b"local!",
        ),
        (
            ConflictPolicy::NewestWins,
            1_200,
            1_300,
            b"remote",
            b"remote",
        ),
        (ConflictPolicy::Defer, 1_100, 1_200, b"local!", b"remote"),
    ];
    for (policy, local_mtime, remote_mtime, want_local, want_remote) in cases {
        let env = Env::new(SyncMode::TwoWay).with_policy(policy);
        env.write("f.txt", b"base", 1_000);
        env.sync_clean().await;
        env.write("f.txt", b"local!", local_mtime);
        env.remote.put("/Remote/f.txt", b"remote", remote_mtime);

        let summary = env.sync().await;
        assert_eq!(env.read("f.txt").unwrap(), want_local, "{policy:?}");
        assert_eq!(
            env.remote.read("/Remote/f.txt").unwrap(),
            want_remote,
            "{policy:?}"
        );
        assert_eq!(env.names(), ["f.txt"], "{policy:?}: no conflict copies");
        if policy == ConflictPolicy::Defer {
            assert_eq!(summary.conflicts[0].outcome, ActionOutcome::Deferred);
            assert!(!summary.is_complete());
            // Still reported on the next run, until the user resolves it.
            assert_eq!(env.sync().await.conflicts.len(), 1);
        } else {
            assert!(summary.is_complete(), "{policy:?}: {}", summary.report());
            assert!(env.sync().await.plan.is_empty(), "{policy:?}");
        }
    }
}

#[tokio::test]
async fn modify_delete_conflicts_keep_the_changed_version() {
    let env = Env::new(SyncMode::TwoWay);
    env.write("changed-here.txt", b"v1", 1_000);
    env.write("changed-there.txt", b"v1", 1_000);
    env.sync_clean().await;
    env.write("changed-here.txt", b"local v2", 1_100);
    env.remote.delete("/Remote/changed-here.txt").await.unwrap();
    env.remote
        .put("/Remote/changed-there.txt", b"remote v2", 1_100);
    std::fs::remove_file(env.root().join("changed-there.txt")).unwrap();

    let summary = env.sync_clean().await;
    // The conflicts run in parallel, so they can finish in either order.
    let mut kinds: Vec<_> = summary.conflicts.iter().map(|c| c.kind).collect();
    kinds.sort_by_key(|k| format!("{k:?}"));
    assert_eq!(
        kinds,
        [
            ConflictKind::LocalDeletedRemoteModified,
            ConflictKind::LocalModifiedRemoteDeleted
        ]
    );
    assert_eq!(
        env.remote.read("/Remote/changed-here.txt").unwrap(),
        b"local v2"
    );
    assert_eq!(env.read("changed-there.txt").unwrap(), b"remote v2");
}

#[tokio::test]
async fn file_versus_folder_renames_the_file() {
    let env = Env::new(SyncMode::TwoWay);
    env.write("thing", b"a file", 1_000);
    env.remote.mkdir("/Remote/thing");
    env.remote
        .put("/Remote/thing/inside.txt", b"in folder", 1_000);

    let summary = env.sync().await;
    let copy = summary.conflicts[0].conflict_copy.clone().unwrap();
    assert!(is_conflict_copy(&copy, "thing", ""), "{copy}");
    // The next run brings both over.
    env.sync_clean().await;
    assert_eq!(env.read("thing/inside.txt").unwrap(), b"in folder");
    assert_eq!(
        env.remote.read(&format!("/Remote/{copy}")).unwrap(),
        b"a file"
    );
}

#[tokio::test]
async fn remote_change_after_the_scan_is_not_overwritten() {
    let env = Env::new(SyncMode::TwoWay);
    env.write("f.txt", b"v1", 1_000);
    env.sync_clean().await;
    env.write("f.txt", b"local v2", 1_100);

    // Someone edits the file on the server between the scan and the upload.
    let remote = env.remote.clone();
    let options = SyncOptions {
        events: Some(Arc::new(move |event| {
            if let SyncEvent::ActionStarted {
                action: Action::Upload { .. },
            } = event
            {
                remote.put("/Remote/f.txt", b"sneaky remote edit", 1_200);
            }
        })),
        ..Default::default()
    };
    let summary = env.sync_with(&options).await;
    assert_eq!(summary.uploaded, 0);
    assert_eq!(summary.skipped[0].path, "f.txt");
    assert_eq!(
        env.remote.read("/Remote/f.txt").unwrap(),
        b"sneaky remote edit"
    );

    // The next run sees both edits and treats them as a conflict.
    let next = env.sync().await;
    assert_eq!(next.conflicts[0].kind, ConflictKind::BothModified);
    assert_eq!(env.read("f.txt").unwrap(), b"sneaky remote edit");
    let copy = next.conflicts[0].conflict_copy.clone().unwrap();
    assert_eq!(env.read(&copy).unwrap(), b"local v2");
}

#[tokio::test]
async fn local_change_after_the_scan_is_not_overwritten() {
    let env = Env::new(SyncMode::TwoWay);
    env.write("f.txt", b"v1", 1_000);
    env.sync_clean().await;
    env.remote.put("/Remote/f.txt", b"remote v2", 1_100);

    let root = env.root();
    let options = SyncOptions {
        events: Some(Arc::new(move |event| {
            if let SyncEvent::ActionStarted {
                action: Action::Download { .. },
            } = event
            {
                std::fs::write(root.join("f.txt"), b"typed just now").unwrap();
            }
        })),
        ..Default::default()
    };
    let summary = env.sync_with(&options).await;
    assert_eq!(summary.downloaded, 0);
    assert_eq!(summary.skipped.len(), 1);
    assert_eq!(env.read("f.txt").unwrap(), b"typed just now");
}

#[tokio::test]
async fn one_failing_file_does_not_stop_the_run() {
    let env = Env::new(SyncMode::TwoWay);
    for name in ["a.txt", "b.txt", "c.txt"] {
        env.write(name, name.as_bytes(), 1_000);
    }
    env.remote.fail("/Remote/b.txt");

    let summary = env.sync().await;
    assert_eq!(summary.uploaded, 2);
    assert_eq!(summary.errors.len(), 1);
    assert_eq!(summary.errors[0].path, "b.txt");
    assert!(summary.errors[0].message.contains("injected failure"));
    assert!(
        env.db.entry("p", "b.txt").unwrap().is_none(),
        "a failed path is not recorded"
    );

    // Once the server recovers, the next run retries just that file.
    env.remote.state().fail.clear();
    let retry = env.sync_clean().await;
    assert_eq!(retry.uploaded, 1);
}

#[tokio::test]
async fn dry_run_changes_nothing() {
    let env = Env::new(SyncMode::TwoWay);
    env.write("a.txt", b"a", 1_000);
    env.remote.put("/Remote/b.txt", b"b", 1_000);
    let summary = env
        .sync_with(&SyncOptions {
            dry_run: true,
            ..Default::default()
        })
        .await;
    assert_eq!(summary.plan.actions.len(), 2);
    assert_eq!((summary.uploaded, summary.downloaded), (0, 0));
    assert_eq!(env.names(), ["a.txt"]);
    assert_eq!(env.remote.names(), ["b.txt"]);
    assert!(env.db.entries("p").unwrap().is_empty());
    assert!(summary.report().contains("> upload        a.txt"));
}

#[tokio::test]
async fn cancelling_stops_new_actions_and_the_next_run_finishes() {
    let env = Env::new(SyncMode::TwoWay);
    for i in 0..10 {
        env.write(&format!("f{i}.txt"), b"data", 1_000);
    }
    let cancel = CancelFlag::new();
    let flag = cancel.clone();
    let options = SyncOptions {
        concurrency: 1,
        cancel,
        events: Some(Arc::new(move |event| {
            if matches!(event, SyncEvent::ActionFinished { .. }) {
                flag.cancel();
            }
        })),
        ..Default::default()
    };
    let summary = env.sync_with(&options).await;
    assert!(summary.cancelled);
    assert_eq!(summary.uploaded, 1);
    assert_eq!(summary.not_started, 9);

    let rest = env.sync_clean().await;
    assert_eq!(rest.uploaded, 9);
}

#[tokio::test]
async fn transfers_run_concurrently_up_to_the_limit() {
    let env = Env::new(SyncMode::TwoWay);
    for i in 0..12 {
        env.write(&format!("f{i}.txt"), b"data", 1_000);
    }
    let summary = env
        .sync_with(&SyncOptions {
            concurrency: 3,
            ..Default::default()
        })
        .await;
    assert_eq!(summary.uploaded, 12);
    assert_eq!(env.remote.state().max_in_flight, 3);
}

#[tokio::test]
async fn missing_roots_are_errors_once_the_pair_has_state() {
    let env = Env::new(SyncMode::TwoWay);
    env.write("a.txt", b"a", 1_000);
    env.sync_clean().await;

    // The server folder vanishes (renamed, or a different account): do not delete locally.
    env.remote.delete("/Remote").await.unwrap();
    let err = sync_pair(
        &env.remote,
        env.local.clone(),
        &env.db,
        &env.pair,
        &SyncOptions::default(),
    )
    .await;
    assert!(
        matches!(err, Err(SyncError::RootMissing { side: "remote", .. })),
        "{err:?}"
    );
    assert_eq!(env.names(), ["a.txt"]);

    // Same for the local folder (an unmounted SD card, say).
    env.remote.mkdir("/Remote");
    std::fs::remove_dir_all(env.root()).unwrap();
    let err = sync_pair(
        &env.remote,
        env.local.clone(),
        &env.db,
        &env.pair,
        &SyncOptions::default(),
    )
    .await;
    assert!(
        matches!(err, Err(SyncError::RootMissing { side: "local", .. })),
        "{err:?}"
    );
}

#[tokio::test]
async fn new_pairs_create_their_missing_root() {
    let up = Env::new(SyncMode::UploadOnly);
    up.remote.delete("/Remote").await.unwrap();
    up.write("a.txt", b"a", 1_000);
    up.sync_clean().await;
    assert_eq!(up.remote.names(), ["a.txt"]);

    let down = Env::new(SyncMode::DownloadOnly);
    std::fs::remove_dir_all(down.root()).unwrap();
    down.remote.put("/Remote/b.txt", b"b", 1_000);
    down.sync_clean().await;
    assert_eq!(down.names(), ["b.txt"]);

    // A download-only pair cannot invent a missing server folder.
    let missing = Env::new(SyncMode::DownloadOnly);
    missing.remote.delete("/Remote").await.unwrap();
    let err = sync_pair(
        &missing.remote,
        missing.local.clone(),
        &missing.db,
        &missing.pair,
        &SyncOptions::default(),
    )
    .await;
    assert!(
        matches!(err, Err(SyncError::RootMissing { side: "remote", .. })),
        "{err:?}"
    );
}

#[tokio::test]
async fn remote_folder_with_new_content_is_not_deleted() {
    let env = Env::new(SyncMode::TwoWay);
    env.write("Dir/a.txt", b"a", 1_000);
    env.sync_clean().await;
    std::fs::remove_dir_all(env.root().join("Dir")).unwrap();

    // While the deletions run, someone adds a file to the folder on the server.
    let remote = env.remote.clone();
    let options = SyncOptions {
        events: Some(Arc::new(move |event| {
            if let SyncEvent::ActionStarted {
                action: Action::DeleteRemote { path, .. },
            } = event
                && path == "Dir/a.txt"
            {
                remote.put("/Remote/Dir/new.txt", b"new", 1_000);
            }
        })),
        ..Default::default()
    };
    let summary = env.sync_with(&options).await;
    assert_eq!(summary.deleted_remote, 1);
    assert_eq!(summary.skipped[0].path, "Dir");
    assert_eq!(env.remote.names(), ["Dir/", "Dir/new.txt"]);
}

/// A local file system without native paths, like Android content URIs.
struct NoNativePaths(StdFs);

impl LocalFs for NoNativePaths {
    fn list(&self, dir: &str) -> io::Result<Vec<LocalEntry>> {
        self.0.list(dir)
    }
    fn stat(&self, path: &str) -> io::Result<Option<LocalEntry>> {
        self.0.stat(path)
    }
    fn open_read(&self, path: &str) -> io::Result<Box<dyn Read + Send>> {
        self.0.open_read(path)
    }
    fn write(&self, path: &str, content: &mut dyn Read, mtime: Option<i64>) -> io::Result<u64> {
        self.0.write(path, content, mtime)
    }
    fn delete(&self, path: &str) -> io::Result<()> {
        self.0.delete(path)
    }
    fn mkdir(&self, path: &str) -> io::Result<()> {
        self.0.mkdir(path)
    }
    fn set_mtime(&self, path: &str, mtime: i64) -> io::Result<()> {
        self.0.set_mtime(path, mtime)
    }
    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        self.0.rename(from, to)
    }
}

#[tokio::test]
async fn downloads_are_staged_when_there_are_no_native_paths() {
    let mut env = Env::new(SyncMode::TwoWay);
    env.local = Arc::new(NoNativePaths(StdFs::new(env.root())));
    env.remote
        .put("/Remote/big.bin", &vec![9u8; 300_000], 1_000);
    env.write("up.bin", &vec![7u8; 200_000], 1_000);
    let staging = env.dir.0.join("cache");

    let options = SyncOptions {
        staging_dir: Some(staging.clone()),
        ..Default::default()
    };
    let summary = env.sync_with(&options).await;
    assert!(summary.is_complete(), "{}", summary.report());
    assert_eq!(env.read("big.bin").unwrap(), vec![9u8; 300_000]);
    assert_eq!(
        env.remote.read("/Remote/up.bin").unwrap(),
        vec![7u8; 200_000]
    );
    let left: Vec<_> = std::fs::read_dir(staging.join("nut-sync-staging"))
        .unwrap()
        .collect();
    assert!(left.is_empty(), "staging files are removed");
    assert!(env.sync_with(&options).await.plan.is_empty());
}

#[tokio::test]
async fn events_describe_the_run() {
    let env = Env::new(SyncMode::TwoWay);
    env.remote.put("/Remote/a.txt", b"hello", 1_000);
    let log = Arc::new(Mutex::new(Vec::new()));
    let sink = log.clone();
    let options = SyncOptions {
        events: Some(Arc::new(move |e| sink.lock().unwrap().push(e))),
        ..Default::default()
    };
    env.sync_with(&options).await;
    let log = log.lock().unwrap();
    assert!(matches!(log.first(), Some(SyncEvent::Planned { counts }) if counts.downloads == 1));
    assert!(
        log.iter()
            .any(|e| matches!(e, SyncEvent::Transfer { path, bytes: 5, .. } if path == "a.txt"))
    );
    assert!(log.iter().any(|e| matches!(
        e,
        SyncEvent::ActionFinished {
            outcome: ActionOutcome::Done,
            ..
        }
    )));
    assert_eq!(
        log.last(),
        Some(&SyncEvent::Finished {
            cancelled: false,
            errors: 0,
            conflicts: 0
        })
    );
}

#[tokio::test]
async fn an_unsaved_pair_is_refused() {
    let env = Env::new(SyncMode::TwoWay);
    let other = FolderPair::new("unsaved", "acct", "/x", "/y");
    let err = sync_pair(
        &env.remote,
        env.local.clone(),
        &env.db,
        &other,
        &SyncOptions::default(),
    )
    .await;
    assert!(matches!(err, Err(SyncError::UnknownPair(_))), "{err:?}");
}

#[test]
fn conflict_copy_names() {
    // 2026-12-20 15:30:45 UTC
    let t = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_797_780_645);
    assert_eq!(
        conflict_copy_name("a/notes.txt", t, 1),
        "a/notes (conflict 2026-12-20 153045).txt"
    );
    assert_eq!(
        conflict_copy_name("archive.tar.gz", t, 1),
        "archive.tar (conflict 2026-12-20 153045).gz"
    );
    assert_eq!(
        conflict_copy_name(".bashrc", t, 1),
        ".bashrc (conflict 2026-12-20 153045)"
    );
    assert_eq!(
        conflict_copy_name("README", t, 2),
        "README (conflict 2026-12-20 153045 2)"
    );
    let leap = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(951_782_400); // 2000-02-29
    assert_eq!(
        conflict_copy_name("x", leap, 1),
        "x (conflict 2000-02-29 000000)"
    );
}

#[tokio::test]
async fn delete_policy_never_restores_deleted_files() {
    let mut env = Env::new(SyncMode::TwoWay);
    env.pair.delete_policy = DeletePolicy::Never;
    env.db.save_pair(&env.pair).unwrap();
    env.write("keep.txt", b"precious", 1_000);
    env.remote.put("/Remote/also.txt", b"also", 1_000);
    env.sync_clean().await;

    std::fs::remove_file(env.root().join("keep.txt")).unwrap();
    env.remote.delete("/Remote/also.txt").await.unwrap();
    let summary = env.sync_clean().await;
    assert_eq!((summary.deleted_local, summary.deleted_remote), (0, 0));
    assert_eq!(env.read("keep.txt").unwrap(), b"precious");
    assert_eq!(env.remote.read("/Remote/also.txt").unwrap(), b"also");
}

// --- Checksums (NUT-052) ---

fn sha1_record(data: &[u8]) -> String {
    format!("SHA1:{}", sha1_hex(data))
}

#[tokio::test]
async fn uploads_record_the_checksum_sent_and_the_local_hash() {
    let env = Env::new(SyncMode::TwoWay);
    env.write("a.txt", b"hello", 1_000);
    env.sync_clean().await;
    assert_eq!(
        env.remote.checksums("/Remote/a.txt"),
        Some(sha1_record(b"hello"))
    );
    let entry = env.db.entry("p", "a.txt").unwrap().unwrap();
    assert_eq!(entry.remote_size, Some(5));
    assert_eq!(entry.remote_checksums, Some(sha1_record(b"hello")));
    assert_eq!(entry.local_sha1, Some(sha1_hex(b"hello")));
}

#[tokio::test]
async fn a_server_edit_that_keeps_the_etag_is_still_downloaded() {
    let env = Env::new(SyncMode::TwoWay);
    env.write("size.txt", b"v1", 1_000);
    env.write("same-size.txt", b"v1", 1_000);
    env.sync_clean().await;

    // Another client overwrites both in the same second as our upload, without a
    // checksum: Nextcloud keeps the ETags. One edit changes the size, the other does not;
    // both clear our checksum.
    env.remote
        .overwrite_keeping_etag("/Remote/size.txt", b"longer v2", 1_000);
    env.remote
        .overwrite_keeping_etag("/Remote/same-size.txt", b"v2", 1_000);

    let run = env.sync_clean().await;
    assert_eq!((run.downloaded, run.uploaded), (2, 0), "{}", run.report());
    assert_eq!(env.read("size.txt").unwrap(), b"longer v2");
    assert_eq!(env.read("same-size.txt").unwrap(), b"v2");
}

#[tokio::test]
async fn a_downloaded_file_without_a_checksum_stays_in_sync() {
    let env = Env::new(SyncMode::TwoWay);
    env.remote
        .put("/Remote/web.txt", b"uploaded on the web", 1_000);
    let run = env.sync_clean().await;
    assert_eq!(run.downloaded, 1);
    let entry = env.db.entry("p", "web.txt").unwrap().unwrap();
    assert_eq!(
        entry.remote_checksums.as_deref(),
        Some(""),
        "server had none"
    );
    assert_eq!(
        entry.local_sha1,
        Some(sha1_hex(b"uploaded on the web")),
        "hashed while downloading"
    );
    assert_eq!(
        env.remote.checksums("/Remote/web.txt"),
        None,
        "never re-uploaded"
    );
}

#[tokio::test]
async fn checksums_from_other_clients_are_compared_only_with_themselves() {
    let env = Env::new(SyncMode::TwoWay);
    // A wrong SHA1 and another algorithm: neither matches the content, which is fine as
    // long as they do not change.
    env.remote.put_with_checksums(
        "/Remote/wrong.txt",
        b"content",
        1_000,
        &format!("SHA1:{}", "0".repeat(40)),
    );
    env.remote
        .put_with_checksums("/Remote/md5.txt", b"content", 1_000, "md5:ABC");
    let run = env.sync_clean().await;
    assert_eq!((run.downloaded, run.uploaded), (2, 0));
    let entry = env.db.entry("p", "md5.txt").unwrap().unwrap();
    assert_eq!(entry.remote_checksums.as_deref(), Some("MD5:abc"));
}

#[tokio::test]
async fn same_size_edits_on_both_sides_are_settled_by_the_hash() {
    let env = Env::new(SyncMode::TwoWay);
    env.write("same.txt", b"v1", 1_000);
    env.write("different.txt", b"v1", 1_000);
    env.write("unknown.txt", b"v1", 1_000);
    env.sync_clean().await;

    // Both sides end up with the same content, and the other client sent its SHA1.
    env.write("same.txt", b"v2", 1_100);
    env.remote
        .put_with_checksums("/Remote/same.txt", b"v2", 1_100, &sha1_record(b"v2"));
    // Same size and mtime, different content, server SHA1 says so.
    env.write("different.txt", b"L2", 1_100);
    env.remote
        .put_with_checksums("/Remote/different.txt", b"R2", 1_100, &sha1_record(b"R2"));
    // Same size and mtime, but the server has no checksum to compare with.
    env.write("unknown.txt", b"L2", 1_100);
    env.remote.put("/Remote/unknown.txt", b"R2", 1_100);

    let run = env.sync().await;
    assert!(run.is_complete(), "{}", run.report());
    let mut conflicts: Vec<_> = run.conflicts.iter().map(|c| c.path.as_str()).collect();
    conflicts.sort();
    assert_eq!(conflicts, ["different.txt", "unknown.txt"]);
    assert_eq!(
        run.state_updates, 1,
        "same.txt only needs its state recorded"
    );
    let entry = env.db.entry("p", "same.txt").unwrap().unwrap();
    assert_eq!(entry.local_sha1, Some(sha1_hex(b"v2")));
}

#[tokio::test]
async fn a_touched_file_is_not_uploaded_again() {
    let env = Env::new(SyncMode::TwoWay);
    env.write("a.txt", b"hello", 1_000);
    env.sync_clean().await;

    env.local.set_mtime("a.txt", 2_000).unwrap();
    let run = env.sync_clean().await;
    assert_eq!(
        (run.uploaded, run.state_updates),
        (0, 1),
        "{}",
        run.report()
    );
    let entry = env.db.entry("p", "a.txt").unwrap().unwrap();
    assert_eq!(entry.local_mtime, Some(2_000));

    // A real edit of the same size is still uploaded.
    env.write("a.txt", b"HELLO", 3_000);
    let run = env.sync_clean().await;
    assert_eq!(run.uploaded, 1);
    assert_eq!(env.remote.read("/Remote/a.txt").unwrap(), b"HELLO");
}

#[tokio::test]
async fn records_from_before_checksums_are_filled_in_without_a_transfer() {
    let env = Env::new(SyncMode::TwoWay);
    env.write("a.txt", b"hello", 1_000);
    env.sync_clean().await;

    // What a version-1 database migrated to version 2 looks like.
    let old = SyncedEntry {
        remote_size: None,
        remote_checksums: None,
        local_sha1: None,
        ..env.db.entry("p", "a.txt").unwrap().unwrap()
    };
    env.db.record("p", &old).unwrap();

    let run = env.sync().await;
    assert!(run.plan.is_empty(), "{:?}", run.plan);
    let entry = env.db.entry("p", "a.txt").unwrap().unwrap();
    assert_eq!(entry.remote_size, Some(5));
    assert_eq!(entry.remote_checksums, Some(sha1_record(b"hello")));

    // From now on a same-second edit is noticed.
    env.remote
        .overwrite_keeping_etag("/Remote/a.txt", b"hello!", 1_000);
    assert_eq!(env.sync_clean().await.downloaded, 1);
}

#[tokio::test]
async fn open_conflicts_wait_for_a_decision_about_the_versions_seen() {
    let env = Env::new(SyncMode::TwoWay).with_policy(ConflictPolicy::Defer);
    let names = ["both", "local", "remote", "stale", "undecided"];
    for name in names {
        env.write(name, b"base", 1_000);
    }
    env.sync().await;
    for name in names {
        env.write(name, b"local!", 1_100);
        env.remote.put(&format!("/Remote/{name}"), b"remote", 1_200);
    }
    let summary = env.sync().await;
    let open = summary.open_conflicts;
    assert_eq!(
        open.iter().map(|c| &c.path).collect::<Vec<_>>(),
        names.iter().collect::<Vec<_>>()
    );
    assert_eq!(open[0].kind, ConflictKind::BothModified);
    assert_eq!(open[0].local.as_ref().unwrap().mtime, Some(1_100));
    assert_eq!(open[0].remote.as_ref().unwrap().size, 6);

    // The user decides, but meanwhile one of the files changes again.
    env.write("stale", b"newer edit", 1_300);
    let resolutions = [
        Resolution::KeepBoth,
        Resolution::UseLocal,
        Resolution::UseRemote,
        Resolution::UseRemote,
    ];
    let choices = open
        .into_iter()
        .zip(resolutions)
        .map(|(conflict, resolution)| ConflictChoice {
            conflict,
            resolution,
        })
        .collect();
    let summary = env
        .sync_with(&SyncOptions {
            choices,
            ..Default::default()
        })
        .await;
    let left: Vec<_> = summary
        .open_conflicts
        .iter()
        .map(|c| c.path.as_str())
        .collect();
    assert_eq!(left, ["stale", "undecided"]);
    assert_eq!(summary.open_conflicts[0].local.as_ref().unwrap().size, 10);

    assert_eq!(env.read("both").unwrap(), b"remote");
    let copy = summary
        .conflicts
        .iter()
        .find_map(|c| c.conflict_copy.clone())
        .unwrap();
    assert_eq!(env.read(&copy).unwrap(), b"local!");
    assert_eq!(env.read("local").unwrap(), b"local!");
    assert_eq!(env.remote.read("/Remote/local").unwrap(), b"local!");
    assert_eq!(env.read("remote").unwrap(), b"remote");
    assert_eq!(env.read("stale").unwrap(), b"newer edit");
}

#[tokio::test]
async fn knows_whether_there_is_something_to_send() {
    let env = Env::new(SyncMode::TwoWay).with_policy(ConflictPolicy::Defer);
    let changed = async || {
        has_changes_to_send(env.local.clone(), &env.db, &env.pair)
            .await
            .unwrap()
    };
    // Like an app that keeps a history, which is where open conflicts are remembered.
    let sync = async || {
        let summary = env.sync().await;
        let run = crate::history::SyncRun::finished(1, 2, &summary);
        env.db
            .record_run(&env.pair.id, &run, Some(&summary.open_conflicts))
            .unwrap();
    };
    assert!(!changed().await, "nothing there");
    env.write("a.txt", b"a", 1_000);
    env.write("clash.txt", b"mine", 1_000);
    env.remote.put("/Remote/clash.txt", b"theirs", 1_100);
    env.remote.put("/Remote/new.txt", b"new", 1_100);
    assert!(changed().await);
    sync().await;
    assert!(
        !changed().await,
        "the open conflict and the download do not count"
    );

    env.write("clash.txt", b"mine again", 1_200);
    assert!(changed().await, "not the version in conflict any more");
    sync().await;
    assert!(!changed().await);
    env.remote.put("/Remote/new.txt", b"newer", 1_300);
    assert!(!changed().await, "only the server changed");
    env.write("scratch.tmp", b"x", 1_300);
    assert!(!changed().await, "filtered out");
    env.write("a.txt", b"edited", 1_300);
    assert!(changed().await);
    sync().await;
    std::fs::remove_file(env.root().join("a.txt")).unwrap();
    assert!(changed().await, "the deletion");
}

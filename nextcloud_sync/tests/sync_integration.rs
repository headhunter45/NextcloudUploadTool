//! Sync scenarios against a real Nextcloud server.
//!
//! Each scenario gets its own server folder and local temporary folder, and runs the engine
//! end to end. They run only when `NEXTCLOUD_TEST_URL` is set, as
//! `scripts/run-integration-tests.sh` does. Without it every scenario returns early and
//! passes.
//!
//! Server edits are made right after the previous write, with no pause: Nextcloud can keep
//! a file's ETag when it is overwritten within the same second, and the engine must notice
//! the change from the size and checksums (NUT-052).

use std::future::Future;
use std::panic::AssertUnwindSafe;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use futures_util::FutureExt;
use nextcloud_client::{ClientConfig, NextcloudClient, UploadParams};
use nextcloud_sync::{
    ActionOutcome, CancelFlag, ConflictKind, DeletePolicy, FolderPair, LocalFs, RunSummary,
    StateDb, StdFs, SyncEvent, SyncMode, SyncOptions, TEMP_FILE_PREFIX, sync_pair,
};
use tokio::sync::Notify;

/// Big enough for a chunked upload (the client switches above 10 MiB).
const BIG: usize = 12 * 1024 * 1024;

fn client() -> Option<NextcloudClient> {
    let url = std::env::var("NEXTCLOUD_TEST_URL").ok()?;
    let url = url.trim();
    if url.is_empty() {
        return None;
    }
    let user = std::env::var("NEXTCLOUD_TEST_USER").unwrap_or_else(|_| "admin".into());
    let pass = std::env::var("NEXTCLOUD_TEST_APP_PASSWORD")
        .or_else(|_| std::env::var("NEXTCLOUD_TEST_PASS"))
        .unwrap_or_else(|_| "AdminTestPass!2026".into());
    let config = ClientConfig::with_credentials(url, &user, &pass).unwrap();
    Some(NextcloudClient::new(config).unwrap())
}

fn big_data(seed: u32) -> Vec<u8> {
    (0..BIG as u32).map(|i| ((i + seed) % 251) as u8).collect()
}

/// Runs `body` with a fresh pair (adjusted by `configure`), then removes the server and
/// local folders whether or not it panicked.
async fn scenario<F, Fut>(name: &str, configure: impl FnOnce(&mut FolderPair), body: F)
where
    F: FnOnce(Arc<Harness>) -> Fut,
    Fut: Future<Output = ()>,
{
    let Some(client) = client() else {
        eprintln!("NEXTCLOUD_TEST_URL is not set; skipping sync scenario '{name}'");
        return;
    };
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let tag = format!("{name}-{}-{nanos}", std::process::id());
    let remote_root = format!("/IntegrationTests/Sync-{tag}");
    let dir = std::env::temp_dir().join(format!("nut-sync-it-{tag}"));
    std::fs::create_dir_all(&dir).unwrap();

    let client = Arc::new(client);
    let root = dir.join("local");
    let mut pair = FolderPair::new(name, "admin", root.to_string_lossy(), &remote_root);
    configure(&mut pair);
    let db = StateDb::open(dir.join("state.db")).unwrap();
    db.save_pair(&pair).unwrap();
    let harness = Arc::new(Harness {
        client: client.clone(),
        local: Arc::new(StdFs::new(&root)),
        root,
        db,
        pair,
    });

    let outcome = AssertUnwindSafe(body(harness)).catch_unwind().await;
    let _ = client.delete(&remote_root).await;
    let _ = std::fs::remove_dir_all(&dir);
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic);
    }
}

struct Harness {
    client: Arc<NextcloudClient>,
    root: PathBuf,
    local: Arc<dyn LocalFs>,
    db: StateDb,
    pair: FolderPair,
}

impl Harness {
    async fn sync_with(&self, options: &SyncOptions) -> RunSummary {
        sync_pair(
            &*self.client,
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

    /// Requires the next run to have nothing to do.
    async fn assert_in_sync(&self) {
        let again = self.sync().await;
        assert!(
            again.plan.is_empty(),
            "the run after a successful sync should plan nothing:\n{}",
            again.plan.summary(true)
        );
    }

    /// Syncs, requires a complete run, then requires the next run to have nothing to do.
    async fn sync_clean(&self) -> RunSummary {
        let summary = self.sync().await;
        assert!(summary.is_complete(), "{}", summary.report());
        self.assert_in_sync().await;
        summary
    }

    fn path(&self, path: &str) -> PathBuf {
        self.root.join(path)
    }

    fn write(&self, path: &str, data: &[u8], mtime: i64) {
        std::fs::create_dir_all(self.path(path).parent().unwrap()).unwrap();
        self.local.write(path, &mut &data[..], Some(mtime)).unwrap();
    }

    fn read(&self, path: &str) -> Vec<u8> {
        std::fs::read(self.path(path)).unwrap_or_else(|e| panic!("reading local {path}: {e}"))
    }

    fn exists(&self, path: &str) -> bool {
        self.path(path).exists()
    }

    fn remove(&self, path: &str) {
        let full = self.path(path);
        if full.is_dir() {
            std::fs::remove_dir_all(full).unwrap();
        } else {
            std::fs::remove_file(full).unwrap();
        }
    }

    /// Names of in-progress download files anywhere under the local folder.
    fn temp_files(&self) -> Vec<PathBuf> {
        fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
            for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, out);
                } else if entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(TEMP_FILE_PREFIX)
                {
                    out.push(path);
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.root, &mut out);
        out
    }

    /// Uploads `data` as another client that sends a SHA1 checksum (as nut and the desktop
    /// client do), creating parent folders as needed.
    async fn remote_put(&self, path: &str, data: Vec<u8>) {
        let parent = path.rsplit_once('/').map_or("", |(dir, _)| dir);
        self.remote_mkdir(parent).await;
        let size = data.len() as u64;
        self.client
            .upload_reader_with(
                std::io::Cursor::new(data),
                &self.pair.remote_path(path),
                size,
                &UploadParams::default(),
            )
            .await
            .unwrap();
    }

    /// Uploads `data` as a client that sends no checksum (a streaming `PUT`), which clears
    /// any checksum the file had.
    async fn remote_put_without_checksum(&self, path: &str, data: Vec<u8>) {
        let size = data.len() as u64;
        let stream =
            futures_util::stream::iter([Ok::<_, std::io::Error>(bytes::Bytes::from(data))]);
        self.client
            .upload_stream(&self.pair.remote_path(path), stream, Some(size), None)
            .await
            .unwrap();
    }

    async fn remote_checksums(&self, path: &str) -> Option<String> {
        self.client
            .stat(&self.pair.remote_path(path))
            .await
            .unwrap()
            .unwrap()
            .checksums
    }

    async fn remote_etag(&self, path: &str) -> Option<String> {
        self.client
            .stat(&self.pair.remote_path(path))
            .await
            .unwrap()
            .unwrap()
            .etag
    }

    async fn remote_mkdir(&self, path: &str) {
        self.client
            .create_folder_all(&self.pair.remote_path(path))
            .await
            .unwrap();
    }

    async fn remote_delete(&self, path: &str) {
        self.client
            .delete(&self.pair.remote_path(path))
            .await
            .unwrap();
    }

    async fn remote_read(&self, path: &str) -> Vec<u8> {
        let mut out = Vec::new();
        self.client
            .download_to_writer(&self.pair.remote_path(path), &mut out, None)
            .await
            .unwrap_or_else(|e| panic!("reading remote {path}: {e}"));
        out
    }

    async fn remote_exists(&self, path: &str) -> bool {
        self.client
            .stat(&self.pair.remote_path(path))
            .await
            .unwrap()
            .is_some()
    }

    /// Starts a run and drops it as soon as `path` has transferred some bytes, as if the
    /// app were killed mid-transfer. Returns the bytes seen before the run was dropped.
    async fn interrupt_transfer(&self, path: &str) -> u64 {
        let seen = Arc::new(Mutex::new(0u64));
        let notify = Arc::new(Notify::new());
        let options = SyncOptions {
            concurrency: 1,
            events: Some({
                let (path, seen, notify) = (path.to_string(), seen.clone(), notify.clone());
                Arc::new(move |event: SyncEvent| {
                    if let SyncEvent::Transfer { path: p, bytes, .. } = &event
                        && *p == path
                        && *bytes > 0
                    {
                        *seen.lock().unwrap() = *bytes;
                        notify.notify_one();
                    }
                })
            }),
            ..Default::default()
        };
        tokio::select! {
            summary = self.sync_with(&options) => {
                panic!("the run finished before it could be interrupted:\n{}", summary.report())
            }
            () = notify.notified() => {}
        }
        *seen.lock().unwrap()
    }
}

#[tokio::test]
async fn initial_upload_with_awkward_names_and_a_chunked_file() {
    scenario(
        "upload",
        |_| {},
        |p: Arc<Harness>| async move {
            p.write("plain.txt", b"plain", 1_700_000_000);
            p.write("Photos/2026/café #1 ?50%.jpg", b"jpeg bytes", 1_700_000_100);
            p.write("With Spaces/a  b .txt", b"spaces", 1_700_000_200);
            p.write(
                "Ünïcødé/日本語 ファイル.txt",
                "こんにちは".as_bytes(),
                1_700_000_300,
            );
            let big = big_data(0);
            p.write("Videos/big.bin", &big, 1_700_000_400);

            // A new pair creates the remote folder.
            let first = p.sync_clean().await;
            assert_eq!(first.uploaded, 5);
            assert_eq!(p.remote_read("plain.txt").await, b"plain");
            assert_eq!(
                p.remote_read("Photos/2026/café #1 ?50%.jpg").await,
                b"jpeg bytes"
            );
            assert_eq!(p.remote_read("With Spaces/a  b .txt").await, b"spaces");
            assert_eq!(
                p.remote_read("Ünïcødé/日本語 ファイル.txt").await,
                "こんにちは".as_bytes()
            );
            let entry = p
                .client
                .stat(&p.pair.remote_path("Videos/big.bin"))
                .await
                .unwrap()
                .unwrap();
            assert_eq!((entry.size, entry.mtime), (BIG as u64, Some(1_700_000_400)));
            assert_eq!(p.remote_read("Videos/big.bin").await, big);
            // The chunked upload stored the SHA1 of the whole file, sent on its final MOVE,
            // and downloads return it in the OC-Checksum header.
            let sha1 = format!("SHA1:{}", nextcloud_client::sha1_hex(&big));
            assert_eq!(p.remote_checksums("Videos/big.bin").await, Some(sha1));
            let mut sink = Vec::new();
            let download = p
                .client
                .download_to_writer(&p.pair.remote_path("plain.txt"), &mut sink, None)
                .await
                .unwrap();
            assert_eq!(
                download.checksums,
                Some(format!("SHA1:{}", nextcloud_client::sha1_hex(b"plain")))
            );
            assert_eq!(download.sha1, Some(nextcloud_client::sha1_hex(b"plain")));
        },
    )
    .await;
}

#[tokio::test]
async fn initial_download_creates_the_local_folder() {
    scenario(
        "download",
        |_| {},
        |p: Arc<Harness>| async move {
            // The server folder exists before the first run; the local folder does not.
            p.remote_put("notes.txt", b"from the server".to_vec()).await;
            p.remote_put("Ünïcødé/naïve café #2.txt", b"accents".to_vec())
                .await;
            p.remote_put("deep/er/still/file with spaces.md", b"# deep".to_vec())
                .await;
            p.remote_mkdir("Empty/Inside").await;
            p.remote_put("Videos/big.bin", big_data(7)).await;
            assert!(!p.root.exists());

            let first = p.sync_clean().await;
            assert_eq!(first.downloaded, 4);
            assert_eq!(p.read("notes.txt"), b"from the server");
            assert_eq!(p.read("Ünïcødé/naïve café #2.txt"), b"accents");
            assert_eq!(p.read("deep/er/still/file with spaces.md"), b"# deep");
            assert!(p.path("Empty/Inside").is_dir());
            assert_eq!(p.read("Videos/big.bin"), big_data(7));
            assert!(p.temp_files().is_empty(), "{:?}", p.temp_files());
        },
    )
    .await;
}

#[tokio::test]
async fn edits_on_one_side_are_copied_to_the_other() {
    scenario(
        "edits",
        |_| {},
        |p: Arc<Harness>| async move {
            p.write("local.txt", b"v1", 1_700_000_000);
            p.write("remote.txt", b"v1", 1_700_000_000);
            p.sync_clean().await;

            p.write("local.txt", b"version two, local", 1_700_001_000);
            p.remote_put("remote.txt", b"version two, server".to_vec())
                .await;
            let run = p.sync_clean().await;
            assert_eq!((run.uploaded, run.downloaded), (1, 1));
            assert_eq!(p.remote_read("local.txt").await, b"version two, local");
            assert_eq!(p.read("remote.txt"), b"version two, server");
        },
    )
    .await;
}

#[tokio::test]
async fn edits_on_both_sides_keep_both_versions() {
    scenario(
        "conflict",
        |_| {},
        |p: Arc<Harness>| async move {
            p.write("plain.txt", b"plain", 1_700_000_000);
            p.sync_clean().await;

            // The server version keeps the name and the local version becomes a conflict
            // copy, which the next run uploads.
            p.write("plain.txt", b"a longer local edit", 1_700_002_000);
            p.remote_put("plain.txt", b"server edit".to_vec()).await;
            let run = p.sync().await;
            assert!(run.is_complete(), "{}", run.report());
            assert_eq!(run.conflicts.len(), 1);
            assert_eq!(run.conflicts[0].kind, ConflictKind::BothModified);
            let copy = run.conflicts[0]
                .conflict_copy
                .clone()
                .expect("a conflict copy");
            assert!(copy.starts_with("plain (conflict "), "{copy}");
            assert_eq!(p.read("plain.txt"), b"server edit");
            assert_eq!(p.read(&copy), b"a longer local edit");

            let next = p.sync_clean().await;
            assert_eq!(next.uploaded, 1);
            assert_eq!(p.remote_read(&copy).await, b"a longer local edit");
            assert_eq!(p.remote_read("plain.txt").await, b"server edit");
        },
    )
    .await;
}

#[tokio::test]
async fn an_edit_wins_over_a_delete_on_the_other_side() {
    scenario(
        "delete-vs-edit",
        |_| {},
        |p: Arc<Harness>| async move {
            p.write("deleted-here.txt", b"v1", 1_700_000_000);
            p.write("deleted-there.txt", b"v1", 1_700_000_000);
            p.sync_clean().await;

            // Deleted locally, edited on the server: the server's edit comes back.
            p.remove("deleted-here.txt");
            p.remote_put("deleted-here.txt", b"edited on the server".to_vec())
                .await;
            // Edited locally, deleted on the server: the local edit goes back up.
            p.write("deleted-there.txt", b"edited locally", 1_700_001_000);
            p.remote_delete("deleted-there.txt").await;

            let run = p.sync().await;
            assert!(run.is_complete(), "{}", run.report());
            let mut kinds: Vec<_> = run.conflicts.iter().map(|c| c.kind).collect();
            kinds.sort_by_key(|k| format!("{k:?}"));
            assert_eq!(
                kinds,
                [
                    ConflictKind::LocalDeletedRemoteModified,
                    ConflictKind::LocalModifiedRemoteDeleted
                ]
            );
            assert!(
                run.conflicts
                    .iter()
                    .all(|c| c.outcome == ActionOutcome::Done && c.conflict_copy.is_none())
            );
            assert_eq!(p.read("deleted-here.txt"), b"edited on the server");
            assert_eq!(p.remote_read("deleted-there.txt").await, b"edited locally");
            p.assert_in_sync().await;
        },
    )
    .await;
}

#[tokio::test]
async fn deletes_propagate_when_enabled() {
    scenario(
        "delete-on",
        |_| {},
        |p: Arc<Harness>| async move {
            p.write("gone-locally.txt", b"a", 1_700_000_000);
            p.write("gone-remotely.txt", b"b", 1_700_000_000);
            p.write("kept.txt", b"c", 1_700_000_000);
            p.sync_clean().await;

            p.remove("gone-locally.txt");
            p.remote_delete("gone-remotely.txt").await;
            let run = p.sync_clean().await;
            assert_eq!((run.deleted_local, run.deleted_remote), (1, 1));
            assert!(!p.remote_exists("gone-locally.txt").await);
            assert!(!p.exists("gone-remotely.txt"));
            assert!(p.exists("kept.txt") && p.remote_exists("kept.txt").await);
        },
    )
    .await;
}

#[tokio::test]
async fn deletes_are_restored_when_propagation_is_off() {
    scenario(
        "delete-off",
        |pair| pair.delete_policy = DeletePolicy::Never,
        |p: Arc<Harness>| async move {
            p.write("gone-locally.txt", b"a", 1_700_000_000);
            p.write("gone-remotely.txt", b"b", 1_700_000_000);
            p.sync_clean().await;

            p.remove("gone-locally.txt");
            p.remote_delete("gone-remotely.txt").await;
            let run = p.sync_clean().await;
            assert_eq!((run.deleted_local, run.deleted_remote), (0, 0));
            assert_eq!((run.uploaded, run.downloaded), (1, 1));
            assert_eq!(p.read("gone-locally.txt"), b"a");
            assert_eq!(p.remote_read("gone-remotely.txt").await, b"b");
        },
    )
    .await;
}

#[tokio::test]
async fn nested_folders_are_created_and_deleted() {
    scenario(
        "nested",
        |_| {},
        |p: Arc<Harness>| async move {
            // Created locally, including an empty folder.
            p.write("a/b/c/file.txt", b"abc", 1_700_000_000);
            std::fs::create_dir_all(p.path("a/empty/too")).unwrap();
            let run = p.sync_clean().await;
            assert_eq!(run.uploaded, 1);
            assert_eq!(
                run.folders_created, 5,
                "a, a/b, a/b/c, a/empty, a/empty/too"
            );
            assert!(p.remote_exists("a/empty/too").await);

            // Created on the server.
            p.remote_put("x/y/z/file.txt", b"xyz".to_vec()).await;
            p.remote_mkdir("x/y/empty").await;
            let run = p.sync_clean().await;
            assert_eq!(run.downloaded, 1);
            assert_eq!(p.read("x/y/z/file.txt"), b"xyz");
            assert!(p.path("x/y/empty").is_dir());

            // Whole trees deleted on either side.
            p.remove("a");
            p.remote_delete("x").await;
            let run = p.sync_clean().await;
            assert!(
                run.deleted_remote >= 1 && run.deleted_local >= 1,
                "{}",
                run.report()
            );
            assert!(!p.remote_exists("a").await);
            assert!(!p.exists("x"));
        },
    )
    .await;
}

#[tokio::test]
async fn upload_only_ignores_server_changes() {
    scenario(
        "upload-only",
        |pair| pair.mode = SyncMode::UploadOnly,
        |p: Arc<Harness>| async move {
            p.write("mine.txt", b"local", 1_700_000_000);
            p.sync_clean().await;

            p.remote_put("theirs.txt", b"server only".to_vec()).await;
            p.write("mine.txt", b"local, edited", 1_700_001_000);
            let run = p.sync_clean().await;
            assert_eq!((run.uploaded, run.downloaded), (1, 0));
            assert!(!p.exists("theirs.txt"));
            assert_eq!(p.remote_read("mine.txt").await, b"local, edited");
        },
    )
    .await;
}

#[tokio::test]
async fn download_only_ignores_local_changes() {
    scenario(
        "download-only",
        |pair| pair.mode = SyncMode::DownloadOnly,
        |p: Arc<Harness>| async move {
            p.remote_put("theirs.txt", b"server".to_vec()).await;
            p.sync_clean().await;
            assert_eq!(p.read("theirs.txt"), b"server");

            p.write("mine.txt", b"local only", 1_700_000_000);
            p.remote_put("theirs.txt", b"server, edited".to_vec()).await;
            let run = p.sync_clean().await;
            assert_eq!((run.uploaded, run.downloaded), (0, 1));
            assert!(!p.remote_exists("mine.txt").await);
            assert_eq!(p.read("theirs.txt"), b"server, edited");
        },
    )
    .await;
}

#[tokio::test]
async fn a_cancelled_run_is_finished_by_the_next_one() {
    scenario(
        "cancel",
        |_| {},
        |p: Arc<Harness>| async move {
            for i in 0..6 {
                p.write(
                    &format!("file{i}.txt"),
                    format!("file {i}").as_bytes(),
                    1_700_000_000,
                );
            }
            // Cancel as soon as the first upload finishes.
            let cancel = CancelFlag::new();
            let options = SyncOptions {
                concurrency: 1,
                cancel: cancel.clone(),
                events: Some({
                    let cancel = cancel.clone();
                    Arc::new(move |event: SyncEvent| {
                        if matches!(&event, SyncEvent::ActionFinished { .. }) {
                            cancel.cancel();
                        }
                    })
                }),
                ..Default::default()
            };
            let first = p.sync_with(&options).await;
            assert!(first.cancelled, "{}", first.report());
            assert!(first.not_started > 0);
            assert!(first.uploaded < 6);

            let rest = p.sync_clean().await;
            assert_eq!(first.uploaded + rest.uploaded, 6);
            for i in 0..6 {
                assert_eq!(
                    p.remote_read(&format!("file{i}.txt")).await,
                    format!("file {i}").as_bytes()
                );
            }
        },
    )
    .await;
}

#[tokio::test]
async fn an_interrupted_download_resumes() {
    scenario(
        "resume-download",
        |_| {},
        |p: Arc<Harness>| async move {
            let big = big_data(3);
            p.remote_put("big.bin", big.clone()).await;

            let seen = p.interrupt_transfer("big.bin").await;
            assert!(seen < BIG as u64, "the download was not interrupted");
            assert!(!p.exists("big.bin"));
            assert!(
                !p.temp_files().is_empty(),
                "an interrupted download keeps its partial file"
            );

            // The next run continues from the partial file instead of starting again.
            let first_progress = Arc::new(Mutex::new(None::<u64>));
            let options = SyncOptions {
                events: Some({
                    let first_progress = first_progress.clone();
                    Arc::new(move |event: SyncEvent| {
                        if let SyncEvent::Transfer { bytes, .. } = &event {
                            first_progress.lock().unwrap().get_or_insert(*bytes);
                        }
                    })
                }),
                ..Default::default()
            };
            let run = p.sync_with(&options).await;
            assert!(run.is_complete(), "{}", run.report());
            assert_eq!(run.downloaded, 1);
            let resumed_from = first_progress.lock().unwrap().unwrap();
            assert!(resumed_from > 0, "the download started again from zero");
            assert_eq!(p.read("big.bin"), big);
            assert!(p.temp_files().is_empty(), "{:?}", p.temp_files());
            p.assert_in_sync().await;
        },
    )
    .await;
}

#[tokio::test]
async fn an_interrupted_chunked_upload_is_redone() {
    scenario(
        "resume-upload",
        |_| {},
        |p: Arc<Harness>| async move {
            let big = big_data(5);
            p.write("big.bin", &big, 1_700_000_000);

            let seen = p.interrupt_transfer("big.bin").await;
            assert!(seen < BIG as u64, "the upload was not interrupted");
            assert!(!p.remote_exists("big.bin").await);

            let run = p.sync_clean().await;
            assert_eq!(run.uploaded, 1);
            assert_eq!(p.remote_read("big.bin").await, big);
            let entry = p
                .client
                .stat(&p.pair.remote_path("big.bin"))
                .await
                .unwrap()
                .unwrap();
            assert_eq!((entry.size, entry.mtime), (BIG as u64, Some(1_700_000_000)));
        },
    )
    .await;
}

#[tokio::test]
async fn same_second_server_edits_are_noticed() {
    scenario(
        "same-second",
        |_| {},
        |p: Arc<Harness>| async move {
            // A busy server may take over a second for the first sync, so the setup is
            // retried with fresh files until at least one overwrite keeps its ETag.
            let mut dir = String::new();
            for attempt in 1..=5 {
                dir = format!("try{attempt}");
                let kept = same_second_overwrites(&p, &dir).await;
                eprintln!("attempt {attempt}: overwrites that kept their ETag: {kept:?}");
                if !kept.is_empty() {
                    break;
                }
                assert!(attempt < 5, "no overwrite kept its ETag in 5 attempts");
                // Settle this attempt's files before trying again.
                assert!(p.sync().await.is_complete());
            }
            let path = |name: &str| format!("{dir}/{name}");

            // A client that sends no checksum clears ours; one that sends one replaces it.
            assert_eq!(p.remote_checksums(&path("same-size.txt")).await, None);
            assert_eq!(
                p.remote_checksums(&path("with-checksum.txt")).await,
                Some(format!("SHA1:{}", nextcloud_client::sha1_hex(b"version 2")))
            );

            let run = p.sync_clean().await;
            assert_eq!((run.downloaded, run.uploaded), (3, 0), "{}", run.report());
            assert_eq!(p.read(&path("resized.txt")), b"version 2, longer");
            assert_eq!(p.read(&path("same-size.txt")), b"version 2");
            assert_eq!(p.read(&path("with-checksum.txt")), b"version 2");

            // The file downloaded without a checksum is not uploaded again (sync_clean
            // checked that), and a later edit to it is still noticed.
            p.remote_put_without_checksum(&path("same-size.txt"), b"version 3!".to_vec())
                .await;
            let run = p.sync_clean().await;
            assert_eq!((run.downloaded, run.uploaded), (1, 0), "{}", run.report());
            assert_eq!(p.read(&path("same-size.txt")), b"version 3!");
        },
    )
    .await;
}

/// Creates three files in `dir`, syncs them, and overwrites them on the server right away
/// as other clients: two that send no checksum (one changing the size) and one that sends
/// its SHA1. Returns the names whose ETag the server kept.
async fn same_second_overwrites(p: &Harness, dir: &str) -> Vec<&'static str> {
    let names = ["resized.txt", "same-size.txt", "with-checksum.txt"];
    let path = |name: &str| format!("{dir}/{name}");
    // Start at the beginning of a second, and give the files the current time, as a fresh
    // edit has: Nextcloud keeps a file's ETag when it is overwritten while its stored
    // modification time (whole seconds) stays the same.
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    tokio::time::sleep(std::time::Duration::from_nanos(
        1_000_000_000 - u64::from(now.subsec_nanos()) + 10_000_000,
    ))
    .await;
    let second = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    for name in names {
        p.write(&path(name), b"version 1", second);
    }
    let first = p.sync().await;
    assert_eq!(first.uploaded, 3, "{}", first.report());

    p.remote_put_without_checksum(&path("resized.txt"), b"version 2, longer".to_vec())
        .await;
    p.remote_put_without_checksum(&path("same-size.txt"), b"version 2".to_vec())
        .await;
    p.remote_put(&path("with-checksum.txt"), b"version 2".to_vec())
        .await;
    let mut kept = Vec::new();
    for name in names {
        let recorded =
            p.db.entry(&p.pair.id, &path(name))
                .unwrap()
                .unwrap()
                .remote_etag;
        if p.remote_etag(&path(name)).await == recorded {
            kept.push(name);
        }
    }
    kept
}

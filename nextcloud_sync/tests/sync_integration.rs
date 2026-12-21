//! Folder sync against a real Nextcloud server.
//!
//! Runs only when `NEXTCLOUD_TEST_URL` is set, as `scripts/run-integration-tests.sh` does.
//! Without it the test returns early and passes.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use nextcloud_client::{ClientConfig, NextcloudClient, UploadParams};
use nextcloud_sync::{FolderPair, LocalFs, RunSummary, StateDb, StdFs, SyncOptions, sync_pair};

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

#[tokio::test]
async fn two_way_sync_on_a_real_server() {
    let Some(client) = client() else {
        eprintln!("NEXTCLOUD_TEST_URL is not set; skipping the sync integration test");
        return;
    };
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let tag = format!("{}-{nanos}", std::process::id());
    let remote_root = format!("/IntegrationTests/Sync-{tag}");
    let local_dir = std::env::temp_dir().join(format!("nut-sync-it-{tag}"));
    std::fs::create_dir_all(local_dir.join("local")).unwrap();

    let client = Arc::new(client);
    let checks = {
        let (client, remote_root, local_dir) =
            (client.clone(), remote_root.clone(), local_dir.clone());
        tokio::spawn(async move { check(&client, &remote_root, &local_dir).await })
    };
    let outcome = checks.await;
    let _ = client.delete(&remote_root).await;
    let _ = std::fs::remove_dir_all(&local_dir);
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic.into_panic());
    }
}

struct Pair<'a> {
    client: &'a NextcloudClient,
    root: PathBuf,
    local: Arc<dyn LocalFs>,
    db: StateDb,
    pair: FolderPair,
}

impl Pair<'_> {
    async fn sync(&self) -> RunSummary {
        sync_pair(
            self.client,
            self.local.clone(),
            &self.db,
            &self.pair,
            &SyncOptions::default(),
        )
        .await
        .unwrap()
    }

    /// Syncs, requires a complete run, then requires the next run to have nothing to do.
    async fn sync_clean(&self) -> RunSummary {
        let summary = self.sync().await;
        assert!(summary.is_complete(), "{}", summary.report());
        let again = self.sync().await;
        assert!(
            again.plan.is_empty(),
            "second run should be a no-op:\n{}",
            again.plan.summary(true)
        );
        summary
    }

    fn write(&self, path: &str, data: &[u8], mtime: i64) {
        let full = self.root.join(path);
        std::fs::create_dir_all(full.parent().unwrap()).unwrap();
        self.local.write(path, &mut &data[..], Some(mtime)).unwrap();
    }

    fn read(&self, path: &str) -> Vec<u8> {
        std::fs::read(self.root.join(path)).unwrap()
    }

    async fn remote_put(&self, path: &str, data: Vec<u8>) {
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

    async fn remote_read(&self, path: &str) -> Vec<u8> {
        let mut out = Vec::new();
        self.client
            .download_to_writer(&self.pair.remote_path(path), &mut out, None)
            .await
            .unwrap();
        out
    }
}

async fn check(client: &NextcloudClient, remote_root: &str, local_dir: &Path) {
    let root = local_dir.join("local");
    let pair = FolderPair::new("it", "admin", root.to_string_lossy(), remote_root);
    let db = StateDb::open(local_dir.join("state.db")).unwrap();
    db.save_pair(&pair).unwrap();
    let p = Pair {
        client,
        local: Arc::new(StdFs::new(&root)),
        root,
        db,
        pair,
    };

    // First sync: a new pair creates the remote folder and uploads everything, including
    // awkward names and a file large enough for chunked upload.
    p.write("plain.txt", b"plain", 1_700_000_000);
    p.write("Photos/2026/café #1 ?50%.jpg", b"jpeg bytes", 1_700_000_100);
    let big: Vec<u8> = (0..11 * 1024 * 1024u32).map(|i| (i % 251) as u8).collect();
    p.write("Videos/big.bin", &big, 1_700_000_200);
    let first = p.sync_clean().await;
    assert_eq!(first.uploaded, 3);
    assert_eq!(
        p.remote_read("Photos/2026/café #1 ?50%.jpg").await,
        b"jpeg bytes"
    );
    let entry = client
        .stat(&p.pair.remote_path("Videos/big.bin"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (entry.size, entry.mtime),
        (big.len() as u64, Some(1_700_000_200))
    );

    // Changes on both sides, and deletions.
    p.write("plain.txt", b"plain, edited locally", 1_700_001_000);
    p.remote_put("Photos/from-server.txt", b"made on the server".to_vec())
        .await;
    std::fs::remove_dir_all(p.root.join("Videos")).unwrap();
    let second = p.sync_clean().await;
    assert_eq!((second.uploaded, second.downloaded), (1, 1));
    assert_eq!(second.deleted_remote, 2, "Videos/big.bin, then Videos/");
    assert_eq!(p.read("Photos/from-server.txt"), b"made on the server");
    assert_eq!(p.remote_read("plain.txt").await, b"plain, edited locally");
    assert!(
        client
            .stat(&p.pair.remote_path("Videos"))
            .await
            .unwrap()
            .is_none()
    );

    // A conflict: both sides edit the same file. The server version keeps the name and
    // the local version becomes a conflict copy, which the next run uploads.
    p.write("plain.txt", b"local edit", 1_700_002_000);
    p.remote_put("plain.txt", b"server edit".to_vec()).await;
    let third = p.sync().await;
    let copy = third.conflicts[0]
        .conflict_copy
        .clone()
        .expect("a conflict copy");
    assert!(copy.starts_with("plain (conflict "), "{copy}");
    assert_eq!(p.read("plain.txt"), b"server edit");
    assert_eq!(p.read(&copy), b"local edit");
    let fourth = p.sync_clean().await;
    assert_eq!(fourth.uploaded, 1);
    assert_eq!(p.remote_read(&copy).await, b"local edit");
}

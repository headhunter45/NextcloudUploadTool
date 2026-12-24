//! Delete, move, rename and conditional uploads against a real Nextcloud server.
//!
//! Runs only when `NEXTCLOUD_TEST_URL` is set, as `scripts/run-integration-tests.sh` does.
//! Without it the test returns early and passes.

use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use nextcloud_client::{
    ClientConfig, DownloadOptions, NextcloudClient, NextcloudError, UploadParams,
    UploadPrecondition,
};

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
async fn remote_operations_on_a_real_server() {
    let Some(client) = client() else {
        eprintln!("NEXTCLOUD_TEST_URL is not set; skipping the operations integration test");
        return;
    };
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let tag = format!("{}-{nanos}", std::process::id());
    let base = format!("IntegrationTests/Ops-{tag}");
    let local_dir = std::env::temp_dir().join(format!("nut-ops-it-{tag}"));
    std::fs::create_dir_all(&local_dir).unwrap();

    let client = std::sync::Arc::new(client);
    let checks = {
        let (client, base, local_dir) = (client.clone(), base.clone(), local_dir.clone());
        tokio::spawn(async move { check(&client, &base, &local_dir).await })
    };
    let outcome = checks.await;
    let _ = client.delete(&base).await;
    let _ = std::fs::remove_dir_all(&local_dir);
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic.into_panic());
    }
}

fn write_file(path: &Path, data: &[u8], mtime: u64) {
    std::fs::write(path, data).unwrap();
    let file = std::fs::File::options().write(true).open(path).unwrap();
    file.set_modified(UNIX_EPOCH + Duration::from_secs(mtime))
        .unwrap();
}

async fn content(client: &NextcloudClient, remote: &str) -> Vec<u8> {
    let mut out = Vec::new();
    client
        .download_to_writer(remote, &mut out, None)
        .await
        .unwrap();
    out
}

fn with(precondition: UploadPrecondition) -> UploadParams {
    UploadParams {
        precondition,
        ..Default::default()
    }
}

async fn check(client: &NextcloudClient, base: &str, local_dir: &Path) {
    let small = local_dir.join("small.txt");
    // Above the 10 MiB threshold, so it goes through chunked upload.
    let big = local_dir.join("big.bin");

    for (label, local, data) in [
        ("single PUT", &small, b"version one".to_vec()),
        ("chunked", &big, vec![7u8; 11 * 1024 * 1024]),
    ] {
        let remote = format!("{base}/{label} #?%.dat");
        write_file(local, &data, 1_234_567_890);

        // IfAbsent creates the file, preserves the mtime and reports ETag and file id.
        let first = client
            .upload_file_with(local, &remote, &with(UploadPrecondition::IfAbsent))
            .await
            .unwrap();
        let entry = client.stat(&remote).await.unwrap().expect("uploaded");
        assert_eq!(
            first.etag, entry.etag,
            "{label}: upload reports the stored ETag"
        );
        assert_eq!(
            first.file_id, entry.file_id,
            "{label}: upload reports the file id"
        );
        assert_eq!(
            entry.mtime,
            Some(1_234_567_890),
            "{label}: X-OC-MTime applied"
        );

        // IfAbsent again: the file exists now.
        let again = client
            .upload_file_with(local, &remote, &with(UploadPrecondition::IfAbsent))
            .await;
        assert!(
            matches!(again, Err(NextcloudError::PreconditionFailed { .. })),
            "{label}: {again:?}"
        );

        // A stale ETag is refused and nothing changes.
        let mut changed = data.clone();
        changed[0] = b'X';
        write_file(local, &changed, 1_300_000_000);
        let stale = client
            .upload_file_with(
                local,
                &remote,
                &with(UploadPrecondition::IfMatch("stale".into())),
            )
            .await;
        assert!(
            matches!(stale, Err(NextcloudError::PreconditionFailed { .. })),
            "{label}: {stale:?}"
        );
        assert_eq!(content(client, &remote).await, data, "{label}: untouched");

        // The current ETag is accepted.
        let current = UploadPrecondition::IfMatch(first.etag.clone().unwrap());
        let second = client
            .upload_file_with(local, &remote, &with(current))
            .await
            .unwrap();
        assert_ne!(second.etag, first.etag);
        assert_eq!(
            second.file_id, first.file_id,
            "{label}: same file, new version"
        );
        assert_eq!(content(client, &remote).await, changed);
        let entry = client.stat(&remote).await.unwrap().unwrap();
        assert_eq!(entry.mtime, Some(1_300_000_000));
        assert_eq!(entry.etag, second.etag);
    }

    // Move, rename, overwrite rules.
    let a = format!("{base}/a.txt");
    let b = format!("{base}/Sub dir/b #1.txt");
    write_file(&small, b"aaa", 1_000_000_000);
    client.upload_file(&small, &a, None).await.unwrap();
    client
        .create_folder_all(&format!("{base}/Sub dir"))
        .await
        .unwrap();
    client.move_item(&a, &b, false).await.unwrap();
    assert!(client.stat(&a).await.unwrap().is_none());
    assert_eq!(content(client, &b).await, b"aaa");

    write_file(&small, b"other", 1_000_000_000);
    client.upload_file(&small, &a, None).await.unwrap();
    let taken = client.move_item(&a, &b, false).await;
    assert!(
        matches!(taken, Err(NextcloudError::AlreadyExists { .. })),
        "{taken:?}"
    );
    assert_eq!(
        content(client, &b).await,
        b"aaa",
        "no overwrite without permission"
    );
    client.move_item(&a, &b, true).await.unwrap();
    assert_eq!(content(client, &b).await, b"other");

    let missing = client
        .move_item(&format!("{base}/nope.txt"), &a, true)
        .await;
    assert!(
        matches!(missing, Err(NextcloudError::NotFound { .. })),
        "{missing:?}"
    );

    client.rename(&b, "renamed?.txt").await.unwrap();
    let renamed = format!("{base}/Sub dir/renamed?.txt");
    assert_eq!(content(client, &renamed).await, b"other");

    // Folders move too.
    client
        .rename(&format!("{base}/Sub dir"), "Moved dir")
        .await
        .unwrap();
    assert_eq!(
        content(client, &format!("{base}/Moved dir/renamed?.txt")).await,
        b"other"
    );

    // Delete a file, a folder with contents, and something already gone.
    client
        .delete(&format!("{base}/Moved dir/renamed?.txt"))
        .await
        .unwrap();
    client
        .delete(&format!("{base}/Moved dir/renamed?.txt"))
        .await
        .unwrap();
    client.delete(&format!("{base}/Moved dir")).await.unwrap();
    assert!(
        client
            .stat(&format!("{base}/Moved dir"))
            .await
            .unwrap()
            .is_none()
    );

    // Downloads still see the right file after all of this.
    let dest = local_dir.join("dl.dat");
    let remote = format!("{base}/single PUT #?%.dat");
    let downloaded = client
        .download_file(&remote, &dest, &DownloadOptions::default())
        .await
        .unwrap();
    assert_eq!(downloaded.mtime, Some(1_300_000_000));
}

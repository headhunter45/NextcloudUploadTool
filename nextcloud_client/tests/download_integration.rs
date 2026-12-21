//! Downloads against a real Nextcloud server, including resume with `Range`/`If-Range`.
//!
//! Runs only when `NEXTCLOUD_TEST_URL` is set, as `scripts/run-integration-tests.sh` does.
//! Without it the test returns early and passes.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use nextcloud_client::{ClientConfig, DownloadOptions, NextcloudClient};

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

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[tokio::test]
async fn downloads_and_resumes_on_a_real_server() {
    let Some(client) = client() else {
        eprintln!("NEXTCLOUD_TEST_URL is not set; skipping the download integration test");
        return;
    };

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let tag = format!("{}-{nanos}", std::process::id());
    let base = format!("/IntegrationTests/Download-{tag}");
    let local_dir = std::env::temp_dir().join(format!("nut-download-it-{tag}"));
    std::fs::create_dir_all(&local_dir).unwrap();

    let client = std::sync::Arc::new(client);
    let checks = {
        let (client, base, local_dir) = (client.clone(), base.clone(), local_dir.clone());
        tokio::spawn(async move { check_downloads(&client, &base, &local_dir).await })
    };

    // Clean up even if an assertion fails.
    let outcome = checks.await;
    if let Ok(url) = client.webdav_url(&base) {
        let _ = client.http().delete(url).send().await;
    }
    let _ = std::fs::remove_dir_all(&local_dir);
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic.into_panic());
    }
}

async fn check_downloads(client: &NextcloudClient, base: &str, local_dir: &Path) {
    let data: Vec<u8> = (0..3_000_000u32).map(|i| (i % 253) as u8).collect();
    let source = local_dir.join("source.bin");
    std::fs::write(&source, &data).unwrap();
    let remote = format!("{base}/Big #1 50%.bin");
    let _ = client.create_folder_all(base).await;
    client.upload_file(&source, &remote, None).await.unwrap();
    let entry = client
        .stat(&remote)
        .await
        .unwrap()
        .expect("uploaded file exists");

    // Full download: content, ETag and mtime match the listing.
    let dest = local_dir.join("dest.bin");
    let full = client
        .download_file(&remote, &dest, &DownloadOptions::default())
        .await
        .unwrap();
    assert_eq!(std::fs::read(&dest).unwrap(), data);
    assert_eq!((full.size, full.resumed_from), (3_000_000, 0));
    assert_eq!(full.etag, entry.etag, "GET and PROPFIND agree on the ETag");
    assert_eq!(full.mtime, entry.mtime);
    let modified = std::fs::metadata(&dest).unwrap().modified().unwrap();
    let modified = modified.duration_since(UNIX_EPOCH).unwrap().as_secs() as i64;
    assert_eq!(Some(modified), entry.mtime);

    // Resume: fake an interrupted download (the first megabyte plus the ETag it came from).
    let partial = local_dir.join(".nut-tmp-dest.bin.part");
    let meta = local_dir.join(".nut-tmp-dest.bin.part.meta");
    let etag_header = format!("\"{}\"", entry.etag.clone().unwrap());
    let write_partial = |etag: &str| {
        std::fs::write(&partial, &data[..1_000_000]).unwrap();
        let json = serde_json::json!({ "remote_path": remote, "etag": etag });
        std::fs::write(&meta, json.to_string()).unwrap();
    };
    write_partial(&etag_header);
    std::fs::remove_file(&dest).unwrap();
    let resumed = client
        .download_file(&remote, &dest, &DownloadOptions::default())
        .await
        .unwrap();
    assert_eq!(
        resumed.resumed_from, 1_000_000,
        "the server honored Range + If-Range"
    );
    assert_eq!(std::fs::read(&dest).unwrap(), data);
    assert_eq!(names(local_dir), ["dest.bin", "source.bin"]);

    // A stale ETag (the file changed since the partial download): start over.
    std::fs::write(&partial, b"stale data that must not end up in the file").unwrap();
    let json = serde_json::json!({ "remote_path": remote, "etag": "\"stale-etag\"" });
    std::fs::write(&meta, json.to_string()).unwrap();
    let restarted = client
        .download_file(&remote, &dest, &DownloadOptions::default())
        .await
        .unwrap();
    assert_eq!(
        restarted.resumed_from, 0,
        "If-Range mismatch sends the whole file"
    );
    assert_eq!(std::fs::read(&dest).unwrap(), data);
    assert_eq!(names(local_dir), ["dest.bin", "source.bin"]);
}

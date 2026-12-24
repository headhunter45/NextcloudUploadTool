//! Remote listing against a real Nextcloud server.
//!
//! Runs only when `NEXTCLOUD_TEST_URL` is set, as `scripts/run-integration-tests.sh` does
//! after starting the container from `scripts/test-server-up.sh`. Without it the test
//! returns early and passes.

use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

use nextcloud_client::{ClientConfig, NextcloudClient, RemoteEntryKind};
use reqwest::Method;
use url::Url;

struct Server {
    client: NextcloudClient,
    files_root: Url,
}

fn server() -> Option<Server> {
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
    let mut files_root = config.server_url.clone();
    files_root
        .path_segments_mut()
        .unwrap()
        .pop_if_empty()
        .extend(["remote.php", "dav", "files", &user, ""]);
    Some(Server {
        client: NextcloudClient::new(config).unwrap(),
        files_root,
    })
}

impl Server {
    /// URL for a remote path, encoding each segment (names may contain `#`, `?`, `%`).
    fn url(&self, path: &str) -> Url {
        let mut url = self.files_root.clone();
        url.path_segments_mut()
            .unwrap()
            .pop_if_empty()
            .extend(path.split('/').filter(|s| !s.is_empty()));
        url
    }

    async fn mkcol(&self, path: &str) {
        let status = self
            .client
            .http()
            .request(Method::from_bytes(b"MKCOL").unwrap(), self.url(path))
            .send()
            .await
            .unwrap()
            .status();
        assert!(status.as_u16() == 201, "MKCOL {path}: {status}");
    }

    async fn put(&self, path: &str, body: &'static [u8]) {
        let status = self
            .client
            .http()
            .put(self.url(path))
            .body(body)
            .send()
            .await
            .unwrap()
            .status();
        assert!(status.is_success(), "PUT {path}: {status}");
    }

    async fn delete(&self, path: &str) {
        let _ = self.client.http().delete(self.url(path)).send().await;
    }
}

#[tokio::test]
async fn lists_folders_trees_and_entries_on_a_real_server() {
    let Some(server) = server() else {
        eprintln!("NEXTCLOUD_TEST_URL is not set; skipping the listing integration test");
        return;
    };

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let base = format!("/IntegrationTests/Listing-{}-{nanos}", std::process::id());

    // Build:
    //   base/plain.txt                      (5 bytes)
    //   base/café 日本.txt                  (5 bytes)
    //   base/hash#and?query%pct &amp.txt   (1 byte)
    //   base/Sub Folder/Deeper/nested.txt   (6 bytes)
    let _ = server.client.create_folder("IntegrationTests").await;
    server.mkcol(&base).await;
    server.mkcol(&format!("{base}/Sub Folder")).await;
    server.mkcol(&format!("{base}/Sub Folder/Deeper")).await;
    server.put(&format!("{base}/plain.txt"), b"hello").await;
    server
        .put(&format!("{base}/café 日本.txt"), "café".as_bytes())
        .await;
    server
        .put(&format!("{base}/hash#and?query%pct &amp.txt"), b"x")
        .await;
    server
        .put(&format!("{base}/Sub Folder/Deeper/nested.txt"), b"nested")
        .await;

    let server = std::sync::Arc::new(server);
    let checks = {
        let server = server.clone();
        let base = base.clone();
        tokio::spawn(async move { check_listing(&server, &base).await })
    };

    // Clean up even if an assertion fails.
    let outcome = checks.await;
    server.delete(&base).await;
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic.into_panic());
    }
}

async fn check_listing(server: &Server, base: &str) {
    {
        // list_folder: direct children only, decoded names, correct kinds and sizes.
        let children = server.client.list_folder(base).await.unwrap();
        let by_name: BTreeMap<&str, _> = children.iter().map(|e| (e.name(), e)).collect();
        assert_eq!(
            by_name.keys().copied().collect::<Vec<_>>(),
            [
                "Sub Folder",
                "café 日本.txt",
                "hash#and?query%pct &amp.txt",
                "plain.txt"
            ]
        );
        assert_eq!(by_name["Sub Folder"].kind, RemoteEntryKind::Folder);
        assert_eq!(by_name["Sub Folder"].size, 6);
        assert_eq!(by_name["plain.txt"].kind, RemoteEntryKind::File);
        assert_eq!(by_name["plain.txt"].size, 5);
        assert_eq!(
            by_name["café 日本.txt"].path,
            format!("{base}/café 日本.txt")
        );
        for entry in &children {
            assert!(entry.etag.is_some(), "{} has an ETag", entry.path);
            assert!(entry.file_id.is_some(), "{} has a file id", entry.path);
            assert!(
                entry.permissions.is_some(),
                "{} has permissions",
                entry.path
            );
            assert!(entry.mtime.is_some(), "{} has an mtime", entry.path);
        }

        // list_tree: everything, each folder before its contents.
        let tree = server.client.list_tree(base).await.unwrap();
        let paths: Vec<&str> = tree.iter().map(|e| e.path.as_str()).collect();
        let sub = format!("{base}/Sub Folder");
        let deeper = format!("{sub}/Deeper");
        let nested = format!("{deeper}/nested.txt");
        assert_eq!(tree.len(), 6, "{paths:?}");
        let pos = |p: &str| paths.iter().position(|x| *x == p).unwrap();
        assert!(
            pos(&sub) < pos(&deeper) && pos(&deeper) < pos(&nested),
            "{paths:?}"
        );

        // stat: a file, a folder, the root, and a missing path.
        let file = server.client.stat(&nested).await.unwrap().unwrap();
        assert_eq!(file.size, 6);
        assert_eq!(file.file_id, tree[pos(&nested)].file_id);
        let folder = server
            .client
            .stat(&format!("{sub}/"))
            .await
            .unwrap()
            .unwrap();
        assert!(folder.is_folder());
        assert_eq!(folder.path, sub);
        let odd = server
            .client
            .stat(&format!("{base}/hash#and?query%pct &amp.txt"))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(odd.size, 1);
        assert!(server.client.stat("/").await.unwrap().unwrap().is_folder());
        assert_eq!(
            server
                .client
                .stat(&format!("{base}/missing.txt"))
                .await
                .unwrap(),
            None
        );

        // The library's own upload and folder functions keep awkward names intact
        // (# ? % used to be cut off or misread when building the request URL).
        let dir = format!("{base}/Up #1/Sub?2 50%");
        server.client.create_folder_all(&dir).await.unwrap();
        let single = format!("{dir}/a#b?c%41.txt");
        server
            .client
            .upload_reader(&b"single put"[..], &single, Some(10), None)
            .await
            .unwrap();
        let local =
            std::env::temp_dir().join(format!("nut-listing-chunked-{}", std::process::id()));
        std::fs::write(&local, b"chunked upload").unwrap();
        let chunked = format!("{dir}/chunked #%3F.bin");
        let uploaded = server
            .client
            .upload_file_chunked(&local, &chunked, 14, None)
            .await;
        let _ = std::fs::remove_file(&local);
        uploaded.unwrap();

        let names: Vec<String> = server
            .client
            .list_folder(&dir)
            .await
            .unwrap()
            .iter()
            .map(|e| e.name().to_string())
            .collect();
        assert_eq!(names.len(), 2, "{names:?}");
        assert_eq!(server.client.stat(&single).await.unwrap().unwrap().size, 10);
        assert_eq!(
            server.client.stat(&chunked).await.unwrap().unwrap().size,
            14
        );
        let truncated = format!("{dir}/a");
        assert_eq!(
            server.client.stat(&truncated).await.unwrap(),
            None,
            "no file named 'a'"
        );

        // Listing a missing folder or a file fails.
        assert!(
            server
                .client
                .list_folder(&format!("{base}/missing"))
                .await
                .is_err()
        );
        assert!(
            server
                .client
                .list_folder(&format!("{base}/plain.txt"))
                .await
                .is_err()
        );
    }
}

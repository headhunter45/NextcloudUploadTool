//! Uses the exported API the way an app does: `SecretStore`, `LocalFs` and `SyncListener`
//! are implemented here, and a small in-process server stands in for Nextcloud.

use std::collections::BTreeMap;
use std::future::Future;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mobile_ffi::*;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};

/// Logs in with an email address, which is not the user ID in file paths.
const USER: &str = "tom@example.com";
/// With characters that are not allowed in a header, as a device name may have.
const USER_AGENT: &str = "Folder Sync (Zoë\u{2019}s\nphone)";
const PASSWORD: &str = "app-password";
/// `tom@example.com:app-password`, encoded for HTTP basic authentication.
const BASIC_AUTH: &str = "Basic dG9tQGV4YW1wbGUuY29tOmFwcC1wYXNzd29yZA==";
const FILES: &str = "/remote.php/dav/files/tom";

// --- The app's side ---

#[derive(Default)]
struct Secrets {
    map: Mutex<BTreeMap<String, String>>,
    broken: AtomicBool,
}

impl Secrets {
    fn check(&self) -> Result<(), SecretStoreError> {
        if self.broken.load(Ordering::SeqCst) {
            return Err(SecretStoreError::Failed {
                reason: "keystore locked".into(),
            });
        }
        Ok(())
    }
}

impl SecretStore for Secrets {
    fn get(&self, key: String) -> Result<Option<String>, SecretStoreError> {
        self.check()?;
        Ok(self.map.lock().unwrap().get(&key).cloned())
    }
    fn set(&self, key: String, secret: String) -> Result<(), SecretStoreError> {
        self.check()?;
        self.map.lock().unwrap().insert(key, secret);
        Ok(())
    }
    fn delete(&self, key: String) -> Result<(), SecretStoreError> {
        self.map.lock().unwrap().remove(&key);
        Ok(())
    }
}

type Files = Arc<Mutex<BTreeMap<String, (Vec<u8>, i64)>>>;

/// A flat folder in memory, without file system paths (as with Android content URIs).
#[derive(Default)]
struct MemoryFs {
    files: Files,
    open_readers: Arc<AtomicUsize>,
    aborted: Arc<AtomicUsize>,
    fail_commit: AtomicBool,
}

impl MemoryFs {
    fn put(&self, path: &str, data: &[u8], mtime: i64) {
        let mut files = self.files.lock().unwrap();
        files.insert(path.into(), (data.to_vec(), mtime));
    }

    fn get(&self, path: &str) -> Option<Vec<u8>> {
        Some(self.files.lock().unwrap().get(path)?.0.clone())
    }
}

fn file_entry(path: &str, (data, mtime): &(Vec<u8>, i64)) -> LocalEntry {
    LocalEntry {
        path: path.into(),
        kind: EntryKind::File,
        size: data.len() as u64,
        mtime: Some(*mtime),
    }
}

impl LocalFs for MemoryFs {
    fn list(&self, dir: String) -> Result<Vec<LocalEntry>, LocalFsError> {
        assert_eq!(dir, "");
        let files = self.files.lock().unwrap();
        Ok(files.iter().map(|(p, f)| file_entry(p, f)).collect())
    }
    fn stat(&self, path: String) -> Result<Option<LocalEntry>, LocalFsError> {
        if path.is_empty() {
            return Ok(Some(LocalEntry {
                path,
                kind: EntryKind::Folder,
                size: 0,
                mtime: None,
            }));
        }
        let files = self.files.lock().unwrap();
        Ok(files.get(&path).map(|f| file_entry(&path, f)))
    }
    fn open_read(&self, path: String) -> Result<Arc<dyn LocalFileReader>, LocalFsError> {
        let data = self.get(&path).ok_or(LocalFsError::NotFound)?;
        self.open_readers.fetch_add(1, Ordering::SeqCst);
        Ok(Arc::new(MemoryReader {
            rest: Mutex::new(data),
            open_readers: self.open_readers.clone(),
        }))
    }
    fn open_write(&self, path: String) -> Result<Arc<dyn LocalFileWriter>, LocalFsError> {
        Ok(Arc::new(MemoryWriter {
            path,
            data: Mutex::default(),
            files: self.files.clone(),
            aborted: self.aborted.clone(),
            fail_commit: self.fail_commit.load(Ordering::SeqCst),
        }))
    }
    fn delete(&self, path: String) -> Result<(), LocalFsError> {
        self.files.lock().unwrap().remove(&path);
        Ok(())
    }
    fn mkdir(&self, _path: String) -> Result<(), LocalFsError> {
        Ok(())
    }
    fn set_mtime(&self, path: String, mtime: i64) -> Result<(), LocalFsError> {
        let mut files = self.files.lock().unwrap();
        files.get_mut(&path).ok_or(LocalFsError::NotFound)?.1 = mtime;
        Ok(())
    }
    fn rename(&self, from: String, to: String) -> Result<(), LocalFsError> {
        let mut files = self.files.lock().unwrap();
        if files.contains_key(&to) {
            return Err(LocalFsError::AlreadyExists);
        }
        let file = files.remove(&from).ok_or(LocalFsError::NotFound)?;
        files.insert(to, file);
        Ok(())
    }
    fn native_path(&self, _path: String) -> Result<Option<String>, LocalFsError> {
        Ok(None)
    }
}

struct MemoryReader {
    rest: Mutex<Vec<u8>>,
    open_readers: Arc<AtomicUsize>,
}

impl LocalFileReader for MemoryReader {
    fn read(&self, max_bytes: u32) -> Result<Vec<u8>, LocalFsError> {
        let mut rest = self.rest.lock().unwrap();
        // Short reads are allowed.
        let count = rest.len().min(max_bytes as usize).min(100_000);
        Ok(rest.drain(..count).collect())
    }
    fn close_file(&self) -> Result<(), LocalFsError> {
        self.open_readers.fetch_sub(1, Ordering::SeqCst);
        Ok(())
    }
}

struct MemoryWriter {
    path: String,
    data: Mutex<Vec<u8>>,
    files: Files,
    aborted: Arc<AtomicUsize>,
    fail_commit: bool,
}

impl LocalFileWriter for MemoryWriter {
    fn write(&self, data: Vec<u8>) -> Result<(), LocalFsError> {
        self.data.lock().unwrap().extend(data);
        Ok(())
    }
    fn commit(&self, mtime: Option<i64>) -> Result<(), LocalFsError> {
        if self.fail_commit {
            return Err(LocalFsError::Other {
                reason: "disk full".into(),
            });
        }
        let data = std::mem::take(&mut *self.data.lock().unwrap());
        let mut files = self.files.lock().unwrap();
        files.insert(self.path.clone(), (data, mtime.unwrap_or(0)));
        Ok(())
    }
    fn abort(&self) -> Result<(), LocalFsError> {
        self.aborted.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

/// Records events, and throws from every call, which must not matter.
#[derive(Default)]
struct Listener(Mutex<Vec<SyncEvent>>);

impl SyncListener for Listener {
    fn on_event(&self, event: SyncEvent) -> Result<(), ListenerError> {
        self.0.lock().unwrap().push(event);
        Err(ListenerError::Failed {
            reason: "listener bug".into(),
        })
    }
}

// --- The server ---

#[derive(Default)]
struct Server {
    /// Files in `/Phone`, by name.
    files: Mutex<BTreeMap<String, Vec<u8>>>,
    /// `OC-Checksum` headers of uploads, by name, which Nextcloud stores and lists.
    checksums: Mutex<BTreeMap<String, String>>,
    /// Folders created by the test, percent-encoded.
    folders: Mutex<Vec<String>>,
    polls: AtomicUsize,
    /// Holds back downloads while set.
    hold: AtomicBool,
    held: AtomicUsize,
}

impl Server {
    async fn start() -> (Arc<Self>, String) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let server = Arc::new(Self::default());
        let (accepting, base) = (server.clone(), url.clone());
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(accepting.clone().serve(stream, base.clone()));
            }
        });
        (server, url)
    }

    async fn serve(self: Arc<Self>, stream: TcpStream, base: String) {
        let mut stream = BufReader::new(stream);
        let mut head = Vec::new();
        loop {
            let mut line = String::new();
            if stream.read_line(&mut line).await.unwrap_or(0) == 0 {
                return;
            }
            if line.trim().is_empty() {
                break;
            }
            head.push(line.trim().to_string());
        }
        let header = |name: &str| {
            head.iter().find_map(|line| {
                let (key, value) = line.split_once(": ")?;
                key.eq_ignore_ascii_case(name).then(|| value.to_string())
            })
        };
        assert_eq!(header("user-agent").unwrap(), "Folder Sync (Zosphone)");
        let mut body = vec![0; header("content-length").map_or(0, |v| v.parse().unwrap())];
        stream.read_exact(&mut body).await.unwrap();

        let mut request = head[0].split(' ');
        let (method, target) = (request.next().unwrap(), request.next().unwrap());
        let authorized = header("authorization").as_deref() == Some(BASIC_AUTH);
        if let ("PUT", Some(checksum)) = (method, header("oc-checksum")) {
            let name = target.rsplit('/').next().unwrap().to_string();
            self.checksums.lock().unwrap().insert(name, checksum);
        }
        let (status, headers, body) = self.answer(&base, method, target, authorized, body).await;
        let response = format!(
            "HTTP/1.1 {status} X\r\nConnection: close\r\nContent-Length: {}\r\n{headers}\r\n",
            body.len()
        );
        let _ = stream.write_all(response.as_bytes()).await;
        let _ = stream.write_all(&body).await;
        let _ = stream.shutdown().await;
    }

    async fn answer(
        &self,
        base: &str,
        method: &str,
        target: &str,
        authorized: bool,
        body: Vec<u8>,
    ) -> (u16, String, Vec<u8>) {
        let none = String::new;
        match (method, target) {
            ("GET", "/status.php") => {
                let status = r#"{"installed":true,"maintenance":false,"version":"35.0.4.1",
                    "versionstring":"35.0.4","edition":"","productname":"Nextcloud"}"#;
                return (200, none(), status.into());
            }
            ("POST", "/index.php/login/v2") => {
                let flow = format!(
                    r#"{{"poll":{{"token":"t0ken","endpoint":"{base}/poll"}},"login":"{base}/flow"}}"#
                );
                return (200, none(), flow.into());
            }
            ("POST", "/poll") => {
                assert_eq!(body, b"token=t0ken");
                // Approved between the first and second poll.
                if self.polls.fetch_add(1, Ordering::SeqCst) == 0 {
                    return (404, none(), b"[]".to_vec());
                }
                let granted = format!(
                    r#"{{"server":"{base}","loginName":"{USER}","appPassword":"{PASSWORD}"}}"#
                );
                return (200, none(), granted.into());
            }
            _ if !authorized => return (401, none(), Vec::new()),
            ("GET", "/ocs/v2.php/cloud/user?format=json") => {
                let user = r#"{"ocs":{"meta":{"status":"ok","statuscode":200,"message":"OK"},
                    "data":{"id":"tom","email":"tom@example.com"}}}"#;
                return (200, none(), user.into());
            }
            _ => {}
        }
        let path = target
            .strip_prefix(FILES)
            .expect(target)
            .trim_end_matches('/');
        let name = path.strip_prefix("/Phone/");
        match (method, name) {
            ("PROPFIND", None) if path.is_empty() || path == "/Phone" => {
                let mut xml = propfind_folder(path);
                if path.is_empty() {
                    xml += &propfind_folder("/Phone");
                    for folder in self.folders.lock().unwrap().iter() {
                        xml += &propfind_folder(folder);
                    }
                } else {
                    for (name, data) in self.files.lock().unwrap().iter() {
                        xml += &self.propfind_file(name, data);
                    }
                }
                (207, none(), multistatus(&xml))
            }
            ("PROPFIND", Some(name)) => match self.files.lock().unwrap().get(name) {
                Some(data) => (207, none(), multistatus(&self.propfind_file(name, data))),
                None => (404, none(), Vec::new()),
            },
            ("GET", Some(name)) => {
                self.held.fetch_add(1, Ordering::SeqCst);
                while self.hold.load(Ordering::SeqCst) {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
                let data = self.files.lock().unwrap()[name].clone();
                (200, format!("ETag: \"{}\"\r\n", etag(&data)), data)
            }
            ("PUT", Some(name)) => {
                let headers = format!("OC-ETag: \"{}\"\r\n", etag(&body));
                self.files.lock().unwrap().insert(name.into(), body);
                (201, headers, Vec::new())
            }
            ("MKCOL", None) => {
                // As Nextcloud answers for a folder that already exists.
                let mut folders = self.folders.lock().unwrap();
                let status = if folders.iter().any(|f| f == path) {
                    405
                } else {
                    201
                };
                if status == 201 {
                    folders.push(path.to_string());
                }
                (status, none(), Vec::new())
            }
            ("PROPFIND", None) => (404, none(), Vec::new()),
            _ => panic!("unexpected request: {method} {target}"),
        }
    }
}

fn etag(data: &[u8]) -> String {
    let sum: usize = data.iter().map(|b| *b as usize).sum();
    format!("{}-{sum}", data.len())
}

fn multistatus(responses: &str) -> Vec<u8> {
    format!(
        r#"<?xml version="1.0"?><d:multistatus xmlns:d="DAV:" xmlns:oc="http://owncloud.org/ns">{responses}</d:multistatus>"#
    )
    .into()
}

fn propfind_folder(path: &str) -> String {
    format!(
        "<d:response><d:href>{FILES}{path}/</d:href><d:propstat><d:prop><d:resourcetype>\
         <d:collection/></d:resourcetype><d:getetag>\"f\"</d:getetag></d:prop>\
         <d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>"
    )
}

impl Server {
    fn propfind_file(&self, name: &str, data: &[u8]) -> String {
        let checksums = match self.checksums.lock().unwrap().get(name) {
            Some(c) => format!("<oc:checksums><oc:checksum>{c}</oc:checksum></oc:checksums>"),
            None => String::new(),
        };
        format!(
            "<d:response><d:href>{FILES}/Phone/{name}</d:href><d:propstat><d:prop><d:resourcetype/>\
         <d:getcontentlength>{}</d:getcontentlength><d:getetag>\"{}\"</d:getetag>\
         <d:getlastmodified>Tue, 14 Nov 2023 22:13:20 GMT</d:getlastmodified>{checksums}</d:prop>\
         <d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>",
            data.len(),
            etag(data)
        )
    }
}

// --- Tests ---

struct App {
    core: Arc<NutCore>,
    secrets: Arc<Secrets>,
    server: Arc<Server>,
    url: String,
    dir: std::path::PathBuf,
}

impl Drop for App {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl App {
    async fn start() -> Self {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "nut-ffi-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let secrets = Arc::new(Secrets::default());
        let core = NutCore::open(
            dir.join("data").to_str().unwrap().into(),
            dir.join("cache").to_str().unwrap().into(),
            USER_AGENT.into(),
            secrets.clone(),
        )
        .await
        .unwrap();
        let (server, url) = Server::start().await;
        Self {
            core,
            secrets,
            server,
            url,
            dir,
        }
    }

    /// Adds the account and a two-way pair with `/Phone`.
    async fn with_pair() -> (Self, FolderPair) {
        let app = Self::start().await;
        let account = app
            .core
            .add_account(app.url.clone(), USER.into(), PASSWORD.into(), true)
            .await
            .unwrap();
        let pair = app
            .core
            .save_pair(FolderPair::new(
                "p1",
                account.id,
                "content://tree/1",
                "Phone/",
            ))
            .await
            .unwrap();
        assert_eq!(pair.remote_root, "/Phone");
        (app, pair)
    }

    fn sync(
        &self,
        fs: &Arc<MemoryFs>,
        dry_run: bool,
        listener: Option<Arc<dyn SyncListener>>,
    ) -> impl Future<Output = Result<SyncSummary, NutError>> + Send + 'static {
        let (core, fs) = (self.core.clone(), fs.clone());
        let options = SyncOptions {
            dry_run,
            concurrency: 1,
            choices: Vec::new(),
        };
        async move { core.sync_pair("p1".into(), fs, options, listener).await }
    }

    /// Starts a sync that is stuck in its first download.
    async fn stuck_sync(
        &self,
        fs: &Arc<MemoryFs>,
    ) -> tokio::task::JoinHandle<Result<SyncSummary, NutError>> {
        self.server.hold.store(true, Ordering::SeqCst);
        let sync = tokio::spawn(self.sync(fs, false, None));
        wait_until(|| self.server.held.load(Ordering::SeqCst) == 1).await;
        sync
    }
}

async fn wait_until(condition: impl Fn() -> bool) {
    for _ in 0..2000 {
        if condition() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("timed out");
}

#[tokio::test]
async fn logs_in_through_the_browser_and_manages_accounts() {
    let app = App::start().await;
    let core = &app.core;

    let address = app.url.strip_prefix("http://").unwrap();
    let found = core.find_server(address.into()).await.unwrap();
    assert_eq!(found.url, app.url);
    assert_eq!(found.info.version, "35.0.4");
    assert!(!found.info.maintenance);

    let login = core.start_login(app.url.clone()).await.unwrap();
    assert_eq!(login.login_url, format!("{}/flow", app.url));
    let account = core.wait_for_login(login, 30, true).await.unwrap();
    assert_eq!(account.username, USER);
    assert!(account.is_default);
    assert_eq!(app.server.polls.load(Ordering::SeqCst), 2);

    let id = account.id.clone();
    assert_eq!(app.secrets.map.lock().unwrap()[&id], PASSWORD);
    let saved = std::fs::read_to_string(app.dir.join("data/accounts.json")).unwrap();
    assert!(!saved.contains(PASSWORD), "{saved}");
    assert_eq!(core.list_accounts().await.unwrap(), [account]);

    core.test_account(id.clone()).await.unwrap();
    let root = core
        .list_remote_folder(id.clone(), "/".into())
        .await
        .unwrap();
    assert_eq!(root.len(), 1);
    assert_eq!(root[0].path, "/Phone");
    assert_eq!(root[0].kind, RemoteEntryKind::Folder);

    for _ in 0..2 {
        core.create_remote_folder(id.clone(), "/New folder".into())
            .await
            .unwrap();
    }
    let root = core
        .list_remote_folder(id.clone(), "/".into())
        .await
        .unwrap();
    assert!(root.iter().any(|e| e.path == "/New folder"), "{root:?}");

    core.set_default_account(id.clone()).await.unwrap();
    core.remove_account(id.clone()).await.unwrap();
    assert!(core.list_accounts().await.unwrap().is_empty());
    assert!(app.secrets.map.lock().unwrap().is_empty());
    let gone = core.test_account(id).await;
    assert!(matches!(gone, Err(NutError::UnknownAccount(_))), "{gone:?}");
}

#[tokio::test]
async fn login_errors_say_what_to_do() {
    let app = App::start().await;
    let core = &app.core;

    let wrong = core
        .add_account(app.url.clone(), USER.into(), "wrong".into(), true)
        .await;
    assert!(matches!(wrong, Err(NutError::Unauthorized(_))), "{wrong:?}");

    let bad_url = core.find_server("two words".into()).await;
    assert!(
        matches!(bad_url, Err(NutError::InvalidInput(_))),
        "{bad_url:?}"
    );

    let offline = core.find_server("http://127.0.0.1:1".into()).await;
    assert!(matches!(offline, Err(NutError::Network(_))), "{offline:?}");

    let login = core.start_login(app.url.clone()).await.unwrap();
    let late = core.wait_for_login(login, 1, true).await;
    assert!(matches!(late, Err(NutError::LoginTimedOut)), "{late:?}");

    app.secrets.broken.store(true, Ordering::SeqCst);
    let unsaved = core
        .add_account(app.url.clone(), USER.into(), PASSWORD.into(), true)
        .await;
    match unsaved {
        Err(NutError::SecretStore(reason)) => assert_eq!(reason, "keystore locked"),
        other => panic!("{other:?}"),
    }
    assert!(core.list_accounts().await.unwrap().is_empty());
}

#[tokio::test]
async fn syncs_both_ways_through_the_apps_file_system() {
    let (app, _) = App::with_pair().await;
    let fs = Arc::new(MemoryFs::default());
    // Larger than a chunk, so both directions need several.
    let photo: Vec<u8> = (0..700_000u32).map(|i| (i % 251) as u8).collect();
    let video: Vec<u8> = (0..600_000u32).map(|i| (i % 13) as u8).collect();
    fs.put("photo.jpg", &photo, 1_700_000_000);
    app.server
        .files
        .lock()
        .unwrap()
        .insert("video.mp4".into(), video.clone());

    let preview = app.sync(&fs, true, None).await.unwrap();
    assert!(preview.dry_run);
    assert_eq!(preview.planned.len(), 2);
    assert_eq!(fs.get("video.mp4"), None);

    let listener = Arc::new(Listener::default());
    let summary = app.sync(&fs, false, Some(listener.clone())).await.unwrap();
    assert!(summary.complete, "{summary:?}");
    assert_eq!((summary.uploaded, summary.downloaded), (1, 1));
    assert_eq!(fs.get("video.mp4").unwrap(), video);
    assert_eq!(app.server.files.lock().unwrap()["photo.jpg"], photo);
    assert_eq!(fs.open_readers.load(Ordering::SeqCst), 0, "readers closed");
    assert_eq!(fs.aborted.load(Ordering::SeqCst), 0);

    let events = listener.0.lock().unwrap().clone();
    assert!(matches!(events.first(), Some(SyncEvent::Planned { counts }) if counts.uploads == 1));
    assert!(
        events
            .iter()
            .any(|e| matches!(e, SyncEvent::Transfer { .. }))
    );
    assert!(matches!(
        events.last(),
        Some(SyncEvent::Finished { errors: 0, .. })
    ));

    let again = app.sync(&fs, true, None).await.unwrap();
    assert_eq!(again.planned, [], "nothing left to do");
}

#[tokio::test]
async fn a_failing_write_is_aborted_and_reported() {
    let (app, _) = App::with_pair().await;
    let fs = Arc::new(MemoryFs::default());
    fs.fail_commit.store(true, Ordering::SeqCst);
    app.server
        .files
        .lock()
        .unwrap()
        .insert("a.txt".into(), b"a".to_vec());

    let summary = app.sync(&fs, false, None).await.unwrap();
    assert!(!summary.complete);
    assert_eq!(summary.errors.len(), 1);
    assert!(
        summary.errors[0].message.contains("disk full"),
        "{summary:?}"
    );
    assert_eq!(fs.aborted.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_running_sync_is_exclusive_and_can_be_cancelled() {
    let (app, pair) = App::with_pair().await;
    let fs = Arc::new(MemoryFs::default());
    for name in ["a.txt", "b.txt", "c.txt"] {
        let mut files = app.server.files.lock().unwrap();
        files.insert(name.into(), b"data".to_vec());
    }
    assert!(!app.core.cancel_sync("p1".into()), "nothing is running");

    let sync = app.stuck_sync(&fs).await;
    let second = app.sync(&fs, false, None).await;
    assert!(
        matches!(second, Err(NutError::SyncInProgress(_))),
        "{second:?}"
    );
    let save = app.core.save_pair(pair).await;
    assert!(matches!(save, Err(NutError::SyncInProgress(_))), "{save:?}");
    let delete = app.core.delete_pair("p1".into()).await;
    assert!(
        matches!(delete, Err(NutError::SyncInProgress(_))),
        "{delete:?}"
    );

    assert!(app.core.cancel_sync("p1".into()));
    app.server.hold.store(false, Ordering::SeqCst);
    let summary = sync.await.unwrap().unwrap();
    assert!(summary.cancelled);
    assert_eq!((summary.downloaded, summary.not_started), (1, 2));

    // The pair is free again, and the next sync finishes the job.
    assert_eq!(app.sync(&fs, false, None).await.unwrap().downloaded, 2);
}

#[tokio::test]
async fn an_interrupted_sync_stops_at_once_and_is_resumed() {
    let (app, _) = App::with_pair().await;
    let fs = Arc::new(MemoryFs::default());
    for name in ["a.txt", "b.txt"] {
        app.server
            .files
            .lock()
            .unwrap()
            .insert(name.into(), name.into());
    }
    assert!(!app.core.interrupt_sync("p1".into()));
    let sync = app.stuck_sync(&fs).await;
    assert!(app.core.interrupt_sync("p1".into()));
    // The server still holds the download back, so this does not wait for it.
    let summary = sync.await.unwrap().unwrap();
    assert!(summary.cancelled);
    assert!(fs.files.lock().unwrap().is_empty());
    let run = app.core.pair_status("p1".into()).await.unwrap().last_run;
    assert!(run.unwrap().cancelled);

    app.server.hold.store(false, Ordering::SeqCst);
    let summary = app.sync(&fs, false, None).await.unwrap();
    assert_eq!((summary.downloaded, summary.complete), (2, true));
}

#[tokio::test]
async fn dropping_the_call_cancels_the_sync() {
    let (app, _) = App::with_pair().await;
    let fs = Arc::new(MemoryFs::default());
    for name in ["a.txt", "b.txt", "c.txt"] {
        let mut files = app.server.files.lock().unwrap();
        files.insert(name.into(), b"data".to_vec());
    }

    // What a cancelled Kotlin coroutine does.
    let sync = app.stuck_sync(&fs).await;
    sync.abort();
    assert!(sync.await.unwrap_err().is_cancelled());
    app.server.hold.store(false, Ordering::SeqCst);

    wait_until(|| !app.core.cancel_sync("p1".into())).await;
    let done = fs.files.lock().unwrap().len();
    assert_eq!(
        done, 1,
        "the running download finished, the others never started"
    );
}

#[tokio::test]
async fn pairs_are_checked_and_forget_their_state_when_a_folder_changes() {
    let (app, pair) = App::with_pair().await;
    let core = &app.core;
    let fs = Arc::new(MemoryFs::default());
    app.server
        .files
        .lock()
        .unwrap()
        .insert("a.txt".into(), b"a".to_vec());
    app.sync(&fs, false, None).await.unwrap();

    let mut invalid = pair.clone();
    invalid.filters = vec![FilterRule::exclude("[")];
    let result = core.save_pair(invalid).await;
    assert!(
        matches!(result, Err(NutError::InvalidInput(_))),
        "{result:?}"
    );
    let mut orphan = pair.clone();
    orphan.account_id = "nobody@nowhere".into();
    let result = core.save_pair(orphan).await;
    assert!(
        matches!(result, Err(NutError::UnknownAccount(_))),
        "{result:?}"
    );

    // The user points the pair at another, empty folder. With the old state kept, the
    // server's file would count as deleted locally and be deleted.
    let mut moved = pair.clone();
    moved.local_root = "content://tree/2".into();
    core.save_pair(moved.clone()).await.unwrap();
    let empty = Arc::new(MemoryFs::default());
    let plan = app.sync(&empty, true, None).await.unwrap().planned;
    assert!(
        matches!(&plan[..], [Action::Download { path, .. }] if path == "a.txt"),
        "{plan:?}"
    );

    assert_eq!(
        core.get_pair("p1".into()).await.unwrap(),
        Some(moved.clone())
    );
    assert_eq!(core.list_pairs().await.unwrap(), [moved]);
    core.delete_pair("p1".into()).await.unwrap();
    assert!(core.list_pairs().await.unwrap().is_empty());
    let result = app.sync(&empty, false, None).await;
    assert!(
        matches!(result, Err(NutError::UnknownPair(_))),
        "{result:?}"
    );
}

#[tokio::test]
async fn syncs_are_remembered_with_their_conflicts() {
    let (app, mut pair) = App::with_pair().await;
    pair.conflict_policy = ConflictPolicy::Defer;
    app.core.save_pair(pair.clone()).await.unwrap();
    let status = || app.core.pair_status("p1".into());
    assert_eq!(status().await.unwrap().last_run, None);

    let fs = Arc::new(MemoryFs::default());
    fs.put("note.txt", b"mine", 1_700_000_000);
    let theirs = ("note.txt".to_string(), b"theirs".to_vec());
    app.server.files.lock().unwrap().extend([theirs]);
    app.sync(&fs, true, None).await.unwrap();
    assert_eq!(status().await.unwrap().last_run, None, "only a preview");

    app.sync(&fs, false, None).await.unwrap();
    let open = status().await.unwrap();
    let run = open.last_run.unwrap();
    assert!(run.started_at > 1_700_000_000 && run.finished_at >= run.started_at);
    assert_eq!((run.conflicts_open, run.conflicts_resolved), (1, 0));
    let conflict = open.open_conflicts[0].clone();
    assert_eq!(conflict.path, "note.txt");
    assert_eq!(conflict.remote.as_ref().unwrap().size, 6);

    // A failure is remembered too, and leaves the conflicts alone.
    app.secrets.broken.store(true, Ordering::SeqCst);
    app.sync(&fs, false, None).await.unwrap_err();
    app.secrets.broken.store(false, Ordering::SeqCst);
    let failed = status().await.unwrap();
    let failure = failed.last_run.unwrap().failure.unwrap();
    assert_eq!(failure.kind, FailureKind::LoginNeeded);
    assert_eq!(failed.open_conflicts.len(), 1);

    let options = SyncOptions {
        dry_run: false,
        concurrency: 1,
        choices: vec![ConflictChoice {
            conflict,
            resolution: Resolution::UseLocal,
        }],
    };
    let summary = app.core.sync_pair("p1".into(), fs.clone(), options, None);
    assert!(summary.await.unwrap().complete);
    assert_eq!(app.server.files.lock().unwrap()["note.txt"], b"mine");
    assert_eq!(status().await.unwrap().open_conflicts, []);
    let runs = app.core.list_runs("p1".into(), 10).await.unwrap();
    assert_eq!(runs.len(), 3);
    assert_eq!(runs[0].conflicts_resolved, 1);
}

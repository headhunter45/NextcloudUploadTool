//! `nut sync` against a real Nextcloud server.
//!
//! Runs only when `NEXTCLOUD_TEST_URL` is set, as `scripts/run-integration-tests.sh` does.
//! Without it the test returns early and passes. (The mock server in `cli_integration.rs`
//! cannot answer folder listings, which syncing needs.)

use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use nextcloud_client::{ClientConfig, NextcloudClient, UploadParams};
use serde_json::Value;

struct Server {
    url: String,
    user: String,
    pass: String,
}

fn server() -> Option<Server> {
    let url = std::env::var("NEXTCLOUD_TEST_URL").ok()?;
    let url = url.trim().trim_end_matches('/').to_string();
    if url.is_empty() {
        return None;
    }
    Some(Server {
        url,
        user: std::env::var("NEXTCLOUD_TEST_USER").unwrap_or_else(|_| "admin".into()),
        pass: std::env::var("NEXTCLOUD_TEST_APP_PASSWORD")
            .or_else(|_| std::env::var("NEXTCLOUD_TEST_PASS"))
            .unwrap_or_else(|_| "AdminTestPass!2026".into()),
    })
}

struct Env {
    client: NextcloudClient,
    config_dir: PathBuf,
    local: PathBuf,
    remote: String,
}

/// The filters every run passes, so the pair's rules stay the same between runs.
const FILTERS: [&str; 4] = ["--include", "keep.log", "--exclude", "*.log"];

impl Env {
    fn nut(&self, args: &[&str]) -> (i32, String, String) {
        let output = Command::new(env!("CARGO_BIN_EXE_nut"))
            .args(args)
            .env("NUT_CONFIG_DIR", &self.config_dir)
            .env("NUT_DISABLE_KEYRING", "1")
            .env("NO_PROXY", "127.0.0.1,localhost")
            .env("no_proxy", "127.0.0.1,localhost")
            .output()
            .expect("run nut");
        (
            output.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&output.stdout).into_owned(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        )
    }

    fn sync(&self, extra: &[&str]) -> (i32, String, String) {
        let local = self.local.to_str().unwrap();
        let mut args = vec!["sync"];
        args.extend(FILTERS);
        args.extend(extra);
        args.extend([local, self.remote.as_str()]);
        self.nut(&args)
    }

    /// Runs `nut sync --json` and returns the exit status and the parsed report.
    fn sync_json(&self, extra: &[&str]) -> (i32, Value) {
        let mut args = vec!["--json"];
        args.extend(extra);
        let (code, stdout, stderr) = self.sync(&args);
        let report: Value = serde_json::from_str(&stdout)
            .unwrap_or_else(|e| panic!("bad JSON ({e}):\n{stdout}\nstderr:\n{stderr}"));
        assert_eq!(report["exit_code"], code, "{report:#}");
        (code, report)
    }

    /// Requires a dry run to plan nothing but state bookkeeping.
    fn assert_in_sync(&self) {
        let (code, report) = self.sync_json(&["-n"]);
        assert_eq!(code, 0, "{report:#}");
        let actions = report["summary"]["plan"]["actions"].as_array().unwrap();
        let pending: Vec<&Value> = actions
            .iter()
            .filter(|a| !matches!(a["action"].as_str(), Some("record_state" | "forget_state")))
            .collect();
        assert!(pending.is_empty(), "expected nothing to do: {pending:#?}");
    }

    fn write(&self, path: &str, data: &str) {
        let full = self.local.join(path);
        fs::create_dir_all(full.parent().unwrap()).unwrap();
        fs::write(full, data).unwrap();
    }

    async fn remote_put(&self, path: &str, data: &str) {
        self.client
            .upload_reader_with(
                std::io::Cursor::new(data.as_bytes().to_vec()),
                &format!("{}/{path}", self.remote),
                data.len() as u64,
                &UploadParams::default(),
            )
            .await
            .unwrap();
    }

    async fn remote_exists(&self, path: &str) -> bool {
        self.client
            .stat(&format!("{}/{path}", self.remote))
            .await
            .unwrap()
            .is_some()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn nut_sync_on_a_real_server() {
    let Some(server) = server() else {
        eprintln!("NEXTCLOUD_TEST_URL is not set; skipping the nut sync integration test");
        return;
    };
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let tag = format!("{}-{nanos}", std::process::id());
    let base = std::env::temp_dir().join(format!("nut-cli-sync-it-{tag}"));
    let env = Env {
        client: NextcloudClient::new(
            ClientConfig::with_credentials(&server.url, &server.user, &server.pass).unwrap(),
        )
        .unwrap(),
        config_dir: base.join("config"),
        local: base.join("local folder"),
        remote: format!("/IntegrationTests/CliSync-{tag}"),
    };
    fs::create_dir_all(&env.local).unwrap();

    let (code, out, err) = env.nut(&["login", &server.url, "-u", &server.user, "-p", &server.pass]);
    assert_eq!(code, 0, "login failed:\n{out}\n{err}");

    // The checks run in their own task so a failure still reaches the cleanup below.
    let env = Arc::new(env);
    let outcome = {
        let env = env.clone();
        tokio::spawn(async move { check(&env).await })
    }
    .await;
    let _ = env.client.delete(&env.remote).await;
    let _ = fs::remove_dir_all(&base);
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic.into_panic());
    }
}

async fn check(env: &Env) {
    // First run: creates the remote folder and uploads everything the filters allow.
    env.write("hello.txt", "hello");
    env.write("nested/ünïcode file #1.txt", "unicode");
    env.write("skip.log", "skipped");
    env.write("keep.log", "kept");
    let (code, report) = env.sync_json(&[]);
    assert_eq!(code, 0, "{report:#}");
    let summary = &report["summary"];
    assert_eq!(summary["uploaded"], 3, "{report:#}");
    assert_eq!(report["mode"], "two_way");
    assert_eq!(report["remote"], env.remote.as_str());
    let state_db = PathBuf::from(report["state_db"].as_str().unwrap());
    assert!(
        state_db.starts_with(&env.config_dir),
        "{}",
        state_db.display()
    );
    assert!(state_db.exists());
    assert!(env.remote_exists("nested/ünïcode file #1.txt").await);
    assert!(env.remote_exists("keep.log").await);
    assert!(
        !env.remote_exists("skip.log").await,
        "--exclude was ignored"
    );
    env.assert_in_sync();

    // -i lists each change; the human summary follows.
    env.write("new.txt", "new");
    let (code, out, err) = env.sync(&["-i"]);
    assert_eq!(code, 0, "{out}\n{err}");
    assert!(out.contains("> upload        new.txt (3 B)"), "{out}");
    assert!(out.contains("1 uploaded"), "{out}");

    // A dry run changes nothing.
    env.write("dry.txt", "dry");
    let (code, out, _) = env.sync(&["-n"]);
    assert_eq!(code, 0);
    assert!(out.contains("> upload        dry.txt"), "{out}");
    assert!(!env.remote_exists("dry.txt").await);
    let (code, _, _) = env.sync(&["-q"]);
    assert_eq!(code, 0);

    // A file changed on both sides: deferring leaves it and exits 4; keep-both keeps the
    // server's version under the name and the local one as a conflict copy.
    // (Different lengths: a same-size file with the same modification time on both sides
    // counts as already in sync.)
    env.remote_put("hello.txt", "server edit").await;
    env.write("hello.txt", "a longer local edit");
    let (code, out, _) = env.sync(&["--conflict", "defer"]);
    assert_eq!(code, 4, "{out}");
    assert!(out.contains("conflict hello.txt"), "{out}");
    assert_eq!(
        fs::read_to_string(env.local.join("hello.txt")).unwrap(),
        "a longer local edit"
    );

    let (code, report) = env.sync_json(&[]);
    assert_eq!(code, 0, "{report:#}");
    let copy = report["summary"]["conflicts"][0]["conflict_copy"]
        .as_str()
        .expect("a conflict copy")
        .to_string();
    assert!(copy.starts_with("hello (conflict "), "{copy}");
    assert_eq!(
        fs::read_to_string(env.local.join("hello.txt")).unwrap(),
        "server edit"
    );
    assert_eq!(
        fs::read_to_string(env.local.join(&copy)).unwrap(),
        "a longer local edit"
    );
    let (code, _, _) = env.sync(&[]);
    assert_eq!(code, 0);
    assert!(
        env.remote_exists(&copy).await,
        "the conflict copy is uploaded next"
    );
    env.assert_in_sync();

    // Deletes propagate only with --delete.
    fs::remove_file(env.local.join("new.txt")).unwrap();
    let (code, report) = env.sync_json(&["-n", "--delete"]);
    assert_eq!(code, 0);
    assert_eq!(
        report["summary"]["plan"]["actions"][0]["action"],
        "delete_remote"
    );
    let (code, report) = env.sync_json(&["--delete"]);
    assert_eq!(code, 0, "{report:#}");
    assert_eq!(report["summary"]["deleted_remote"], 1, "{report:#}");
    assert!(!env.remote_exists("new.txt").await);

    // A second run of the same pair is refused while the first holds the lock.
    let lock = File::options()
        .write(true)
        .open(state_db.with_extension("lock"))
        .unwrap();
    lock.try_lock().unwrap();
    let (code, _, err) = env.sync(&[]);
    assert_eq!(code, 5, "{err}");
    assert!(err.contains("already running"), "{err}");
    drop(lock);
    env.assert_in_sync();

    // The same folder written differently is the same pair.
    let dotted: &Path = &env.local.join("nested/..");
    let (code, report) = {
        let mut args = vec!["sync", "--json", "-n"];
        args.extend(FILTERS);
        args.extend([dotted.to_str().unwrap(), env.remote.as_str()]);
        let (code, out, _) = env.nut(&args);
        (code, serde_json::from_str::<Value>(&out).unwrap())
    };
    assert_eq!(code, 0);
    assert_eq!(report["state_db"], state_db.to_str().unwrap());
}

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use nextcloud_client::{
    AccountCredentials, AccountStore, ClientConfig, NextcloudClient, NextcloudError,
    discover_server, initiate_login_flow, normalize_remote_path, poll_login_flow,
};
use nextcloud_sync::{CancelFlag, StateDb};
use tokio::sync::Notify;
use tokio::time::{Instant, sleep};

use crate::error::{NutError, Result};
use crate::local_fs::{ForeignFs, LocalFs};
use crate::runtime::{blocking, run, run_detached};
use crate::secrets::{ForeignSecrets, SecretStore};
use crate::types::*;

const LOGIN_POLL_INTERVAL: Duration = Duration::from_secs(2);
const STATE_DB_NAME: &str = "sync-state.db";

/// Accounts, folder pairs and syncing. Create one per app and share it: it is what keeps
/// two syncs of the same pair from running at once.
#[derive(uniffi::Object)]
pub struct NutCore {
    accounts: Arc<Accounts>,
    db: Arc<StateDb>,
    cache_dir: PathBuf,
    running: Arc<Running>,
}

#[uniffi::export]
impl NutCore {
    /// Opens the app's data, creating it on first use.
    ///
    /// `data_dir` holds the account list and sync state, and should not be backed up to
    /// other devices. `cache_dir` holds downloads until they are complete.
    /// `user_agent` names the app and device; Nextcloud shows it when the user approves a
    /// login and in the list of connected devices.
    #[uniffi::constructor]
    pub async fn open(
        data_dir: String,
        cache_dir: String,
        user_agent: String,
        secrets: Arc<dyn SecretStore>,
    ) -> Result<Arc<Self>> {
        blocking(move || {
            let (data_dir, cache_dir) = (PathBuf::from(data_dir), PathBuf::from(cache_dir));
            for dir in [&data_dir, &cache_dir] {
                std::fs::create_dir_all(dir).map_err(|e| {
                    NutError::LocalStorage(format!("Cannot create '{}': {e}", dir.display()))
                })?;
            }
            let db = StateDb::open(data_dir.join(STATE_DB_NAME))?;
            let store = AccountStore::new(data_dir, Some(Arc::new(ForeignSecrets(secrets))))
                .without_plaintext_fallback();
            Ok(Arc::new(Self {
                accounts: Arc::new(Accounts {
                    store: Mutex::new(store),
                    // Header values must be ASCII, but device names may not be.
                    user_agent: user_agent
                        .chars()
                        .filter(|c| matches!(c, ' '..='~'))
                        .collect(),
                }),
                db: Arc::new(db),
                cache_dir,
                running: Arc::default(),
            }))
        })
        .await
    }

    // --- Login and accounts ---

    /// Finds the Nextcloud server at an address the user typed, such as `cloud.example.com`
    /// or the address of a page copied from a browser. Without a scheme `https` is tried
    /// before `http`, and without a path the `nextcloud` folder is tried too.
    ///
    /// If the result starts with `http://` and the user did not type that, ask them before
    /// logging in: their password would travel unencrypted.
    pub async fn find_server(&self, address: String) -> Result<FoundServer> {
        let accounts = self.accounts.clone();
        run(async move {
            let found = discover_server(&address, &accounts.user_agent).await?;
            Ok(FoundServer {
                url: found.url.as_str().trim_end_matches('/').to_string(),
                info: found.status.into(),
            })
        })
        .await
    }

    /// Starts a browser login (Login Flow v2). Open the result's `login_url` for the user,
    /// then call `wait_for_login`.
    pub async fn start_login(&self, server_url: String) -> Result<PendingLogin> {
        let client = self.accounts.new_client(&server_url, None)?;
        run(async move {
            let flow = initiate_login_flow(client.http(), &client.config().server_url).await?;
            Ok(PendingLogin {
                login_url: flow.login,
                poll_endpoint: flow.poll.endpoint,
                poll_token: flow.poll.token,
            })
        })
        .await
    }

    /// Waits until the user approves `login` in the browser, then saves the account.
    /// Connection problems meanwhile are ignored, as phones lose the network when switching
    /// apps. Throws `LoginTimedOut` after `timeout_seconds`.
    pub async fn wait_for_login(
        &self,
        login: PendingLogin,
        timeout_seconds: u32,
        make_default: bool,
    ) -> Result<Account> {
        let client = self.accounts.new_client(&login.poll_endpoint, None)?;
        let accounts = self.accounts.clone();
        run(async move {
            let deadline = Instant::now() + Duration::from_secs(timeout_seconds.into());
            let mut granted = None;
            loop {
                let attempt = async {
                    if granted.is_none() {
                        granted =
                            poll_login_flow(client.http(), &login.poll_endpoint, &login.poll_token)
                                .await?;
                    }
                    // The server hands out the password only once, so it is kept in case the
                    // connection fails now.
                    let Some(login) = &granted else {
                        return Ok(None);
                    };
                    accounts
                        .connect(
                            &login.server,
                            &login.login_name,
                            &login.app_password,
                            make_default,
                        )
                        .await
                        .map(Some)
                };
                match attempt.await {
                    Ok(Some(account)) => return Ok(account),
                    Ok(None) | Err(NutError::Network(_)) => {}
                    Err(e) => return Err(e),
                }
                if Instant::now() + LOGIN_POLL_INTERVAL > deadline {
                    return Err(NutError::LoginTimedOut);
                }
                sleep(LOGIN_POLL_INTERVAL).await;
            }
        })
        .await
    }

    /// Adds an account with an app password the user typed in, after checking that it works.
    pub async fn add_account(
        &self,
        server_url: String,
        username: String,
        app_password: String,
        make_default: bool,
    ) -> Result<Account> {
        let accounts = self.accounts.clone();
        run(async move {
            accounts
                .connect(&server_url, &username, &app_password, make_default)
                .await
        })
        .await
    }

    pub async fn list_accounts(&self) -> Result<Vec<Account>> {
        self.with_accounts(|store| {
            Ok(store
                .list_accounts()?
                .into_iter()
                .map(Account::from)
                .collect())
        })
        .await
    }

    pub async fn set_default_account(&self, account_id: String) -> Result<()> {
        self.with_accounts(move |store| {
            require_account(store, &account_id)?;
            Ok(store.set_default_account(&account_id)?)
        })
        .await
    }

    /// Removes an account and its password from this device. Its folder pairs stay, and
    /// fail to sync until the account is added again or they are deleted.
    pub async fn remove_account(&self, account_id: String) -> Result<()> {
        self.with_accounts(move |store| {
            require_account(store, &account_id)?;
            Ok(store.delete_account(&account_id)?)
        })
        .await
    }

    /// Checks that the server is reachable and still accepts the account's password.
    pub async fn test_account(&self, account_id: String) -> Result<ServerInfo> {
        let accounts = self.accounts.clone();
        run(async move {
            let client = accounts.client(account_id).await?;
            Ok(client.test_connection().await?.into())
        })
        .await
    }

    // --- Remote files ---

    /// Lists the files and folders directly inside the remote folder at `path` (`/` for the
    /// user's files root).
    pub async fn list_remote_folder(
        &self,
        account_id: String,
        path: String,
    ) -> Result<Vec<RemoteEntry>> {
        let accounts = self.accounts.clone();
        run(async move {
            let client = accounts.client(account_id).await?;
            Ok(client.list_folder(&path).await?)
        })
        .await
    }

    /// Creates the remote folder at `path`, whose parent must exist. Succeeds if the folder
    /// already exists.
    pub async fn create_remote_folder(&self, account_id: String, path: String) -> Result<()> {
        let accounts = self.accounts.clone();
        run(async move {
            let client = accounts.client(account_id).await?;
            Ok(client.create_folder(&path).await?)
        })
        .await
    }

    // --- Folder pairs ---

    pub async fn list_pairs(&self) -> Result<Vec<FolderPair>> {
        let db = self.db.clone();
        blocking(move || Ok(db.pairs()?)).await
    }

    pub async fn get_pair(&self, pair_id: String) -> Result<Option<FolderPair>> {
        let db = self.db.clone();
        blocking(move || Ok(db.pair(&pair_id)?)).await
    }

    /// Creates the pair, or replaces the one with the same id, and returns it as saved.
    ///
    /// Changing a pair's account or either folder makes the next sync a first sync, so
    /// files missing from the new folder are not mistaken for deleted ones.
    pub async fn save_pair(&self, mut pair: FolderPair) -> Result<FolderPair> {
        let (db, accounts, running) =
            (self.db.clone(), self.accounts.clone(), self.running.clone());
        blocking(move || {
            if pair.id.is_empty() || pair.local_root.is_empty() {
                return Err(NutError::InvalidInput(
                    "A folder pair needs an id and a local folder".into(),
                ));
            }
            pair.filter_set()?;
            pair.remote_root = normalize_remote_path(&pair.remote_root);
            require_account(&accounts.lock(), &pair.account_id)?;

            let _claim = running.claim(&pair.id)?;
            if let Some(old) = db.pair(&pair.id)?
                && (&old.account_id, &old.local_root, &old.remote_root)
                    != (&pair.account_id, &pair.local_root, &pair.remote_root)
            {
                // Before saving, so a crash in between cannot leave old state with new folders.
                db.forget(&pair.id, "")?;
                db.clear_open_conflicts(&pair.id)?;
            }
            db.save_pair(&pair)?;
            Ok(pair)
        })
        .await
    }

    /// Whether the device folder has changes that a sync would send to the server. This only
    /// compares the folder with what the last sync recorded, and works offline.
    pub async fn has_changes_to_send(
        &self,
        pair_id: String,
        local_fs: Arc<dyn LocalFs>,
    ) -> Result<bool> {
        let db = self.db.clone();
        run(async move {
            let pair = db.pair(&pair_id)?.ok_or(NutError::UnknownPair(pair_id))?;
            let local = Arc::new(ForeignFs(local_fs));
            Ok(nextcloud_sync::has_changes_to_send(local, &db, &pair).await?)
        })
        .await
    }

    /// The pair's last sync, and the conflicts waiting for the user.
    pub async fn pair_status(&self, pair_id: String) -> Result<PairStatus> {
        let db = self.db.clone();
        blocking(move || {
            Ok(PairStatus {
                last_run: db.runs(&pair_id, 1)?.pop(),
                open_conflicts: db.open_conflicts(&pair_id)?,
            })
        })
        .await
    }

    /// The pair's past syncs, latest first. Only the last 100 are kept.
    pub async fn list_runs(&self, pair_id: String, limit: u32) -> Result<Vec<SyncRun>> {
        let db = self.db.clone();
        blocking(move || Ok(db.runs(&pair_id, limit)?)).await
    }

    /// Deletes the pair, its sync state and its history. The files on both sides stay.
    pub async fn delete_pair(&self, pair_id: String) -> Result<()> {
        let (db, running) = (self.db.clone(), self.running.clone());
        blocking(move || {
            let _claim = running.claim(&pair_id)?;
            Ok(db.delete_pair(&pair_id)?)
        })
        .await
    }

    // --- Syncing ---

    /// Syncs a pair once. `local_fs` gives access to the pair's `local_root`.
    ///
    /// Problems with single files are reported in the summary; an exception means the sync
    /// could not run. Either way, unless it was a dry run, `pair_status` and `list_runs` show
    /// the result. Throws `SyncInProgress` if the pair is already being synced.
    #[uniffi::method(default(listener = None))]
    pub async fn sync_pair(
        &self,
        pair_id: String,
        local_fs: Arc<dyn LocalFs>,
        options: SyncOptions,
        listener: Option<Arc<dyn SyncListener>>,
    ) -> Result<SyncSummary> {
        let claim = self.running.claim(&pair_id)?;
        // If the caller goes away, stop the way cancel_sync does instead of mid-transfer.
        let _cancel = CancelOnDrop(claim.stop.cancel.clone());
        let (accounts, db, cache_dir) = (
            self.accounts.clone(),
            self.db.clone(),
            self.cache_dir.clone(),
        );
        run_detached(async move {
            let pair = db.pair(&pair_id)?.ok_or(NutError::UnknownPair(pair_id))?;
            let started_at = unix_now();
            let options = nextcloud_sync::SyncOptions {
                dry_run: options.dry_run,
                concurrency: options.concurrency.max(1) as usize,
                events: listener.map(|listener| -> nextcloud_sync::EventCallback {
                    Arc::new(move |event: nextcloud_sync::SyncEvent| {
                        let _ = listener.on_event(event.into());
                    })
                }),
                cancel: claim.stop.cancel.clone(),
                staging_dir: Some(cache_dir),
                choices: options.choices,
            };
            let mut interrupted = false;
            let result: Result<nextcloud_sync::RunSummary> = async {
                let client = accounts.client(pair.account_id.clone()).await?;
                let local = Arc::new(ForeignFs(local_fs));
                tokio::select! {
                    result = nextcloud_sync::sync_pair(&client, local, &db, &pair, &options) => {
                        Ok(result?)
                    }
                    () = claim.stop.interrupt.notified() => {
                        interrupted = true;
                        Ok(nextcloud_sync::RunSummary {
                            dry_run: options.dry_run,
                            cancelled: true,
                            ..Default::default()
                        })
                    }
                }
            }
            .await;

            if !options.dry_run {
                match &result {
                    Ok(summary) => {
                        let run = SyncRun::finished(started_at, unix_now(), summary);
                        // An interrupted run does not know the conflicts.
                        let conflicts = (!interrupted).then_some(summary.open_conflicts.as_slice());
                        db.record_run(&pair.id, &run, conflicts)?;
                    }
                    Err(e) => {
                        let run = SyncRun::failed(started_at, unix_now(), e.into());
                        // The error itself matters more than failing to remember it.
                        let _ = db.record_run(&pair.id, &run, None);
                    }
                }
            }
            drop(claim);
            Ok(result?.into())
        })
        .await
    }

    /// Asks a running sync of the pair to stop. Transfers already running finish first;
    /// `sync_pair` then returns with `cancelled` set. Returns false if none is running.
    pub fn cancel_sync(&self, pair_id: String) -> bool {
        self.running.cancel(&pair_id)
    }

    /// Stops a running sync of the pair at once, abandoning the files being transferred, for
    /// when the network may no longer be used. What it did so far is not in its result, but
    /// the next sync notices and carries on from there. Returns false if none was running.
    pub fn interrupt_sync(&self, pair_id: String) -> bool {
        self.running.interrupt(&pair_id)
    }
}

impl NutCore {
    async fn with_accounts<T: Send + 'static>(
        &self,
        work: impl FnOnce(&AccountStore) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let accounts = self.accounts.clone();
        blocking(move || work(&accounts.lock())).await
    }
}

/// The account store. The lock keeps two changes from overwriting each other's.
struct Accounts {
    store: Mutex<AccountStore>,
    user_agent: String,
}

impl Accounts {
    fn lock(&self) -> MutexGuard<'_, AccountStore> {
        self.store.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn new_client(
        &self,
        server_url: &str,
        credentials: Option<AccountCredentials>,
    ) -> Result<NextcloudClient> {
        let config = ClientConfig::new(server_url, credentials)
            .map_err(|e| NutError::InvalidInput(e.to_string()))?
            .with_user_agent(&self.user_agent);
        Ok(NextcloudClient::new(config)?)
    }

    /// Checks that the login works, and saves the account.
    async fn connect(
        self: &Arc<Self>,
        server_url: &str,
        username: &str,
        app_password: &str,
        make_default: bool,
    ) -> Result<Account> {
        let credentials = AccountCredentials::new(username, app_password);
        let user_id = self
            .new_client(server_url, Some(credentials.clone()))?
            .verify_login()
            .await?;

        let (accounts, server_url) = (self.clone(), server_url.to_string());
        blocking(move || {
            let store = accounts.lock();
            let account = store
                .save_account(
                    &server_url,
                    &credentials.username,
                    &credentials.app_password,
                    make_default,
                )
                .map_err(secret_error)?;
            store.set_user_id(&account.id, &user_id)?;
            Ok(account.into())
        })
        .await
    }

    async fn client(self: &Arc<Self>, account_id: String) -> Result<NextcloudClient> {
        let accounts = self.clone();
        blocking(move || {
            let store = accounts.lock();
            require_account(&store, &account_id)?;
            let (account, credentials) = store
                .get_credentials(&account_id)
                .map_err(secret_error)?
                .ok_or_else(|| {
                    NutError::SecretStore(format!(
                        "The password for '{account_id}' is missing; log in again"
                    ))
                })?;
            accounts.new_client(&account.server_url, Some(credentials))
        })
        .await
    }
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn require_account(store: &AccountStore, id: &str) -> Result<()> {
    if store.list_accounts()?.iter().any(|a| a.id == id) {
        Ok(())
    } else {
        Err(NutError::UnknownAccount(id.into()))
    }
}

/// The store reports a failing [`SecretStore`] as `Other`.
fn secret_error(e: NextcloudError) -> NutError {
    match e {
        NextcloudError::Other(reason) => NutError::SecretStore(reason),
        e => e.into(),
    }
}

/// The pairs being synced or changed, by id.
#[derive(Default)]
struct Running(Mutex<HashMap<String, Stop>>);

/// The ways to stop a running sync.
#[derive(Clone)]
struct Stop {
    cancel: CancelFlag,
    interrupt: Arc<Notify>,
}

impl Running {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, Stop>> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn claim(self: &Arc<Self>, pair_id: &str) -> Result<Claim> {
        let mut pairs = self.lock();
        if pairs.contains_key(pair_id) {
            return Err(NutError::SyncInProgress(pair_id.into()));
        }
        let stop = Stop {
            cancel: CancelFlag::new(),
            interrupt: Arc::new(Notify::new()),
        };
        pairs.insert(pair_id.into(), stop.clone());
        Ok(Claim {
            running: self.clone(),
            pair_id: pair_id.into(),
            stop,
        })
    }

    fn cancel(&self, pair_id: &str) -> bool {
        match self.lock().get(pair_id) {
            Some(stop) => {
                stop.cancel.cancel();
                true
            }
            None => false,
        }
    }

    fn interrupt(&self, pair_id: &str) -> bool {
        match self.lock().get(pair_id) {
            Some(stop) => {
                stop.cancel.cancel();
                stop.interrupt.notify_one();
                true
            }
            None => false,
        }
    }
}

/// Exclusive use of a pair until dropped.
struct Claim {
    running: Arc<Running>,
    pair_id: String,
    stop: Stop,
}

impl Drop for Claim {
    fn drop(&mut self) {
        self.running.lock().remove(&self.pair_id);
    }
}

struct CancelOnDrop(CancelFlag);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

//! Account registry with injectable storage, usable on every platform.
//!
//! [`AccountStore`] keeps account metadata in `accounts.json` inside a directory the caller
//! chooses, and keeps app passwords in a [`SecretStore`]. When no secret store is given, or
//! storing a secret fails, the password is saved in `accounts.json` instead
//! ([`StoredAccount::fallback_password`]).
//!
//! Desktop callers usually use [`CredentialStore`](crate::credentials::CredentialStore),
//! which builds an `AccountStore` from the user's config directory and OS keyring.

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use url::Url;

use crate::client::NextcloudClient;
use crate::config::{AccountCredentials, ClientConfig};
use crate::error::{NextcloudError, Result};
use crate::secrets::SecretStore;

/// Name of the account registry file inside the config directory.
pub const ACCOUNTS_FILE_NAME: &str = "accounts.json";

/// Metadata record of a configured Nextcloud account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredAccount {
    /// Unique identifier for this account (e.g. `"tom@cloud.example.com"`).
    pub id: String,

    /// Optional user-friendly label/alias (e.g. `"Personal"`, `"Work"`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,

    /// Username for this account on Nextcloud.
    pub username: String,

    /// The user's ID on the server, if it differs from `username` (which may be an email
    /// address).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_id: Option<String>,

    /// Full server URL (e.g. `"https://cloud.example.com"`).
    pub server_url: String,

    /// Whether this is the default active account.
    #[serde(default)]
    pub is_default: bool,

    /// Fallback password storage (populated if the secret store is unavailable).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fallback_password: Option<String>,
}

impl StoredAccount {
    /// Create a new `StoredAccount` with a generated canonical ID (`username@host`).
    pub fn new(username: impl Into<String>, server_url: impl Into<String>) -> Self {
        let username = username.into();
        let server_url = server_url.into();

        let host = Url::parse(&server_url)
            .ok()
            .and_then(|u| u.host_str().map(|h| h.to_string()))
            .unwrap_or_else(|| "unknown-host".to_string());

        let id = format!("{username}@{host}");

        Self {
            id,
            label: None,
            username,
            user_id: None,
            server_url,
            is_default: false,
            fallback_password: None,
        }
    }

    /// Set a friendly label for the account.
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Key under which this account's secret is kept in the [`SecretStore`].
    pub fn keyring_key(&self) -> &str {
        &self.id
    }

    fn matches(&self, query: &str) -> bool {
        self.id == query || self.label.as_deref() == Some(query) || self.username == query
    }
}

/// Manages Nextcloud accounts stored in a caller-chosen directory, with secrets kept in an
/// optional [`SecretStore`].
#[derive(Debug, Clone)]
pub struct AccountStore {
    config_dir: PathBuf,
    secrets: Option<Arc<dyn SecretStore>>,
    plaintext_fallback: bool,
}

impl AccountStore {
    /// Creates a store that keeps `accounts.json` in `config_dir` and secrets in `secrets`.
    /// With `secrets` set to `None`, passwords are kept in `accounts.json`.
    ///
    /// The directory is created when accounts are first saved.
    pub fn new(config_dir: impl Into<PathBuf>, secrets: Option<Arc<dyn SecretStore>>) -> Self {
        Self {
            config_dir: config_dir.into(),
            secrets,
            plaintext_fallback: true,
        }
    }

    /// Never writes a password to `accounts.json`: errors from the [`SecretStore`] are
    /// returned instead of falling back. For platforms that always have a secure store
    /// (Android Keystore, iOS Keychain).
    pub fn without_plaintext_fallback(mut self) -> Self {
        self.plaintext_fallback = false;
        self
    }

    /// The directory holding `accounts.json`.
    pub fn config_dir(&self) -> &Path {
        &self.config_dir
    }

    /// Path to the `accounts.json` file.
    pub fn accounts_file_path(&self) -> PathBuf {
        self.config_dir.join(ACCOUNTS_FILE_NAME)
    }

    /// Load all stored account metadata.
    pub fn list_accounts(&self) -> Result<Vec<StoredAccount>> {
        let path = self.accounts_file_path();
        if !path.exists() {
            return Ok(Vec::new());
        }

        let content = fs::read_to_string(&path)?;
        let accounts: Vec<StoredAccount> = serde_json::from_str(&content).unwrap_or_default();
        Ok(accounts)
    }

    /// Save the complete list of account records to disk.
    pub fn save_accounts(&self, accounts: &[StoredAccount]) -> Result<()> {
        if !self.config_dir.exists() {
            fs::create_dir_all(&self.config_dir).map_err(|e| {
                NextcloudError::Other(format!("Failed to create config directory: {e}"))
            })?;
        }
        let json = serde_json::to_string_pretty(accounts)?;
        fs::write(self.accounts_file_path(), json)?;
        Ok(())
    }

    /// Find an account by ID, label, or username.
    pub fn find_account(&self, query: &str) -> Result<Option<StoredAccount>> {
        Ok(self.list_accounts()?.into_iter().find(|a| a.matches(query)))
    }

    /// Retrieve full credentials (including the app password) for an account matching `query`.
    pub fn get_credentials(
        &self,
        query: &str,
    ) -> Result<Option<(StoredAccount, AccountCredentials)>> {
        let account = match self.find_account(query)? {
            Some(a) => a,
            None => return Ok(None),
        };

        if let Some(secrets) = &self.secrets {
            // Look up by the full id (username@host), then by username alone, which older
            // versions used as the key.
            let mut found = None;
            for key in [account.keyring_key(), account.username.as_str()] {
                found = match secrets.get(key) {
                    Err(e) if !self.plaintext_fallback => return Err(e),
                    result => result.ok().flatten(),
                };
                if found.is_some() {
                    break;
                }
            }
            if let Some(password) = found {
                let credentials = AccountCredentials::new(&account.username, password)
                    .with_user_id(account.user_id.clone());
                return Ok(Some((account, credentials)));
            }
        }

        if let Some(pass) = account.fallback_password.clone() {
            let credentials = AccountCredentials::new(&account.username, pass)
                .with_user_id(account.user_id.clone());
            return Ok(Some((account, credentials)));
        }

        Ok(None)
    }

    /// Retrieve the default/active account credentials.
    pub fn get_default_credentials(&self) -> Result<Option<(StoredAccount, AccountCredentials)>> {
        let accounts = self.list_accounts()?;
        let default_account = accounts
            .iter()
            .find(|a| a.is_default)
            .or_else(|| accounts.first());

        match default_account {
            Some(acc) => match self.get_credentials(&acc.id)? {
                Some(res) => Ok(Some(res)),
                None => Err(NextcloudError::AuthenticationFailed {
                    username: acc.username.clone(),
                    message: format!(
                        "Account '{}' is registered, but its password was not found in Keychain. Please re-authenticate by running 'nut login {}'.",
                        acc.id, acc.server_url
                    ),
                }),
            },
            None => Ok(None),
        }
    }

    /// Set an account as the default active account.
    pub fn set_default_account(&self, query: &str) -> Result<()> {
        let mut accounts = self.list_accounts()?;
        let mut found = false;

        for acc in accounts.iter_mut() {
            acc.is_default = acc.matches(query);
            found |= acc.is_default;
        }

        if found {
            self.save_accounts(&accounts)
        } else {
            Err(NextcloudError::Other(format!(
                "Account '{query}' not found"
            )))
        }
    }

    /// Save or update an account with server URL and app password.
    ///
    /// The password goes to the secret store; if there is none, or storing fails, it is kept
    /// in `accounts.json` instead.
    pub fn save_account(
        &self,
        server_url: &str,
        username: &str,
        app_password: &str,
        set_as_default: bool,
    ) -> Result<StoredAccount> {
        let mut accounts = self.list_accounts()?;
        let mut new_account = StoredAccount::new(username, server_url);

        // If setting as default, clear default on existing accounts
        if set_as_default {
            for acc in &mut accounts {
                acc.is_default = false;
            }
        }

        new_account.is_default = set_as_default || accounts.is_empty();

        let secret_saved = match &self.secrets {
            Some(s) => s.set(new_account.keyring_key(), app_password),
            None => Err(NextcloudError::Other("No secret store is available".into())),
        };
        if let Err(e) = secret_saved {
            if !self.plaintext_fallback {
                return Err(e);
            }
            new_account.fallback_password = Some(app_password.to_string());
        }

        // Update existing or append new
        if let Some(existing) = accounts.iter_mut().find(|a| a.id == new_account.id) {
            existing.server_url = server_url.to_string();
            existing.fallback_password = new_account.fallback_password.clone();
            if set_as_default {
                existing.is_default = true;
            }
            new_account = existing.clone();
        } else {
            accounts.push(new_account.clone());
        }

        self.save_accounts(&accounts)?;
        Ok(new_account)
    }

    /// Record the user's ID on the server for the account with ID `account_id`.
    pub fn set_user_id(&self, account_id: &str, user_id: &str) -> Result<()> {
        let mut accounts = self.list_accounts()?;
        let account = accounts.iter_mut().find(|a| a.id == account_id).ok_or_else(|| {
            NextcloudError::Other(format!("Account '{account_id}' not found"))
        })?;
        account.user_id = (user_id != account.username).then(|| user_id.to_string());
        self.save_accounts(&accounts)
    }

    /// Look up the user's ID on the server for a saved account and store it, returning the
    /// updated account.
    ///
    /// Call this after saving the account of a browser login: the server hands out its app
    /// password only once, so it must not depend on another request succeeding.
    pub async fn resolve_user_id(&self, account_id: &str) -> Result<StoredAccount> {
        const ATTEMPTS: u32 = 3;
        let client = self.create_client_for_account(account_id)?;
        let mut attempt = 1;
        let user_id = loop {
            match client.fetch_user_id().await {
                Err(NextcloudError::Http(_)) if attempt < ATTEMPTS => {
                    attempt += 1;
                    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                }
                result => break result?,
            }
        };
        self.set_user_id(account_id, &user_id)?;
        self.find_account(account_id)?.ok_or_else(|| {
            NextcloudError::Other(format!("Account '{account_id}' not found"))
        })
    }

    /// Delete an account and its secret.
    pub fn delete_account(&self, query: &str) -> Result<()> {
        let mut accounts = self.list_accounts()?;
        let target = accounts.iter().find(|a| a.matches(query)).cloned();

        let Some(acc) = target else {
            return Err(NextcloudError::Other(format!(
                "Account '{query}' not found"
            )));
        };

        if let Some(secrets) = &self.secrets {
            let _ = secrets.delete(acc.keyring_key());
        }

        accounts.retain(|a| a.id != acc.id);

        // Ensure at least one account is marked default if accounts remain
        if !accounts.is_empty() && !accounts.iter().any(|a| a.is_default) {
            accounts[0].is_default = true;
        }

        self.save_accounts(&accounts)
    }

    /// Create an initialized `NextcloudClient` for an account matching `query`.
    pub fn create_client_for_account(&self, query: &str) -> Result<NextcloudClient> {
        let (account, creds) = self.get_credentials(query)?.ok_or_else(|| {
            NextcloudError::Other(format!(
                "No credentials found for account '{query}'. Run 'nut login' to authenticate."
            ))
        })?;

        let config = ClientConfig::new(&account.server_url, Some(creds))?;
        NextcloudClient::new(config)
    }

    /// Create an initialized `NextcloudClient` for the default account.
    pub fn create_client_for_default(&self) -> Result<NextcloudClient> {
        let (account, creds) = self.get_default_credentials()?.ok_or_else(|| {
            NextcloudError::Other("No accounts configured. Please run 'nut login <server_url>' to connect your Nextcloud instance.".into())
        })?;

        let config = ClientConfig::new(&account.server_url, Some(creds))?;
        NextcloudClient::new(config)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secrets::MemorySecretStore;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A fresh, empty directory under the system temp dir, removed on drop.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static COUNTER: AtomicUsize = AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "nut-accounts-test-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::SeqCst)
            ));
            let _ = fs::remove_dir_all(&path);
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// A secret store whose writes always fail, like an unavailable keyring.
    #[derive(Debug)]
    struct BrokenSecretStore;

    impl SecretStore for BrokenSecretStore {
        fn get(&self, _key: &str) -> Result<Option<String>> {
            Err(NextcloudError::Other("unavailable".into()))
        }
        fn set(&self, _key: &str, _secret: &str) -> Result<()> {
            Err(NextcloudError::Other("unavailable".into()))
        }
        fn delete(&self, _key: &str) -> Result<()> {
            Err(NextcloudError::Other("unavailable".into()))
        }
    }

    #[test]
    fn without_plaintext_fallback_secret_store_errors_are_returned() {
        let dir = TempDir::new();
        let store = AccountStore::new(&dir.0, Some(Arc::new(BrokenSecretStore)))
            .without_plaintext_fallback();
        assert!(store.save_account("https://cloud.example.com", "tom", "pw", true).is_err());
        assert!(!store.accounts_file_path().exists(), "nothing was written");

        // A password written by a store that may fall back is not used either.
        AccountStore::new(&dir.0, None)
            .save_account("https://cloud.example.com", "tom", "pw", true)
            .unwrap();
        assert!(store.get_credentials("tom@cloud.example.com").is_err());
    }

    #[test]
    fn user_id_is_kept_with_the_account_and_used_for_paths() {
        let dir = TempDir::new();
        let store = AccountStore::new(&dir.0, None);
        let account = store
            .save_account("https://cloud.example.com", "tom@example.com", "pw", true)
            .unwrap();
        store.set_user_id(&account.id, "tom").unwrap();
        // Logging in again keeps it.
        store.save_account("https://cloud.example.com", "tom@example.com", "pw2", true).unwrap();

        let client = store.create_client_for_account(&account.id).unwrap();
        assert_eq!(client.username(), Some("tom@example.com"));
        let files = client.webdav_url("a.txt").unwrap();
        assert_eq!(files.path(), "/remote.php/dav/files/tom/a.txt");
        let uploads = client.uploads_url("u1").unwrap();
        assert_eq!(uploads.path(), "/remote.php/dav/uploads/tom/u1/");

        store.set_user_id(&account.id, "tom@example.com").unwrap();
        assert_eq!(store.list_accounts().unwrap()[0].user_id, None);
        assert!(store.set_user_id("nobody", "x").is_err());
    }

    #[test]
    fn test_stored_account_generation() {
        let account =
            StoredAccount::new("tom", "https://cloud.example.com").with_label("Personal Cloud");

        assert_eq!(account.id, "tom@cloud.example.com");
        assert_eq!(account.label.as_deref(), Some("Personal Cloud"));
        assert_eq!(account.username, "tom");
        assert_eq!(account.server_url, "https://cloud.example.com");
        assert_eq!(account.keyring_key(), "tom@cloud.example.com");
    }

    #[test]
    fn test_stored_account_serialization() {
        let account = StoredAccount::new("tom", "https://cloud.example.com").with_label("Personal");

        let json = serde_json::to_string(&account).unwrap();
        assert!(json.contains("\"id\":\"tom@cloud.example.com\""));
        assert!(json.contains("\"label\":\"Personal\""));

        let deserialized: StoredAccount = serde_json::from_str(&json).unwrap();
        assert_eq!(deserialized, account);
    }

    #[test]
    fn test_unified_config_accounts_parsing() {
        let json_data = r#"[
            {
                "id": "alice@cloud.example.com",
                "label": "Work",
                "username": "alice",
                "server_url": "https://cloud.example.com",
                "is_default": true,
                "fallback_password": "app-password-token"
            },
            {
                "id": "bob@personal.nextcloud.com",
                "label": "Personal",
                "username": "bob",
                "server_url": "https://personal.nextcloud.com",
                "is_default": false
            }
        ]"#;

        let accounts: Vec<StoredAccount> = serde_json::from_str(json_data).unwrap();
        assert_eq!(accounts.len(), 2);
        assert_eq!(accounts[0].id, "alice@cloud.example.com");
        assert_eq!(accounts[0].label.as_deref(), Some("Work"));
        assert!(accounts[0].is_default);
        assert_eq!(
            accounts[0].fallback_password.as_deref(),
            Some("app-password-token")
        );

        assert_eq!(accounts[1].id, "bob@personal.nextcloud.com");
        assert_eq!(accounts[1].label.as_deref(), Some("Personal"));
        assert!(!accounts[1].is_default);
        assert_eq!(accounts[1].fallback_password, None);
    }

    #[test]
    fn secret_goes_to_secret_store_not_file() {
        let dir = TempDir::new();
        let secrets = Arc::new(MemorySecretStore::new());
        let store = AccountStore::new(&dir.0, Some(secrets.clone()));

        let account = store
            .save_account("https://cloud.example.com", "alice", "pw-1", false)
            .unwrap();

        assert!(account.is_default, "the first account becomes the default");
        assert_eq!(account.fallback_password, None);
        assert_eq!(
            secrets.get("alice@cloud.example.com").unwrap().as_deref(),
            Some("pw-1")
        );
        let file = fs::read_to_string(store.accounts_file_path()).unwrap();
        assert!(
            !file.contains("pw-1"),
            "password must not be written to accounts.json"
        );

        let (_, creds) = store.get_credentials("alice").unwrap().unwrap();
        assert_eq!(creds.app_password, "pw-1");
    }

    #[test]
    fn falls_back_to_file_without_secret_store() {
        let dir = TempDir::new();
        let store = AccountStore::new(&dir.0, None);

        let account = store
            .save_account("https://cloud.example.com", "alice", "pw-1", false)
            .unwrap();
        assert_eq!(account.fallback_password.as_deref(), Some("pw-1"));

        let (_, creds) = store
            .get_credentials("alice@cloud.example.com")
            .unwrap()
            .unwrap();
        assert_eq!(creds.app_password, "pw-1");
    }

    #[test]
    fn falls_back_to_file_when_secret_store_fails() {
        let dir = TempDir::new();
        let store = AccountStore::new(&dir.0, Some(Arc::new(BrokenSecretStore)));

        let account = store
            .save_account("https://cloud.example.com", "alice", "pw-1", false)
            .unwrap();
        assert_eq!(account.fallback_password.as_deref(), Some("pw-1"));

        let (_, creds) = store.get_credentials("alice").unwrap().unwrap();
        assert_eq!(creds.app_password, "pw-1");
        store.delete_account("alice").unwrap();
        assert!(store.list_accounts().unwrap().is_empty());
    }

    #[test]
    fn finds_secret_stored_under_legacy_username_key() {
        let dir = TempDir::new();
        let secrets = Arc::new(MemorySecretStore::new());
        let store = AccountStore::new(&dir.0, Some(secrets.clone()));
        store
            .save_accounts(&[StoredAccount::new("bob", "https://cloud.example.com")])
            .unwrap();
        secrets.set("bob", "legacy-pw").unwrap();

        let (_, creds) = store.get_credentials("bob").unwrap().unwrap();
        assert_eq!(creds.app_password, "legacy-pw");
    }

    #[test]
    fn default_and_delete_keep_one_default() {
        let dir = TempDir::new();
        let secrets = Arc::new(MemorySecretStore::new());
        let store = AccountStore::new(&dir.0, Some(secrets.clone()));
        store
            .save_account("https://a.example.com", "alice", "pw-a", false)
            .unwrap();
        store
            .save_account("https://b.example.com", "bob", "pw-b", false)
            .unwrap();

        store.set_default_account("bob").unwrap();
        let (default, _) = store.get_default_credentials().unwrap().unwrap();
        assert_eq!(default.id, "bob@b.example.com");

        store.delete_account("bob@b.example.com").unwrap();
        assert_eq!(secrets.get("bob@b.example.com").unwrap(), None);
        let remaining = store.list_accounts().unwrap();
        assert_eq!(remaining.len(), 1);
        assert!(remaining[0].is_default);

        assert!(store.set_default_account("nobody").is_err());
        assert!(store.delete_account("nobody").is_err());
    }

    #[test]
    fn missing_secret_for_default_account_is_an_auth_error() {
        let dir = TempDir::new();
        let store = AccountStore::new(&dir.0, Some(Arc::new(MemorySecretStore::new())));
        store
            .save_accounts(&[StoredAccount::new("carol", "https://cloud.example.com")])
            .unwrap();

        assert!(matches!(
            store.get_default_credentials(),
            Err(NextcloudError::AuthenticationFailed { .. })
        ));
    }
}

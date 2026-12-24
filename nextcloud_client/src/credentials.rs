//! Desktop account storage: the user's config directory plus the OS keyring.
//!
//! [`CredentialStore`] is a convenience wrapper around [`AccountStore`] for the CLI and GUI.
//! This module needs the `desktop` feature. Other platforms build an [`AccountStore`] with
//! their own directory and [`SecretStore`].

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use crate::accounts::AccountStore;
pub use crate::accounts::StoredAccount;
use crate::client::NextcloudClient;
use crate::config::AccountCredentials;
use crate::error::{NextcloudError, Result};
use crate::secrets::{KeyringSecretStore, SecretStore};

/// Service name identifier for OS Keychain / Keyring storage.
pub const KEYRING_SERVICE_NAME: &str = "me.majinnaibu.nut";

/// Environment variable that overrides the config directory. Setting it also disables the
/// OS keyring, so tests and CI stay isolated from the user's real credentials.
pub const CONFIG_DIR_ENV: &str = "NUT_CONFIG_DIR";

/// Environment variable that disables the OS keyring (passwords go to `accounts.json`).
pub const DISABLE_KEYRING_ENV: &str = "NUT_DISABLE_KEYRING";

/// Returns the `NUT_CONFIG_DIR` override, if set to a non-empty value.
fn config_dir_override() -> Option<PathBuf> {
    let custom = std::env::var(CONFIG_DIR_ENV).ok()?;
    let trimmed = custom.trim();
    (!trimmed.is_empty()).then(|| PathBuf::from(trimmed))
}

fn ensure_dir(dir: PathBuf) -> Result<PathBuf> {
    if !dir.exists() {
        fs::create_dir_all(&dir).map_err(|e| {
            NextcloudError::Other(format!("Failed to create config directory: {e}"))
        })?;
    }
    Ok(dir)
}

/// Manages multiple Nextcloud account credentials using the system keychain (macOS Keychain,
/// Windows Credential Manager, Linux Secret Service) with fallback file persistence.
#[derive(Debug, Clone, Default)]
pub struct CredentialStore;

impl CredentialStore {
    /// Get the configuration directory path for NUT, creating it if needed.
    ///
    /// Uses `NUT_CONFIG_DIR` if set, otherwise `<user config dir>/nut` (or `~/nut` when the
    /// platform has no config directory).
    pub fn config_dir() -> Result<PathBuf> {
        if let Some(dir) = config_dir_override() {
            return ensure_dir(dir);
        }
        let base = dirs::config_dir().or_else(dirs::home_dir).ok_or_else(|| {
            NextcloudError::Other("Could not determine user config directory".into())
        })?;
        ensure_dir(base.join("nut"))
    }

    /// Path to the `accounts.json` file.
    pub fn accounts_file_path() -> Result<PathBuf> {
        Ok(Self::config_dir()?.join(crate::accounts::ACCOUNTS_FILE_NAME))
    }

    /// Returns true unless `NUT_CONFIG_DIR` or `NUT_DISABLE_KEYRING` is set (isolated
    /// testing/CI environments).
    fn use_keyring() -> bool {
        std::env::var_os(CONFIG_DIR_ENV).is_none()
            && std::env::var_os(DISABLE_KEYRING_ENV).is_none()
    }

    /// The [`AccountStore`] the desktop apps use: [`Self::config_dir`] and the OS keyring
    /// (unless disabled by environment variable).
    pub fn account_store() -> Result<AccountStore> {
        let secrets: Option<Arc<dyn SecretStore>> = if Self::use_keyring() {
            Some(Arc::new(KeyringSecretStore::new(KEYRING_SERVICE_NAME)))
        } else {
            None
        };
        Ok(AccountStore::new(Self::config_dir()?, secrets))
    }

    /// Load all stored account metadata.
    pub fn list_accounts() -> Result<Vec<StoredAccount>> {
        Self::account_store()?.list_accounts()
    }

    /// Save the complete list of account records to disk.
    pub fn save_accounts(accounts: &[StoredAccount]) -> Result<()> {
        Self::account_store()?.save_accounts(accounts)
    }

    /// Find an account by ID, label, or username.
    pub fn find_account(query: &str) -> Result<Option<StoredAccount>> {
        Self::account_store()?.find_account(query)
    }

    /// Retrieve full credentials (including secret app password) for an account matching `query`.
    pub fn get_credentials(query: &str) -> Result<Option<(StoredAccount, AccountCredentials)>> {
        Self::account_store()?.get_credentials(query)
    }

    /// Retrieve the default/active account credentials.
    pub fn get_default_credentials() -> Result<Option<(StoredAccount, AccountCredentials)>> {
        Self::account_store()?.get_default_credentials()
    }

    /// Set an account as the default active account.
    pub fn set_default_account(query: &str) -> Result<()> {
        Self::account_store()?.set_default_account(query)
    }

    /// Save or update an account with server URL and app password.
    pub fn save_account(
        server_url: &str,
        username: &str,
        app_password: &str,
        set_as_default: bool,
    ) -> Result<StoredAccount> {
        Self::account_store()?.save_account(server_url, username, app_password, set_as_default)
    }

    /// Record the user's ID on the server for an account (see [`AccountStore::set_user_id`]).
    pub fn set_user_id(account_id: &str, user_id: &str) -> Result<()> {
        Self::account_store()?.set_user_id(account_id, user_id)
    }

    /// Look up and record the user's ID (see [`AccountStore::resolve_user_id`]).
    pub async fn resolve_user_id(account_id: &str) -> Result<StoredAccount> {
        Self::account_store()?.resolve_user_id(account_id).await
    }

    /// Delete an account from both OS Keyring and local account registry.
    pub fn delete_account(query: &str) -> Result<()> {
        Self::account_store()?.delete_account(query)
    }

    /// Create an initialized `NextcloudClient` for an account matching `query`.
    pub fn create_client_for_account(query: &str) -> Result<NextcloudClient> {
        Self::account_store()?.create_client_for_account(query)
    }

    /// Create an initialized `NextcloudClient` for the default account.
    pub fn create_client_for_default() -> Result<NextcloudClient> {
        Self::account_store()?.create_client_for_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_keyring_constants() {
        assert_eq!(KEYRING_SERVICE_NAME, "me.majinnaibu.nut");
    }
}

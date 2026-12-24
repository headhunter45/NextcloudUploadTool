//! Pluggable storage for account secrets (app passwords).
//!
//! [`AccountStore`](crate::accounts::AccountStore) keeps account metadata in a JSON file
//! and asks a [`SecretStore`] to hold each account's app password. Each platform supplies
//! its own store:
//!
//! - Desktop (`desktop` feature): `KeyringSecretStore`, backed by the macOS Keychain,
//!   Windows Credential Manager, or Linux Secret Service.
//! - Mobile: the app implements [`SecretStore`] over Android Keystore or the iOS Keychain.
//! - Tests: [`MemorySecretStore`].

use std::collections::HashMap;
use std::sync::Mutex;

use crate::error::{NextcloudError, Result};

/// Stores secrets by key.
///
/// Implementations must be thread-safe. A store that cannot be used at all (for example,
/// no keyring service is running) should return `Err` from [`set`](Self::set) so the
/// caller can fall back to another storage method.
pub trait SecretStore: Send + Sync + std::fmt::Debug {
    /// Returns the secret stored under `key`, or `Ok(None)` if there is none.
    fn get(&self, key: &str) -> Result<Option<String>>;

    /// Stores `secret` under `key`, replacing any existing secret.
    fn set(&self, key: &str, secret: &str) -> Result<()>;

    /// Removes the secret stored under `key`. Removing a missing key succeeds.
    fn delete(&self, key: &str) -> Result<()>;
}

/// A [`SecretStore`] that keeps secrets in memory only. Useful for tests and for callers
/// that hold credentials for a single session.
#[derive(Debug, Default)]
pub struct MemorySecretStore {
    secrets: Mutex<HashMap<String, String>>,
}

impl MemorySecretStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> Result<std::sync::MutexGuard<'_, HashMap<String, String>>> {
        self.secrets
            .lock()
            .map_err(|_| NextcloudError::Other("Secret store lock was poisoned".into()))
    }
}

impl SecretStore for MemorySecretStore {
    fn get(&self, key: &str) -> Result<Option<String>> {
        Ok(self.lock()?.get(key).cloned())
    }

    fn set(&self, key: &str, secret: &str) -> Result<()> {
        self.lock()?.insert(key.to_string(), secret.to_string());
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<()> {
        self.lock()?.remove(key);
        Ok(())
    }
}

/// A [`SecretStore`] backed by the operating system's keyring.
#[cfg(feature = "desktop")]
#[derive(Debug, Clone)]
pub struct KeyringSecretStore {
    service: String,
}

#[cfg(feature = "desktop")]
impl KeyringSecretStore {
    /// Creates a store whose entries belong to `service` (the desktop apps use
    /// [`KEYRING_SERVICE_NAME`](crate::credentials::KEYRING_SERVICE_NAME)).
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }

    fn entry(&self, key: &str) -> Result<keyring::Entry> {
        keyring::Entry::new(&self.service, key)
            .map_err(|e| NextcloudError::Other(format!("Keyring unavailable: {e}")))
    }
}

#[cfg(feature = "desktop")]
impl SecretStore for KeyringSecretStore {
    fn get(&self, key: &str) -> Result<Option<String>> {
        match self.entry(key)?.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(NextcloudError::Other(format!("Keyring read failed: {e}"))),
        }
    }

    fn set(&self, key: &str, secret: &str) -> Result<()> {
        self.entry(key)?
            .set_password(secret)
            .map_err(|e| NextcloudError::Other(format!("Keyring write failed: {e}")))
    }

    fn delete(&self, key: &str) -> Result<()> {
        match self.entry(key)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(NextcloudError::Other(format!("Keyring delete failed: {e}"))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_store_round_trip() {
        let store = MemorySecretStore::new();
        assert_eq!(store.get("a").unwrap(), None);
        store.set("a", "one").unwrap();
        store.set("a", "two").unwrap();
        assert_eq!(store.get("a").unwrap().as_deref(), Some("two"));
        store.delete("a").unwrap();
        store.delete("a").unwrap();
        assert_eq!(store.get("a").unwrap(), None);
    }
}

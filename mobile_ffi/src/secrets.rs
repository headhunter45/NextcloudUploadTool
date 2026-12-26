use std::fmt;
use std::sync::Arc;

use nextcloud_client::NextcloudError;

use crate::error::first_line;

/// Stores app passwords. Implemented by the app over Android Keystore or the iOS Keychain.
///
/// Called on background threads, possibly several at a time.
#[uniffi::export(with_foreign)]
pub trait SecretStore: Send + Sync {
    /// Returns the secret stored under `key`, or null if there is none.
    fn get(&self, key: String) -> Result<Option<String>, SecretStoreError>;
    /// Stores `secret` under `key`, replacing any existing one. If this fails the account
    /// is not saved; the password is never written anywhere else.
    fn set(&self, key: String, secret: String) -> Result<(), SecretStoreError>;
    /// Removes the secret stored under `key`. Removing a missing key succeeds.
    fn delete(&self, key: String) -> Result<(), SecretStoreError>;
}

/// Thrown by a [`SecretStore`]. Any other exception is treated the same way.
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum SecretStoreError {
    #[error("{reason}")]
    Failed { reason: String },
}

impl From<uniffi::UnexpectedUniFFICallbackError> for SecretStoreError {
    fn from(e: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::Failed {
            reason: first_line(&e.reason),
        }
    }
}

/// Adapts the app's store to the client library's trait.
pub(crate) struct ForeignSecrets(pub Arc<dyn SecretStore>);

impl fmt::Debug for ForeignSecrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ForeignSecrets")
    }
}

fn convert(e: SecretStoreError) -> NextcloudError {
    NextcloudError::Other(e.to_string())
}

impl nextcloud_client::SecretStore for ForeignSecrets {
    fn get(&self, key: &str) -> nextcloud_client::Result<Option<String>> {
        self.0.get(key.into()).map_err(convert)
    }

    fn set(&self, key: &str, secret: &str) -> nextcloud_client::Result<()> {
        self.0.set(key.into(), secret.into()).map_err(convert)
    }

    fn delete(&self, key: &str) -> nextcloud_client::Result<()> {
        self.0.delete(key.into()).map_err(convert)
    }
}

//! # Mobile bindings
//!
//! Exposes the Nextcloud client and the sync engine to Kotlin (and later Swift) through
//! [UniFFI](https://mozilla.github.io/uniffi-rs/).
//!
//! - [`NutCore`] is the entry point: accounts and login, remote listing, folder pairs, and
//!   syncing. An app creates one and shares it.
//! - The app implements [`SecretStore`] (Android Keystore, iOS Keychain), [`LocalFs`]
//!   (Storage Access Framework, security-scoped URLs) and [`SyncListener`] (progress).
//! - [`NutError`] is thrown by every call that can fail.
//!
//! ## Threads and cancellation
//!
//! Async functions do their work on this library's own threads, so they are safe to call
//! from a UI thread. Callbacks arrive on those threads, several at a time, never on the
//! caller's thread.
//!
//! Cancelling the calling coroutine stops the work. A sync stops cooperatively: actions
//! already running finish first, just as with [`NutCore::cancel_sync`].

mod core;
mod error;
mod local_fs;
mod runtime;
mod secrets;
mod types;

pub use crate::core::NutCore;
pub use error::NutError;
pub use local_fs::{LocalFileReader, LocalFileWriter, LocalFs, LocalFsError};
pub use secrets::{SecretStore, SecretStoreError};
pub use types::*;

uniffi::setup_scaffolding!();

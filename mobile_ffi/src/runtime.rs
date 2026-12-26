//! The library's own Tokio runtime.
//!
//! UniFFI polls exported futures on the caller's thread, which may be a UI thread. Work is
//! therefore spawned here, and the exported future only waits for it.

use std::future::Future;
use std::sync::OnceLock;

use tokio::runtime::{Builder, Runtime};
use tokio::task::JoinHandle;

use crate::error::{NutError, Result};

fn runtime() -> &'static Runtime {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("nut")
            .enable_all()
            .build()
            .expect("cannot start the async runtime")
    })
}

struct AbortOnDrop<T>(JoinHandle<T>);

impl<T> Drop for AbortOnDrop<T> {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Runs `work` on the runtime. Dropping the returned future aborts it.
pub(crate) async fn run<T: Send + 'static>(
    work: impl Future<Output = Result<T>> + Send + 'static,
) -> Result<T> {
    let mut task = AbortOnDrop(runtime().spawn(work));
    (&mut task.0).await.unwrap_or_else(|e| Err(e.into()))
}

/// Runs `work` on the runtime. Dropping the returned future leaves it running.
pub(crate) async fn run_detached<T: Send + 'static>(
    work: impl Future<Output = Result<T>> + Send + 'static,
) -> Result<T> {
    runtime()
        .spawn(work)
        .await
        .unwrap_or_else(|e| Err(e.into()))
}

/// Runs blocking `work` (files, SQLite, the app's secret store) on a thread meant for it.
pub(crate) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    runtime()
        .spawn_blocking(work)
        .await
        .unwrap_or_else(|e| Err(e.into()))
}

impl From<tokio::task::JoinError> for NutError {
    fn from(e: tokio::task::JoinError) -> Self {
        NutError::Internal(e.to_string())
    }
}

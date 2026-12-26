//! The server side of a folder pair, as the sync executor uses it.
//!
//! [`Remote`] is implemented by [`NextcloudClient`]; tests use an in-memory implementation.
//! Paths are server paths (`/Photos/a.jpg`), not pair-relative ones.

use std::future::Future;
use std::path::Path;
use std::pin::Pin;

use nextcloud_client::{
    DownloadOptions, DownloadResult, NextcloudClient, ProgressCallback, RemoteEntry,
    Result as ClientResult, UploadParams, UploadResult,
};
use tokio::io::{AsyncRead, AsyncWrite};

/// A readable body for an upload.
pub type UploadBody = Pin<Box<dyn AsyncRead + Send + Sync>>;

/// The remote operations sync needs. Errors are [`NextcloudError`](nextcloud_client::NextcloudError)s,
/// whose variants (`NotFound`, `PreconditionFailed`, `AlreadyExists`, …) the executor acts on.
pub trait Remote: Send + Sync {
    /// Every entry below `root` (not `root` itself). Fails with `NotFound` if `root` does
    /// not exist.
    fn list_tree(&self, root: &str) -> impl Future<Output = ClientResult<Vec<RemoteEntry>>> + Send;

    /// The entry at `path`, or `None`.
    fn stat(&self, path: &str) -> impl Future<Output = ClientResult<Option<RemoteEntry>>> + Send;

    /// Creates the folder at `path`, succeeding if it already exists. The parent must exist.
    fn create_folder(&self, path: &str) -> impl Future<Output = ClientResult<()>> + Send;

    /// Creates the folder at `path` and any missing parents.
    fn create_folder_all(&self, path: &str) -> impl Future<Output = ClientResult<()>> + Send;

    /// Uploads exactly `size` bytes from `body` to `path` (whose folder exists).
    fn upload(
        &self,
        path: &str,
        body: UploadBody,
        size: u64,
        params: UploadParams,
    ) -> impl Future<Output = ClientResult<UploadResult>> + Send;

    /// Streams the file at `path` into `writer`.
    fn download_to_writer(
        &self,
        path: &str,
        writer: &mut (dyn AsyncWrite + Send + Unpin),
        callback: Option<ProgressCallback>,
    ) -> impl Future<Output = ClientResult<DownloadResult>> + Send;

    /// Downloads the file at `path` to a local file, atomically and resumably.
    fn download_file(
        &self,
        path: &str,
        local: &Path,
        options: &DownloadOptions,
    ) -> impl Future<Output = ClientResult<DownloadResult>> + Send;

    /// Deletes a file or folder; succeeds if it does not exist.
    fn delete(&self, path: &str) -> impl Future<Output = ClientResult<()>> + Send;

    /// Moves a file or folder; without `overwrite`, fails with `AlreadyExists` if `to` exists.
    fn move_item(
        &self,
        from: &str,
        to: &str,
        overwrite: bool,
    ) -> impl Future<Output = ClientResult<()>> + Send;
}

impl Remote for NextcloudClient {
    async fn list_tree(&self, root: &str) -> ClientResult<Vec<RemoteEntry>> {
        NextcloudClient::list_tree(self, root).await
    }

    async fn stat(&self, path: &str) -> ClientResult<Option<RemoteEntry>> {
        NextcloudClient::stat(self, path).await
    }

    async fn create_folder(&self, path: &str) -> ClientResult<()> {
        NextcloudClient::create_folder(self, path).await
    }

    async fn create_folder_all(&self, path: &str) -> ClientResult<()> {
        NextcloudClient::create_folder_all(self, path).await
    }

    async fn upload(
        &self,
        path: &str,
        body: UploadBody,
        size: u64,
        params: UploadParams,
    ) -> ClientResult<UploadResult> {
        self.upload_reader_with(body, path, size, &params).await
    }

    async fn download_to_writer(
        &self,
        path: &str,
        writer: &mut (dyn AsyncWrite + Send + Unpin),
        callback: Option<ProgressCallback>,
    ) -> ClientResult<DownloadResult> {
        NextcloudClient::download_to_writer(self, path, writer, callback).await
    }

    async fn download_file(
        &self,
        path: &str,
        local: &Path,
        options: &DownloadOptions,
    ) -> ClientResult<DownloadResult> {
        NextcloudClient::download_file(self, path, local, options).await
    }

    async fn delete(&self, path: &str) -> ClientResult<()> {
        NextcloudClient::delete(self, path).await
    }

    async fn move_item(&self, from: &str, to: &str, overwrite: bool) -> ClientResult<()> {
        NextcloudClient::move_item(self, from, to, overwrite).await
    }
}

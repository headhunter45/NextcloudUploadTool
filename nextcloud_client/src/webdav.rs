use bytes::Bytes;
use futures_util::{Stream, StreamExt};
use reqwest::header::CONTENT_LENGTH;
use reqwest::Method;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::AsyncRead;
use tokio_util::io::ReaderStream;

use crate::client::NextcloudClient;
use crate::error::{NextcloudError, Result};
use crate::progress::{ProgressCallback, ProgressEvent, ProgressStream};

/// Default buffer size for streaming file uploads (64 KiB).
pub const DEFAULT_CHUNK_SIZE: usize = 64 * 1024;

/// Default chunk size for Nextcloud chunked uploads (10 MiB; v2 requires >= 5 MB except the last).
pub const NEXTCLOUD_CHUNK_SIZE: usize = 10 * 1024 * 1024;

/// Maximum number of chunks allowed by Nextcloud's chunked upload v2 API (chunks 1..=10000).
pub const NEXTCLOUD_MAX_CHUNKS: u64 = 10_000;

/// Timeout for the final chunked-upload `MOVE`, during which the server assembles the file
/// and sends no data, so the inactivity watchdog cannot apply.
pub const CHUNK_ASSEMBLY_TIMEOUT: Duration = Duration::from_secs(3600);

/// How many times `MKCOL` is sent in total while the server answers `423 Locked`.
///
/// Nextcloud locks a folder while creating it, so a concurrent `MKCOL` for the same
/// folder (e.g. two uploads into the same new folder) is briefly rejected with 423.
pub const MKCOL_LOCKED_MAX_ATTEMPTS: u32 = 6;

/// Delay before the first `MKCOL` retry after `423 Locked`; doubled for each further retry
/// (250 ms, 500 ms, 1 s, 2 s, 4 s: about 7.75 s in total before giving up).
#[cfg(not(test))]
const MKCOL_LOCKED_INITIAL_DELAY: Duration = Duration::from_millis(250);
#[cfg(test)]
const MKCOL_LOCKED_INITIAL_DELAY: Duration = Duration::from_millis(5);

/// Chunk size to use for `total_size` bytes: `base`, grown if needed so the number of
/// chunks stays within [`NEXTCLOUD_MAX_CHUNKS`].
fn effective_chunk_size(total_size: u64, base: usize) -> usize {
    let min_for_limit = total_size.div_ceil(NEXTCLOUD_MAX_CHUNKS) as usize;
    base.max(min_for_limit)
}

/// Tracks the time of the most recent upload progress (a body chunk handed to the transport).
#[derive(Clone)]
struct ActivityTracker {
    origin: Instant,
    last_ms: Arc<AtomicU64>,
}

impl ActivityTracker {
    fn new() -> Self {
        Self {
            origin: Instant::now(),
            last_ms: Arc::new(AtomicU64::new(0)),
        }
    }

    fn touch(&self) {
        let now = self.origin.elapsed().as_millis() as u64;
        self.last_ms.store(now, Ordering::Relaxed);
    }

    fn idle(&self) -> Duration {
        let last = Duration::from_millis(self.last_ms.load(Ordering::Relaxed));
        self.origin.elapsed().saturating_sub(last)
    }
}

impl NextcloudClient {
    /// Build the WebDAV uploads base URL for chunked transfers.
    ///
    /// Nextcloud chunked upload endpoint format:
    /// `https://<host>/remote.php/dav/uploads/<username>/<upload_id>/`
    pub fn uploads_url(&self, upload_id: &str) -> Result<url::Url> {
        let username = self.username().ok_or_else(|| {
            NextcloudError::Other("Cannot generate uploads URL without username credentials".into())
        })?;

        let clean_id = upload_id.trim_matches('/');
        let path_segment = format!("remote.php/dav/uploads/{username}/{clean_id}/");

        self.config
            .server_url
            .join(&path_segment)
            .map_err(NextcloudError::from)
    }

    /// Upload a stream of bytes to a Nextcloud WebDAV destination with optional progress reporting.
    /// Automatically ensures any parent directories exist before uploading.
    ///
    /// # Arguments
    /// * `remote_path` - The destination path on Nextcloud (e.g. `"Uploads/photo.jpg"`).
    /// * `stream` - An async stream yielding chunks of bytes.
    /// * `content_length` - The total size of the stream in bytes, if known.
    /// * `callback` - Optional callback invoked as byte chunks are transferred.
    pub async fn upload_stream<S, E>(
        &self,
        remote_path: &str,
        stream: S,
        content_length: Option<u64>,
        callback: Option<ProgressCallback>,
    ) -> Result<u64>
    where
        S: Stream<Item = std::result::Result<Bytes, E>> + Send + Sync + 'static,
        E: Into<Box<dyn std::error::Error + Send + Sync>> + 'static,
    {
        self.ensure_parent_folders(remote_path).await?;
        self.put_stream(remote_path, stream, content_length, callback)
            .await
    }

    /// Single streaming `PUT` to `remote_path` (parent folders must already exist).
    async fn put_stream<S, E>(
        &self,
        remote_path: &str,
        stream: S,
        content_length: Option<u64>,
        callback: Option<ProgressCallback>,
    ) -> Result<u64>
    where
        S: Stream<Item = std::result::Result<Bytes, E>> + Send + Sync + 'static,
        E: Into<Box<dyn std::error::Error + Send + Sync>> + 'static,
    {
        let url = self.webdav_url(remote_path)?;
        let activity = ActivityTracker::new();
        let tracker = activity.clone();
        let tracked_stream = stream.inspect(move |_| tracker.touch());
        let progress_stream = ProgressStream::new(tracked_stream, content_length, callback);
        let body = reqwest::Body::wrap_stream(progress_stream);

        // Uploads use a client without a total request deadline; a transfer is aborted only
        // when it makes no progress for `upload_stall_timeout`.
        let mut req = self.upload_http.put(url).body(body);
        if let Some(len) = content_length {
            req = req.header(CONTENT_LENGTH, len);
        }

        let response = self
            .send_with_stall_guard(req, &activity, remote_path)
            .await?;

        if response.status().is_success() {
            // 200 OK, 201 Created, or 204 No Content
            Ok(content_length.unwrap_or(0))
        } else {
            Err(self.upload_error(response, remote_path, None).await)
        }
    }

    /// Create the parent folders of `remote_path`, if it has any.
    async fn ensure_parent_folders(&self, remote_path: &str) -> Result<()> {
        let clean_path = remote_path.trim_start_matches('/');
        if let Some((parent_dir, _)) = clean_path.rsplit_once('/')
            && !parent_dir.is_empty()
        {
            self.create_folder_all(parent_dir).await?;
        }
        Ok(())
    }

    /// Send an upload request on the upload client, aborting with
    /// [`NextcloudError::UploadStalled`] if `activity` records no progress for
    /// `upload_stall_timeout` (while sending the body or waiting for the response).
    async fn send_with_stall_guard(
        &self,
        req: reqwest::RequestBuilder,
        activity: &ActivityTracker,
        remote_path: &str,
    ) -> Result<reqwest::Response> {
        let stall = self.config.upload_stall_timeout;
        let check_interval = (stall / 4).clamp(Duration::from_millis(10), Duration::from_secs(1));
        let send = req.send();
        tokio::pin!(send);
        loop {
            tokio::select! {
                res = &mut send => return Ok(res?),
                _ = tokio::time::sleep(check_interval) => {
                    if activity.idle() >= stall {
                        return Err(NextcloudError::UploadStalled {
                            path: remote_path.to_string(),
                            stall,
                        });
                    }
                }
            }
        }
    }

    /// Map an unsuccessful upload response to a [`NextcloudError`].
    async fn upload_error(
        &self,
        response: reqwest::Response,
        remote_path: &str,
        context: Option<&str>,
    ) -> NextcloudError {
        let status = response.status();
        if status == reqwest::StatusCode::UNAUTHORIZED {
            NextcloudError::AuthenticationFailed {
                username: self.username().unwrap_or("unknown").to_string(),
                message: "Invalid credentials or unauthorized WebDAV access".to_string(),
            }
        } else if status == reqwest::StatusCode::NOT_FOUND && context.is_none() {
            NextcloudError::NotFound {
                path: remote_path.to_string(),
            }
        } else if status == reqwest::StatusCode::CONFLICT && context.is_none() {
            NextcloudError::Other(format!(
                "WebDAV Conflict (409) at '{remote_path}'. Ensure the destination directory exists."
            ))
        } else {
            let error_text = response.text().await.unwrap_or_default();
            NextcloudError::ServerError {
                status: status.as_u16(),
                message: match context {
                    Some(ctx) => format!("{ctx}: {error_text}"),
                    None => error_text,
                },
            }
        }
    }

    /// Upload a local file from disk to Nextcloud WebDAV.
    /// Files larger than [`NEXTCLOUD_CHUNK_SIZE`] (10 MiB) are automatically uploaded
    /// in chunks using Nextcloud's chunked upload v2 API.
    ///
    /// # Arguments
    /// * `local_path` - Path to the local file to read and upload.
    /// * `remote_path` - The destination path on Nextcloud.
    /// * `callback` - Optional callback for real-time upload progress.
    pub async fn upload_file<P: AsRef<Path>>(
        &self,
        local_path: P,
        remote_path: &str,
        callback: Option<ProgressCallback>,
    ) -> Result<u64> {
        let local_path = local_path.as_ref();
        let metadata = tokio::fs::metadata(local_path).await?;

        if !metadata.is_file() {
            return Err(NextcloudError::InvalidPath {
                path: local_path.display().to_string(),
                reason: "Specified path is not a file".to_string(),
            });
        }

        let total_size = metadata.len();
        self.ensure_parent_folders(remote_path).await?;

        if total_size > NEXTCLOUD_CHUNK_SIZE as u64 {
            self.upload_file_chunked(local_path, remote_path, total_size, callback)
                .await
        } else {
            let file = tokio::fs::File::open(local_path).await?;
            let stream = ReaderStream::with_capacity(file, DEFAULT_CHUNK_SIZE);
            self.put_stream(remote_path, stream, Some(total_size), callback)
                .await
        }
    }

    /// Upload a file using Nextcloud's chunked upload v2 API with [`NEXTCLOUD_CHUNK_SIZE`]
    /// chunks. Parent folders of `remote_path` must already exist.
    pub async fn upload_file_chunked(
        &self,
        local_path: &Path,
        remote_path: &str,
        total_size: u64,
        callback: Option<ProgressCallback>,
    ) -> Result<u64> {
        self.upload_chunked_with_size(
            local_path,
            remote_path,
            total_size,
            NEXTCLOUD_CHUNK_SIZE,
            callback,
        )
        .await
    }

    async fn upload_chunked_with_size(
        &self,
        local_path: &Path,
        remote_path: &str,
        total_size: u64,
        chunk_size: usize,
        callback: Option<ProgressCallback>,
    ) -> Result<u64> {
        let chunk_size = effective_chunk_size(total_size, chunk_size);
        let upload_id = format!(
            "nut-{}-{:08x}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis(),
            std::process::id()
        );

        let target_url = self.webdav_url(remote_path)?;
        let destination = target_url.as_str().to_string();
        let upload_folder_url = self.uploads_url(&upload_id)?;

        // 1. Create the upload folder (v2: Destination header binds it to the target).
        let mkcol_method =
            Method::from_bytes(b"MKCOL").map_err(|e| NextcloudError::Other(e.to_string()))?;
        let res = self
            .http
            .request(mkcol_method, upload_folder_url.clone())
            .header("Destination", &destination)
            .send()
            .await?;
        if !res.status().is_success() {
            return Err(self
                .upload_error(res, remote_path, Some("Failed to create chunked upload folder"))
                .await);
        }

        if let Some(ref cb) = callback {
            cb(ProgressEvent::Started {
                total_bytes: Some(total_size),
            });
        }

        // 2. Upload chunks, then 3. assemble; clean up the upload folder on any failure.
        let result: Result<()> = async {
            self.upload_chunks(
                local_path,
                remote_path,
                &upload_folder_url,
                &destination,
                total_size,
                chunk_size,
                callback.clone(),
            )
            .await?;

            let move_method =
                Method::from_bytes(b"MOVE").map_err(|e| NextcloudError::Other(e.to_string()))?;
            let move_res = self
                .upload_http
                .request(move_method, upload_folder_url.join(".file")?)
                .header("Destination", &destination)
                .header("OC-Total-Length", total_size.to_string())
                .header("Overwrite", "T")
                .timeout(CHUNK_ASSEMBLY_TIMEOUT)
                .send()
                .await?;
            if !move_res.status().is_success() {
                let context = format!("Failed to assemble file at '{remote_path}'");
                return Err(self
                    .upload_error(move_res, remote_path, Some(&context))
                    .await);
            }
            Ok(())
        }
        .await;

        if let Err(e) = result {
            let _ = self.http.delete(upload_folder_url).send().await;
            return Err(e);
        }

        if let Some(ref cb) = callback {
            cb(ProgressEvent::Completed {
                total_bytes: total_size,
            });
        }

        Ok(total_size)
    }

    #[allow(clippy::too_many_arguments)]
    async fn upload_chunks(
        &self,
        local_path: &Path,
        remote_path: &str,
        upload_folder_url: &url::Url,
        destination: &str,
        total_size: u64,
        chunk_size: usize,
        callback: Option<ProgressCallback>,
    ) -> Result<()> {
        use tokio::io::AsyncReadExt;

        let mut file = tokio::fs::File::open(local_path).await?;
        let transferred = Arc::new(AtomicU64::new(0));
        let mut sent: u64 = 0;
        let mut chunk_number: usize = 1;

        while sent < total_size {
            let len = std::cmp::min(chunk_size as u64, total_size - sent) as usize;
            let mut buffer = vec![0u8; len];
            file.read_exact(&mut buffer).await?;
            let chunk = Bytes::from(buffer);

            // Feed the chunk to the transport in small slices so progress and stall
            // detection advance continuously rather than once per chunk.
            let activity = ActivityTracker::new();
            let tracker = activity.clone();
            let counter = transferred.clone();
            let cb = callback.clone();
            let slices = futures_util::stream::iter(
                (0..len)
                    .step_by(DEFAULT_CHUNK_SIZE)
                    .map(move |off| {
                        let end = std::cmp::min(off + DEFAULT_CHUNK_SIZE, len);
                        Ok::<Bytes, std::io::Error>(chunk.slice(off..end))
                    })
                    .collect::<Vec<_>>(),
            )
            .inspect(move |item| {
                tracker.touch();
                if let (Ok(bytes), Some(cb)) = (item, cb.as_ref()) {
                    let done = counter.fetch_add(bytes.len() as u64, Ordering::Relaxed)
                        + bytes.len() as u64;
                    cb(ProgressEvent::Progress {
                        bytes_transferred: done,
                        total_bytes: Some(total_size),
                    });
                }
            });

            let chunk_url = upload_folder_url.join(&format!("{chunk_number:05}"))?;
            let req = self
                .upload_http
                .put(chunk_url)
                .header("Destination", destination)
                .header("OC-Total-Length", total_size.to_string())
                .header(CONTENT_LENGTH, len as u64)
                .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
                .body(reqwest::Body::wrap_stream(slices));

            let res = self
                .send_with_stall_guard(req, &activity, remote_path)
                .await?;
            if !res.status().is_success() {
                let context = format!("Failed to upload chunk {chunk_number}");
                return Err(self.upload_error(res, remote_path, Some(&context)).await);
            }

            sent += len as u64;
            chunk_number += 1;
        }

        Ok(())
    }

    /// Upload data from any async reader (e.g. standard input `tokio::io::stdin()`).
    ///
    /// # Arguments
    /// * `reader` - An async reader implementing [`AsyncRead`].
    /// * `remote_path` - The destination path on Nextcloud.
    /// * `total_size` - Known byte size, or `None` for chunked transfer.
    /// * `callback` - Optional callback for upload progress.
    pub async fn upload_reader<R>(
        &self,
        reader: R,
        remote_path: &str,
        total_size: Option<u64>,
        callback: Option<ProgressCallback>,
    ) -> Result<u64>
    where
        R: AsyncRead + Send + Sync + 'static,
    {
        let stream = ReaderStream::with_capacity(reader, DEFAULT_CHUNK_SIZE);
        self.upload_stream(remote_path, stream, total_size, callback)
            .await
    }

    /// Create a remote directory using the WebDAV `MKCOL` method.
    ///
    /// Returns `Ok(())` if the directory was created (201) or already exists (405).
    /// While the server answers `423 Locked` (another request is creating the same
    /// folder), the request is retried with exponential backoff, up to
    /// [`MKCOL_LOCKED_MAX_ATTEMPTS`] attempts in total.
    pub async fn create_folder(&self, remote_dir: &str) -> Result<()> {
        let url = self.webdav_url(remote_dir)?;
        let mkcol_method =
            Method::from_bytes(b"MKCOL").map_err(|e| NextcloudError::Other(e.to_string()))?;

        let mut delay = MKCOL_LOCKED_INITIAL_DELAY;
        let mut attempt = 1;
        let response = loop {
            let response = self
                .http
                .request(mkcol_method.clone(), url.clone())
                .send()
                .await?;
            if response.status() != reqwest::StatusCode::LOCKED
                || attempt >= MKCOL_LOCKED_MAX_ATTEMPTS
            {
                break response;
            }
            tokio::time::sleep(delay).await;
            delay *= 2;
            attempt += 1;
        };
        let status = response.status();

        // 201 Created = success
        // 405 Method Not Allowed = directory already exists in WebDAV
        if status.is_success() || status == reqwest::StatusCode::METHOD_NOT_ALLOWED {
            Ok(())
        } else if status == reqwest::StatusCode::UNAUTHORIZED {
            Err(NextcloudError::AuthenticationFailed {
                username: self.username().unwrap_or("unknown").to_string(),
                message: "Unauthorized to create folder".to_string(),
            })
        } else {
            let error_text = response.text().await.unwrap_or_default();
            Err(NextcloudError::ServerError {
                status: status.as_u16(),
                message: error_text,
            })
        }
    }

    /// Recursively ensure all parent and subdirectories exist using WebDAV `MKCOL`.
    pub async fn create_folder_all(&self, remote_dir: &str) -> Result<()> {
        let clean = remote_dir.trim_matches('/');
        if clean.is_empty() {
            return Ok(());
        }

        let mut current_path = String::new();
        for segment in clean.split('/') {
            if segment.is_empty() {
                continue;
            }
            if !current_path.is_empty() {
                current_path.push('/');
            }
            current_path.push_str(segment);
            self.create_folder(&current_path).await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ClientConfig;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    /// Minimal HTTP/1.1 server: accepts one PUT, reads the full body, replies 201,
    /// and returns the number of body bytes received.
    async fn spawn_put_server() -> (String, tokio::task::JoinHandle<usize>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = Vec::new();
            let mut tmp = [0u8; 8192];
            let header_end = loop {
                let n = sock.read(&mut tmp).await.unwrap();
                if n == 0 {
                    return 0;
                }
                buf.extend_from_slice(&tmp[..n]);
                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                    break pos + 4;
                }
            };
            let headers = String::from_utf8_lossy(&buf[..header_end]).to_ascii_lowercase();
            let content_length: usize = headers
                .lines()
                .find_map(|l| l.strip_prefix("content-length:"))
                .map(|v| v.trim().parse().unwrap())
                .unwrap_or(0);
            let mut received = buf.len() - header_end;
            while received < content_length {
                let n = sock.read(&mut tmp).await.unwrap();
                if n == 0 {
                    return received;
                }
                received += n;
            }
            sock.write_all(b"HTTP/1.1 201 Created\r\nContent-Length: 0\r\n\r\n")
                .await
                .unwrap();
            received
        });
        (format!("http://{addr}/"), handle)
    }

    /// A body stream that yields `chunks` chunks of `size` bytes, sleeping `delay` before each.
    fn slow_stream(
        chunks: usize,
        size: usize,
        delay: Duration,
    ) -> impl Stream<Item = std::result::Result<Bytes, std::io::Error>> + Send + Sync + 'static {
        futures_util::stream::unfold(0usize, move |i| async move {
            if i >= chunks {
                return None;
            }
            tokio::time::sleep(delay).await;
            Some((Ok(Bytes::from(vec![b'x'; size])), i + 1))
        })
    }

    #[tokio::test]
    async fn upload_longer_than_request_timeout_succeeds() {
        let (url, server) = spawn_put_server().await;
        let config = ClientConfig::with_credentials(&url, "user", "pass")
            .unwrap()
            .with_timeout(Duration::from_millis(300))
            .with_upload_stall_timeout(Duration::from_secs(2));
        let client = NextcloudClient::new(config).unwrap();

        // 8 chunks x 150ms = ~1.2s total, well beyond the 300ms request timeout.
        let total = 8 * 1024;
        let result = client
            .upload_stream(
                "big.bin",
                slow_stream(8, 1024, Duration::from_millis(150)),
                Some(total as u64),
                None,
            )
            .await;

        assert_eq!(result.unwrap(), total as u64);
        assert_eq!(server.await.unwrap(), total);
    }

    #[tokio::test]
    async fn stalled_upload_fails_with_stall_error() {
        let (url, _server) = spawn_put_server().await;
        let config = ClientConfig::with_credentials(&url, "user", "pass")
            .unwrap()
            .with_upload_stall_timeout(Duration::from_millis(300));
        let client = NextcloudClient::new(config).unwrap();

        let started = Instant::now();
        let result = client
            .upload_stream(
                "stalled.bin",
                slow_stream(2, 1024, Duration::from_secs(5)),
                Some(2048),
                None,
            )
            .await;

        assert!(
            matches!(result, Err(NextcloudError::UploadStalled { .. })),
            "expected UploadStalled, got {result:?}"
        );
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    #[tokio::test]
    async fn http_error_message_includes_underlying_cause() {
        let (url, _server) = spawn_put_server().await;
        let config = ClientConfig::with_credentials(&url, "user", "pass")
            .unwrap()
            .with_timeout(Duration::from_millis(100));
        let client = NextcloudClient::new(config).unwrap();

        let body = reqwest::Body::wrap_stream(slow_stream(1, 16, Duration::from_secs(2)));
        let err = client
            .http()
            .put(format!("{url}x"))
            .header(CONTENT_LENGTH, 16)
            .body(body)
            .send()
            .await
            .unwrap_err();
        let message = NextcloudError::from(err).to_string();
        assert!(message.contains("timed out"), "message was: {message}");
    }

    #[derive(Debug, Clone)]
    struct RecordedRequest {
        method: String,
        path: String,
        headers: std::collections::HashMap<String, String>,
        body_len: usize,
    }

    /// Keep-alive HTTP/1.1 server that records every request and replies with the status
    /// chosen by `status_for(method, path)`.
    async fn spawn_recording_server(
        status_for: fn(&str, &str) -> u16,
    ) -> (String, Arc<std::sync::Mutex<Vec<RecordedRequest>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let log = Arc::new(std::sync::Mutex::new(Vec::new()));
        let log_srv = log.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else { return };
                let log = log_srv.clone();
                tokio::spawn(async move {
                    let mut buf: Vec<u8> = Vec::new();
                    let mut tmp = [0u8; 8192];
                    loop {
                        // Read one request's headers.
                        let header_end = loop {
                            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                                break pos + 4;
                            }
                            match sock.read(&mut tmp).await {
                                Ok(0) | Err(_) => return,
                                Ok(n) => buf.extend_from_slice(&tmp[..n]),
                            }
                        };
                        let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
                        let mut lines = head.lines();
                        let mut parts = lines.next().unwrap_or("").split_whitespace();
                        let method = parts.next().unwrap_or("").to_string();
                        let path = parts.next().unwrap_or("").to_string();
                        let headers: std::collections::HashMap<String, String> = lines
                            .filter_map(|l| l.split_once(':'))
                            .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
                            .collect();
                        let body_len: usize = headers
                            .get("content-length")
                            .and_then(|v| v.parse().ok())
                            .unwrap_or(0);
                        while buf.len() < header_end + body_len {
                            match sock.read(&mut tmp).await {
                                Ok(0) | Err(_) => return,
                                Ok(n) => buf.extend_from_slice(&tmp[..n]),
                            }
                        }
                        buf.drain(..header_end + body_len);
                        let status = status_for(&method, &path);
                        log.lock().unwrap().push(RecordedRequest {
                            method,
                            path,
                            headers,
                            body_len,
                        });
                        let resp = format!("HTTP/1.1 {status} X\r\nContent-Length: 0\r\n\r\n");
                        if sock.write_all(resp.as_bytes()).await.is_err() {
                            return;
                        }
                    }
                });
            }
        });
        (format!("http://{addr}/"), log)
    }

    fn temp_file(name: &str, size: usize) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("nut-test-{}-{name}", std::process::id()));
        std::fs::write(&path, vec![b'z'; size]).unwrap();
        path
    }

    fn ok_for_all(method: &str, _path: &str) -> u16 {
        match method {
            "MKCOL" | "PUT" | "MOVE" => 201,
            _ => 204,
        }
    }

    fn mkcol_client(url: &str) -> NextcloudClient {
        NextcloudClient::new(ClientConfig::with_credentials(url, "user", "pass").unwrap()).unwrap()
    }

    fn mkcol_methods(log: &Arc<std::sync::Mutex<Vec<RecordedRequest>>>) -> Vec<String> {
        log.lock()
            .unwrap()
            .iter()
            .map(|r| r.method.clone())
            .collect()
    }

    #[tokio::test]
    async fn create_folder_retries_while_locked_then_succeeds() {
        // Each status function keeps its own counter, so tests do not share state.
        fn locked_twice_then_created(_method: &str, _path: &str) -> u16 {
            static CALLS: AtomicU64 = AtomicU64::new(0);
            if CALLS.fetch_add(1, Ordering::SeqCst) < 2 {
                423
            } else {
                201
            }
        }
        let (url, log) = spawn_recording_server(locked_twice_then_created).await;

        mkcol_client(&url).create_folder("Shared").await.unwrap();

        assert_eq!(mkcol_methods(&log), ["MKCOL", "MKCOL", "MKCOL"]);
    }

    #[tokio::test]
    async fn create_folder_accepts_already_exists_after_lock() {
        fn locked_then_exists(_method: &str, _path: &str) -> u16 {
            static CALLS: AtomicU64 = AtomicU64::new(0);
            if CALLS.fetch_add(1, Ordering::SeqCst) < 1 {
                423
            } else {
                405
            }
        }
        let (url, log) = spawn_recording_server(locked_then_exists).await;

        mkcol_client(&url).create_folder("Shared").await.unwrap();

        assert_eq!(mkcol_methods(&log), ["MKCOL", "MKCOL"]);
    }

    #[tokio::test]
    async fn create_folder_fails_when_lock_never_clears() {
        fn always_locked(_method: &str, _path: &str) -> u16 {
            423
        }
        let (url, log) = spawn_recording_server(always_locked).await;

        let err = mkcol_client(&url)
            .create_folder("Shared")
            .await
            .unwrap_err();

        assert!(
            matches!(err, NextcloudError::ServerError { status: 423, .. }),
            "unexpected error: {err:?}"
        );
        assert_eq!(
            log.lock().unwrap().len(),
            MKCOL_LOCKED_MAX_ATTEMPTS as usize
        );
    }

    #[tokio::test]
    async fn create_folder_all_retries_a_locked_parent() {
        fn parent_locked_once(_method: &str, path: &str) -> u16 {
            static PARENT_CALLS: AtomicU64 = AtomicU64::new(0);
            if path.ends_with("/IntegrationTests")
                && PARENT_CALLS.fetch_add(1, Ordering::SeqCst) == 0
            {
                423
            } else {
                201
            }
        }
        let (url, log) = spawn_recording_server(parent_locked_once).await;

        mkcol_client(&url)
            .create_folder_all("IntegrationTests/Pipelines")
            .await
            .unwrap();

        let paths: Vec<String> = log.lock().unwrap().iter().map(|r| r.path.clone()).collect();
        assert_eq!(
            paths,
            [
                "/remote.php/dav/files/user/IntegrationTests",
                "/remote.php/dav/files/user/IntegrationTests",
                "/remote.php/dav/files/user/IntegrationTests/Pipelines",
            ]
        );
    }

    #[tokio::test]
    async fn chunked_upload_follows_v2_protocol() {
        let (url, log) = spawn_recording_server(ok_for_all).await;
        let client =
            NextcloudClient::new(ClientConfig::with_credentials(&url, "user", "pass").unwrap())
                .unwrap();
        let file = temp_file("chunked.bin", 2500);

        let events = Arc::new(std::sync::Mutex::new(Vec::new()));
        let events_cb = events.clone();
        let callback: ProgressCallback = Arc::new(move |e| events_cb.lock().unwrap().push(e));

        let result = client
            .upload_chunked_with_size(&file, "file.bin", 2500, 1024, Some(callback))
            .await;
        std::fs::remove_file(&file).ok();
        assert_eq!(result.unwrap(), 2500);

        let reqs = log.lock().unwrap().clone();
        let destination = format!("{url}remote.php/dav/files/user/file.bin");
        let methods: Vec<&str> = reqs.iter().map(|r| r.method.as_str()).collect();
        assert_eq!(methods, ["MKCOL", "PUT", "PUT", "PUT", "MOVE"]);

        let folder = &reqs[0].path;
        assert!(folder.starts_with("/remote.php/dav/uploads/user/nut-"), "{folder}");
        assert!(folder.ends_with('/'));
        for r in &reqs {
            assert_eq!(r.headers.get("destination"), Some(&destination), "{r:?}");
        }

        let chunks: Vec<(String, usize)> = reqs[1..4]
            .iter()
            .map(|r| (r.path.trim_start_matches(folder.as_str()).to_string(), r.body_len))
            .collect();
        assert_eq!(
            chunks,
            [
                ("00001".to_string(), 1024),
                ("00002".to_string(), 1024),
                ("00003".to_string(), 452)
            ]
        );
        for r in &reqs[1..] {
            assert_eq!(r.headers.get("oc-total-length").map(String::as_str), Some("2500"));
        }
        assert_eq!(reqs[4].path, format!("{folder}.file"));

        let events = events.lock().unwrap().clone();
        assert_eq!(events.first(), Some(&ProgressEvent::Started { total_bytes: Some(2500) }));
        assert_eq!(events.last(), Some(&ProgressEvent::Completed { total_bytes: 2500 }));
        let progress: Vec<u64> = events
            .iter()
            .filter_map(|e| match e {
                ProgressEvent::Progress { bytes_transferred, .. } => Some(*bytes_transferred),
                _ => None,
            })
            .collect();
        assert!(progress.windows(2).all(|w| w[0] < w[1]), "{progress:?}");
        assert_eq!(progress.last(), Some(&2500));
    }

    #[tokio::test]
    async fn chunked_upload_progress_is_reported_within_chunks() {
        let (url, _log) = spawn_recording_server(ok_for_all).await;
        let client =
            NextcloudClient::new(ClientConfig::with_credentials(&url, "user", "pass").unwrap())
                .unwrap();
        // One chunk of 4 stream buffers.
        let size = 4 * DEFAULT_CHUNK_SIZE;
        let file = temp_file("progress.bin", size);

        let count = Arc::new(AtomicU64::new(0));
        let count_cb = count.clone();
        let callback: ProgressCallback = Arc::new(move |e| {
            if matches!(e, ProgressEvent::Progress { .. }) {
                count_cb.fetch_add(1, Ordering::Relaxed);
            }
        });

        let result = client
            .upload_chunked_with_size(&file, "p.bin", size as u64, size, Some(callback))
            .await;
        std::fs::remove_file(&file).ok();
        result.unwrap();
        assert_eq!(count.load(Ordering::Relaxed), 4);
    }

    #[tokio::test]
    async fn failed_chunk_deletes_upload_folder() {
        fn fail_second_chunk(method: &str, path: &str) -> u16 {
            if method == "PUT" && path.ends_with("/00002") {
                507
            } else {
                ok_for_all(method, path)
            }
        }
        let (url, log) = spawn_recording_server(fail_second_chunk).await;
        let client =
            NextcloudClient::new(ClientConfig::with_credentials(&url, "user", "pass").unwrap())
                .unwrap();
        let file = temp_file("fail.bin", 2500);

        let result = client
            .upload_chunked_with_size(&file, "file.bin", 2500, 1024, None)
            .await;
        std::fs::remove_file(&file).ok();

        match result {
            Err(NextcloudError::ServerError { status: 507, message }) => {
                assert!(message.contains("chunk 2"), "{message}")
            }
            other => panic!("expected 507 ServerError, got {other:?}"),
        }
        let reqs = log.lock().unwrap().clone();
        let methods: Vec<&str> = reqs.iter().map(|r| r.method.as_str()).collect();
        assert_eq!(methods, ["MKCOL", "PUT", "PUT", "DELETE"]);
        assert_eq!(reqs[3].path, reqs[0].path);
    }

    #[test]
    fn chunk_size_grows_to_respect_chunk_limit() {
        let base = NEXTCLOUD_CHUNK_SIZE;
        assert_eq!(effective_chunk_size(500 * 1024 * 1024, base), base);
        let huge = (base as u64) * NEXTCLOUD_MAX_CHUNKS * 3;
        let size = effective_chunk_size(huge, base);
        assert!(huge.div_ceil(size as u64) <= NEXTCLOUD_MAX_CHUNKS);
        assert!(size > base);
    }
}

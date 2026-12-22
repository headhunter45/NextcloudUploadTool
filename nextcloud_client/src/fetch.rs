//! Authenticated WebDAV downloads that survive flaky connections.
//!
//! [`NextcloudClient::download_file`] streams a remote file into a partial file next to the
//! destination and renames it into place only once it is complete, so an interrupted
//! download never replaces a good file. The partial file is kept when a download fails, and
//! the next call resumes it with a `Range` request guarded by `If-Range`: if the remote file
//! changed in the meantime, the server sends the whole new file instead and the download
//! starts over.
//!
//! Like uploads, downloads have no total deadline: they fail only when no data arrives for
//! [`ClientConfig::upload_stall_timeout`](crate::ClientConfig::upload_stall_timeout).

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use futures_util::StreamExt;
use reqwest::StatusCode;
use reqwest::header::{CONTENT_RANGE, ETAG, HeaderMap, IF_RANGE, LAST_MODIFIED, RANGE};
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncWrite, AsyncWriteExt};

use crate::checksum::{Sha1Hasher, normalize_checksums};
use crate::client::NextcloudClient;
use crate::error::{NextcloudError, Result};
use crate::listing::parse_http_date;
use crate::progress::{ProgressCallback, ProgressEvent};

/// Prefix of the partial files written next to a download's destination (and of their
/// metadata files). Sync filters should ignore names starting with it.
pub const PARTIAL_FILE_PREFIX: &str = ".nut-tmp-";

const PARTIAL_SUFFIX: &str = ".part";
const META_SUFFIX: &str = ".meta";

/// Options for [`NextcloudClient::download_file`].
#[derive(Clone)]
pub struct DownloadOptions {
    /// Called as the download progresses.
    pub callback: Option<ProgressCallback>,
    /// Resume a partial file left by an earlier, interrupted download of the same remote
    /// file. Defaults to `true`.
    pub resume: bool,
    /// Set the downloaded file's modification time to the remote file's. Defaults to `true`.
    pub set_mtime: bool,
}

impl Default for DownloadOptions {
    fn default() -> Self {
        Self {
            callback: None,
            resume: true,
            set_mtime: true,
        }
    }
}

impl std::fmt::Debug for DownloadOptions {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DownloadOptions")
            .field("callback", &self.callback.as_ref().map(|_| "<callback>"))
            .field("resume", &self.resume)
            .field("set_mtime", &self.set_mtime)
            .finish()
    }
}

/// The outcome of a successful download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DownloadResult {
    /// Size of the complete file in bytes.
    pub size: u64,
    /// How many of those bytes came from an earlier, interrupted download (0 if the
    /// download started from the beginning).
    pub resumed_from: u64,
    /// The remote file's ETag, without quotes (the same form as
    /// [`RemoteEntry::etag`](crate::RemoteEntry::etag)).
    pub etag: Option<String>,
    /// The remote file's modification time, in Unix seconds.
    pub mtime: Option<i64>,
    /// SHA1 (40 lowercase hex digits) of the complete file as written, including any
    /// resumed part.
    pub sha1: Option<String>,
    /// The checksums the server returned in its `OC-Checksum` header, normalized with
    /// [`normalize_checksums`]; `None` when it sent none.
    pub checksums: Option<String>,
}

/// What is stored next to a partial file so the download can be resumed safely.
#[derive(Debug, Serialize, Deserialize)]
struct PartialMeta {
    remote_path: String,
    /// The raw `ETag` header of the response the partial data came from.
    etag: String,
}

impl NextcloudClient {
    /// Downloads a remote file into `writer`, returning its size, ETag and modification
    /// time. The download is not resumable; use [`download_file`](Self::download_file) for
    /// that.
    pub async fn download_to_writer<W>(
        &self,
        remote_path: &str,
        writer: &mut W,
        callback: Option<ProgressCallback>,
    ) -> Result<DownloadResult>
    where
        W: AsyncWrite + Unpin + ?Sized,
    {
        let response = self.download_request(remote_path, None).await?;
        let info = ResponseInfo::from_headers(response.headers());
        let total = response.content_length();
        let mut hasher = Sha1Hasher::new();
        let size = self
            .copy_body(
                response,
                writer,
                0,
                total,
                callback.as_ref(),
                remote_path,
                &mut hasher,
            )
            .await?;
        writer.flush().await?;
        Ok(DownloadResult {
            size,
            resumed_from: 0,
            etag: info.etag(),
            mtime: info.mtime,
            sha1: Some(hasher.finish()),
            checksums: info.checksums,
        })
    }

    /// Downloads a remote file to `local_path`, replacing it atomically once the download
    /// is complete.
    ///
    /// Data is written to a partial file (named with [`PARTIAL_FILE_PREFIX`]) in the same
    /// folder, which must exist. If the download fails, the partial file is kept, and a
    /// later call with [`DownloadOptions::resume`] continues where it stopped, unless the
    /// remote file has changed since, in which case it starts over.
    pub async fn download_file(
        &self,
        remote_path: &str,
        local_path: impl AsRef<Path>,
        options: &DownloadOptions,
    ) -> Result<DownloadResult> {
        let local_path = local_path.as_ref();
        let (partial, meta_path) = partial_paths(local_path)?;
        let callback = options.callback.as_ref();

        // Try to resume a partial file from an earlier attempt.
        let mut started = None;
        if options.resume
            && let Some((offset, etag)) = resumable(&partial, &meta_path, remote_path).await
        {
            let response = self
                .download_request(remote_path, Some((offset, &etag)))
                .await?;
            match response.status() {
                StatusCode::PARTIAL_CONTENT => {
                    if let Some((start, total)) = content_range(response.headers())
                        && start == offset
                    {
                        started = Some((response, offset, total));
                    }
                }
                // The file changed since the partial download (If-Range did not match): the
                // server sent the whole new file.
                StatusCode::OK => {
                    let total = response.content_length();
                    started = Some((response, 0, total));
                }
                // 416 or anything unexpected: start over below.
                _ => {}
            }
        }

        let (response, offset, total) = match started {
            Some(started) => started,
            None => {
                let response = self.download_request(remote_path, None).await?;
                let total = response.content_length();
                (response, 0, total)
            }
        };
        let info = ResponseInfo::from_headers(response.headers());

        let mut file = if offset > 0 {
            tokio::fs::OpenOptions::new()
                .append(true)
                .open(&partial)
                .await?
        } else {
            let file = tokio::fs::File::create(&partial).await?;
            // Remember which version this data belongs to, so the download can be resumed.
            // Weak ETags cannot be used with If-Range.
            match info.raw_etag.as_deref() {
                Some(etag) if options.resume && !etag.starts_with("W/") => {
                    let meta = PartialMeta {
                        remote_path: remote_path.to_string(),
                        etag: etag.to_string(),
                    };
                    tokio::fs::write(&meta_path, serde_json::to_vec(&meta)?).await?;
                }
                _ => remove_if_present(&meta_path).await?,
            }
            file
        };

        let mut hasher = Sha1Hasher::new();
        if offset > 0 {
            hash_prefix(&partial, offset, &mut hasher).await?;
        }
        let copied = self
            .copy_body(
                response,
                &mut file,
                offset,
                total,
                callback,
                remote_path,
                &mut hasher,
            )
            .await;
        let size = match copied {
            Ok(size) => size,
            Err(e) => {
                // Finish writing what arrived (tokio writes in the background), so the
                // partial file is complete when the caller looks at it or resumes it.
                let _ = file.flush().await;
                return Err(e);
            }
        };
        file.flush().await?;
        file.sync_all().await?;
        let file = file.into_std().await;
        if options.set_mtime
            && let Some(mtime) = info.mtime
        {
            let time = if mtime >= 0 {
                SystemTime::UNIX_EPOCH + Duration::from_secs(mtime as u64)
            } else {
                SystemTime::UNIX_EPOCH - Duration::from_secs(mtime.unsigned_abs())
            };
            file.set_modified(time)?;
        }
        drop(file);

        tokio::fs::rename(&partial, local_path).await?;
        remove_if_present(&meta_path).await?;

        Ok(DownloadResult {
            size,
            resumed_from: offset,
            etag: info.etag(),
            mtime: info.mtime,
            sha1: Some(hasher.finish()),
            checksums: info.checksums,
        })
    }

    /// Sends a `GET` for `remote_path`, optionally for the bytes from `offset` on if the
    /// file still has the ETag `if_range`. Returns the response for 200, 206 and 416;
    /// other statuses become errors.
    async fn download_request(
        &self,
        remote_path: &str,
        range: Option<(u64, &str)>,
    ) -> Result<reqwest::Response> {
        let url = self.webdav_url(remote_path)?;
        // The upload client has no total deadline; the watchdog below limits waiting.
        let mut request = self.upload_http.get(url);
        if let Some((offset, etag)) = range {
            request = request
                .header(RANGE, format!("bytes={offset}-"))
                .header(IF_RANGE, etag);
        }

        let stall = self.config.upload_stall_timeout;
        let response = tokio::time::timeout(stall, request.send())
            .await
            .map_err(|_| NextcloudError::DownloadStalled {
                path: remote_path.to_string(),
                stall,
            })??;

        match response.status() {
            StatusCode::OK | StatusCode::PARTIAL_CONTENT | StatusCode::RANGE_NOT_SATISFIABLE => {
                Ok(response)
            }
            StatusCode::UNAUTHORIZED => Err(NextcloudError::AuthenticationFailed {
                username: self.username().unwrap_or_default().to_string(),
                message: "The server rejected the credentials while downloading".into(),
            }),
            StatusCode::NOT_FOUND => Err(NextcloudError::NotFound {
                path: remote_path.to_string(),
            }),
            status => {
                let body = response.text().await.unwrap_or_default();
                Err(NextcloudError::ServerError {
                    status: status.as_u16(),
                    message: format!("GET {remote_path} failed: {}", body.trim()),
                })
            }
        }
    }

    /// Streams a response body into `writer`, failing if no data arrives for the stall
    /// timeout or if the body ends before `total` bytes. `offset` bytes are already
    /// written. Returns the total number of bytes, including `offset`.
    #[allow(clippy::too_many_arguments)] // private helper; grew a hasher for NUT-052
    async fn copy_body<W>(
        &self,
        response: reqwest::Response,
        writer: &mut W,
        offset: u64,
        total: Option<u64>,
        callback: Option<&ProgressCallback>,
        remote_path: &str,
        hasher: &mut Sha1Hasher,
    ) -> Result<u64>
    where
        W: AsyncWrite + Unpin + ?Sized,
    {
        let stall = self.config.upload_stall_timeout;
        // For a 206 response `total` is the whole file; for 200 it is the body length.
        let notify = |event| {
            if let Some(callback) = callback {
                callback(event);
            }
        };
        notify(ProgressEvent::Started { total_bytes: total });

        let mut written = offset;
        let mut stream = response.bytes_stream();
        loop {
            let next = tokio::time::timeout(stall, stream.next())
                .await
                .map_err(|_| NextcloudError::DownloadStalled {
                    path: remote_path.to_string(),
                    stall,
                })?;
            let Some(chunk) = next else { break };
            let chunk = chunk?;
            writer.write_all(&chunk).await?;
            hasher.update(&chunk);
            written += chunk.len() as u64;
            notify(ProgressEvent::Progress {
                bytes_transferred: written,
                total_bytes: total,
            });
        }

        if let Some(total) = total
            && written != total
        {
            return Err(NextcloudError::Other(format!(
                "Download of '{remote_path}' ended after {written} of {total} bytes"
            )));
        }
        notify(ProgressEvent::Completed {
            total_bytes: written,
        });
        Ok(written)
    }
}

/// The headers of a download response that describe the remote file.
struct ResponseInfo {
    raw_etag: Option<String>,
    mtime: Option<i64>,
    checksums: Option<String>,
}

impl ResponseInfo {
    fn from_headers(headers: &HeaderMap) -> Self {
        let text = |name| headers.get(name).and_then(|v| v.to_str().ok());
        Self {
            raw_etag: text(ETAG.as_str())
                .or_else(|| text("OC-ETag"))
                .map(str::to_string),
            mtime: text(LAST_MODIFIED.as_str()).and_then(parse_http_date),
            checksums: text("OC-Checksum")
                .map(normalize_checksums)
                .filter(|c| !c.is_empty()),
        }
    }

    fn etag(&self) -> Option<String> {
        let etag = self.raw_etag.as_deref()?;
        Some(etag.trim_start_matches("W/").trim_matches('"').to_string())
    }
}

/// Feeds the first `len` bytes of the partial file at `path` to `hasher`, so a resumed
/// download's checksum covers the whole file.
async fn hash_prefix(path: &Path, len: u64, hasher: &mut Sha1Hasher) -> Result<()> {
    use tokio::io::AsyncReadExt;
    let mut file = tokio::fs::File::open(path).await?.take(len);
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buffer).await?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    Ok(())
}

/// Parses `Content-Range: bytes <start>-<end>/<total>` into the start and the total size
/// (`None` when the total is `*`).
fn content_range(headers: &HeaderMap) -> Option<(u64, Option<u64>)> {
    let value = headers.get(CONTENT_RANGE)?.to_str().ok()?;
    let (range, total) = value.strip_prefix("bytes ")?.split_once('/')?;
    let start = range.split_once('-')?.0.trim().parse().ok()?;
    let total = match total.trim() {
        "*" => None,
        t => Some(t.parse().ok()?),
    };
    Some((start, total))
}

/// The partial file and its metadata file for a download to `local_path`.
fn partial_paths(local_path: &Path) -> Result<(PathBuf, PathBuf)> {
    let name = local_path
        .file_name()
        .ok_or_else(|| NextcloudError::InvalidPath {
            path: local_path.display().to_string(),
            reason: "the download destination has no file name".into(),
        })?;
    let mut partial_name = OsString::from(PARTIAL_FILE_PREFIX);
    partial_name.push(name);
    partial_name.push(PARTIAL_SUFFIX);
    let partial = local_path.with_file_name(&partial_name);
    partial_name.push(META_SUFFIX);
    let meta = local_path.with_file_name(partial_name);
    Ok((partial, meta))
}

/// The size and ETag of a resumable partial file for `remote_path`, if there is one.
async fn resumable(partial: &Path, meta_path: &Path, remote_path: &str) -> Option<(u64, String)> {
    let size = tokio::fs::metadata(partial).await.ok()?.len();
    let meta: PartialMeta = serde_json::from_slice(&tokio::fs::read(meta_path).await.ok()?).ok()?;
    (size > 0 && meta.remote_path == remote_path).then_some((size, meta.etag))
}

async fn remove_if_present(path: &Path) -> Result<()> {
    match tokio::fs::remove_file(path).await {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ClientConfig;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    /// The remote file the mock server serves, and how it misbehaves.
    struct Remote {
        content: Vec<u8>,
        etag: String,
        /// Close the connection after sending this many body bytes (once).
        cut_after: Option<usize>,
        /// Send the headers, then nothing.
        stall: bool,
        /// (Range, If-Range) of each request.
        requests: Vec<(Option<String>, Option<String>)>,
    }

    type Shared = Arc<Mutex<Remote>>;

    /// A WebDAV GET server honoring `Range` with `If-Range`, like Nextcloud.
    async fn spawn_server(content: &[u8], etag: &str) -> (String, Shared) {
        let remote = Arc::new(Mutex::new(Remote {
            content: content.to_vec(),
            etag: etag.to_string(),
            cut_after: None,
            stall: false,
            requests: Vec::new(),
        }));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let shared = remote.clone();
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let remote = shared.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                        let n = socket.read(&mut chunk).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                    }
                    let head = String::from_utf8_lossy(&buf).to_string();
                    let header = |name: &str| {
                        head.lines().find_map(|l| {
                            let (k, v) = l.split_once(':')?;
                            k.eq_ignore_ascii_case(name).then(|| v.trim().to_string())
                        })
                    };
                    let (range, if_range) = (header("range"), header("if-range"));
                    let path = head.split_whitespace().nth(1).unwrap_or("").to_string();

                    let (status, extra, body, cut, stall) = {
                        let mut r = remote.lock().unwrap();
                        r.requests.push((range.clone(), if_range.clone()));
                        let quoted = format!("\"{}\"", r.etag);
                        let len = r.content.len();
                        let start = range
                            .as_deref()
                            .and_then(|v| v.strip_prefix("bytes="))
                            .and_then(|v| v.strip_suffix('-'))
                            .and_then(|v| v.parse::<usize>().ok())
                            .filter(|_| if_range.as_deref() == Some(quoted.as_str()));
                        let cut = r.cut_after.take();
                        if !path.ends_with("/file.bin") {
                            (404, String::new(), Vec::new(), None, false)
                        } else {
                            match start {
                                Some(s) if s >= len => (
                                    416,
                                    format!("Content-Range: bytes */{len}\r\n"),
                                    Vec::new(),
                                    None,
                                    false,
                                ),
                                Some(s) => (
                                    206,
                                    format!("Content-Range: bytes {s}-{}/{len}\r\n", len - 1),
                                    r.content[s..].to_vec(),
                                    cut,
                                    r.stall,
                                ),
                                None => (200, String::new(), r.content.clone(), cut, r.stall),
                            }
                        }
                    };
                    let etag = remote.lock().unwrap().etag.clone();
                    let response = format!(
                        "HTTP/1.1 {status} X\r\nETag: \"{etag}\"\r\nLast-Modified: Sun, 06 Nov 1994 08:49:37 GMT\r\nOC-Checksum: md5:FF SHA1:AB\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = socket.write_all(response.as_bytes()).await;
                    if stall {
                        tokio::time::sleep(Duration::from_secs(5)).await;
                        return;
                    }
                    let end = cut.unwrap_or(body.len()).min(body.len());
                    let _ = socket.write_all(&body[..end]).await;
                    let _ = socket.flush().await;
                });
            }
        });
        (url, remote)
    }

    fn client(url: &str) -> NextcloudClient {
        let mut config = ClientConfig::with_credentials(url, "user", "pass").unwrap();
        config.upload_stall_timeout = Duration::from_millis(300);
        NextcloudClient::new(config).unwrap()
    }

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static COUNTER: AtomicUsize = AtomicUsize::new(0);
            let path = std::env::temp_dir().join(format!(
                "nut-fetch-test-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::SeqCst)
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn names(&self) -> Vec<String> {
            let mut names: Vec<String> = std::fs::read_dir(&self.0)
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn content(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i % 251) as u8).collect()
    }

    const NOV_1994: i64 = 784_111_777;

    #[tokio::test]
    async fn downloads_a_whole_file_and_sets_its_mtime() {
        let data = content(100_000);
        let (url, _) = spawn_server(&data, "v1").await;
        let dir = TempDir::new();
        let dest = dir.0.join("out.bin");
        std::fs::write(&dest, b"old").unwrap();

        let events = Arc::new(Mutex::new(Vec::new()));
        let log = events.clone();
        let options = DownloadOptions {
            callback: Some(Arc::new(move |e| log.lock().unwrap().push(e))),
            ..Default::default()
        };
        let result = client(&url)
            .download_file("/file.bin", &dest, &options)
            .await
            .unwrap();

        assert_eq!(
            result,
            DownloadResult {
                size: 100_000,
                resumed_from: 0,
                etag: Some("v1".into()),
                mtime: Some(NOV_1994),
                sha1: Some(crate::checksum::sha1_hex(&data)),
                checksums: Some("MD5:ff SHA1:ab".into()),
            }
        );
        assert_eq!(std::fs::read(&dest).unwrap(), data);
        let modified = std::fs::metadata(&dest).unwrap().modified().unwrap();
        assert_eq!(
            modified,
            SystemTime::UNIX_EPOCH + Duration::from_secs(NOV_1994 as u64)
        );
        assert_eq!(dir.names(), ["out.bin"], "no partial files left behind");

        let events = events.lock().unwrap();
        assert_eq!(
            events.first(),
            Some(&ProgressEvent::Started {
                total_bytes: Some(100_000)
            })
        );
        assert_eq!(
            events.last(),
            Some(&ProgressEvent::Completed {
                total_bytes: 100_000
            })
        );
    }

    #[tokio::test]
    async fn interrupted_download_keeps_the_old_file_and_resumes() {
        let data = content(200_000);
        let (url, remote) = spawn_server(&data, "v1").await;
        let dir = TempDir::new();
        let dest = dir.0.join("out.bin");
        std::fs::write(&dest, b"good old file").unwrap();
        let client = client(&url);

        remote.lock().unwrap().cut_after = Some(70_000);
        let err = client
            .download_file("/file.bin", &dest, &DownloadOptions::default())
            .await;
        assert!(err.is_err(), "a cut-off body must fail: {err:?}");
        assert_eq!(std::fs::read(&dest).unwrap(), b"good old file");
        assert_eq!(
            dir.names(),
            [
                ".nut-tmp-out.bin.part",
                ".nut-tmp-out.bin.part.meta",
                "out.bin"
            ]
        );
        let partial = std::fs::metadata(dir.0.join(".nut-tmp-out.bin.part"))
            .unwrap()
            .len();
        assert!(partial > 0 && partial < 200_000);

        let result = client
            .download_file("/file.bin", &dest, &DownloadOptions::default())
            .await
            .unwrap();
        assert_eq!(result.size, 200_000);
        assert_eq!(result.resumed_from, partial);
        assert_eq!(std::fs::read(&dest).unwrap(), data);
        assert_eq!(
            result.sha1,
            Some(crate::checksum::sha1_hex(&data)),
            "the checksum covers the resumed part too"
        );
        assert_eq!(dir.names(), ["out.bin"]);

        let requests = &remote.lock().unwrap().requests;
        assert_eq!(
            requests[1],
            (Some(format!("bytes={partial}-")), Some("\"v1\"".into()))
        );
    }

    #[tokio::test]
    async fn remote_change_before_resume_restarts_the_download() {
        let (url, remote) = spawn_server(&content(150_000), "v1").await;
        let dir = TempDir::new();
        let dest = dir.0.join("out.bin");
        let client = client(&url);

        remote.lock().unwrap().cut_after = Some(50_000);
        assert!(
            client
                .download_file("/file.bin", &dest, &DownloadOptions::default())
                .await
                .is_err()
        );

        // The file changes on the server: If-Range no longer matches, so the server sends
        // the whole new file, which must replace the partial data rather than extend it.
        let new_data: Vec<u8> = content(120_000).into_iter().rev().collect();
        {
            let mut r = remote.lock().unwrap();
            r.content = new_data.clone();
            r.etag = "v2".into();
        }
        let result = client
            .download_file("/file.bin", &dest, &DownloadOptions::default())
            .await
            .unwrap();
        assert_eq!((result.size, result.resumed_from), (120_000, 0));
        assert_eq!(result.etag.as_deref(), Some("v2"));
        assert_eq!(std::fs::read(&dest).unwrap(), new_data);
        assert_eq!(dir.names(), ["out.bin"]);
    }

    #[tokio::test]
    async fn unsatisfiable_range_restarts_the_download() {
        let data = content(1_000);
        let (url, _) = spawn_server(&data, "v1").await;
        let dir = TempDir::new();
        let dest = dir.0.join("out.bin");
        // A partial file as long as the remote file (e.g. interrupted just before rename).
        std::fs::write(dir.0.join(".nut-tmp-out.bin.part"), &data).unwrap();
        std::fs::write(
            dir.0.join(".nut-tmp-out.bin.part.meta"),
            r#"{"remote_path":"/file.bin","etag":"\"v1\""}"#,
        )
        .unwrap();

        let result = client(&url)
            .download_file("/file.bin", &dest, &DownloadOptions::default())
            .await
            .unwrap();
        assert_eq!((result.size, result.resumed_from), (1_000, 0));
        assert_eq!(std::fs::read(&dest).unwrap(), data);
    }

    #[tokio::test]
    async fn partial_file_for_another_remote_path_is_not_resumed() {
        let data = content(1_000);
        let (url, remote) = spawn_server(&data, "v1").await;
        let dir = TempDir::new();
        let dest = dir.0.join("out.bin");
        std::fs::write(dir.0.join(".nut-tmp-out.bin.part"), b"junk").unwrap();
        std::fs::write(
            dir.0.join(".nut-tmp-out.bin.part.meta"),
            r#"{"remote_path":"/other/file.bin","etag":"\"v1\""}"#,
        )
        .unwrap();

        let result = client(&url)
            .download_file("/file.bin", &dest, &DownloadOptions::default())
            .await
            .unwrap();
        assert_eq!(result.resumed_from, 0);
        assert_eq!(std::fs::read(&dest).unwrap(), data);
        assert_eq!(remote.lock().unwrap().requests, [(None, None)]);
    }

    #[tokio::test]
    async fn stalled_download_fails_and_keeps_the_partial_file() {
        let (url, remote) = spawn_server(&content(1_000), "v1").await;
        remote.lock().unwrap().stall = true;
        let dir = TempDir::new();
        let dest = dir.0.join("out.bin");

        let err = client(&url)
            .download_file("/file.bin", &dest, &DownloadOptions::default())
            .await;
        assert!(
            matches!(err, Err(NextcloudError::DownloadStalled { .. })),
            "{err:?}"
        );
        assert!(!dest.exists());
        assert!(dir.0.join(".nut-tmp-out.bin.part.meta").exists());
    }

    #[tokio::test]
    async fn missing_remote_file_is_not_found_and_leaves_nothing() {
        let (url, _) = spawn_server(b"x", "v1").await;
        let dir = TempDir::new();
        let err = client(&url)
            .download_file(
                "/missing.bin",
                dir.0.join("out.bin"),
                &DownloadOptions::default(),
            )
            .await;
        assert!(
            matches!(err, Err(NextcloudError::NotFound { .. })),
            "{err:?}"
        );
        assert!(dir.names().is_empty());
    }

    #[tokio::test]
    async fn downloads_into_a_writer() {
        let data = content(5_000);
        let (url, _) = spawn_server(&data, "v1").await;
        let mut out = Vec::new();
        let result = client(&url)
            .download_to_writer("/file.bin", &mut out, None)
            .await
            .unwrap();
        assert_eq!(out, data);
        assert_eq!(result.etag.as_deref(), Some("v1"));
        assert_eq!(result.mtime, Some(NOV_1994));
    }

    #[test]
    fn parses_content_range() {
        let mut headers = HeaderMap::new();
        headers.insert(CONTENT_RANGE, "bytes 100-199/1000".parse().unwrap());
        assert_eq!(content_range(&headers), Some((100, Some(1000))));
        headers.insert(CONTENT_RANGE, "bytes 5-9/*".parse().unwrap());
        assert_eq!(content_range(&headers), Some((5, None)));
        headers.insert(CONTENT_RANGE, "bytes */1000".parse().unwrap());
        assert_eq!(content_range(&headers), None);
    }

    #[test]
    fn partial_files_sit_next_to_the_destination() {
        let (partial, meta) = partial_paths(Path::new("/a/b/photo #1.jpg")).unwrap();
        assert_eq!(partial, Path::new("/a/b/.nut-tmp-photo #1.jpg.part"));
        assert_eq!(meta, Path::new("/a/b/.nut-tmp-photo #1.jpg.part.meta"));
        assert!(partial_paths(Path::new("/")).is_err());
    }
}

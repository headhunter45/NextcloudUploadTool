use reqwest::header::{HeaderMap, HeaderValue, AUTHORIZATION, USER_AGENT};
use serde::{Deserialize, Serialize};
use std::path::Path;
use url::Url;

use crate::config::ClientConfig;
use crate::error::{NextcloudError, Result};
use crate::models::{UploadOptions, UploadResult};
use crate::progress::ProgressCallback;
use crate::sharing::OcsEnvelope;

/// Response payload from Nextcloud's `/status.php` endpoint.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerStatus {
    pub installed: bool,
    pub maintenance: bool,
    pub version: String,

    #[serde(rename = "versionstring")]
    pub version_string: String,

    pub edition: String,

    #[serde(rename = "productname", default)]
    pub product_name: Option<String>,
}

/// The core Nextcloud client instance.
#[derive(Debug, Clone)]
pub struct NextcloudClient {
    pub(crate) config: ClientConfig,
    pub(crate) http: reqwest::Client,
    /// Client for streaming uploads: no total request deadline (uploads may legitimately take
    /// far longer than `config.timeout`); stalls are detected by `upload_stall_timeout` instead.
    pub(crate) upload_http: reqwest::Client,
}

impl NextcloudClient {
    /// Create a new `NextcloudClient` from a [`ClientConfig`].
    pub fn new(config: ClientConfig) -> Result<Self> {
        let mut headers = HeaderMap::new();

        // Set User-Agent
        headers.insert(
            USER_AGENT,
            HeaderValue::from_str(&config.user_agent)
                .map_err(|e| NextcloudError::Other(e.to_string()))?,
        );

        // Set Basic Auth header if credentials are provided
        if let Some(ref creds) = config.credentials {
            let raw_auth = format!("{}:{}", creds.username, creds.app_password);
            let encoded = base64_encode(raw_auth.as_bytes());
            let mut auth_val = HeaderValue::from_str(&format!("Basic {encoded}"))
                .map_err(|e| NextcloudError::Other(e.to_string()))?;
            auth_val.set_sensitive(true);
            headers.insert(AUTHORIZATION, auth_val);
        }

        // Standard Nextcloud OCS headers for JSON responses
        headers.insert("OCS-APIRequest", HeaderValue::from_static("true"));

        let http = reqwest::Client::builder()
            .default_headers(headers.clone())
            .timeout(config.timeout)
            .build()?;

        let upload_http = reqwest::Client::builder()
            .default_headers(headers)
            .connect_timeout(config.timeout)
            .tcp_keepalive(std::time::Duration::from_secs(30))
            .build()?;

        Ok(Self {
            config,
            http,
            upload_http,
        })
    }

    /// Reference to the underlying client configuration.
    pub fn config(&self) -> &ClientConfig {
        &self.config
    }

    /// Access the underlying `reqwest::Client` for raw HTTP operations.
    pub fn http(&self) -> &reqwest::Client {
        &self.http
    }

    /// Nextcloud username configured for this client (if any).
    pub fn username(&self) -> Option<&str> {
        self.config.credentials.as_ref().map(|c| c.username.as_str())
    }

    /// The user's ID on the server, used in WebDAV paths: the configured one, else the
    /// username.
    pub fn user_id(&self) -> Option<&str> {
        let credentials = self.config.credentials.as_ref()?;
        Some(credentials.user_id.as_deref().unwrap_or(&credentials.username))
    }

    /// Ask the server for the ID of the user this client logs in as. It differs from the
    /// username when that is an email address, and WebDAV paths only work with the ID.
    pub async fn fetch_user_id(&self) -> Result<String> {
        #[derive(Deserialize)]
        struct User {
            id: String,
        }

        let url = self.config.server_url.join("ocs/v2.php/cloud/user?format=json")?;
        let response = self.http.get(url).send().await?;
        if response.status() == reqwest::StatusCode::UNAUTHORIZED {
            return Err(NextcloudError::AuthenticationFailed {
                username: self.username().unwrap_or_default().to_string(),
                message: "Invalid credentials or unauthorized access".to_string(),
            });
        }
        let envelope: OcsEnvelope<User> = response.error_for_status()?.json().await?;
        Ok(envelope.into_data()?.id)
    }

    /// Check that the login works, including access to the user's files, and return the
    /// user's ID to store with the account (see [`Self::fetch_user_id`]).
    pub async fn verify_login(&self) -> Result<String> {
        let user_id = self.fetch_user_id().await?;
        let mut client = self.clone();
        if let Some(credentials) = &mut client.config.credentials {
            credentials.user_id = Some(user_id.clone());
        }
        client.test_connection().await?;
        Ok(user_id)
    }

    /// Build the full WebDAV URL for a given remote file path.
    ///
    /// Nextcloud WebDAV endpoint format:
    /// `https://<host>/remote.php/dav/files/<user id>/<path>`
    ///
    /// Each path segment is percent-encoded, so names may contain `#`, `?`, `%`, spaces,
    /// and non-ASCII characters. A trailing slash in `remote_path` is kept.
    pub fn webdav_url(&self, remote_path: &str) -> Result<Url> {
        let user_id = self.user_id().ok_or_else(|| {
            NextcloudError::Other("Cannot generate WebDAV URL without username credentials".into())
        })?;
        let trailing_slash = remote_path.is_empty() || remote_path.ends_with('/');
        self.dav_url(
            &["remote.php", "dav", "files", user_id],
            remote_path,
            trailing_slash,
        )
    }

    /// Builds `<server_url>/<prefix...>/<remote_path...>`, percent-encoding every segment.
    ///
    /// Each name between slashes is encoded on its own, so characters such as `#`, `?`, `%`
    /// and spaces stay part of the name instead of starting a URL fragment or query, or
    /// being read as an escape. Empty segments are dropped (`a//b` is `a/b`).
    pub(crate) fn dav_url(
        &self,
        prefix: &[&str],
        remote_path: &str,
        trailing_slash: bool,
    ) -> Result<Url> {
        let mut url = self.config.server_url.clone();
        {
            let mut segments = url
                .path_segments_mut()
                .map_err(|_| NextcloudError::Other("Server URL cannot be a base URL".into()))?;
            segments
                .pop_if_empty()
                .extend(prefix)
                .extend(remote_path.split('/').filter(|s| !s.is_empty()));
            if trailing_slash {
                segments.push("");
            }
        }
        Ok(url)
    }

    /// Build the OCS sharing API URL.
    ///
    /// Nextcloud OCS sharing endpoint:
    /// `https://<host>/ocs/v2.php/apps/files_sharing/api/v1/shares`
    pub fn ocs_shares_url(&self) -> Result<Url> {
        self.config
            .server_url
            .join("ocs/v2.php/apps/files_sharing/api/v1/shares?format=json")
            .map_err(NextcloudError::from)
    }

    /// Check server reachability and retrieve server version info from `/status.php`.
    ///
    /// This endpoint does not require authentication.
    pub async fn check_status(&self) -> Result<ServerStatus> {
        let status_url = self.config.server_url.join("status.php")?;

        let response = self
            .http
            .get(status_url)
            .send()
            .await?
            .error_for_status()?;

        let status = response.json::<ServerStatus>().await?;
        Ok(status)
    }

    /// Test server connectivity and verify user credentials via WebDAV PROPFIND.
    pub async fn test_connection(&self) -> Result<ServerStatus> {
        let status = self.check_status().await?;

        if let Some(username) = self.username() {
            let root_dav = self.webdav_url("")?;
            let res = self
                .http
                .request(reqwest::Method::from_bytes(b"PROPFIND").unwrap(), root_dav)
                .header("Depth", "0")
                .send()
                .await?;

            if res.status() == reqwest::StatusCode::UNAUTHORIZED {
                return Err(NextcloudError::AuthenticationFailed {
                    username: username.to_string(),
                    message: "Invalid credentials or unauthorized access".to_string(),
                });
            }

            res.error_for_status()?;
        }

        Ok(status)
    }

    /// High-level orchestration method that uploads a file from disk and optionally generates a public share link.
    pub async fn upload_and_share<P: AsRef<Path>>(
        &self,
        local_path: P,
        options: &UploadOptions,
        progress: Option<ProgressCallback>,
    ) -> Result<UploadResult> {
        let uploaded = self
            .upload_file_with(
                local_path,
                &options.remote_path,
                &crate::webdav::UploadParams {
                    callback: progress,
                    ..Default::default()
                },
            )
            .await?;

        let (share_url, direct_download_url) = if options.create_share {
            let share = self
                .create_public_share(&options.remote_path, options.share_password.as_deref())
                .await?;
            let direct = self.direct_download_url(&share.token)?.to_string();
            (Some(share.url), Some(direct))
        } else {
            (None, None)
        };

        Ok(UploadResult {
            share_url,
            direct_download_url,
            ..uploaded
        })
    }
}

/// Simple Base64 encoder helper avoiding extra external crate dependencies.
fn base64_encode(data: &[u8]) -> String {
    const CHARSET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);

    for chunk in data.chunks(3) {
        let b0 = chunk[0];
        let b1 = chunk.get(1).copied().unwrap_or(0);
        let b2 = chunk.get(2).copied().unwrap_or(0);

        out.push(CHARSET[(b0 >> 2) as usize] as char);
        out.push(CHARSET[(((b0 & 0x03) << 4) | (b1 >> 4)) as usize] as char);

        if chunk.len() > 1 {
            out.push(CHARSET[(((b1 & 0x0F) << 2) | (b2 >> 6)) as usize] as char);
        } else {
            out.push('=');
        }

        if chunk.len() > 2 {
            out.push(CHARSET[(b2 & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AccountCredentials;

    #[test]
    fn test_webdav_url_builder() {
        let config = ClientConfig::new(
            "https://nextcloud.example.com",
            Some(AccountCredentials::new("bob", "app-pass")),
        )
        .unwrap();

        let client = NextcloudClient::new(config).unwrap();
        let url = client.webdav_url("Documents/test.pdf").unwrap();

        assert_eq!(
            url.as_str(),
            "https://nextcloud.example.com/remote.php/dav/files/bob/Documents/test.pdf"
        );
    }

    #[test]
    fn webdav_url_encodes_each_segment() {
        let config = ClientConfig::new(
            "https://cloud.example.com/nextcloud",
            Some(AccountCredentials::new("tom@example.com", "app-pass")),
        )
        .unwrap();
        let client = NextcloudClient::new(config).unwrap();
        let url = |p: &str| client.webdav_url(p).unwrap().to_string();
        let root = "https://cloud.example.com/nextcloud/remote.php/dav/files/tom@example.com";

        assert_eq!(url(""), format!("{root}/"));
        assert_eq!(url("/Docs/"), format!("{root}/Docs/"));
        assert_eq!(url("a#b.txt"), format!("{root}/a%23b.txt"));
        assert_eq!(url("a?b.txt"), format!("{root}/a%3Fb.txt"));
        assert_eq!(url("50% off.txt"), format!("{root}/50%25%20off.txt"));
        assert_eq!(
            url("%41.txt"),
            format!("{root}/%2541.txt"),
            "an existing escape is not decoded"
        );
        assert_eq!(
            url("Docs//café 日本.txt"),
            format!("{root}/Docs/caf%C3%A9%20%E6%97%A5%E6%9C%AC.txt")
        );
        assert_eq!(
            url("a+b.txt"),
            format!("{root}/a+b.txt"),
            "plus is literal in a path"
        );

        let parsed = client.webdav_url("x/a#b?c.txt").unwrap();
        assert_eq!(parsed.query(), None);
        assert_eq!(parsed.fragment(), None);
    }

    #[test]
    fn test_status_deserialization() {
        let sample_json = r#"{
            "installed": true,
            "maintenance": false,
            "version": "28.0.2.5",
            "versionstring": "28.0.2",
            "edition": "Community",
            "productname": "Nextcloud"
        }"#;

        let status: ServerStatus = serde_json::from_str(sample_json).unwrap();
        assert_eq!(status.version_string, "28.0.2");
        assert_eq!(status.product_name.as_deref(), Some("Nextcloud"));
    }
}

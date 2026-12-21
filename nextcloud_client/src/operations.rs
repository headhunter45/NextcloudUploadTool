//! WebDAV operations on existing remote files and folders: delete, move and rename.

use reqwest::{Method, StatusCode};

use crate::client::NextcloudClient;
use crate::error::{NextcloudError, Result};

impl NextcloudClient {
    /// Deletes a remote file or folder (a folder with everything in it). Deleting something
    /// that does not exist succeeds, so a repeated or concurrent delete is not an error.
    ///
    /// Nextcloud moves deleted items to the user's trash bin when the Deleted Files app is
    /// enabled.
    pub async fn delete(&self, remote_path: &str) -> Result<()> {
        if remote_path.trim_matches('/').is_empty() {
            return Err(NextcloudError::InvalidPath {
                path: remote_path.to_string(),
                reason: "refusing to delete the root folder".into(),
            });
        }
        let response = self
            .http
            .delete(self.webdav_url(remote_path)?)
            .send()
            .await?;
        match response.status() {
            StatusCode::NOT_FOUND => Ok(()),
            status if status.is_success() => Ok(()),
            _ => Err(self.operation_error(response, "DELETE", remote_path).await),
        }
    }

    /// Moves a remote file or folder to `to`, which must be a full path (including the
    /// name) in an existing folder.
    ///
    /// With `overwrite`, an existing item at `to` is replaced; without it, the move fails
    /// with [`NextcloudError::AlreadyExists`] and nothing changes. A missing source fails
    /// with [`NextcloudError::NotFound`].
    pub async fn move_item(&self, from: &str, to: &str, overwrite: bool) -> Result<()> {
        let destination = self.webdav_url(to)?;
        let response = self
            .http
            .request(
                Method::from_bytes(b"MOVE").expect("valid method"),
                self.webdav_url(from)?,
            )
            .header("Destination", destination.as_str())
            .header("Overwrite", if overwrite { "T" } else { "F" })
            .send()
            .await?;
        match response.status() {
            status if status.is_success() => Ok(()),
            StatusCode::NOT_FOUND => Err(NextcloudError::NotFound {
                path: from.to_string(),
            }),
            StatusCode::PRECONDITION_FAILED => Err(NextcloudError::AlreadyExists {
                path: to.to_string(),
            }),
            StatusCode::CONFLICT => Err(NextcloudError::NotFound {
                path: parent(to).to_string(),
            }),
            _ => Err(self.operation_error(response, "MOVE", from).await),
        }
    }

    /// Renames a remote file or folder within its folder. Fails with
    /// [`NextcloudError::AlreadyExists`] if the new name is taken.
    pub async fn rename(&self, remote_path: &str, new_name: &str) -> Result<()> {
        if new_name.is_empty() || new_name.contains('/') || new_name == "." || new_name == ".." {
            return Err(NextcloudError::InvalidPath {
                path: new_name.to_string(),
                reason: "a new name must be a single, non-empty path segment".into(),
            });
        }
        let folder = parent(remote_path.trim_end_matches('/'));
        let to = if folder.is_empty() {
            new_name.to_string()
        } else {
            format!("{folder}/{new_name}")
        };
        self.move_item(remote_path, &to, false).await
    }

    async fn operation_error(
        &self,
        response: reqwest::Response,
        method: &str,
        remote_path: &str,
    ) -> NextcloudError {
        let status = response.status();
        if status == StatusCode::UNAUTHORIZED {
            return NextcloudError::AuthenticationFailed {
                username: self.username().unwrap_or_default().to_string(),
                message: format!("The server rejected the credentials for {method}"),
            };
        }
        let body = response.text().await.unwrap_or_default();
        NextcloudError::ServerError {
            status: status.as_u16(),
            message: format!("{method} {remote_path} failed: {}", body.trim()),
        }
    }
}

/// The parent folder of a `/`-separated path (`""` for a top-level item).
fn parent(path: &str) -> &str {
    let path = path.trim_end_matches('/');
    path.rfind('/').map_or("", |i| &path[..i])
}

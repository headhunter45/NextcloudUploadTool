//! Remote folder listing over WebDAV `PROPFIND`.
//!
//! Paths given to and returned by these functions are relative to the user's files root,
//! written with forward slashes and a leading `/` (`/Photos/2026/beach.jpg`). The root
//! itself is `/`. Returned paths are fully decoded, so names may contain spaces, `#`, `?`,
//! `%`, and non-ASCII characters.

use std::collections::VecDeque;

use percent_encoding::percent_decode_str;
use quick_xml::NsReader;
use quick_xml::escape::resolve_predefined_entity;
use quick_xml::events::Event;
use quick_xml::name::{Namespace, ResolveResult};
use reqwest::header::{CONTENT_TYPE, HeaderValue};
use reqwest::{Method, StatusCode};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::checksum::normalize_checksums;
use crate::client::NextcloudClient;
use crate::error::{NextcloudError, Result};

const DAV_NS: &[u8] = b"DAV:";
const OC_NS: &[u8] = b"http://owncloud.org/ns";

/// The properties requested for every entry.
const PROPFIND_BODY: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<d:propfind xmlns:d="DAV:" xmlns:oc="http://owncloud.org/ns">
  <d:prop>
    <d:resourcetype/>
    <d:getcontentlength/>
    <d:getlastmodified/>
    <d:getetag/>
    <oc:size/>
    <oc:fileid/>
    <oc:permissions/>
    <oc:checksums/>
  </d:prop>
</d:propfind>"#;

/// Whether a remote entry is a file or a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RemoteEntryKind {
    File,
    Folder,
}

/// Metadata of one file or folder on the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteEntry {
    /// Decoded path relative to the user's files root, with a leading `/` and no trailing
    /// slash (`/Documents/report.pdf`). The root is `/`.
    pub path: String,

    /// File or folder.
    pub kind: RemoteEntryKind,

    /// Size in bytes. For folders this is the total size of their contents (`oc:size`).
    pub size: u64,

    /// Last modification time in seconds since the Unix epoch, if the server reported one.
    pub mtime: Option<i64>,

    /// ETag without surrounding quotes. Changes whenever the entry (or, for a folder,
    /// anything inside it) changes.
    pub etag: Option<String>,

    /// Nextcloud's stable file id (`oc:fileid`), which survives renames and moves.
    pub file_id: Option<u64>,

    /// Nextcloud permission letters (`oc:permissions`, e.g. `RGDNVW` for a file,
    /// `RGDNVCK` for a folder).
    pub permissions: Option<String>,

    /// The checksums stored with the file (`oc:checksums`, such as `SHA1:<hex>`), normalized
    /// with [`normalize_checksums`]; `None` when it has none. Nextcloud stores whatever the
    /// uploading client sent, without verifying it, and clears it when a client overwrites
    /// the file without one.
    #[serde(default)]
    pub checksums: Option<String>,
}

impl RemoteEntry {
    /// The last path component (`report.pdf`), or an empty string for the root.
    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or("")
    }

    pub fn is_folder(&self) -> bool {
        self.kind == RemoteEntryKind::Folder
    }

    pub fn is_file(&self) -> bool {
        self.kind == RemoteEntryKind::File
    }
}

/// Normalizes a caller-supplied remote path to `/a/b` form (`/` for the root).
pub fn normalize_remote_path(remote_path: &str) -> String {
    let segments: Vec<&str> = remote_path
        .split('/')
        .filter(|s| !s.is_empty() && *s != ".")
        .collect();
    format!("/{}", segments.join("/"))
}

impl NextcloudClient {
    /// URL of the user's WebDAV files root, `.../remote.php/dav/files/<username>/`.
    fn files_root_url(&self) -> Result<Url> {
        self.webdav_url("")
    }

    /// WebDAV URL for a normalized remote path. Folders get a trailing slash.
    fn entry_url(&self, path: &str, as_folder: bool) -> Result<Url> {
        if as_folder {
            self.webdav_url(&format!("{path}/"))
        } else {
            self.webdav_url(path)
        }
    }

    /// Sends a `PROPFIND` and returns the parsed entries, or `Ok(None)` on 404.
    async fn propfind(
        &self,
        path: &str,
        depth: &'static str,
        as_folder: bool,
    ) -> Result<Option<Vec<RemoteEntry>>> {
        let url = self.entry_url(path, as_folder)?;
        let response = self
            .http
            .request(Method::from_bytes(b"PROPFIND").expect("valid method"), url)
            .header("Depth", depth)
            .header(
                CONTENT_TYPE,
                HeaderValue::from_static("application/xml; charset=utf-8"),
            )
            .body(PROPFIND_BODY)
            .send()
            .await?;

        let status = response.status();
        if status == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if status == StatusCode::UNAUTHORIZED {
            return Err(NextcloudError::AuthenticationFailed {
                username: self.username().unwrap_or_default().to_string(),
                message: "The server rejected the credentials while listing files".into(),
            });
        }
        if status != StatusCode::MULTI_STATUS {
            let body = response.text().await.unwrap_or_default();
            return Err(NextcloudError::ServerError {
                status: status.as_u16(),
                message: format!("PROPFIND {path} failed: {}", body.trim()),
            });
        }

        let body = response.text().await?;
        let root_path = self.files_root_url()?.path().to_string();
        parse_multistatus(&body, &root_path).map(Some)
    }

    /// Lists the direct children of a remote folder (`PROPFIND` with `Depth: 1`).
    ///
    /// The folder itself is not included. Fails with [`NextcloudError::NotFound`] if the
    /// folder does not exist, and with an error if `remote_path` is a file.
    pub async fn list_folder(&self, remote_path: &str) -> Result<Vec<RemoteEntry>> {
        let path = normalize_remote_path(remote_path);
        let entries = self
            .propfind(&path, "1", true)
            .await?
            .ok_or_else(|| NextcloudError::NotFound { path: path.clone() })?;

        let mut is_folder = None;
        let mut children = Vec::with_capacity(entries.len().saturating_sub(1));
        for entry in entries {
            if entry.path == path {
                is_folder = Some(entry.is_folder());
            } else {
                children.push(entry);
            }
        }
        if is_folder == Some(false) {
            return Err(NextcloudError::InvalidPath {
                path,
                reason: "is a file, not a folder".into(),
            });
        }
        Ok(children)
    }

    /// Lists everything below a remote folder, recursively.
    ///
    /// Each folder is listed with its own `Depth: 1` request (servers often disable
    /// `Depth: infinity`). Entries are returned breadth-first: a folder always comes before
    /// its contents. The starting folder itself is not included.
    pub async fn list_tree(&self, remote_path: &str) -> Result<Vec<RemoteEntry>> {
        let mut all = Vec::new();
        let mut pending = VecDeque::from([normalize_remote_path(remote_path)]);

        while let Some(folder) = pending.pop_front() {
            for entry in self.list_folder(&folder).await? {
                if entry.is_folder() {
                    pending.push_back(entry.path.clone());
                }
                all.push(entry);
            }
        }
        Ok(all)
    }

    /// Returns the metadata of a single remote file or folder, or `None` if it does not
    /// exist (`PROPFIND` with `Depth: 0`).
    pub async fn stat(&self, remote_path: &str) -> Result<Option<RemoteEntry>> {
        let path = normalize_remote_path(remote_path);
        // The root must be addressed as a folder; for anything else the server answers the
        // same with or without a trailing slash, so request it without one.
        let Some(entries) = self.propfind(&path, "0", path == "/").await? else {
            return Ok(None);
        };
        Ok(entries.into_iter().find(|e| e.path == path))
    }
}

/// Converts an `href` from a multistatus response into a normalized remote path.
///
/// `root_path` is the (percent-encoded) URL path of the user's files root. Both are
/// decoded before comparing, since servers differ in which characters they encode.
fn href_to_remote_path(href: &str, root_path: &str) -> Option<String> {
    // An href may be an absolute URL or an absolute path.
    let href_path = match Url::parse(href) {
        Ok(url) => url.path().to_string(),
        Err(_) => href.to_string(),
    };
    let decoded = percent_decode_str(&href_path).decode_utf8().ok()?;
    let root = percent_decode_str(root_path).decode_utf8().ok()?;
    let relative = decoded.strip_prefix(root.trim_end_matches('/'))?;
    if !(relative.is_empty() || relative.starts_with('/')) {
        return None;
    }
    Some(normalize_remote_path(relative))
}

/// Parses an HTTP date (RFC 1123, `Sun, 06 Nov 1994 08:49:37 GMT`) into Unix seconds.
pub(crate) fn parse_http_date(value: &str) -> Option<i64> {
    let mut parts = value.split_whitespace();
    let _weekday = parts.next()?;
    let day: i64 = parts.next()?.parse().ok()?;
    let month = match parts.next()? {
        "Jan" => 1,
        "Feb" => 2,
        "Mar" => 3,
        "Apr" => 4,
        "May" => 5,
        "Jun" => 6,
        "Jul" => 7,
        "Aug" => 8,
        "Sep" => 9,
        "Oct" => 10,
        "Nov" => 11,
        "Dec" => 12,
        _ => return None,
    };
    let year: i64 = parts.next()?.parse().ok()?;
    let mut time = parts.next()?.split(':');
    let hour: i64 = time.next()?.parse().ok()?;
    let minute: i64 = time.next()?.parse().ok()?;
    let second: i64 = time.next()?.parse().ok()?;
    if !matches!(parts.next(), Some("GMT") | Some("UTC")) {
        return None;
    }
    if !(1..=31).contains(&day) || hour > 23 || minute > 59 || second > 60 {
        return None;
    }

    // Days from 1970-01-01 to the given civil date (Howard Hinnant's algorithm).
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;

    Some(days * 86_400 + hour * 3_600 + minute * 60 + second)
}

/// Properties collected for one `<d:response>`.
#[derive(Default)]
struct ResponseBuilder {
    href: Option<String>,
    is_collection: bool,
    content_length: Option<u64>,
    oc_size: Option<u64>,
    last_modified: Option<String>,
    etag: Option<String>,
    file_id: Option<u64>,
    permissions: Option<String>,
    checksums: Option<String>,
}

/// Properties inside one `<d:propstat>`; kept only if its status is 200.
#[derive(Default)]
struct PropstatBuilder {
    status_ok: bool,
    is_collection: bool,
    content_length: Option<u64>,
    oc_size: Option<u64>,
    last_modified: Option<String>,
    etag: Option<String>,
    file_id: Option<u64>,
    permissions: Option<String>,
    checksums: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Field {
    Href,
    Status,
    ContentLength,
    OcSize,
    LastModified,
    Etag,
    FileId,
    Permissions,
    Checksum,
}

/// Parses a WebDAV multistatus body into entries. `root_path` is the URL path of the user's
/// files root; responses outside it are skipped.
fn parse_multistatus(xml: &str, root_path: &str) -> Result<Vec<RemoteEntry>> {
    let mut reader = NsReader::from_str(xml);
    // Text is trimmed once per value; trimming each piece would drop spaces around entities.
    reader.config_mut().trim_text(false);

    let mut entries = Vec::new();
    let mut response: Option<ResponseBuilder> = None;
    let mut propstat: Option<PropstatBuilder> = None;
    let mut field: Option<Field> = None;
    let mut text = String::new();
    // Element nesting depth, and whether the document element was <d:multistatus>. A
    // truncated body must be an error, not a shorter listing: sync would read missing
    // entries as deletions.
    let mut depth = 0usize;
    let mut saw_multistatus = false;

    let xml_error =
        |e: quick_xml::Error| NextcloudError::Other(format!("Invalid PROPFIND response: {e}"));

    loop {
        let (ns, event) = reader.read_resolved_event().map_err(xml_error)?;
        let in_ns =
            |expected: &[u8]| matches!(ns, ResolveResult::Bound(Namespace(n)) if n == expected);

        match event {
            Event::Start(ref e) | Event::Empty(ref e) => {
                let local = e.local_name();
                let local = local.as_ref();
                let is_empty = matches!(event, Event::Empty(_));
                if depth == 0 {
                    saw_multistatus = in_ns(DAV_NS) && local == b"multistatus";
                }
                if !is_empty {
                    depth += 1;
                }
                if in_ns(DAV_NS) {
                    match local {
                        b"response" if !is_empty => response = Some(ResponseBuilder::default()),
                        b"propstat" if !is_empty => propstat = Some(PropstatBuilder::default()),
                        b"collection" => {
                            if let Some(p) = propstat.as_mut() {
                                p.is_collection = true;
                            }
                        }
                        b"href" if propstat.is_none() => field = Some(Field::Href),
                        b"status" => field = Some(Field::Status),
                        b"getcontentlength" => field = Some(Field::ContentLength),
                        b"getlastmodified" => field = Some(Field::LastModified),
                        b"getetag" => field = Some(Field::Etag),
                        _ => {}
                    }
                } else if in_ns(OC_NS) {
                    match local {
                        b"size" => field = Some(Field::OcSize),
                        b"fileid" => field = Some(Field::FileId),
                        b"permissions" => field = Some(Field::Permissions),
                        b"checksum" => field = Some(Field::Checksum),
                        _ => {}
                    }
                }
                text.clear();
                if is_empty {
                    field = None;
                }
            }
            Event::Text(t) => {
                if field.is_some() {
                    let raw = t
                        .decode()
                        .map_err(|e| xml_error(quick_xml::Error::Encoding(e)))?;
                    text.push_str(&raw);
                }
            }
            // Entity and character references (`&amp;`, `&#233;`) arrive as separate events.
            Event::GeneralRef(r) => {
                if field.is_some() {
                    if let Some(c) = r.resolve_char_ref().map_err(xml_error)? {
                        text.push(c);
                    } else {
                        let name = r
                            .decode()
                            .map_err(|e| xml_error(quick_xml::Error::Encoding(e)))?;
                        let resolved = resolve_predefined_entity(&name).ok_or_else(|| {
                            NextcloudError::Other(format!(
                                "Invalid PROPFIND response: unknown entity &{name};"
                            ))
                        })?;
                        text.push_str(resolved);
                    }
                }
            }
            Event::CData(t) => {
                if field.is_some() {
                    text.push_str(&String::from_utf8_lossy(&t));
                }
            }
            Event::End(ref e) => {
                depth = depth.saturating_sub(1);
                let local = e.local_name();
                let local = local.as_ref();
                if let Some(f) = field.take() {
                    let value = text.trim().to_string();
                    match f {
                        Field::Href => {
                            if let Some(r) = response.as_mut() {
                                r.href = Some(value);
                            }
                        }
                        Field::Status => {
                            if let Some(p) = propstat.as_mut() {
                                p.status_ok = value.split_whitespace().nth(1) == Some("200");
                            }
                        }
                        _ => {
                            if let Some(p) = propstat.as_mut() {
                                match f {
                                    Field::ContentLength => p.content_length = value.parse().ok(),
                                    Field::OcSize => p.oc_size = value.parse().ok(),
                                    Field::LastModified => p.last_modified = Some(value),
                                    Field::Etag => {
                                        p.etag = Some(value.trim_matches('"').to_string())
                                            .filter(|s| !s.is_empty())
                                    }
                                    Field::FileId => p.file_id = value.parse().ok(),
                                    Field::Permissions => p.permissions = Some(value),
                                    // `oc:checksums` holds one or more `oc:checksum`s.
                                    Field::Checksum => {
                                        let all = match p.checksums.take() {
                                            Some(prev) => format!("{prev} {value}"),
                                            None => value,
                                        };
                                        p.checksums = Some(all);
                                    }
                                    Field::Href | Field::Status => {}
                                }
                            }
                        }
                    }
                }
                text.clear();

                if in_ns(DAV_NS)
                    && local == b"propstat"
                    && let (Some(p), Some(r)) = (propstat.take(), response.as_mut())
                {
                    if p.status_ok {
                        r.is_collection |= p.is_collection;
                        r.content_length = r.content_length.or(p.content_length);
                        r.oc_size = r.oc_size.or(p.oc_size);
                        r.last_modified = r.last_modified.take().or(p.last_modified);
                        r.etag = r.etag.take().or(p.etag);
                        r.file_id = r.file_id.or(p.file_id);
                        r.permissions = r.permissions.take().or(p.permissions);
                        r.checksums = r.checksums.take().or(p.checksums);
                    }
                } else if in_ns(DAV_NS)
                    && local == b"response"
                    && let Some(entry) = response.take().and_then(|r| build_entry(r, root_path))
                {
                    entries.push(entry);
                }
            }
            Event::Eof => {
                if !saw_multistatus {
                    return Err(NextcloudError::Other(
                        "Invalid PROPFIND response: not a WebDAV multistatus document".into(),
                    ));
                }
                if depth != 0 {
                    return Err(NextcloudError::Other(
                        "Invalid PROPFIND response: the document is incomplete".into(),
                    ));
                }
                break;
            }
            _ => {}
        }
    }

    Ok(entries)
}

fn build_entry(r: ResponseBuilder, root_path: &str) -> Option<RemoteEntry> {
    let path = href_to_remote_path(r.href.as_deref()?, root_path)?;
    let kind = if r.is_collection {
        RemoteEntryKind::Folder
    } else {
        RemoteEntryKind::File
    };
    let size = match kind {
        RemoteEntryKind::File => r.content_length.or(r.oc_size),
        RemoteEntryKind::Folder => r.oc_size.or(r.content_length),
    }
    .unwrap_or(0);

    Some(RemoteEntry {
        path,
        kind,
        size,
        mtime: r.last_modified.as_deref().and_then(parse_http_date),
        etag: r.etag,
        file_id: r.file_id,
        permissions: r.permissions,
        checksums: r
            .checksums
            .as_deref()
            .map(normalize_checksums)
            .filter(|c| !c.is_empty()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::ClientConfig;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    const DEPTH1: &str = include_str!("testdata/propfind_depth1.xml");
    const DEPTH0_FILE: &str = include_str!("testdata/propfind_depth0_file.xml");
    const VARIANT: &str = include_str!("testdata/propfind_variant.xml");
    const ADMIN_ROOT: &str = "/remote.php/dav/files/admin/";

    #[test]
    fn parses_recorded_depth1_listing() {
        let entries = parse_multistatus(DEPTH1, ADMIN_ROOT).unwrap();
        let paths: Vec<&str> = entries.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(
            paths,
            [
                "/ListingFixture",
                "/ListingFixture/Sub Folder",
                "/ListingFixture/plain.txt",
                "/ListingFixture/café 日本.txt",
                "/ListingFixture/hash#and?query%pct &amp.txt",
            ]
        );

        let folder = &entries[1];
        assert_eq!(folder.kind, RemoteEntryKind::Folder);
        assert_eq!(folder.name(), "Sub Folder");
        assert_eq!(folder.size, 6, "folder size comes from oc:size");
        assert_eq!(folder.file_id, Some(77));
        assert_eq!(folder.permissions.as_deref(), Some("RGDNVCK"));
        assert_eq!(folder.etag.as_deref(), Some("6b28ad382b2c9"));

        let file = &entries[2];
        assert_eq!(file.kind, RemoteEntryKind::File);
        assert_eq!(file.size, 5);
        assert_eq!(file.mtime, Some(1_797_827_895));
        assert_eq!(
            file.etag.as_deref(),
            Some("b1be1dd5d82ade3b701482be1af80af6")
        );
        assert_eq!(file.file_id, Some(79));
        assert_eq!(file.permissions.as_deref(), Some("RGDNVW"));
    }

    #[test]
    fn parses_checksums_when_present() {
        let xml = r#"<?xml version="1.0"?>
<d:multistatus xmlns:d="DAV:" xmlns:oc="http://owncloud.org/ns">
  <d:response><d:href>/remote.php/dav/files/admin/a.txt</d:href>
    <d:propstat><d:prop><d:getetag>"e1"</d:getetag>
      <oc:checksums><oc:checksum>sha1:ABCD MD5:EF01</oc:checksum></oc:checksums>
    </d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat>
  </d:response>
  <d:response><d:href>/remote.php/dav/files/admin/b.txt</d:href>
    <d:propstat><d:prop><d:getetag>"e2"</d:getetag></d:prop>
      <d:status>HTTP/1.1 200 OK</d:status></d:propstat>
    <d:propstat><d:prop><oc:checksums/></d:prop>
      <d:status>HTTP/1.1 404 Not Found</d:status></d:propstat>
  </d:response>
  <d:response><d:href>/remote.php/dav/files/admin/c.txt</d:href>
    <d:propstat><d:prop><oc:checksums><oc:checksum></oc:checksum></oc:checksums></d:prop>
      <d:status>HTTP/1.1 200 OK</d:status></d:propstat>
  </d:response>
</d:multistatus>"#;
        let entries = parse_multistatus(xml, ADMIN_ROOT).unwrap();
        let checksums: Vec<_> = entries.iter().map(|e| e.checksums.as_deref()).collect();
        assert_eq!(checksums, [Some("MD5:ef01 SHA1:abcd"), None, None]);
    }

    #[test]
    fn parses_recorded_depth0_file_with_entity_quoted_etag() {
        let entries = parse_multistatus(DEPTH0_FILE, ADMIN_ROOT).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].path, "/ListingFixture/plain.txt");
        assert_eq!(
            entries[0].etag.as_deref(),
            Some("b1be1dd5d82ade3b701482be1af80af6")
        );
    }

    #[test]
    fn parses_variant_prefixes_absolute_hrefs_and_subpath_install() {
        let root = "/nextcloud/remote.php/dav/files/tom%40example.com/";
        let entries = parse_multistatus(VARIANT, root).unwrap();
        assert_eq!(
            entries.len(),
            2,
            "the href outside the files root is skipped"
        );

        assert_eq!(entries[0].path, "/Docs");
        assert!(entries[0].is_folder());
        assert_eq!(entries[0].size, 42);
        assert_eq!(entries[0].mtime, Some(0));

        assert_eq!(entries[1].path, "/Docs/Tom & Jerry.md");
        assert!(entries[1].is_file());
        assert_eq!(entries[1].size, 42);
        assert_eq!(entries[1].mtime, Some(1_835_481_599), "leap day");
        assert_eq!(entries[1].etag.as_deref(), Some("quoted-etag"));
        assert_eq!(entries[1].file_id, Some(8));
    }

    #[test]
    fn ignores_properties_from_non_200_propstat() {
        let xml = r#"<d:multistatus xmlns:d="DAV:" xmlns:oc="http://owncloud.org/ns">
          <d:response><d:href>/remote.php/dav/files/admin/f.txt</d:href>
            <d:propstat><d:prop><d:getcontentlength>9</d:getcontentlength></d:prop>
              <d:status>HTTP/1.1 200 OK</d:status></d:propstat>
            <d:propstat><d:prop><oc:fileid>123</oc:fileid></d:prop>
              <d:status>HTTP/1.1 403 Forbidden</d:status></d:propstat>
          </d:response></d:multistatus>"#;
        let entries = parse_multistatus(xml, ADMIN_ROOT).unwrap();
        assert_eq!(entries[0].size, 9);
        assert_eq!(entries[0].file_id, None);
    }

    #[test]
    fn rejects_malformed_truncated_and_non_multistatus_xml() {
        let truncated = &DEPTH1[..DEPTH1.len() / 2];
        assert!(
            parse_multistatus(truncated, ADMIN_ROOT).is_err(),
            "truncated body"
        );
        assert!(parse_multistatus("<d:multistatus xmlns:d=\"DAV:\"></wrong>", ADMIN_ROOT).is_err());
        assert!(parse_multistatus("<html><body>Proxy error</body></html>", ADMIN_ROOT).is_err());
        assert!(parse_multistatus("", ADMIN_ROOT).is_err());
        assert!(
            parse_multistatus("<d:multistatus xmlns:d=\"DAV:\"/>", ADMIN_ROOT)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn href_paths_are_decoded_and_normalized() {
        let root = "/remote.php/dav/files/admin/";
        assert_eq!(href_to_remote_path(root, root).as_deref(), Some("/"));
        assert_eq!(
            href_to_remote_path("/remote.php/dav/files/admin/a%2Fb/", root).as_deref(),
            Some("/a/b"),
            "an encoded slash cannot appear in a Nextcloud name, so it decodes to a separator"
        );
        assert_eq!(
            href_to_remote_path("/remote.php/dav/files/admin2/x", root),
            None
        );
        assert_eq!(
            href_to_remote_path("/remote.php/dav/files/%FF/x", root),
            None
        );
    }

    #[test]
    fn normalizes_remote_paths() {
        assert_eq!(normalize_remote_path(""), "/");
        assert_eq!(normalize_remote_path("/"), "/");
        assert_eq!(normalize_remote_path("a/b/"), "/a/b");
        assert_eq!(normalize_remote_path("//a/./b"), "/a/b");
    }

    #[test]
    fn parses_http_dates() {
        assert_eq!(
            parse_http_date("Sun, 06 Nov 1994 08:49:37 GMT"),
            Some(784_111_777)
        );
        assert_eq!(
            parse_http_date("Mon, 21 Dec 2026 04:38:16 GMT"),
            Some(1_797_827_896)
        );
        assert_eq!(parse_http_date("Sun, 06 Nov 1994 08:49:37 PST"), None);
        assert_eq!(parse_http_date("garbage"), None);
    }

    #[test]
    fn entry_urls_encode_each_segment() {
        let client = NextcloudClient::new(
            ClientConfig::with_credentials("https://cloud.example.com/nc", "tom@example.com", "pw")
                .unwrap(),
        )
        .unwrap();
        assert_eq!(
            client.files_root_url().unwrap().as_str(),
            "https://cloud.example.com/nc/remote.php/dav/files/tom@example.com/"
        );
        assert_eq!(
            client.entry_url("/a b/c#d?e%f", false).unwrap().as_str(),
            "https://cloud.example.com/nc/remote.php/dav/files/tom@example.com/a%20b/c%23d%3Fe%25f"
        );
        assert_eq!(
            client.entry_url("/Docs", true).unwrap().as_str(),
            "https://cloud.example.com/nc/remote.php/dav/files/tom@example.com/Docs/"
        );
    }

    // --- HTTP behavior against a tiny mock server ---

    #[derive(Debug, Clone)]
    struct Recorded {
        method: String,
        path: String,
        depth: Option<String>,
    }

    type Handler = fn(&str, &str) -> (u16, String);

    /// Serves `handler(path, depth)` responses and records each request.
    async fn spawn_server(handler: Handler) -> (String, Arc<Mutex<Vec<Recorded>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let log = Arc::new(Mutex::new(Vec::new()));
        let log_server = log.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let log = log_server.clone();
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 4096];
                    // Read headers, then the body by Content-Length.
                    let header_end = loop {
                        let n = socket.read(&mut chunk).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            break i + 4;
                        }
                    };
                    let head = String::from_utf8_lossy(&buf[..header_end]).to_string();
                    let header = |name: &str| {
                        head.lines().find_map(|l| {
                            let (k, v) = l.split_once(':')?;
                            k.eq_ignore_ascii_case(name).then(|| v.trim().to_string())
                        })
                    };
                    let length: usize = header("content-length")
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(0);
                    while buf.len() < header_end + length {
                        let n = socket.read(&mut chunk).await.unwrap_or(0);
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&chunk[..n]);
                    }
                    let mut first = head.lines().next().unwrap_or("").split_whitespace();
                    let method = first.next().unwrap_or("").to_string();
                    let path = first.next().unwrap_or("").to_string();
                    let depth = header("depth");
                    let (status, body) = handler(&path, depth.as_deref().unwrap_or(""));
                    log.lock().unwrap().push(Recorded {
                        method,
                        path,
                        depth,
                    });
                    let response = format!(
                        "HTTP/1.1 {status} X\r\nContent-Type: application/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = socket.write_all(response.as_bytes()).await;
                });
            }
        });
        (url, log)
    }

    fn client(url: &str) -> NextcloudClient {
        NextcloudClient::new(ClientConfig::with_credentials(url, "admin", "pw").unwrap()).unwrap()
    }

    fn multistatus(entries: &[(&str, bool)]) -> String {
        let mut xml =
            String::from(r#"<d:multistatus xmlns:d="DAV:" xmlns:oc="http://owncloud.org/ns">"#);
        for (href, folder) in entries {
            let kind = if *folder { "<d:collection/>" } else { "" };
            xml.push_str(&format!(
                "<d:response><d:href>{href}</d:href><d:propstat><d:prop><d:resourcetype>{kind}</d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>"
            ));
        }
        xml.push_str("</d:multistatus>");
        xml
    }

    fn tree_server(path: &str, _depth: &str) -> (u16, String) {
        let r = "/remote.php/dav/files/admin";
        let body = match path {
            p if p == format!("{r}/Root/") => multistatus(&[
                (&format!("{r}/Root/"), true),
                (&format!("{r}/Root/a.txt"), false),
                (&format!("{r}/Root/Sub%20Dir/"), true),
            ]),
            p if p == format!("{r}/Root/Sub%20Dir/") => multistatus(&[
                (&format!("{r}/Root/Sub%20Dir/"), true),
                (&format!("{r}/Root/Sub%20Dir/b.txt"), false),
            ]),
            p if p == format!("{r}/Root/a.txt") => {
                multistatus(&[(&format!("{r}/Root/a.txt"), false)])
            }
            _ => return (404, String::new()),
        };
        (207, body)
    }

    #[tokio::test]
    async fn list_folder_sends_depth_1_and_excludes_the_folder_itself() {
        let (url, log) = spawn_server(tree_server).await;
        let entries = client(&url).list_folder("Root").await.unwrap();
        let paths: Vec<_> = entries.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(paths, ["/Root/a.txt", "/Root/Sub Dir"]);

        let log = log.lock().unwrap();
        assert_eq!(log[0].method, "PROPFIND");
        assert_eq!(log[0].depth.as_deref(), Some("1"));
        assert_eq!(log[0].path, "/remote.php/dav/files/admin/Root/");
    }

    #[tokio::test]
    async fn list_tree_walks_each_folder_with_depth_1() {
        let (url, log) = spawn_server(tree_server).await;
        let entries = client(&url).list_tree("/Root/").await.unwrap();
        let paths: Vec<_> = entries.iter().map(|e| e.path.as_str()).collect();
        assert_eq!(
            paths,
            ["/Root/a.txt", "/Root/Sub Dir", "/Root/Sub Dir/b.txt"]
        );

        let log = log.lock().unwrap();
        assert_eq!(log.len(), 2);
        assert!(
            log.iter().all(|r| r.depth.as_deref() == Some("1")),
            "never Depth: infinity"
        );
    }

    #[tokio::test]
    async fn stat_returns_entry_or_none_on_404() {
        let (url, log) = spawn_server(tree_server).await;
        let c = client(&url);

        let entry = c.stat("Root/a.txt").await.unwrap().unwrap();
        assert_eq!(entry.path, "/Root/a.txt");
        assert!(entry.is_file());
        assert_eq!(log.lock().unwrap()[0].depth.as_deref(), Some("0"));

        assert_eq!(c.stat("Root/missing.txt").await.unwrap(), None);
    }

    #[tokio::test]
    async fn list_folder_errors_for_missing_folder_and_for_a_file() {
        let (url, _log) = spawn_server(tree_server).await;
        let c = client(&url);
        assert!(matches!(
            c.list_folder("Nope").await,
            Err(NextcloudError::NotFound { .. })
        ));

        fn file_as_folder(_path: &str, _depth: &str) -> (u16, String) {
            (
                207,
                multistatus(&[("/remote.php/dav/files/admin/f.txt", false)]),
            )
        }
        let (url, _log) = spawn_server(file_as_folder).await;
        assert!(matches!(
            client(&url).list_folder("f.txt").await,
            Err(NextcloudError::InvalidPath { .. })
        ));
    }

    #[tokio::test]
    async fn unauthorized_is_an_authentication_error() {
        fn unauthorized(_path: &str, _depth: &str) -> (u16, String) {
            (401, String::new())
        }
        let (url, _log) = spawn_server(unauthorized).await;
        assert!(matches!(
            client(&url).list_folder("/").await,
            Err(NextcloudError::AuthenticationFailed { .. })
        ));
    }
}

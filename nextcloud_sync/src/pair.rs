//! Folder pairs: a local folder kept in sync with a Nextcloud folder.

use serde::{Deserialize, Serialize};

use crate::error::Result;
use crate::filter::{FilterRule, FilterSet};

/// Which direction changes flow in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncMode {
    /// Local changes are uploaded; remote changes are ignored.
    UploadOnly,
    /// Remote changes are downloaded; local changes are ignored.
    DownloadOnly,
    /// Changes on either side are copied to the other.
    TwoWay,
    /// The remote folder is made identical to the local one: remote-only files and remote
    /// edits are replaced or removed.
    UploadMirror,
    /// The local folder is made identical to the remote one: local-only files and local
    /// edits are replaced or removed.
    DownloadMirror,
}

/// Whether deleting a file on one side deletes it on the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeletePolicy {
    /// Never delete because the other side deleted; the file is copied back instead.
    Never,
    /// Deleting on one side deletes on the other (in the directions the mode allows).
    Propagate,
}

/// What to do when the same file changed on both sides since the last sync.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConflictPolicy {
    /// Keep both: the remote version keeps the name, and the local version is renamed to a
    /// conflicted copy that is then uploaded too.
    KeepBoth,
    /// The local version wins.
    PreferLocal,
    /// The remote version wins.
    PreferRemote,
    /// The version with the later modification time wins. When the times are equal or
    /// unknown, both are kept (as with [`KeepBoth`](Self::KeepBoth)).
    NewestWins,
    /// Change nothing and report the conflict so the user can decide later.
    Defer,
}

/// A local folder mapped to a remote folder, with the rules for syncing them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FolderPair {
    /// Stable identifier chosen by the app (for example a UUID). Keys the sync state.
    pub id: String,

    /// The account to sync with ([`nextcloud_client::StoredAccount::id`], e.g.
    /// `tom@cloud.example.com`).
    pub account_id: String,

    /// The local folder. Its meaning belongs to the [`LocalFs`](crate::LocalFs) in use: a
    /// file system path for [`StdFs`](crate::StdFs), a `content://` tree URI on Android.
    pub local_root: String,

    /// The remote folder, relative to the user's files root (e.g. `/Photos/Phone`).
    pub remote_root: String,

    pub mode: SyncMode,
    pub delete_policy: DeletePolicy,
    pub conflict_policy: ConflictPolicy,

    /// The pair's own filter rules, checked in order before the defaults.
    #[serde(default)]
    pub filters: Vec<FilterRule>,

    /// Whether [`DEFAULT_EXCLUDES`](crate::filter::DEFAULT_EXCLUDES) apply after
    /// `filters`.
    #[serde(default = "default_true")]
    pub use_default_filters: bool,

    /// Whether the app should sync this pair automatically. This and the settings
    /// below are for the app's scheduler; [`sync_pair`](crate::sync_pair) ignores them.
    #[serde(default = "default_true")]
    pub enabled: bool,

    /// How long to wait between automatic syncs.
    #[serde(default = "default_interval")]
    pub interval_minutes: u32,

    /// Also sync soon after local files change, not only every `interval_minutes`.
    #[serde(default)]
    pub instant: bool,

    /// Sync automatically only on Wi-Fi (or another unmetered network).
    #[serde(default)]
    pub wifi_only: bool,

    /// Sync automatically only while the device is charging.
    #[serde(default)]
    pub charging_only: bool,
}

fn default_interval() -> u32 {
    60
}

fn default_true() -> bool {
    true
}

impl FolderPair {
    /// Creates a two-way pair that propagates deletes, keeps both versions on conflict, and
    /// uses the default filters.
    pub fn new(
        id: impl Into<String>,
        account_id: impl Into<String>,
        local_root: impl Into<String>,
        remote_root: &str,
    ) -> Self {
        Self {
            id: id.into(),
            account_id: account_id.into(),
            local_root: local_root.into(),
            remote_root: nextcloud_client::normalize_remote_path(remote_root),
            mode: SyncMode::TwoWay,
            delete_policy: DeletePolicy::Propagate,
            conflict_policy: ConflictPolicy::KeepBoth,
            filters: Vec::new(),
            use_default_filters: true,
            enabled: true,
            interval_minutes: default_interval(),
            instant: false,
            wifi_only: false,
            charging_only: false,
        }
    }

    /// Compiles the pair's filters (plus the defaults, if enabled).
    pub fn filter_set(&self) -> Result<FilterSet> {
        if self.use_default_filters {
            FilterSet::with_defaults(&self.filters)
        } else {
            FilterSet::new(&self.filters)
        }
    }

    /// The remote path of a pair-relative path (`remote_path("a/b")` is
    /// `/Photos/Phone/a/b` for remote root `/Photos/Phone`).
    pub fn remote_path(&self, relative: &str) -> String {
        let root = self.remote_root.trim_end_matches('/');
        if relative.is_empty() {
            if root.is_empty() {
                "/".into()
            } else {
                root.to_string()
            }
        } else {
            format!("{root}/{relative}")
        }
    }

    /// The pair-relative path of a remote path, or `None` if it is outside the remote root.
    pub fn relative_remote_path<'a>(&self, remote_path: &'a str) -> Option<&'a str> {
        let root = self.remote_root.trim_end_matches('/');
        let rest = remote_path.strip_prefix(root)?;
        if rest.is_empty() {
            Some("")
        } else {
            rest.strip_prefix('/')
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_pair_has_safe_defaults() {
        let pair = FolderPair::new("p1", "tom@cloud", "/home/tom/Pics", "Photos/Phone/");
        assert_eq!(pair.remote_root, "/Photos/Phone");
        assert_eq!(pair.mode, SyncMode::TwoWay);
        assert_eq!(pair.conflict_policy, ConflictPolicy::KeepBoth);
        assert!(pair.use_default_filters);
        assert!(!pair.filter_set().unwrap().allows("x.part", false));
    }

    #[test]
    fn maps_between_remote_and_relative_paths() {
        let pair = FolderPair::new("p1", "a", "/l", "/Photos/Phone");
        assert_eq!(pair.remote_path(""), "/Photos/Phone");
        assert_eq!(pair.remote_path("a/b.jpg"), "/Photos/Phone/a/b.jpg");
        assert_eq!(pair.relative_remote_path("/Photos/Phone"), Some(""));
        assert_eq!(
            pair.relative_remote_path("/Photos/Phone/a/b.jpg"),
            Some("a/b.jpg")
        );
        assert_eq!(pair.relative_remote_path("/Photos/PhoneX/a"), None);
        assert_eq!(pair.relative_remote_path("/Other"), None);

        let root_pair = FolderPair::new("p2", "a", "/l", "/");
        assert_eq!(root_pair.remote_path(""), "/");
        assert_eq!(root_pair.remote_path("a"), "/a");
        assert_eq!(root_pair.relative_remote_path("/a/b"), Some("a/b"));
    }

    #[test]
    fn serializes_with_readable_enums() {
        let mut pair = FolderPair::new("p1", "a", "/l", "/r");
        pair.mode = SyncMode::UploadMirror;
        pair.filters = vec![FilterRule::exclude("*.mp4")];
        let json = serde_json::to_string(&pair).unwrap();
        assert!(json.contains(r#""mode":"upload_mirror""#), "{json}");
        assert!(json.contains(r#""action":"exclude""#), "{json}");
        assert_eq!(serde_json::from_str::<FolderPair>(&json).unwrap(), pair);

        let minimal = r#"{"id":"p","account_id":"a","local_root":"/l","remote_root":"/r",
            "mode":"two_way","delete_policy":"never","conflict_policy":"defer"}"#;
        let parsed: FolderPair = serde_json::from_str(minimal).unwrap();
        assert!(parsed.filters.is_empty());
        assert!(parsed.use_default_filters, "defaults on unless turned off");
        assert!(parsed.enabled && !parsed.wifi_only && !parsed.charging_only);
        assert_eq!(parsed.interval_minutes, 60);
        assert!(!parsed.instant);
    }
}

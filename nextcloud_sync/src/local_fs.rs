//! Access to the local side of a folder pair.
//!
//! The engine never touches the local file system directly; it goes through [`LocalFs`].
//! [`StdFs`] implements it with `std::fs` for desktop and the CLI. The Android app
//! implements it over the Storage Access Framework, where a folder is a `content://` tree
//! URI rather than a path.
//!
//! The trait is synchronous so foreign-language implementations (Kotlin, Swift) stay
//! simple; async callers run it on a blocking thread.

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::path;

/// Whether an entry is a file or a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EntryKind {
    File,
    Folder,
}

/// Metadata of a local file or folder.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalEntry {
    /// Pair-relative path (`a/b.txt`).
    pub path: String,
    pub kind: EntryKind,
    /// Size in bytes (0 for folders).
    pub size: u64,
    /// Modification time in whole seconds since the Unix epoch, if known.
    pub mtime: Option<i64>,
}

impl LocalEntry {
    pub fn is_folder(&self) -> bool {
        self.kind == EntryKind::Folder
    }

    pub fn is_file(&self) -> bool {
        self.kind == EntryKind::File
    }
}

/// The local side of a folder pair. All paths are pair-relative (see [`crate::path`]);
/// `""` is the pair root.
pub trait LocalFs: Send + Sync {
    /// Lists the direct children of the folder at `dir`. Entries that are neither regular
    /// files nor folders (symbolic links, sockets, devices) are left out.
    fn list(&self, dir: &str) -> io::Result<Vec<LocalEntry>>;

    /// Returns the entry at `path`, or `None` if nothing is there.
    fn stat(&self, path: &str) -> io::Result<Option<LocalEntry>>;

    /// Opens the file at `path` for reading.
    fn open_read(&self, path: &str) -> io::Result<Box<dyn Read + Send>>;

    /// Writes `content` to `path`, creating or replacing the file atomically: the data goes
    /// to a temporary file in the same folder, which is renamed over `path` only once
    /// complete, so a reader never sees a partial file and a failed write leaves any
    /// existing file untouched. Sets the modification time to `mtime` if given. Returns the
    /// number of bytes written. The parent folder must exist.
    fn write(&self, path: &str, content: &mut dyn Read, mtime: Option<i64>) -> io::Result<u64>;

    /// Deletes the file or empty folder at `path`. Deleting something that does not exist
    /// succeeds.
    fn delete(&self, path: &str) -> io::Result<()>;

    /// Creates the folder at `path` and any missing parents.
    fn mkdir(&self, path: &str) -> io::Result<()>;

    /// Sets the modification time of the file at `path`.
    fn set_mtime(&self, path: &str, mtime: i64) -> io::Result<()>;

    /// Renames the file or folder at `from` to `to` (in an existing folder). Never
    /// replaces anything: fails with [`io::ErrorKind::AlreadyExists`] if `to` exists.
    fn rename(&self, from: &str, to: &str) -> io::Result<()>;

    /// The path of `path` in the operating system's file system, if the files are ordinary
    /// files there. When available, downloads go straight to the file and an interrupted
    /// download can resume. The default is `None` (for example, Android content URIs).
    fn native_path(&self, path: &str) -> Option<PathBuf> {
        let _ = path;
        None
    }
}

/// Prefix of temporary files created by [`LocalFs::write`]. The default filters exclude
/// it, so a write interrupted by a crash is never synced.
pub const TEMP_FILE_PREFIX: &str = ".nut-tmp-";

/// [`LocalFs`] over a folder of the local file system.
#[derive(Debug, Clone)]
pub struct StdFs {
    root: PathBuf,
}

impl StdFs {
    /// Uses `root` as the pair root. The folder does not need to exist yet.
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The file system path of a pair-relative path. Rejects paths that would escape the
    /// root (`..`, drive prefixes).
    fn resolve(&self, relative: &str) -> io::Result<PathBuf> {
        let normalized = path::normalize(relative)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e.to_string()))?;
        let mut full = self.root.clone();
        full.extend(normalized.split('/').filter(|s| !s.is_empty()));
        Ok(full)
    }

    fn entry(relative: String, metadata: &fs::Metadata) -> Option<LocalEntry> {
        let kind = if metadata.is_file() {
            EntryKind::File
        } else if metadata.is_dir() {
            EntryKind::Folder
        } else {
            return None;
        };
        Some(LocalEntry {
            path: relative,
            kind,
            size: if kind == EntryKind::File {
                metadata.len()
            } else {
                0
            },
            mtime: metadata.modified().ok().and_then(to_unix_seconds),
        })
    }
}

impl LocalFs for StdFs {
    fn list(&self, dir: &str) -> io::Result<Vec<LocalEntry>> {
        let dir = path::normalize(dir)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e.to_string()))?;
        let mut entries = Vec::new();
        for item in fs::read_dir(self.resolve(&dir)?)? {
            let item = item?;
            // Names that are not valid UTF-8 cannot be represented on the server.
            let Ok(name) = item.file_name().into_string() else {
                continue;
            };
            // symlink_metadata: links are reported as links (and skipped), never followed.
            let metadata = fs::symlink_metadata(item.path())?;
            if let Some(entry) = Self::entry(path::join(&dir, &name), &metadata) {
                entries.push(entry);
            }
        }
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(entries)
    }

    fn stat(&self, relative: &str) -> io::Result<Option<LocalEntry>> {
        let normalized = path::normalize(relative)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e.to_string()))?;
        match fs::symlink_metadata(self.resolve(&normalized)?) {
            Ok(metadata) => Ok(Self::entry(normalized, &metadata)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn open_read(&self, relative: &str) -> io::Result<Box<dyn Read + Send>> {
        Ok(Box::new(fs::File::open(self.resolve(relative)?)?))
    }

    fn write(&self, relative: &str, content: &mut dyn Read, mtime: Option<i64>) -> io::Result<u64> {
        let target = self.resolve(relative)?;
        let name = target.file_name().and_then(|n| n.to_str()).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidInput, "cannot write to the pair root")
        })?;
        let temp = target.with_file_name(temp_file_name(name));

        let result = (|| {
            let mut file = fs::File::create(&temp)?;
            let written = io::copy(content, &mut file)?;
            file.flush()?;
            file.sync_all()?;
            if let Some(mtime) = mtime {
                file.set_modified(from_unix_seconds(mtime))?;
            }
            drop(file);
            fs::rename(&temp, &target)?;
            Ok(written)
        })();

        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        result
    }

    fn delete(&self, relative: &str) -> io::Result<()> {
        let target = self.resolve(relative)?;
        if target == self.root {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "refusing to delete the pair root",
            ));
        }
        let metadata = match fs::symlink_metadata(&target) {
            Ok(m) => m,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        let result = if metadata.is_dir() {
            fs::remove_dir(&target)
        } else {
            fs::remove_file(&target)
        };
        match result {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            other => other,
        }
    }

    fn mkdir(&self, relative: &str) -> io::Result<()> {
        fs::create_dir_all(self.resolve(relative)?)
    }

    fn set_mtime(&self, relative: &str, mtime: i64) -> io::Result<()> {
        let file = fs::File::options()
            .write(true)
            .open(self.resolve(relative)?)?;
        file.set_modified(from_unix_seconds(mtime))
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        let (source, target) = (self.resolve(from)?, self.resolve(to)?);
        if source == self.root || target == self.root {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "refusing to rename the pair root",
            ));
        }
        // std::fs::rename replaces an existing file on Unix, so check first. The window
        // between the check and the rename is accepted.
        if fs::symlink_metadata(&target).is_ok() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                format!("'{to}' already exists"),
            ));
        }
        fs::rename(source, target)
    }

    fn native_path(&self, relative: &str) -> Option<PathBuf> {
        self.resolve(relative).ok()
    }
}

/// A unique temporary name next to `name`: `.nut-tmp-<name>-<pid>-<n>`.
fn temp_file_name(name: &str) -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    format!(
        "{TEMP_FILE_PREFIX}{name}-{}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

/// Whole seconds since the Unix epoch (negative before 1970).
pub(crate) fn to_unix_seconds(time: SystemTime) -> Option<i64> {
    match time.duration_since(UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_secs()).ok(),
        Err(e) => {
            let d = e.duration();
            // Round towards negative infinity so -0.5 s is -1, matching floor semantics.
            let secs = i64::try_from(d.as_secs()).ok()?;
            Some(if d.subsec_nanos() > 0 {
                -secs - 1
            } else {
                -secs
            })
        }
    }
}

pub(crate) fn from_unix_seconds(seconds: i64) -> SystemTime {
    if seconds >= 0 {
        UNIX_EPOCH + Duration::from_secs(seconds as u64)
    } else {
        UNIX_EPOCH - Duration::from_secs(seconds.unsigned_abs())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static N: AtomicU64 = AtomicU64::new(0);
            let path = std::env::temp_dir().join(format!(
                "nut-sync-fs-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::SeqCst)
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn names(fs: &StdFs, dir: &str) -> Vec<String> {
        fs.list(dir).unwrap().into_iter().map(|e| e.path).collect()
    }

    #[test]
    fn lists_files_and_folders_with_metadata() {
        let dir = TempDir::new();
        let local = StdFs::new(&dir.0);
        local.mkdir("Sub Folder/Deeper").unwrap();
        local
            .write("café #1.txt", &mut &b"hello"[..], Some(1_700_000_000))
            .unwrap();

        let entries = local.list("").unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].path, "Sub Folder");
        assert!(entries[0].is_folder());
        assert_eq!(entries[0].size, 0);
        assert_eq!(entries[1].path, "café #1.txt");
        assert!(entries[1].is_file());
        assert_eq!(entries[1].size, 5);
        assert_eq!(entries[1].mtime, Some(1_700_000_000));

        assert_eq!(names(&local, "Sub Folder"), ["Sub Folder/Deeper"]);
        assert_eq!(names(&local, "/Sub Folder/"), ["Sub Folder/Deeper"]);
    }

    #[test]
    fn stat_reports_missing_as_none() {
        let dir = TempDir::new();
        let local = StdFs::new(&dir.0);
        assert_eq!(local.stat("nope.txt").unwrap(), None);
        assert!(local.stat("").unwrap().unwrap().is_folder());
        local.write("a.txt", &mut &b"x"[..], None).unwrap();
        assert_eq!(local.stat("a.txt").unwrap().unwrap().size, 1);
    }

    #[test]
    fn write_replaces_atomically_and_leaves_no_temp_file() {
        let dir = TempDir::new();
        let local = StdFs::new(&dir.0);
        assert_eq!(local.write("a.txt", &mut &b"first"[..], None).unwrap(), 5);
        assert_eq!(
            local
                .write("a.txt", &mut &b"second!"[..], Some(86_400))
                .unwrap(),
            7
        );

        let mut content = String::new();
        local
            .open_read("a.txt")
            .unwrap()
            .read_to_string(&mut content)
            .unwrap();
        assert_eq!(content, "second!");
        assert_eq!(local.stat("a.txt").unwrap().unwrap().mtime, Some(86_400));
        assert_eq!(names(&local, ""), ["a.txt"]);
    }

    #[test]
    fn failed_write_keeps_the_old_file_and_removes_the_temp_file() {
        struct FailingReader(usize);
        impl Read for FailingReader {
            fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
                if self.0 == 0 {
                    return Err(io::Error::other("connection lost"));
                }
                self.0 -= 1;
                buf[0] = b'x';
                Ok(1)
            }
        }

        let dir = TempDir::new();
        let local = StdFs::new(&dir.0);
        local.write("a.txt", &mut &b"original"[..], None).unwrap();
        assert!(local.write("a.txt", &mut FailingReader(3), None).is_err());

        let mut content = String::new();
        local
            .open_read("a.txt")
            .unwrap()
            .read_to_string(&mut content)
            .unwrap();
        assert_eq!(content, "original");
        assert_eq!(
            names(&local, ""),
            ["a.txt"],
            "no temporary file is left behind"
        );
    }

    #[test]
    fn delete_handles_files_empty_folders_and_missing_paths() {
        let dir = TempDir::new();
        let local = StdFs::new(&dir.0);
        local.mkdir("d/e").unwrap();
        local.write("d/f.txt", &mut &b"x"[..], None).unwrap();

        assert!(
            local.delete("d").is_err(),
            "a non-empty folder is not deleted"
        );
        local.delete("d/f.txt").unwrap();
        local.delete("d/e").unwrap();
        local.delete("d").unwrap();
        local.delete("d").unwrap();
        assert!(names(&local, "").is_empty());
        assert!(local.delete("").is_err(), "the root is never deleted");
    }

    #[test]
    fn set_mtime_changes_the_modification_time() {
        let dir = TempDir::new();
        let local = StdFs::new(&dir.0);
        local.write("a.txt", &mut &b"x"[..], None).unwrap();
        local.set_mtime("a.txt", 1_234_567_890).unwrap();
        assert_eq!(
            local.stat("a.txt").unwrap().unwrap().mtime,
            Some(1_234_567_890)
        );
    }

    #[test]
    fn rejects_paths_that_escape_the_root() {
        let dir = TempDir::new();
        let local = StdFs::new(dir.0.join("root"));
        local.mkdir("").unwrap();
        fs::write(dir.0.join("secret.txt"), "s").unwrap();

        assert!(local.open_read("../secret.txt").is_err());
        assert!(local.stat("../secret.txt").is_err());
        assert!(local.write("../evil.txt", &mut &b"x"[..], None).is_err());
        assert!(local.delete("../secret.txt").is_err());
        assert!(dir.0.join("secret.txt").exists());
        assert!(!dir.0.join("evil.txt").exists());
    }

    #[cfg(unix)]
    #[test]
    fn symlinks_are_skipped_not_followed() {
        let dir = TempDir::new();
        let local = StdFs::new(dir.0.join("root"));
        local.mkdir("").unwrap();
        fs::create_dir(dir.0.join("outside")).unwrap();
        fs::write(dir.0.join("outside/x.txt"), "x").unwrap();
        std::os::unix::fs::symlink(dir.0.join("outside"), dir.0.join("root/link")).unwrap();
        std::os::unix::fs::symlink(dir.0.join("outside/x.txt"), dir.0.join("root/file-link"))
            .unwrap();

        assert!(names(&local, "").is_empty());
        assert_eq!(local.stat("link").unwrap(), None);
    }

    #[test]
    fn rename_never_overwrites() {
        let dir = TempDir::new();
        let fs = StdFs::new(&dir.0);
        fs.write("a.txt", &mut &b"a"[..], None).unwrap();
        fs.write("b.txt", &mut &b"b"[..], None).unwrap();
        let err = fs.rename("a.txt", "b.txt").unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(dir.0.join("b.txt")).unwrap(), b"b");
        fs.rename("a.txt", "c.txt").unwrap();
        assert_eq!(names(&fs, ""), ["b.txt", "c.txt"]);
        assert!(fs.rename("", "x").is_err());
        assert_eq!(
            fs.native_path("sub/c.txt"),
            Some(dir.0.join("sub").join("c.txt"))
        );
    }

    #[test]
    fn converts_unix_seconds_both_ways() {
        for s in [0, 1, 1_797_827_896, -1, -86_400] {
            assert_eq!(to_unix_seconds(from_unix_seconds(s)), Some(s));
        }
        assert_eq!(
            to_unix_seconds(UNIX_EPOCH - Duration::from_millis(500)),
            Some(-1)
        );
    }
}

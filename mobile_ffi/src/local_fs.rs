//! The app's side of a folder pair's local folder, and its adapter to the sync engine.
//!
//! File contents cross the language boundary in chunks, so a file never has to fit in
//! memory.

use std::io::{self, Read};
use std::path::PathBuf;
use std::sync::Arc;

use crate::error::first_line;
use crate::types::LocalEntry;

/// How much is read or written per call across the language boundary.
const CHUNK_SIZE: usize = 256 * 1024;

/// The local folder of one pair. Implemented by the app over the Storage Access Framework
/// or security-scoped URLs.
///
/// Paths are relative to the pair's folder, separated by `/`, without a leading slash;
/// the empty string is the folder itself. Called on background threads, several at a time.
#[uniffi::export(with_foreign)]
pub trait LocalFs: Send + Sync {
    /// Lists the direct children of the folder at `dir`, with their full relative paths.
    /// Leaves out anything that is not a regular file or folder. Must throw rather than
    /// return a partial list: a missing entry counts as deleted.
    fn list(&self, dir: String) -> Result<Vec<LocalEntry>, LocalFsError>;

    /// Returns the entry at `path`, or null if nothing is there.
    fn stat(&self, path: String) -> Result<Option<LocalEntry>, LocalFsError>;

    /// Opens the file at `path` for reading.
    fn open_read(&self, path: String) -> Result<Arc<dyn LocalFileReader>, LocalFsError>;

    /// Starts writing the file at `path`, in an existing folder. The data belongs in a
    /// temporary file whose name starts with `.nut-tmp-` (which sync ignores); any existing
    /// file at `path` stays as it is until [`LocalFileWriter::commit`].
    fn open_write(&self, path: String) -> Result<Arc<dyn LocalFileWriter>, LocalFsError>;

    /// Deletes the file or empty folder at `path`. Deleting something that does not exist
    /// succeeds.
    fn delete(&self, path: String) -> Result<(), LocalFsError>;

    /// Creates the folder at `path` and any missing parents.
    fn mkdir(&self, path: String) -> Result<(), LocalFsError>;

    /// Sets the modification time of the file at `path`, in seconds since the Unix epoch.
    fn set_mtime(&self, path: String, mtime: i64) -> Result<(), LocalFsError>;

    /// Renames the file or folder at `from` to `to`, in an existing folder. Throws
    /// `AlreadyExists` instead of replacing anything.
    fn rename(&self, from: String, to: String) -> Result<(), LocalFsError>;

    /// The file system path of `path` if it is an ordinary file this process can open, else
    /// null (as for Android content URIs). With a path, interrupted downloads can resume.
    fn native_path(&self, path: String) -> Result<Option<String>, LocalFsError>;
}

/// An open file being read. Used by one thread at a time.
#[uniffi::export(with_foreign)]
pub trait LocalFileReader: Send + Sync {
    /// Returns the next bytes, at most `max_bytes`; empty only at the end of the file.
    fn read(&self, max_bytes: u32) -> Result<Vec<u8>, LocalFsError>;
    /// Closes the file. Always called once, also after an error. (Not named `close`, which
    /// clashes with Kotlin's `AutoCloseable` in the generated code.)
    fn close_file(&self) -> Result<(), LocalFsError>;
}

/// A file being written. Used by one thread at a time, and always ended by one call to
/// `commit` or, if anything failed (`commit` included), one call to `abort`.
#[uniffi::export(with_foreign)]
pub trait LocalFileWriter: Send + Sync {
    /// Appends `data`.
    fn write(&self, data: Vec<u8>) -> Result<(), LocalFsError>;
    /// Sets the modification time if one is given, and puts the finished file in place,
    /// replacing any existing file.
    fn commit(&self, mtime: Option<i64>) -> Result<(), LocalFsError>;
    /// Discards what was written.
    fn abort(&self) -> Result<(), LocalFsError>;
}

/// Thrown by a [`LocalFs`]. Any other exception counts as `Other`.
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum LocalFsError {
    #[error("No such file or folder")]
    NotFound,
    #[error("Already exists")]
    AlreadyExists,
    #[error("Permission denied")]
    PermissionDenied,
    #[error("{reason}")]
    Other { reason: String },
}

impl From<uniffi::UnexpectedUniFFICallbackError> for LocalFsError {
    fn from(e: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::Other {
            reason: first_line(&e.reason),
        }
    }
}

impl From<LocalFsError> for io::Error {
    fn from(e: LocalFsError) -> Self {
        let kind = match e {
            LocalFsError::NotFound => io::ErrorKind::NotFound,
            LocalFsError::AlreadyExists => io::ErrorKind::AlreadyExists,
            LocalFsError::PermissionDenied => io::ErrorKind::PermissionDenied,
            LocalFsError::Other { .. } => io::ErrorKind::Other,
        };
        io::Error::new(kind, e)
    }
}

/// Adapts the app's [`LocalFs`] to the sync engine's trait.
pub(crate) struct ForeignFs(pub Arc<dyn LocalFs>);

impl nextcloud_sync::LocalFs for ForeignFs {
    fn list(&self, dir: &str) -> io::Result<Vec<LocalEntry>> {
        Ok(self.0.list(dir.into())?)
    }

    fn stat(&self, path: &str) -> io::Result<Option<LocalEntry>> {
        Ok(self.0.stat(path.into())?)
    }

    fn open_read(&self, path: &str) -> io::Result<Box<dyn Read + Send>> {
        Ok(Box::new(ChunkReader {
            file: self.0.open_read(path.into())?,
            chunk: Vec::new(),
            position: 0,
        }))
    }

    fn write(&self, path: &str, content: &mut dyn Read, mtime: Option<i64>) -> io::Result<u64> {
        let file = self.0.open_write(path.into())?;
        let result = (|| {
            let mut written = 0;
            loop {
                let mut chunk = Vec::with_capacity(CHUNK_SIZE);
                content.take(CHUNK_SIZE as u64).read_to_end(&mut chunk)?;
                if chunk.is_empty() {
                    break;
                }
                written += chunk.len() as u64;
                file.write(chunk)?;
            }
            file.commit(mtime)?;
            Ok(written)
        })();
        if result.is_err() {
            let _ = file.abort();
        }
        result
    }

    fn delete(&self, path: &str) -> io::Result<()> {
        Ok(self.0.delete(path.into())?)
    }

    fn mkdir(&self, path: &str) -> io::Result<()> {
        Ok(self.0.mkdir(path.into())?)
    }

    fn set_mtime(&self, path: &str, mtime: i64) -> io::Result<()> {
        Ok(self.0.set_mtime(path.into(), mtime)?)
    }

    fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        Ok(self.0.rename(from.into(), to.into())?)
    }

    fn native_path(&self, path: &str) -> Option<PathBuf> {
        self.0
            .native_path(path.into())
            .ok()
            .flatten()
            .map(PathBuf::from)
    }
}

/// Reads a [`LocalFileReader`] through a buffer and closes it when dropped.
struct ChunkReader {
    file: Arc<dyn LocalFileReader>,
    chunk: Vec<u8>,
    position: usize,
}

impl Read for ChunkReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if self.position == self.chunk.len() {
            self.chunk = self.file.read(CHUNK_SIZE as u32)?;
            self.position = 0;
        }
        let count = buf.len().min(self.chunk.len() - self.position);
        buf[..count].copy_from_slice(&self.chunk[self.position..self.position + count]);
        self.position += count;
        Ok(count)
    }
}

impl Drop for ChunkReader {
    fn drop(&mut self) {
        let _ = self.file.close_file();
    }
}

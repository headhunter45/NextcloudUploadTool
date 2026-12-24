//! Paths inside a folder pair.
//!
//! The sync engine names every file and folder by its path relative to the pair's root,
//! on both sides: forward slashes, no leading or trailing slash, and `""` for the root
//! itself (`Photos/2026/beach.jpg`). The same relative path identifies an entry locally, on
//! the server, and in the state database.

use crate::error::{Result, SyncError};

/// Validates and normalizes a pair-relative path.
///
/// Accepts `/` or `\` separators and ignores empty and `.` segments. Rejects `..`, NUL
/// characters, and Windows drive prefixes, so a path can never escape the pair root.
pub fn normalize(path: &str) -> Result<String> {
    let mut segments = Vec::new();
    for segment in path.split(['/', '\\']) {
        match segment {
            "" | "." => {}
            ".." => return Err(invalid(path, "contains '..'")),
            s if s.contains('\0') => return Err(invalid(path, "contains a NUL character")),
            s if segments.is_empty() && s.len() == 2 && s.ends_with(':') => {
                return Err(invalid(path, "has a drive prefix"));
            }
            s => segments.push(s),
        }
    }
    Ok(segments.join("/"))
}

/// Joins a pair-relative directory and a child name (`join("a", "b")` is `a/b`,
/// `join("", "b")` is `b`).
pub fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() {
        name.to_string()
    } else {
        format!("{dir}/{name}")
    }
}

/// The parent of a pair-relative path (`""` for top-level entries and the root).
pub fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(parent, _)| parent)
}

/// The last component of a pair-relative path.
pub fn file_name(path: &str) -> &str {
    path.rsplit_once('/').map_or(path, |(_, name)| name)
}

fn invalid(path: &str, reason: &str) -> SyncError {
    SyncError::InvalidPath {
        path: path.to_string(),
        reason: reason.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_separators_and_dots() {
        assert_eq!(normalize("").unwrap(), "");
        assert_eq!(normalize("/").unwrap(), "");
        assert_eq!(normalize("/a//b/./c/").unwrap(), "a/b/c");
        assert_eq!(normalize("a\\b").unwrap(), "a/b");
        assert_eq!(normalize("café 日本/#?%").unwrap(), "café 日本/#?%");
    }

    #[test]
    fn rejects_escapes() {
        assert!(normalize("../x").is_err());
        assert!(normalize("a/../../x").is_err());
        assert!(normalize("a\0b").is_err());
        assert!(normalize("C:/Windows").is_err());
        assert!(normalize("C:\\Windows").is_err());
        assert_eq!(
            normalize("a/C:").unwrap(),
            "a/C:",
            "only a leading drive is rejected"
        );
    }

    #[test]
    fn joins_and_splits() {
        assert_eq!(join("", "b"), "b");
        assert_eq!(join("a", "b"), "a/b");
        assert_eq!(parent("a/b/c"), "a/b");
        assert_eq!(parent("a"), "");
        assert_eq!(file_name("a/b/c"), "c");
        assert_eq!(file_name("c"), "c");
    }
}

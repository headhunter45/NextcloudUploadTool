//! Content checksums in Nextcloud's `OC-Checksum` format.
//!
//! Nextcloud stores the `OC-Checksum` header sent with an upload (`SHA1:<hex>`, or several
//! space-separated `TYPE:value` pairs) and returns it in listings as `oc:checksums` and on
//! downloads as an `OC-Checksum` header. It never verifies the value, and it clears it when
//! a client overwrites the file without sending one. Uploads made by this crate always send
//! the SHA1 of the bytes sent.

use sha1::{Digest, Sha1};

/// An incremental SHA1, for hashing data while it is transferred.
#[derive(Clone, Default)]
pub struct Sha1Hasher(Sha1);

impl Sha1Hasher {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn update(&mut self, data: &[u8]) {
        self.0.update(data);
    }

    /// The digest as 40 lowercase hex digits.
    pub fn finish(self) -> String {
        hex(&self.0.finalize())
    }
}

/// The SHA1 of `data` as 40 lowercase hex digits.
pub fn sha1_hex(data: &[u8]) -> String {
    let mut hasher = Sha1Hasher::new();
    hasher.update(data);
    hasher.finish()
}

/// The `OC-Checksum` header value for a SHA1 digest (`SHA1:<hex>`).
pub fn oc_checksum(sha1_hex: &str) -> String {
    format!("SHA1:{sha1_hex}")
}

/// Puts a checksum list (`SHA1:… MD5:… ADLER32:…`) in a canonical form so lists can be
/// compared: algorithm names upper-case, values lower-case, pairs sorted and separated by
/// single spaces. Tokens without a `:` are dropped. Returns an empty string when nothing is
/// left.
pub fn normalize_checksums(value: &str) -> String {
    let mut pairs: Vec<String> = value
        .split_whitespace()
        .filter_map(|token| {
            let (algorithm, digest) = token.split_once(':')?;
            if algorithm.is_empty() || digest.is_empty() {
                return None;
            }
            Some(format!(
                "{}:{}",
                algorithm.to_ascii_uppercase(),
                digest.to_ascii_lowercase()
            ))
        })
        .collect();
    pairs.sort();
    pairs.dedup();
    pairs.join(" ")
}

/// The SHA1 digest (lowercase hex) from a checksum list, if it has a well-formed one.
pub fn find_sha1(checksums: &str) -> Option<String> {
    checksums.split_whitespace().find_map(|token| {
        let (algorithm, digest) = token.split_once(':')?;
        (algorithm.eq_ignore_ascii_case("SHA1")
            && digest.len() == 40
            && digest.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| digest.to_ascii_lowercase())
    })
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut out, b| {
            let _ = write!(out, "{b:02x}");
            out
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha1_matches_known_digests() {
        assert_eq!(sha1_hex(b""), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        let mut hasher = Sha1Hasher::new();
        hasher.update(b"hello ");
        hasher.update(b"world");
        assert_eq!(hasher.finish(), sha1_hex(b"hello world"));
        assert_eq!(
            oc_checksum(&sha1_hex(b"abc")),
            "SHA1:a9993e364706816aba3e25717850c26c9cd0d89d"
        );
    }

    #[test]
    fn checksum_lists_are_normalized() {
        assert_eq!(
            normalize_checksums("  md5:ABC SHA1:DEF  adler32:01 "),
            "ADLER32:01 MD5:abc SHA1:def"
        );
        assert_eq!(normalize_checksums(""), "");
        assert_eq!(normalize_checksums("garbage :x y:"), "");
    }

    #[test]
    fn sha1_is_found_only_when_well_formed() {
        let sha = "A9993E364706816ABA3E25717850C26C9CD0D89D";
        assert_eq!(
            find_sha1(&format!("MD5:00 sha1:{sha}")).as_deref(),
            Some("a9993e364706816aba3e25717850c26c9cd0d89d")
        );
        assert_eq!(find_sha1("SHA1:1234"), None);
        assert_eq!(
            find_sha1("MD5:a9993e364706816aba3e25717850c26c9cd0d89d"),
            None
        );
        assert_eq!(find_sha1(""), None);
    }
}

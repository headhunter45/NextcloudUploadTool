use std::env;
use std::path::Path;
use std::process::Command;

/// Path of the shared version script, relative to this crate's directory.
const VERSION_SCRIPT: &str = "../scripts/compute-version.sh";

/// Resolves the version baked into the binaries as `NUT_VERSION`.
///
/// 1. An explicit `NUT_VERSION` environment variable wins (CI computes the version
///    once and passes it to every build, including cross and Windows builds).
/// 2. Otherwise `scripts/compute-version.sh` derives it from Git tags, so local,
///    CI, and release builds all follow the same rules.
fn resolve_version() -> Option<String> {
    if let Ok(explicit) = env::var("NUT_VERSION") {
        let trimmed = explicit.trim().trim_start_matches('v');
        if !trimmed.is_empty() {
            return Some(trimmed.to_string());
        }
    }

    if !Path::new(VERSION_SCRIPT).exists() {
        return None;
    }

    let output = Command::new("bash").arg(VERSION_SCRIPT).output().ok()?;
    if !output.status.success() {
        return None;
    }

    let version = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if version.is_empty() {
        None
    } else {
        Some(version)
    }
}

fn main() {
    println!("cargo:rerun-if-env-changed=NUT_VERSION");
    println!("cargo:rerun-if-changed={VERSION_SCRIPT}");

    // Re-run when the checked-out commit, branches, or tags change.
    let git_dir = Path::new("../.git");
    if git_dir.is_dir() {
        println!("cargo:rerun-if-changed=../.git/HEAD");
        println!("cargo:rerun-if-changed=../.git/packed-refs");
        println!("cargo:rerun-if-changed=../.git/refs/heads");
        println!("cargo:rerun-if-changed=../.git/refs/tags");
    }

    // Without Git or bash (e.g. a source tarball) fall back to the crate version.
    let fallback = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".to_string());
    let version = resolve_version().unwrap_or(fallback);

    println!("cargo:rustc-env=NUT_VERSION={version}");
}

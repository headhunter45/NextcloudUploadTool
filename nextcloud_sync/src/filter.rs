//! Include/exclude filter rules, modelled on rsync's filter rules and `.gitignore`.
//!
//! A [`FilterSet`] holds an ordered list of rules. For each path the **first** rule whose
//! pattern matches decides whether it is included or excluded; a path no rule matches is
//! included. A folder that is excluded excludes everything inside it, whatever later rules
//! say about its contents.
//!
//! Patterns are matched against pair-relative paths (`Photos/2026/beach.jpg`):
//!
//! | Pattern | Matches |
//! |---|---|
//! | `*.tmp` | a name at any depth (no `/` in the pattern) |
//! | `/build` | only `build` at the pair root (leading `/` anchors) |
//! | `docs/*.md` | relative to the pair root (a `/` inside the pattern anchors) |
//! | `cache/` | only folders named `cache` (trailing `/`) |
//! | `**/drafts/**` | `**` matches any number of folders |
//!
//! `*` and `?` never match `/`. `[abc]` matches one listed character, `{a,b}` either
//! alternative, and `\` escapes the next character.
//!
//! Rules can be written as text, one per line: `+ pattern` includes, `- pattern` excludes,
//! and lines starting with `#` are comments (see [`FilterRule::parse_lines`]).

use globset::{GlobBuilder, GlobMatcher};
use serde::{Deserialize, Serialize};

use crate::error::{Result, SyncError};

/// Whether a matching rule includes or excludes the path.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FilterAction {
    Include,
    Exclude,
}

/// One include or exclude rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FilterRule {
    pub action: FilterAction,
    pub pattern: String,
}

impl FilterRule {
    pub fn include(pattern: impl Into<String>) -> Self {
        Self {
            action: FilterAction::Include,
            pattern: pattern.into(),
        }
    }

    pub fn exclude(pattern: impl Into<String>) -> Self {
        Self {
            action: FilterAction::Exclude,
            pattern: pattern.into(),
        }
    }

    /// Parses rules written one per line as `+ pattern` or `- pattern`. Blank lines and
    /// lines starting with `#` are ignored.
    pub fn parse_lines(text: &str) -> Result<Vec<FilterRule>> {
        let mut rules = Vec::new();
        for line in text.lines() {
            let line = line.trim_end();
            let trimmed = line.trim_start();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let (action, pattern) = match trimmed.split_once(' ') {
                Some(("+", pattern)) => (FilterAction::Include, pattern),
                Some(("-", pattern)) => (FilterAction::Exclude, pattern),
                _ => {
                    return Err(SyncError::InvalidFilter {
                        rule: line.to_string(),
                        reason: "expected '+ pattern' or '- pattern'".into(),
                    });
                }
            };
            let pattern = pattern.trim_start();
            if pattern.is_empty() {
                return Err(SyncError::InvalidFilter {
                    rule: line.to_string(),
                    reason: "the pattern is empty".into(),
                });
            }
            rules.push(FilterRule {
                action,
                pattern: pattern.to_string(),
            });
        }
        Ok(rules)
    }
}

/// Exclude patterns applied after a pair's own rules (so a pair can still include any of
/// them explicitly): partial and temporary files, editor and office lock files, OS
/// metadata, Android's pending and trashed media, and sync-client metadata.
pub const DEFAULT_EXCLUDES: &[&str] = &[
    // nut's own in-progress downloads (see `LocalFs::write`).
    ".nut-tmp-*",
    // Partial downloads and temporary files.
    "*.part",
    "*.partial",
    "*.crdownload",
    "*.tmp",
    "*~",
    "*.swp",
    // Office and LibreOffice lock files.
    "~$*",
    ".~lock.*#",
    // OS metadata.
    ".DS_Store",
    "._*",
    "Thumbs.db",
    "desktop.ini",
    // Android MediaStore files that are being written or are in the trash.
    ".pending-*",
    ".trashed-*",
    // Nextcloud/ownCloud desktop client metadata.
    ".sync_*.db*",
    "._sync_*.db*",
    ".nextcloudsync.log",
    ".owncloudsync.log",
    ".sync-exclude.lst",
];

#[derive(Debug, Clone)]
struct CompiledRule {
    action: FilterAction,
    matcher: GlobMatcher,
    dir_only: bool,
}

/// A compiled, ordered list of filter rules.
#[derive(Debug, Clone)]
pub struct FilterSet {
    rules: Vec<CompiledRule>,
}

impl FilterSet {
    /// Compiles `rules` exactly as given (no defaults).
    pub fn new(rules: &[FilterRule]) -> Result<Self> {
        let rules = rules.iter().map(compile).collect::<Result<_>>()?;
        Ok(Self { rules })
    }

    /// Compiles `rules` followed by [`DEFAULT_EXCLUDES`].
    pub fn with_defaults(rules: &[FilterRule]) -> Result<Self> {
        let mut all = rules.to_vec();
        all.extend(DEFAULT_EXCLUDES.iter().map(|p| FilterRule::exclude(*p)));
        Self::new(&all)
    }

    /// Whether the pair-relative `path` is synced. `is_dir` says whether it is a folder.
    /// A path inside an excluded folder is never synced. The pair root (`""`) always is.
    pub fn allows(&self, path: &str, is_dir: bool) -> bool {
        if path.is_empty() {
            return true;
        }
        let mut end = 0;
        while let Some(i) = path[end..].find('/') {
            let ancestor = &path[..end + i];
            if self.decide(ancestor, true) == FilterAction::Exclude {
                return false;
            }
            end += i + 1;
        }
        self.decide(path, is_dir) == FilterAction::Include
    }

    fn decide(&self, path: &str, is_dir: bool) -> FilterAction {
        self.rules
            .iter()
            .find(|r| (is_dir || !r.dir_only) && r.matcher.is_match(path))
            .map_or(FilterAction::Include, |r| r.action)
    }
}

fn compile(rule: &FilterRule) -> Result<CompiledRule> {
    let invalid = |reason: String| SyncError::InvalidFilter {
        rule: rule.pattern.clone(),
        reason,
    };

    let mut pattern = rule.pattern.trim();
    let dir_only = pattern.ends_with('/');
    pattern = pattern.trim_end_matches('/');
    let leading_slash = pattern.starts_with('/');
    pattern = pattern.trim_start_matches('/');
    if pattern.is_empty() {
        return Err(invalid("the pattern is empty".into()));
    }

    // Like .gitignore: a slash at the start or in the middle anchors to the pair root;
    // otherwise the pattern matches a name at any depth.
    let glob = if leading_slash || pattern.contains('/') {
        pattern.to_string()
    } else {
        format!("**/{pattern}")
    };

    let matcher = GlobBuilder::new(&glob)
        .literal_separator(true)
        .backslash_escape(true)
        .build()
        .map_err(|e| invalid(e.kind().to_string()))?
        .compile_matcher();

    Ok(CompiledRule {
        action: rule.action,
        matcher,
        dir_only,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(text: &str) -> FilterSet {
        FilterSet::new(&FilterRule::parse_lines(text).unwrap()).unwrap()
    }

    #[test]
    fn no_rules_allows_everything() {
        let f = FilterSet::new(&[]).unwrap();
        assert!(f.allows("a/b/c.txt", false));
        assert!(f.allows("", true));
    }

    #[test]
    fn unanchored_patterns_match_names_at_any_depth() {
        let f = set("- *.log");
        assert!(!f.allows("x.log", false));
        assert!(!f.allows("a/b/x.log", false));
        assert!(f.allows("a/b/x.log.txt", false));
    }

    #[test]
    fn leading_or_inner_slash_anchors_to_the_root() {
        let f = set("- /build\n- docs/*.md");
        assert!(!f.allows("build", true));
        assert!(f.allows("src/build", true));
        assert!(!f.allows("docs/a.md", false));
        assert!(f.allows("x/docs/a.md", false));
        assert!(f.allows("docs/sub/a.md", false), "* does not cross folders");
    }

    #[test]
    fn double_star_crosses_folders() {
        let f = set("- docs/**/*.md");
        assert!(!f.allows("docs/a.md", false));
        assert!(!f.allows("docs/x/y/a.md", false));
    }

    #[test]
    fn trailing_slash_matches_folders_only() {
        let f = set("- cache/");
        assert!(!f.allows("cache", true));
        assert!(f.allows("cache", false));
        assert!(
            !f.allows("cache/file.bin", false),
            "contents of an excluded folder"
        );
        assert!(!f.allows("a/cache/file.bin", false));
    }

    #[test]
    fn first_matching_rule_wins() {
        let f = set("+ keep.tmp\n- *.tmp");
        assert!(f.allows("keep.tmp", false));
        assert!(!f.allows("other.tmp", false));

        let f = set("- *.tmp\n+ keep.tmp");
        assert!(!f.allows("keep.tmp", false));
    }

    #[test]
    fn excluded_folder_cannot_be_reentered() {
        let f = set("- private/\n+ private/ok.txt");
        assert!(!f.allows("private/ok.txt", false));
    }

    #[test]
    fn include_only_pattern_with_catch_all() {
        let f = set("+ */\n+ *.jpg\n- *");
        assert!(f.allows("DCIM", true));
        assert!(f.allows("DCIM/Camera/a.jpg", false));
        assert!(!f.allows("DCIM/Camera/a.mp4", false));
    }

    #[test]
    fn defaults_skip_temp_and_metadata_but_pairs_can_override() {
        let f = FilterSet::with_defaults(&[]).unwrap();
        for path in [
            "a/.nut-tmp-photo.jpg-1-2",
            "video.mp4.part",
            "Downloads/file.crdownload",
            "doc/~$report.docx",
            "doc/.~lock.report.odt#",
            ".DS_Store",
            "x/._photo.jpg",
            "Thumbs.db",
            "DCIM/.pending-1700000000-IMG_1.jpg",
            "DCIM/.trashed-1700000000-IMG_2.jpg",
            ".sync_0123abcd.db",
            ".sync_0123abcd.db-wal",
            ".nextcloudsync.log",
        ] {
            assert!(
                !f.allows(path, false),
                "{path} should be excluded by default"
            );
        }
        assert!(f.allows("DCIM/Camera/IMG_1.jpg", false));
        assert!(f.allows("notes.txt", false));

        let f = FilterSet::with_defaults(&[FilterRule::include("*.tmp")]).unwrap();
        assert!(
            f.allows("data.tmp", false),
            "a pair rule comes before the defaults"
        );
    }

    #[test]
    fn special_characters_and_escapes() {
        let f = set("- report#1.pdf\n- \\*literal\\*");
        assert!(!f.allows("report#1.pdf", false));
        assert!(!f.allows("*literal*", false));
        assert!(f.allows("xliteralx", false));
    }

    #[test]
    fn parses_rule_text() {
        let rules = FilterRule::parse_lines("# photos only\n\n+ *.jpg\n- *\n").unwrap();
        assert_eq!(
            rules,
            [FilterRule::include("*.jpg"), FilterRule::exclude("*")]
        );
        assert!(FilterRule::parse_lines("* foo").is_err());
        assert!(FilterRule::parse_lines("+ ").is_err());
        assert!(FilterSet::new(&[FilterRule::exclude("a[")]).is_err());
        assert!(FilterSet::new(&[FilterRule::exclude("/")]).is_err());
    }
}

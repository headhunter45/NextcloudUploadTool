#!/usr/bin/env bash
# Helpers for CHANGELOG.md, the source of the release notes.
#
# CHANGELOG.md describes the next release. It starts with a first-level header
# naming that release, followed by Markdown release notes:
#
#   # Changelog for v1.2.3
#
#   ## Fixed
#   - ...
#
# HTML comments (<!-- ... -->) are ignored, so the file can carry instructions.
# The released version always comes from the Git tag; the header is only checked.
#
# Usage:
#   scripts/changelog.sh get-version   print the version named in the header
#   scripts/changelog.sh notes         print the release notes (everything under the
#                                      header, without comments); fails if empty
# CHANGELOG_FILE overrides the file (default: <repo root>/CHANGELOG.md).
# Exit codes: 0 success, 1 missing file/header/notes, 2 bad usage.
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
CHANGELOG_FILE="${CHANGELOG_FILE:-$ROOT_DIR/CHANGELOG.md}"

die() { echo "changelog: $*" >&2; exit 1; }

usage() {
  sed -n '2,20p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'
}

require_file() {
  [[ -f "$CHANGELOG_FILE" ]] || die "$CHANGELOG_FILE does not exist. Create it with a '# Changelog for v<version>' header."
}

header_line() { awk '/^# / { print; exit }' "$CHANGELOG_FILE"; }

get_version() {
  require_file
  local header version
  header="$(header_line)"
  [[ -n "$header" ]] || die "$CHANGELOG_FILE has no first-level header ('# Changelog for v<version>')."
  version="$(printf '%s\n' "$header" | sed -n -E 's/^# +[Cc]hangelog +for +v?([0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?) *$/\1/p')"
  [[ -n "$version" ]] || die "header '$header' does not look like '# Changelog for v<version>'."
  printf '%s\n' "$version"
}

notes() {
  require_file
  [[ -n "$(header_line)" ]] || die "$CHANGELOG_FILE has no first-level header ('# Changelog for v<version>')."
  local out
  # Drop everything up to and including the header, strip HTML comments (which may
  # span lines), drop lines that only held comments, and trim leading/trailing and
  # repeated blank lines.
  out="$(awk '
    BEGIN { seen = 0; incomment = 0; started = 0; blanks = 0 }
    !seen { if ($0 ~ /^# /) seen = 1; next }
    {
      line = $0; text = ""; had_comment = incomment
      while (length(line) > 0) {
        if (incomment) {
          i = index(line, "-->")
          if (i == 0) { line = "" } else { line = substr(line, i + 3); incomment = 0 }
          had_comment = 1
        } else {
          i = index(line, "<!--")
          if (i == 0) { text = text line; line = "" }
          else { text = text substr(line, 1, i - 1); line = substr(line, i + 4); incomment = 1; had_comment = 1 }
        }
      }
      if (had_comment) sub(/[ \t\r]+$/, "", text)
      if (text ~ /^[ \t\r]*$/) {
        if (!had_comment && started) blanks++
        next
      }
      if (started && blanks > 0) print ""
      blanks = 0; started = 1
      print text
    }' "$CHANGELOG_FILE")"
  [[ -n "$out" ]] || die "$CHANGELOG_FILE has no release notes under its header. Describe what changed in this release (HTML comments do not count)."
  printf '%s\n' "$out"
}

case "${1:-}" in
  get-version) get_version ;;
  notes) notes ;;
  -h|--help) usage ;;
  *) usage >&2; exit 2 ;;
esac

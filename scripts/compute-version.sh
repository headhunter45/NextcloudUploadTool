#!/usr/bin/env bash
# Prints the project version (without a leading "v") derived from Git tags.
# nextcloud_client/build.rs, scripts/build-cli.sh, ci.yml and release.yml all call
# this script so every build agrees on the version.
#
# Tags look like v1.2.3 (release) or v1.2.3-<suffix> (prerelease, e.g. v1.2.3-rc1).
# Tags ending in "-dev" are development markers and are never released.
#
# Rules:
#   1. A commit with release or prerelease tags uses one of them: the greatest
#      unsuffixed tag if it has any, otherwise the greatest suffixed tag.
#   2. Otherwise take the greatest non-dev tag reachable from the commit through
#      any of its parents (git tag --merged, so tags on merged branches count),
#      add 1 to its patch number, and append "-dev" (v0.2.0 -> 0.2.1-dev).
#      If a reachable -dev tag has a greater version than that result, it is used
#      as-is instead; this lets you announce a minor or major bump (v0.3.0-dev).
#      You never need to create -dev tags for ordinary patch development.
#   3. With no reachable tags at all the version is 0.0.1-dev.
#
# Usage: scripts/compute-version.sh [--explain] [rev]    (rev defaults to HEAD)
#   --explain   print how the version was chosen to stderr
# Exit codes: 0 success, 1 rev is not a commit, 2 bad usage.
set -euo pipefail

EXPLAIN=0
REV="HEAD"
REV_SET=0
for arg in "$@"; do
  case "$arg" in
    --explain) EXPLAIN=1 ;;
    -h|--help) sed -n '2,24p' "${BASH_SOURCE[0]}" | sed 's/^# \{0,1\}//'; exit 0 ;;
    -*) echo "compute-version: unknown option '$arg'" >&2; exit 2 ;;
    *)
      if [[ "$REV_SET" == 1 ]]; then echo "compute-version: only one rev may be given" >&2; exit 2; fi
      REV="$arg"; REV_SET=1 ;;
  esac
done

explain() {
  if [[ "$EXPLAIN" == 1 ]]; then echo "compute-version: $*" >&2; fi
}

# Use the Git repository of the current directory (tests run it inside throwaway
# repos); outside any repository, fall back to the repository holding this script.
if ! git rev-parse --git-dir >/dev/null 2>&1; then
  SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
  cd "$SCRIPT_DIR/.."
fi

if ! git rev-parse --git-dir >/dev/null 2>&1; then
  echo "compute-version: not a Git checkout; using 0.0.1-dev" >&2
  echo "0.0.1-dev"
  exit 0
fi
if ! git rev-parse --verify -q "${REV}^{commit}" >/dev/null; then
  echo "compute-version: '$REV' is not a commit in this repository." >&2
  exit 1
fi
if [[ "$(git rev-parse --is-shallow-repository 2>/dev/null || echo false)" == "true" ]]; then
  echo "compute-version: warning: shallow clone, tags may be missing (use fetch-depth: 0)." >&2
fi

# Reads tag names on stdin and prints the greatest valid one, or nothing.
#   kind: "release" = only non-dev tags, "dev" = only -dev tags
#   order: "head" = unsuffixed beats suffixed, then higher number wins
#          "number" = higher number wins, then unsuffixed beats suffixed
pick_greatest() {
  awk -v kind="$1" -v order="$2" '
    /^v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?$/ {
      core = substr($0, 2); suffix = ""
      i = index(core, "-")
      if (i > 0) { suffix = substr(core, i + 1); core = substr(core, 1, i - 1) }
      is_dev = (suffix == "dev")
      if (kind == "release" && is_dev) next
      if (kind == "dev" && !is_dev) next
      split(core, p, ".")
      num = sprintf("%09d.%09d.%09d", p[1], p[2], p[3])
      plain = (suffix == "") ? "1" : "0"
      key = (order == "head") ? plain "|" num "|" suffix : num "|" plain "|" suffix
      if (best == "" || key > best) { best = key; besttag = $0 }
    }
    END { if (besttag != "") print besttag }'
}

# Prints a zero-padded comparable key for a version without suffix (1.2.3).
numeric_key() {
  local major minor patch
  IFS=. read -r major minor patch <<<"$1"
  printf '%09d.%09d.%09d' "$major" "$minor" "$patch"
}

# Rule 1: the commit itself is tagged.
tagged="$(git tag --points-at "$REV" | pick_greatest release head)"
if [[ -n "$tagged" ]]; then
  explain "$REV is tagged $tagged"
  echo "${tagged#v}"
  exit 0
fi

# Rule 2: derive a -dev version from reachable tags.
reachable="$(git tag --merged "$REV")"
base="$(pick_greatest release number <<<"$reachable")"
dev_tag="$(pick_greatest dev number <<<"$reachable")"

if [[ -n "$base" ]]; then
  numeric="${base#v}"
  numeric="${numeric%%-*}"
  IFS=. read -r major minor patch <<<"$numeric"
  candidate="$major.$minor.$((patch + 1))"
  explain "$REV is untagged; greatest reachable release tag is $base, so next is $candidate-dev"
else
  candidate="0.0.1"
  explain "$REV is untagged and no release tags are reachable; starting at $candidate-dev"
fi

if [[ -n "$dev_tag" ]]; then
  dev_numeric="${dev_tag#v}"
  dev_numeric="${dev_numeric%-dev}"
  if [[ "$(numeric_key "$dev_numeric")" > "$(numeric_key "$candidate")" ]]; then
    explain "reachable development tag $dev_tag is ahead of $candidate-dev; using it"
    candidate="$dev_numeric"
  else
    explain "ignoring development tag $dev_tag (not ahead of $candidate-dev)"
  fi
fi

echo "$candidate-dev"

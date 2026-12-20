#!/usr/bin/env bash
# Tests for scripts/compute-version.sh using throwaway Git repositories.
set -euo pipefail

SCRIPT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)/compute-version.sh"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

failures=0
pass() { echo "ok   - $1"; }
fail() { echo "FAIL - $1"; failures=$((failures + 1)); }

expect() {
  local name="$1" expected="$2"; shift 2
  local actual
  actual="$("$SCRIPT" "$@" 2>/dev/null)" || { fail "$name (script failed)"; return; }
  if [[ "$actual" == "$expected" ]]; then pass "$name"; else fail "$name: expected '$expected', got '$actual'"; fi
}

new_repo() {
  local dir="$WORK/$1"
  mkdir -p "$dir"
  cd "$dir"
  git init -q -b develop
  git config user.name test
  git config user.email test@example.com
  git config commit.gpgsign false
  git config tag.gpgsign false
}

commit() { git commit -q --allow-empty -m "$1"; }

# --- no tags -----------------------------------------------------------------
new_repo no-tags
commit one
expect "no tags gives 0.0.1-dev" "0.0.1-dev"

# --- tagged commit -----------------------------------------------------------
new_repo tagged
commit one
git tag v1.2.3
expect "tagged commit uses its tag" "1.2.3"

# --- untagged after a release tag ---------------------------------------------
commit two
expect "untagged commit bumps patch and adds -dev" "1.2.4-dev"
commit three
expect "still bumped from the nearest release" "1.2.4-dev"

# --- several tags on one commit --------------------------------------------------
new_repo multi-tag
commit one
git tag v2.0.0-rc1
git tag v1.9.0
expect "unsuffixed tag beats a higher prerelease on the same commit" "1.9.0"
new_repo prerelease-only
commit one
git tag v2.0.0-rc1
git tag v2.0.0-rc2
expect "greatest prerelease tag when all are suffixed" "2.0.0-rc2"
commit two
expect "untagged after a prerelease bumps its patch" "2.0.1-dev"

# --- -dev tags ---------------------------------------------------------------
new_repo dev-tags
commit one
git tag v0.1.0
commit two
git tag v0.1.1-dev
commit three
git tag v0.2.0
commit four
expect "older -dev tags are ignored" "0.2.1-dev"
git tag v0.3.0-dev
expect "a -dev tag on the commit itself is treated like an untagged commit" "0.3.0-dev"
commit five
expect "a -dev tag ahead of the next patch announces a bigger bump" "0.3.0-dev"
new_repo dev-not-ahead
commit one
git tag v0.2.0
commit two
git tag v0.2.1-dev
commit three
expect "a -dev tag equal to the next patch gives the same version" "0.2.1-dev"

# --- merges: the higher tag is on the second parent ------------------------------
new_repo merge-second-parent
commit base
git tag v0.1.0
git switch -q -c releases/v0.2.0
commit "release v0.2.0"
git tag v0.2.0
git switch -q develop
commit "work on develop"
git merge -q --no-ff -m "merge release" releases/v0.2.0
expect "tag reachable through a merged branch is used" "0.2.1-dev"
commit "after merge"
expect "descendants of the merge keep the merged tag" "0.2.1-dev"

# --- merges: the higher tag is on the first parent -------------------------------
new_repo merge-first-parent
commit base
git tag v0.1.0
git switch -q -c feature
commit "feature work"
git switch -q develop
commit "develop work"
git tag v0.3.0
git merge -q --no-ff -m "merge feature" feature
expect "higher tag on the first parent wins over an older one" "0.3.1-dev"

# --- numeric (not lexical) ordering ------------------------------------------------
new_repo numeric-order
commit one
git tag v0.9.0
commit two
git tag v0.10.0
commit three
expect "0.10.0 is greater than 0.9.0" "0.10.1-dev"

# --- explicit rev argument ---------------------------------------------------------
new_repo explicit-rev
commit one
git tag v1.0.0
first="$(git rev-parse HEAD)"
commit two
expect "rev argument is honoured" "1.0.0" "$first"
expect "HEAD by default" "1.0.1-dev"

# --- non-version tags are ignored ----------------------------------------------------
new_repo junk-tags
commit one
git tag v1.0.0
git tag latest
git tag vfoo
git tag v1.0
commit two
expect "tags that are not vX.Y.Z are ignored" "1.0.1-dev"

# --- bad rev -------------------------------------------------------------------------
if "$SCRIPT" does-not-exist >/dev/null 2>&1; then
  fail "unknown rev exits non-zero"
else
  pass "unknown rev exits non-zero"
fi

echo
if [[ "$failures" -gt 0 ]]; then
  echo "$failures compute-version test(s) failed"
  exit 1
fi
echo "All compute-version tests passed"

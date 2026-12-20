#!/usr/bin/env bash
# Tests for scripts/changelog.sh.
set -euo pipefail

SCRIPT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)/changelog.sh"
WORK="$(mktemp -d)"
trap 'rm -rf "$WORK"' EXIT

failures=0
pass() { echo "ok   - $1"; }
fail() { echo "FAIL - $1"; failures=$((failures + 1)); }

write() { printf '%s' "$2" > "$WORK/$1"; }

expect_output() {
  local name="$1" file="$2" cmd="$3" expected="$4" actual
  if ! actual="$(CHANGELOG_FILE="$WORK/$file" "$SCRIPT" "$cmd" 2>/dev/null)"; then
    fail "$name (script failed)"; return
  fi
  if [[ "$actual" == "$expected" ]]; then pass "$name"; else
    fail "$name"; printf '  expected:\n%s\n  actual:\n%s\n' "$expected" "$actual"
  fi
}

expect_failure() {
  local name="$1" file="$2" cmd="$3"
  if CHANGELOG_FILE="$WORK/$file" "$SCRIPT" "$cmd" >/dev/null 2>&1; then fail "$name"; else pass "$name"; fi
}

write basic '# Changelog for v1.2.3

## Fixed

- A bug.
'
expect_output "get-version reads the header" basic get-version "1.2.3"
expect_output "notes are everything under the header" basic notes '## Fixed

- A bug.'

write no-v '# Changelog for 1.2.3
x
'
expect_output "header without v" no-v get-version "1.2.3"

write prerelease '# Changelog for v2.0.0-rc1
x
'
expect_output "prerelease version in header" prerelease get-version "2.0.0-rc1"

write comments '# Changelog for v0.3.0

<!--
  Instructions for maintainers.

  More instructions.
-->

## Added

- Feature one. <!-- inline note -->


- Feature two.
<!-- trailing comment -->
'
expect_output "comments are removed and blank lines collapsed" comments notes '## Added

- Feature one.

- Feature two.'

write only-comments '# Changelog for v0.3.0

<!-- Nothing yet. -->
'
expect_failure "notes fail when only comments remain" only-comments notes
expect_output "get-version still works without notes" only-comments get-version "0.3.0"

write header-only '# Changelog for v0.3.0
'
expect_failure "notes fail with an empty body" header-only notes

write bad-header '# Changelog — v0.2.1
- something
'
expect_failure "old em-dash header is rejected by get-version" bad-header get-version
expect_output "notes do not depend on the header wording" bad-header notes "- something"

write no-header 'Just text
'
expect_failure "missing header fails get-version" no-header get-version
expect_failure "missing header fails notes" no-header notes

expect_failure "missing file fails" does-not-exist notes

if "$SCRIPT" bogus >/dev/null 2>&1; then fail "unknown command exits non-zero"; else pass "unknown command exits non-zero"; fi

echo
if [[ "$failures" -gt 0 ]]; then
  echo "$failures changelog test(s) failed"
  exit 1
fi
echo "All changelog tests passed"

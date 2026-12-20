#!/usr/bin/env bash
# Runs all shell script tests. Used by CI and runnable locally.
set -euo pipefail

DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
status=0
for test in "$DIR"/test-*.sh; do
  echo "==> $(basename "$test")"
  bash "$test" || status=1
  echo
done
exit "$status"

#!/usr/bin/env bash
# Fails unless the commit status CHECK_CONTEXT is "success" on commit SHA.
# release.yml uses this so a release is never published from a commit CI has not passed.
#
# Required env: GH_TOKEN, REPOSITORY (owner/name), SHA, CHECK_CONTEXT (e.g. ci/gate)
# Optional env: LABEL (what is being released, used in messages)
# Exit codes: 0 the check passed, 1 it is missing, pending, or failed.
set -euo pipefail

: "${GH_TOKEN:?GH_TOKEN is required}" "${REPOSITORY:?REPOSITORY is required}"
: "${SHA:?SHA is required}" "${CHECK_CONTEXT:?CHECK_CONTEXT is required}"
LABEL="${LABEL:-$SHA}"
SHORT_SHA="${SHA:0:12}"

refuse() {
  local reason="$1"
  echo "::error title=Refusing to release ${LABEL}::${reason//$'\n'/%0A}"
  printf 'Refusing to release %s:\n%s\n' "$LABEL" "$reason" >&2
  if [[ -n "${GITHUB_STEP_SUMMARY:-}" ]]; then
    printf '### Release refused: %s\n\n%s\n' "$LABEL" "$reason" >> "$GITHUB_STEP_SUMMARY"
  fi
  exit 1
}

# The combined status endpoint reports the latest status for each context.
status="$(gh api "repos/${REPOSITORY}/commits/${SHA}/status?per_page=100" \
  --jq ".statuses[] | select(.context == \"${CHECK_CONTEXT}\") | [.state, .target_url] | @tsv" | head -n 1)"

if [[ -z "$status" ]]; then
  refuse "No '${CHECK_CONTEXT}' status exists for commit ${SHORT_SHA}, so CI has not built it.
Push the commit to develop (or the tag that points at it) and wait for the CI workflow to pass, then run this release again."
fi

state="${status%%$'\t'*}"
url="${status#*$'\t'}"
case "$state" in
  success)
    echo "CI status '${CHECK_CONTEXT}' passed for commit ${SHORT_SHA}: ${url}"
    ;;
  pending)
    refuse "The CI build for commit ${SHORT_SHA} has not finished yet: ${url}
Wait for it to pass, then run this release again."
    ;;
  *)
    refuse "The CI build for commit ${SHORT_SHA} did not pass ('${CHECK_CONTEXT}' is ${state}): ${url}
Fix the failure, get CI green on a commit, tag that commit, and run this release again."
    ;;
esac

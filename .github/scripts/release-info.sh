#!/usr/bin/env bash
# Prints "<id> <state>" for the GitHub release of TAG, where state is "draft" or
# "published", or prints "none" when no release exists. Draft releases cannot be
# looked up by tag through the REST API, so this lists all releases.
#
# Required env: GH_TOKEN, REPOSITORY (owner/name), TAG
set -euo pipefail

: "${GH_TOKEN:?GH_TOKEN is required}" "${REPOSITORY:?REPOSITORY is required}" "${TAG:?TAG is required}"

info="$(gh api --paginate "repos/${REPOSITORY}/releases?per_page=100" \
  --jq ".[] | select(.tag_name == \"${TAG}\") | \"\(.id) \(if .draft then \"draft\" else \"published\" end)\"" \
  | head -n 1)"

echo "${info:-none}"

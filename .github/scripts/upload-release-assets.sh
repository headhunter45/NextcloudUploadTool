#!/usr/bin/env bash
# Uploads files to a GitHub release (draft or published) by release id, replacing any
# existing asset with the same name. Asset names are the files' base names.
#
# Usage: upload-release-assets.sh <release-id> <file>...
# Required env: GH_TOKEN, REPOSITORY (owner/name)
set -euo pipefail

: "${GH_TOKEN:?GH_TOKEN is required}" "${REPOSITORY:?REPOSITORY is required}"
RELEASE_ID="${1:?release id is required}"
shift
[[ $# -gt 0 ]] || { echo "upload-release-assets: no files given" >&2; exit 2; }

existing="$(gh api --paginate "repos/${REPOSITORY}/releases/${RELEASE_ID}/assets?per_page=100" \
  --jq '.[] | "\(.id)\t\(.name)"')"

for file in "$@"; do
  name="$(basename "$file")"
  old_id="$(awk -F'\t' -v n="$name" '$2 == n { print $1; exit }' <<<"$existing")"
  if [[ -n "$old_id" ]]; then
    echo "Replacing existing asset ${name} (${old_id})"
    gh api -X DELETE "repos/${REPOSITORY}/releases/assets/${old_id}" >/dev/null
  fi
  encoded="$(jq -rn --arg n "$name" '$n | @uri')"
  echo "Uploading ${name}"
  gh api -X POST \
    -H "Content-Type: application/octet-stream" \
    "https://uploads.github.com/repos/${REPOSITORY}/releases/${RELEASE_ID}/assets?name=${encoded}" \
    --input "$file" >/dev/null
done

#!/usr/bin/env bash
set -euo pipefail

release_ids=$(gh api --paginate --slurp 'repos/{owner}/{repo}/releases?per_page=100' |
  jq -r '
    [.[][] | select(.draft == false)] |
    if all(.[]; (.id | type) == "number" and (.published_at | type) == "string") then .
    else error("Invalid published release metadata") end |
    unique_by(.id) | sort_by(.published_at, .id) | reverse | .[10:][].id')
if [[ -z "$release_ids" ]]; then
  exit 0
fi

while IFS= read -r release_id; do
  gh api --method DELETE "repos/{owner}/{repo}/releases/$release_id"
done <<< "$release_ids"

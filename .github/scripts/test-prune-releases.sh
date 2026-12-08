#!/usr/bin/env bash
set -euo pipefail

fixture_dir=$(mktemp -d)
trap 'rm -rf "$fixture_dir"' EXIT
export fixture_dir

gh() {
  local releases="$fixture_dir/releases.json"
  if [[ $# == 4 && "$*" == 'api --paginate --slurp repos/{owner}/{repo}/releases?per_page=100' ]]; then
    printf 'list\n' >> "$fixture_dir/requests"
    [[ ${fail_list:-0} == 0 ]] || return 42
    cat "$releases"
  elif [[ $# == 4 && "$1 $2 $3" == 'api --method DELETE' &&
          "$4" =~ ^repos/\{owner\}/\{repo\}/releases/([0-9]+)$ ]]; then
    local id=${BASH_REMATCH[1]}
    printf 'delete %s\n' "$id" >> "$fixture_dir/requests"
    [[ ${fail_delete_id:-} != "$id" ]] || return 42
    jq --argjson id "$id" 'map(map(select(.id != $id)))' "$releases" > "$releases.next" &&
      mv "$releases.next" "$releases"
  else
    printf 'Unexpected gh arguments: %s\n' "$*" >&2
    return 43
  fi
}
export -f gh

run_prune() {
  : > "$fixture_dir/requests"
  bash .github/scripts/prune-releases.sh
}

assert_requests() {
  printf '%s\n' "$@" | diff -u - "$fixture_dir/requests"
}

releases="$fixture_dir/releases.json"
printf '[[]]\n' > "$releases"
run_prune
assert_requests list

jq -n '[[range(1; 11) | {id: ., draft: false, published_at: "2026-01-01T00:00:00Z"}]]' > "$releases"
run_prune
assert_requests list

jq '. as [$page] | [$page, [$page[0] + {id: 11}]]' "$releases" > "$releases.next"
mv "$releases.next" "$releases"
run_prune
assert_requests list 'delete 1'

jq -n '
  [range(1; 13) | {id: ., draft: false, prerelease: (. == 3 or . == 4), published_at: "2026-01-02T00:00:00Z"}]
  | .[0].published_at = "2026-01-03T00:00:00Z"
  | [[.[11], .[0], .[2:7][], {id: 100, draft: true}],
     [.[1], .[7:][], {id: 99, draft: false, published_at: "2026-01-01T00:00:00Z"}]]
' > "$releases"

status=0
fail_list=1 run_prune || status=$?
test "$status" -eq 42
assert_requests list

status=0
fail_delete_id=2 run_prune || status=$?
test "$status" -eq 42
assert_requests list 'delete 3' 'delete 2'

run_prune
assert_requests list 'delete 2' 'delete 99'
jq -e '[.[][] | .id] | unique == ([1] + [range(4; 13)] + [100])' "$releases" > /dev/null
run_prune
assert_requests list

printf '[[{"id": 1, "draft": false}]]\n' > "$releases"
if run_prune 2> "$fixture_dir/error"; then
  printf 'Invalid metadata should fail\n' >&2
  exit 1
fi
assert_requests list
grep -q 'Invalid published release metadata' "$fixture_dir/error"

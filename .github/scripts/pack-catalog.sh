#!/usr/bin/env bash
# Packs the next catalog into dist/ and shows the owner what is in it. Runs no Lua.
#
#   GITHUB_SHA=... GITHUB_STEP_SUMMARY=... [PREVIOUS_PUBKEY=...] pack-catalog.sh <ember-app> <shots dir> <previous dir|none> <previous number> >> "$GITHUB_OUTPUT"
#       (from the root of a checkout)
#
# Prints changed=true|false and, when true, number=<n>, catalog-sha256=<hash> and files, the list
# that artifact-hashes.sh checks.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
app="${1:?ember-app}"
shots="${2:?the directory with the screenshots}"
previous="${3:?the directory of the previous catalog, or none}"
before="${4:?the number of the previous catalog, 0 for none}"

fail() {
  echo "::error::pack: $*" >&2
  exit 1
}

work="$(mktemp -d)"
trap 'rm -rf -- "$work"' EXIT
touch "$work/summary.md"
result=0
"$app" pack dist --shots "$shots" --previous "$previous" \
  ${PREVIOUS_PUBKEY:+--previous-pubkey "$PREVIOUS_PUBKEY"} --commit "${GITHUB_SHA:?}" \
  --created "$(date -u +%Y-%m-%dT%H:%M:%SZ)" --summary "$work/summary.md" > "$work/output" || result=$?
# Also after an error: the summary then says what is wrong.
cat "$work/summary.md" >> "${GITHUB_STEP_SUMMARY:?}"
[ "$result" = 0 ] || exit "$result"

# Only the two known lines go on to GitHub.
output="$(cat "$work/output")"
pattern=$'^number=([1-9][0-9]{0,5})\nchanged=(true|false)$'
[[ "$output" =~ $pattern ]] || fail "ember-app did not print a number and whether anything changed"
number="${BASH_REMATCH[1]}"
changed="${BASH_REMATCH[2]}"
if [ "$changed" = false ]; then
  echo "::notice::Nothing in the catalog changed, so nothing is published" >&2
  echo "changed=false"
  exit 0
fi

[ "$number" = "$((before + 1))" ] || fail "the next catalog has number $number, and the previous one $before"
sum="$(sha256sum < dist/catalog.json)"
sum="${sum%% *}"
# What the owner reads must be about the file that will be signed.
grep -qF -- "$sum" "$work/summary.md" || fail "the summary does not show the SHA-256 of catalog.json ($sum)"
printf 'changed=true\nnumber=%s\ncatalog-sha256=%s\n' "$number" "$sum"
bash "$here/artifact-hashes.sh" list files dist/*

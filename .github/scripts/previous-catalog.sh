#!/usr/bin/env bash
# Finds the newest published catalog and downloads catalog.json and catalog.json.sig from it. It looks
# at every release for the highest catalog-<n> and never at "latest", which can be set by hand. Any
# error of the API stops it: a catalog that was not found must never look like "there is none".
# It does not check the signature: ember-app and ember-sign do that before they use the files.
#
#   GH_TOKEN=... GITHUB_REPOSITORY=<owner/name> previous-catalog.sh <new dir> any|first|later >> "$GITHUB_OUTPUT"
#       any    there may be no catalog yet (pull requests)
#       first  there must be none: no release and no tag catalog-*, nor a draft where the token sees it
#       later  there must be one
# Prints previous=<dir> or previous=none (for --previous), number=<n> (0 for none) and
# commit=<the commit it was made from> (empty for none).
set -euo pipefail
export LC_ALL=C

fail() {
  echo "::error::previous-catalog: $*" >&2
  exit 1
}

dir="${1:?a new directory}"
mode="${2:?any, first or later}"
repo="${GITHUB_REPOSITORY:?the repository, owner/name}"
case "$mode" in any | first | later) ;; *) fail "unknown mode $mode" ;; esac
{ [ ! -e "$dir" ] && [ ! -L "$dir" ]; } || fail "$dir exists already"

releases="$(gh api --paginate "repos/$repo/releases?per_page=100" --jq '.[] | "\(.draft) \(.tag_name)"')" \
  || fail "GitHub did not list the releases: run this again"

if [ "$mode" = first ]; then
  tags="$(gh api --paginate "repos/$repo/git/matching-refs/tags/catalog-" --jq '.[].ref')" \
    || fail "GitHub did not list the tags: run this again"
  found="$(sed -n 's/^[a-z]* \(catalog-.*\)$/release \1/p' <<< "$releases")"
  if [ -n "$found$tags" ]; then
    printf '%s\n' "$found" "$tags" >&2
    fail "this is not the first catalog: a catalog release, draft or tag exists. Run the workflow without \"first\", or delete a draft that a failed first run left"
  fi
fi

number="$(sed -nE 's/^false catalog-([1-9][0-9]{0,5})$/\1/p' <<< "$releases" | sort -n | tail -n 1)"
if [ -z "$number" ]; then
  [ "$mode" != later ] || fail "there is no published catalog. Start the first one by hand with \"first\""
  printf 'previous=none\nnumber=0\ncommit=\n'
  exit 0
fi

mkdir -p -- "$dir"
gh release download "catalog-$number" --repo "$repo" --dir "$dir" \
  --pattern catalog.json --pattern catalog.json.sig >&2 || fail "catalog-$number could not be downloaded"
for name in catalog.json catalog.json.sig; do
  [ -f "$dir/$name" ] || fail "the release catalog-$number has no $name"
done
# An older catalog in a newer release would pass its signature check, so compare the number here.
facts="$(jq -r '"\(.number) \(.commit)"' "$dir/catalog.json")" || fail "catalog.json of catalog-$number is not JSON"
[[ "$facts" =~ ^([0-9]+)\ ([0-9a-f]{40})$ ]] || fail "catalog.json of catalog-$number has no number and commit"
[ "${BASH_REMATCH[1]}" = "$number" ] || fail "the release catalog-$number holds catalog number ${BASH_REMATCH[1]}"
printf 'previous=%s\nnumber=%s\ncommit=%s\n' "$dir" "$number" "${BASH_REMATCH[2]}"

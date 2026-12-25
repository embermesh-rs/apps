#!/usr/bin/env bash
# Publishes the files of a signed catalog as the release catalog-<n>: makes a draft, compares what
# GitHub holds with the files here, and only then publishes it as the latest release.
#
#   GH_TOKEN=... GITHUB_REPOSITORY=... GITHUB_SHA=... GITHUB_STEP_SUMMARY=... publish-catalog.sh <dir> <n> <number of the newest published catalog>
#
# It never deletes a release. A draft that a failed run left stops it, until the owner deletes that draft.
set -euo pipefail
export LC_ALL=C
dir="${1:?the directory with the files}"
number="${2:?the number of the catalog}"
before="${3:?the number of the newest published catalog, 0 for none}"
repo="${GITHUB_REPOSITORY:?the repository, owner/name}"
sha="${GITHUB_SHA:?the commit of this run}"
export tag="catalog-$number"

fail() {
  echo "::error::publish: $*" >&2
  exit 1
}

[[ "$number" =~ ^[1-9][0-9]{0,5}$ ]] || fail "not the number of a catalog: $number"
[ "$before" = "$((number - 1))" ] || fail "the newest published catalog is $before, so $number is not the next one: start a new run"
[ "$(jq -r .number "$dir/catalog.json")" = "$number" ] || fail "catalog.json does not have the number $number"

# "<id> <draft> <url>" of every release with this tag. gh gives `tag` to jq through the environment.
of_tag() {
  gh api --paginate "repos/$repo/releases?per_page=100" \
    --jq '.[] | select(.tag_name == env.tag) | "\(.id) \(.draft) \(.html_url)"'
}
there="$(of_tag)" || fail "GitHub did not list the releases"
[ -z "$there" ] || fail "a release of $tag exists already (id, draft, address: $there). If it is a draft that a failed run left, delete it by hand and run this job again"
tags="$(gh api --paginate "repos/$repo/git/matching-refs/tags/$tag" --jq '.[].ref')" || fail "GitHub did not list the tags"
! grep -qxF "refs/tags/$tag" <<< "$tags" || fail "the tag $tag exists already"

sum="$(sha256sum < "$dir/catalog.json")"
gh release create "$tag" "$dir"/* --repo "$repo" --draft --target "$sha" --title "App catalog $number" \
  --notes "Catalog $number of the EmberMesh app store, made from commit $sha. The store reads these files; there is no need to download them by hand.

SHA-256 of \`catalog.json\`: \`${sum%% *}\`"

# GitHub may list a new release, or the digest of a file, a moment late.
want="$(cd -- "$dir" && for file in *; do
  hash="$(sha256sum < "$file")"
  echo "$file $(stat -c %s -- "$file") uploaded sha256:${hash%% *}"
done | sort)"
have=""
for wait in 0 5 15 30; do
  sleep "$wait"
  draft="$(of_tag)" || fail "GitHub did not list the releases"
  [[ "$draft" =~ ^([0-9]+)\ true\ [^[:space:]]+$ ]] || continue
  id="${BASH_REMATCH[1]}"
  have="$(gh api --paginate "repos/$repo/releases/$id/assets?per_page=100" \
    --jq '.[] | "\(.name) \(.size) \(.state) \(.digest)"' | sort)" || fail "GitHub did not list the files of the draft"
  [ "$have" != "$want" ] || break
done
if [ "$have" != "$want" ]; then
  diff <(echo "$want") <(echo "$have") >&2 || true
  fail "the draft of $tag does not hold exactly the files of this run (< here, > in the draft). It was not published: delete the draft and run this job again"
fi

# By its id: exactly the draft that was compared.
published="$(gh api --method PATCH "repos/$repo/releases/$id" -F draft=false -f make_latest=true \
  --jq '"\(.draft) \(.tag_name) \(.immutable)"')" || fail "GitHub did not publish the draft of $tag"
case "$published" in
  "false $tag true") ;;
  "false $tag "*) echo "::warning::$tag is not immutable: turn on immutable releases in the settings of the repository" ;;
  *) fail "GitHub did not publish $tag (draft, tag, immutable: $published)" ;;
esac
at="$(gh api "repos/$repo/git/ref/tags/$tag" --jq .object.sha)" || fail "$tag is published, but its tag could not be read"
[ "$at" = "$sha" ] || fail "$tag is published, but its tag is at $at and not at $sha"
echo "Published [$tag](https://github.com/$repo/releases/tag/$tag), SHA-256 of \`catalog.json\`: \`${sum%% *}\`" >> "${GITHUB_STEP_SUMMARY:?}"

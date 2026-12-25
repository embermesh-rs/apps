#!/usr/bin/env bash
# Stops a run that is no longer about the newest commit of main, or whose commit does not follow the one
# of the previous catalog. An approval can come days after the push: without this, an old run could take
# back a block that was made in the meantime.
#
#   GH_TOKEN=... GITHUB_REPOSITORY=... GITHUB_SHA=... check-commit.sh "<commit of the previous catalog, or empty>"
set -euo pipefail
previous="${1?the commit of the previous catalog, or an empty text}"
repo="${GITHUB_REPOSITORY:?the repository, owner/name}"
sha="${GITHUB_SHA:?the commit of this run}"

fail() {
  echo "::error::$*" >&2
  exit 1
}

main="$(gh api "repos/$repo/git/ref/heads/main" --jq .object.sha)" || fail "GitHub did not say where main is"
[ "$main" = "$sha" ] || fail "main is at $main now, and this run is for $sha: start a new run on main"
if [ -n "$previous" ]; then
  status="$(gh api "repos/$repo/compare/$previous...$sha?per_page=1" --jq .status)" \
    || fail "GitHub did not compare $sha with $previous, the commit of the previous catalog"
  case "$status" in
    ahead | identical) ;;
    *) fail "$sha does not follow $previous, the commit of the previous catalog (GitHub says: $status)" ;;
  esac
fi
echo "main is at $sha, which follows the previous catalog"

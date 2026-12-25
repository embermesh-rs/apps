#!/usr/bin/env bash
# Whether this run may publish, before anything is built and before anyone is asked to approve.
#
#   GH_TOKEN=... EM_APPS_PUBKEY=... PUBLISH_MODE=first|later [PREVIOUS_PUBKEY=...] check-settings.sh >> "$GITHUB_OUTPUT"
#       (from the root of a checkout; also uses GITHUB_REPOSITORY and GITHUB_REF)
#
# Prints go=true and pubkey=<the checked public key>, or go=false when there is no first catalog yet
# and this run was not asked to make it. It cannot see whether the secret exists: only a job in the
# environment can, and such a job starts after the approval. The sign job looks first of all.
set -euo pipefail
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
repo="${GITHUB_REPOSITORY:?the repository, owner/name}"
mode="${PUBLISH_MODE:?first or later}"
key="${EM_APPS_PUBKEY-}"

fail() {
  echo "::error::$*" >&2
  exit 1
}

[ "${GITHUB_REF:?}" = refs/heads/main ] || fail "catalogs are published from main only, not from $GITHUB_REF"

# Given by hand after a replaced key, and passed on to ember-app and ember-sign.
[ -z "${PREVIOUS_PUBKEY-}" ] || [[ "$PREVIOUS_PUBKEY" =~ ^[0-9a-f]{64}$ ]] \
  || fail "the input previous_pubkey is not 64 lowercase hex digits"

# A push may come before the first catalog; that is no error.
[ "$mode" = first ] || mode=any
work="$(mktemp -d)"
trap 'rm -rf -- "$work"' EXIT
state="$(bash "$here/previous-catalog.sh" "$work/previous" "$mode")"
if [ "$mode" = any ] && grep -qx 'number=0' <<< "$state"; then
  echo "::notice::Nothing was published: there is no catalog yet. The owner starts the first one by hand: Actions, Publish, Run workflow, with \"first\"" >&2
  echo "go=false"
  exit 0
fi

# The key: the variable and the file in the repository must be the same.
[ -n "$key" ] || fail "the variable EM_APPS_PUBKEY is not set. Make it a variable of the repository, not of the environment"
[[ "$key" =~ ^[0-9a-f]{64}$ ]] || fail "the variable EM_APPS_PUBKEY is not 64 lowercase hex digits"
[ -f keys/catalog.pub ] || fail "keys/catalog.pub is missing: commit the public key, 64 lowercase hex digits and a line feed"
printf '%s\n' "$key" | cmp -s - keys/catalog.pub \
  || fail "keys/catalog.pub is not the key in the variable EM_APPS_PUBKEY (and one line feed)"

# GitHub makes an environment that does not exist on first use, without any protection. Then nobody
# would be asked, so its rules are checked here.
environment="$(gh api "repos/$repo/environments/catalog")" \
  || fail "the environment \"catalog\" could not be read: make it, with the owner as required reviewer"
jq -e '[.protection_rules[]? | select(.type == "required_reviewers") | .reviewers[]?] | length > 0' \
  <<< "$environment" > /dev/null || fail "the environment \"catalog\" has no required reviewer: nobody would be asked before signing"
jq -e '.deployment_branch_policy.custom_branch_policies == true and .deployment_branch_policy.protected_branches == false' \
  <<< "$environment" > /dev/null \
  || fail "the environment \"catalog\" must allow only main: choose \"Selected branches and tags\" and add one branch rule, main"
jq -e '.can_admins_bypass == false' <<< "$environment" > /dev/null \
  || fail "administrators can bypass the rules of the environment \"catalog\": turn that off. (If GitHub gave no can_admins_bypass, the read token of this workflow cannot see it, and nothing is published)"
policies="$(gh api "repos/$repo/environments/catalog/deployment-branch-policies")" \
  || fail "the branch rules of the environment \"catalog\" could not be read: the read token of this workflow (contents and actions) may not be allowed to see them"
jq -e '.total_count == 1 and (.branch_policies | length) == 1
  and .branch_policies[0].name == "main" and .branch_policies[0].type == "branch"' <<< "$policies" > /dev/null \
  || fail "the environment \"catalog\" must have exactly one branch rule, for the branch main. (If GitHub gave no names or types, the read token of this workflow cannot see them)"

printf 'go=true\npubkey=%s\n' "$key"

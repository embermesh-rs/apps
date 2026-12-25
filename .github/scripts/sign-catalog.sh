#!/usr/bin/env bash
# Signs dist/catalog.json. Run it in the one step that has the key.
#
#   EM_APPS_SIGNING_KEY=... EM_APPS_PUBKEY=... CATALOG_SHA256=... GITHUB_SHA=... [PREVIOUS_PUBKEY=...] sign-catalog.sh <ember-sign> <dist> <previous dir|none>
#
# CATALOG_SHA256 is the hash in the summary that the owner approved.
set -euo pipefail
# No memory of this shell or of the signer may end up in a file.
ulimit -c 0
# Out of the environment, so that no other program gets it. The signer reads it from standard input.
key="${EM_APPS_SIGNING_KEY-}"
unset EM_APPS_SIGNING_KEY
here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
signer="$(realpath -- "${1:?ember-sign}")"
dist="${2:?the directory with the files of the release}"
previous="${3:?the directory of the previous catalog, or none}"
want="${CATALOG_SHA256:?the hash of the approved catalog}"

fail() {
  echo "::error::sign: $*" >&2
  exit 1
}
is_approved() { sha256sum --check --strict --status <<< "$want  $dist/catalog.json"; }

[ -n "$key" ] || fail "the secret EM_APPS_SIGNING_KEY is missing in the environment \"catalog\""
is_approved || fail "catalog.json is not the one that was approved ($want)"
echo "Signing catalog.json with SHA-256 $want"
printf '%s\n' "$key" | bash "$here/offline.sh" "$signer" "$dist" --previous "$previous" \
  ${PREVIOUS_PUBKEY:+--previous-pubkey "$PREVIOUS_PUBKEY"} \
  --pubkey "${EM_APPS_PUBKEY:?}" --commit "${GITHUB_SHA:?}" --key-stdin
is_approved || fail "catalog.json changed while it was signed"
[ -f "$dist/catalog.json.sig" ] || fail "there is no signature"

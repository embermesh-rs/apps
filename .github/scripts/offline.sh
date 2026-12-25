#!/usr/bin/env bash
# Runs a command without any network, in new user and network namespaces. It fails when that is not
# possible, and never runs the command with a network instead.
#
#   offline.sh <command> [<argument>...]
set -euo pipefail
[ "$#" -gt 0 ] || { echo "usage: offline.sh <command> [<argument>...]" >&2; exit 2; }

# A new network namespace has no route, so the kernel lists none (at most the line with the titles).
works() {
  local routes
  routes="$(unshare --user --map-root-user --net cat /proc/self/net/route)" && [ "$(wc -l <<< "$routes")" -le 1 ]
}

# Ubuntu 24.04 does not let ordinary users make such namespaces, but the runner may change that.
if ! works 2> /dev/null; then
  sudo -n sysctl -q kernel.apparmor_restrict_unprivileged_userns=0 >&2 < /dev/null || true
  works || { echo "::error::offline: this runner cannot run a command without a network" >&2; exit 1; }
fi
exec unshare --user --map-root-user --net -- "$@"

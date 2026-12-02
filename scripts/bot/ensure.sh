#!/usr/bin/env bash
# scripts/bot/ensure.sh [--check]   make sure rust/aipbot/bin/aipbot of THIS checkout is built from its current sources: when the binary or its stamp (aipbot.stamp, written by
# scripts/bot/build.sh) is missing or the stamp differs from scripts/bot/stamp.sh, build it (about 4 minutes); one build at a time per checkout (flock), so parallel callers
# (scripts/t26/suite.sh's three run.sh) wait for the first one's build instead of starting their own. --check only reports (exit 1 when stale). The binary is gitignored:
# the deploy path (scripts/t26/console.sh deploy), the harness (scripts/t26/run.sh) and the CI (scripts/ci/regress.sh, scripts/sim/ci.sh) call this.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd); bin=$root/rust/aipbot/bin/aipbot
current() { [ -x "$bin" ] && [ -f "$bin.stamp" ] && [ "$(cat "$bin.stamp")" = "$("$root/scripts/bot/stamp.sh")" ]; }
if [ "${1:-}" = --check ]; then current && { echo "aipbot current ($(cat "$bin.stamp" | cut -c1-12))"; exit 0; }; echo "aipbot missing or stale: scripts/bot/build.sh" >&2; exit 1; fi
current && exit 0
mkdir -p "$root/rust/aipbot/bin"
exec 8>"$root/rust/aipbot/bin/.build.lock"; flock 8
current && exit 0                       # built by the caller we waited for
echo "aipbot: building $root (sources changed or no binary)" >&2
"$root/scripts/bot/build.sh"
current || { echo "aipbot: built, but the stamp does not match (sources changed during the build?)" >&2; exit 1; }

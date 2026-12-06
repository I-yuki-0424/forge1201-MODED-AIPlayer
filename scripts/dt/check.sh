#!/usr/bin/env bash
# scripts/dt/check.sh NAME...: run the named differential-test scenarios on both servers (scripts/dt/run.sh) and exit 0 only when every one of
# them behaves the same at every step. The acceptance command of a unit that fixes scenarios (docs/proposed/fabric-engine/dt.md).
set -uo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
out=$("$here/run.sh" "$@" 2>&1); echo "$out" | tail -n $(( $# + 12 ))
echo "$out" | grep -q "^$#/$# scenarios behave the same"

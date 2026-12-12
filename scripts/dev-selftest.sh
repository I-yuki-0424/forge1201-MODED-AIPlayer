#!/usr/bin/env bash
# scripts/dev-selftest.sh   the proof of docs/guides/PORTABLE.md: a CLEAN CLONE of this checkout's HEAD in a temp directory, no access to /mnt/data or any other host
# data, `scripts/dev.sh build` then `scripts/dev.sh sim move_a`; prints SELFTEST OK only when both succeed. SELFTEST_TEST=name picks another test of scripts/ci/plan.txt.
# Takes about as long as the build plus one test (minutes on 6 cores). The clone is removed at the end (KEEP=1 keeps it).
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
[ -z "${AIP_IN_DEV:-}" ] || { echo "dev-selftest: run it on the host (it starts the container itself)" >&2; exit 2; }
d=$(mktemp -d "${TMPDIR:-/tmp}/aip-selftest-XXXXXX")
cleanup() { [ "${KEEP:-0}" = 1 ] && { echo "kept $d"; return; }; docker run --rm -v "$d":/c busybox rm -rf /c/clone >/dev/null 2>&1 || true; rm -rf "$d"; }
trap cleanup EXIT
GIT_LFS_SKIP_SMUDGE=1 git clone -q --no-hardlinks "file://$here" "$d/clone"
echo "selftest: clean clone of $(git -C "$d/clone" rev-parse --short HEAD) in $d/clone"
t0=$(date +%s)
"$d/clone/scripts/dev.sh" build
t1=$(date +%s); echo "selftest: build $((t1 - t0)) s"
# the proof is that the whole path ran (generated world, host, harness, result file), not that the bots pass: exit 1 = the test finished with a failed trial
# (move_a on the plan's seed: 3/4, deterministic), exit 2+ = the environment broke
t=${SELFTEST_TEST:-move_a}; rc=0; "$d/clone/scripts/dev.sh" sim "$t" || rc=$?
[ "$rc" -le 1 ] && [ -s "$d/clone/.aip-data/t26/out/dev-$t/$t-w0.json" ] || { echo "selftest: sim $t exit $rc or no result file" >&2; exit 1; }
echo "selftest: sim $(( $(date +%s) - t1 )) s"
echo "SELFTEST OK"

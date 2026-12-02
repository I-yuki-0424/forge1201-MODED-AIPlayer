#!/usr/bin/env bash
# L4 of the action layer (rust/aipbot/src/skills, tests/skills_l4.rs; docs/proposed/bot-rust/skills.md) on the recorded corpus: every recorded
# top-level `execute` runs as the Rust command on a fork of the recorded bot. Release build in the rust container, the corpus read-only at /corpus.
# RUNS=a,b limits the runs (substring of the run directory), CMDS=mine,place the commands, PLAN_NODES overrides the work layer's planNodes,
# STRICT=1 fails on any divergence. The report is kept in $OUT (default /mnt/data/forgeaip-play/tmp/skills_l4-<time>.txt).
# Target dir as scripts/bot/test.sh (KEEP_TARGET=1 keeps it).
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
mkdir -p /mnt/data/forgeaip-play/tmp
if [ "${KEEP_TARGET:-0}" = 1 ]; then t=/mnt/data/forgeaip-play/tmp/aipbot-target-$(echo "$root" | md5sum | cut -c1-8); mkdir -p "$t"; else t=$(mktemp -d /mnt/data/forgeaip-play/tmp/aipbot-XXXXXX); trap 'rm -rf "$t"' EXIT; fi
C=${CORPUS:-/mnt/data/forgeaip-play/corpus}
out=${OUT:-/mnt/data/forgeaip-play/tmp/skills_l4-$(date +%m%d-%H%M%S).txt}
rc=0
docker run --rm --network none -e CARGO_TARGET_DIR=/t -e AIPBOT_CORPUS=/corpus -e AIPBOT_L4_RUNS="${RUNS:-}" -e AIPBOT_L4_CMDS="${CMDS:-}" \
    ${PLAN_NODES:+-e AIPBOT_PLAN_NODES=$PLAN_NODES} ${DEBUG_CMD:+-e AIPBOT_L4_DEBUG=$DEBUG_CMD} ${DEBUG_PLANS:+-e AIPBOT_L4_DEBUG_PLANS=1} ${STRICT:+-e AIPBOT_L4_STRICT=$STRICT} -e AIPBOT_L4_REPORT=/t/skills_l4.txt \
    -v "$root/rust":/w/rust:ro -v "$root/tools/sim":/w/tools/sim:ro -v "$t":/t -v "$C":/corpus:ro -w /w/rust/aipbot rust:1-bookworm \
    cargo test --offline -q --release --test skills_l4 -- --nocapture || rc=$?
[ -f "$t/skills_l4.txt" ] && cp "$t/skills_l4.txt" "$out" && echo "report: $out"
exit $rc

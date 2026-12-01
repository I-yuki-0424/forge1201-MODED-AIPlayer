#!/usr/bin/env bash
# L4 of the work bot (rust/aipbot/src/work/bot/l4.rs, tests/work_bot_l4.rs; docs/proposed/bot-rust/work-bot.md) on the FORMAT 5+ corpus: every recorded
# work move (pillar, bridge, descend, takeMany ...) runs as the Rust move on a fork of the recorded bot. Release build in the rust container, the
# repository read-only, the corpus read-only at /corpus. RUNS=a,b limits the runs, CMDS=pillar,bridge the moves (JS function names), STRICT=1 fails on
# any divergence. The report is kept in $OUT (default /mnt/data/forgeaip-play/tmp/work_bot_l4-<time>.txt). Target dir as scripts/bot/test.sh.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
mkdir -p /mnt/data/forgeaip-play/tmp
if [ "${KEEP_TARGET:-0}" = 1 ]; then t=/mnt/data/forgeaip-play/tmp/aipbot-target-$(echo "$root" | md5sum | cut -c1-8); mkdir -p "$t"; else t=$(mktemp -d /mnt/data/forgeaip-play/tmp/aipbot-XXXXXX); trap 'rm -rf "$t"' EXIT; fi
C=${CORPUS:-/mnt/data/forgeaip-play/corpus}
out=${OUT:-/mnt/data/forgeaip-play/tmp/work_bot_l4-$(date +%m%d-%H%M%S).txt}
rc=0
docker run --rm --network none -e CARGO_TARGET_DIR=/t -e AIPBOT_CORPUS=/corpus -e AIPBOT_L4_RUNS="${RUNS:-}" -e AIPBOT_L4_CMDS="${CMDS:-}" ${STRICT:+-e AIPBOT_L4_STRICT=$STRICT} \
    -e AIPBOT_L4_REPORT=/t/work_bot_l4.txt -v "$root":/w:ro -v "$t":/t -v "$C":/corpus:ro -w /w/rust/aipbot rust:1-bookworm \
    cargo test --offline -q --release --test work_bot_l4 -- --nocapture || rc=$?
[ -f "$t/work_bot_l4.txt" ] && cp "$t/work_bot_l4.txt" "$out" && echo "report: $out"
exit $rc

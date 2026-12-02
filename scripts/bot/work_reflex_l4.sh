#!/usr/bin/env bash
# L4 of the reflex watcher (rust/aipbot/src/work/bot/watch.rs, l4_reflex.rs, tests/work_reflex_l4.rs; docs/proposed/bot-rust/work-bot.md section 8) on the FORMAT 5+ corpus:
# connection file replayed with the reflexes' inputs produced by the Rust watcher (fire ticks, kinds, packets, state; FORMAT 7: timers and onEvent records).
# Release build in the rust container, the repository and the corpus read-only. RUNS=a,b limits the runs, STRICT=1 fails on any difference.
# The report is kept in $OUT (default /mnt/data/forgeaip-play/tmp/work_reflex_l4-<time>.txt). Target dir as scripts/bot/test.sh.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
mkdir -p /mnt/data/forgeaip-play/tmp
if [ "${KEEP_TARGET:-0}" = 1 ]; then t=/mnt/data/forgeaip-play/tmp/aipbot-target-$(echo "$root" | md5sum | cut -c1-8); mkdir -p "$t"; else t=$(mktemp -d /mnt/data/forgeaip-play/tmp/aipbot-XXXXXX); trap 'rm -rf "$t"' EXIT; fi
C=${CORPUS:-/mnt/data/forgeaip-play/corpus}
out=${OUT:-/mnt/data/forgeaip-play/tmp/work_reflex_l4-$(date +%m%d-%H%M%S).txt}
rc=0
docker run --rm --network none -e CARGO_TARGET_DIR=/t -e AIPBOT_CORPUS=/corpus -e AIPBOT_L4_RUNS="${RUNS:-}" ${STRICT:+-e AIPBOT_L4_STRICT=$STRICT} \
    -e AIPBOT_L4_REPORT=/t/work_reflex_l4.txt -v "$root":/w:ro -v "$t":/t -v "$C":/corpus:ro -w /w/rust/aipbot rust:1-bookworm \
    cargo test --offline -q --release --test work_reflex_l4 -- --nocapture || rc=$?
[ -f "$t/work_reflex_l4.txt" ] && cp "$t/work_reflex_l4.txt" "$out" && echo "report: $out"
exit $rc

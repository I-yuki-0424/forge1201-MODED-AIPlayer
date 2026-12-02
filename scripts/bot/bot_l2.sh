#!/usr/bin/env bash
# L2 and L4 of the assembled bot (rust/aipbot/src/host/bot.rs, rust/aipbot/src/rec/follow.rs) on the recorded corpus (docs/proposed/bot-rust/bot.md):
# tests/bot_l2.rs (TEST=bot_l4: tests/bot_l4.rs) in the rust container, release build, the corpus read-only at /corpus. RUNS=a,b limits the runs
# (substring of the run directory); the report is printed and kept in $OUT (default /mnt/data/forgeaip-play/tmp/<test>-<time>.txt). DEBUG=1 prints
# the craft machine's polls. Target dir as scripts/bot/test.sh (KEEP_TARGET=1 keeps it).
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
mkdir -p /mnt/data/forgeaip-play/tmp
if [ "${KEEP_TARGET:-0}" = 1 ]; then t=/mnt/data/forgeaip-play/tmp/aipbot-target-$(echo "$root" | md5sum | cut -c1-8); mkdir -p "$t"; else t=$(mktemp -d /mnt/data/forgeaip-play/tmp/aipbot-XXXXXX); trap 'rm -rf "$t"' EXIT; fi
C=${CORPUS:-/mnt/data/forgeaip-play/corpus}
T=${TEST:-bot_l2}
case "$T" in bot_l2|bot_l4) ;; *) echo "TEST must be bot_l2 or bot_l4" >&2; exit 2;; esac
out=${OUT:-/mnt/data/forgeaip-play/tmp/$T-$(date +%m%d-%H%M%S).txt}
rc=0
docker run --rm --network none -e CARGO_TARGET_DIR=/t -e AIPBOT_CORPUS=/corpus -e AIPBOT_L2_RUNS="${RUNS:-}" -e AIPBOT_L4_RUNS="${RUNS:-}" ${DEBUG:+-e AIPBOT_L2_DEBUG=1} \
    -e AIPBOT_L2_REPORT=/t/$T.txt -e AIPBOT_L4_REPORT=/t/$T.txt -v "$root/rust":/w/rust:ro -v "$root/tools/sim":/w/tools/sim:ro -v "$t":/t -v "$C":/corpus:ro -w /w/rust/aipbot rust:1-bookworm \
    cargo test --offline -q --release --test "$T" -- --nocapture || rc=$?
[ -f "$t/$T.txt" ] && cp "$t/$T.txt" "$out" && echo "report: $out"
exit $rc

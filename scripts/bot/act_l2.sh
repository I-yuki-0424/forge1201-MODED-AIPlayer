#!/usr/bin/env bash
# L2 parity of the body (rust/aipbot/src/act) on the recorded corpus (docs/proposed/bot-rust/act.md): tests/act_l2.rs in the rust container, release
# build, the corpus read-only at /corpus. RUNS=a,b limits the runs (substring of the run directory); the per-file report is printed and kept in
# $OUT (default /mnt/data/forgeaip-play/tmp/act-l2-<time>.txt). Target dir as scripts/bot/test.sh (KEEP_TARGET=1 keeps it).
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
mkdir -p /mnt/data/forgeaip-play/tmp
if [ "${KEEP_TARGET:-0}" = 1 ]; then t=/mnt/data/forgeaip-play/tmp/aipbot-target-$(echo "$root" | md5sum | cut -c1-8); mkdir -p "$t"; else t=$(mktemp -d /mnt/data/forgeaip-play/tmp/aipbot-XXXXXX); trap 'rm -rf "$t"' EXIT; fi
C=${CORPUS:-/mnt/data/forgeaip-play/corpus}
out=${OUT:-/mnt/data/forgeaip-play/tmp/act-l2-$(date +%m%d-%H%M%S).txt}
rc=0
docker run --rm --network none -e CARGO_TARGET_DIR=/t -e AIPBOT_CORPUS=/corpus -e AIPBOT_L2_RUNS="${RUNS:-}" -e AIPBOT_L2_REPORT=/t/act-l2.txt \
    -v "$root/rust":/w/rust:ro -v "$root/tools/sim":/w/tools/sim:ro -v "$t":/t -v "$C":/corpus:ro -w /w/rust/aipbot rust:1-bookworm \
    cargo test --offline -q --release --test act_l2 -- --nocapture || rc=$?
[ -f "$t/act-l2.txt" ] && cp "$t/act-l2.txt" "$out" && echo "report: $out"
exit $rc

#!/usr/bin/env bash
# L4 of the pit's units (rust/aipbot/tests/pit_l4.rs, docs/proposed/bot-rust/pit-jobs.md section 5) on a corpus of FORMAT 8 recordings, with the repository mounted
# read-only so the pit's expert reads the shipped models/experts/pit.json. CORPUS (default /mnt/data/forgeaip-play/corpus) at /corpus; AIPBOT_L4_RUNS / AIPBOT_L4_STRICT
# passed on; the report also to /mnt/data/forgeaip-play/t26/out/pit_l4-<time>.txt. Target dir as scripts/bot/test.sh (KEEP_TARGET=1 keeps it). Args: other cargo test arguments.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
mkdir -p /mnt/data/forgeaip-play/tmp /mnt/data/forgeaip-play/t26/out
if [ "${KEEP_TARGET:-0}" = 1 ]; then t=/mnt/data/forgeaip-play/tmp/aipbot-target-$(echo "$root" | md5sum | cut -c1-8); mkdir -p "$t"; else t=$(mktemp -d /mnt/data/forgeaip-play/tmp/aipbot-XXXXXX); trap 'rm -rf "$t"' EXIT; fi
C=${CORPUS:-/mnt/data/forgeaip-play/corpus}; rep=pit_l4-$(date +%m%d-%H%M%S).txt
docker run --rm --network none -e CARGO_TARGET_DIR=/t -e AIPBOT_CORPUS=/corpus -e "AIPBOT_L4_RUNS=${AIPBOT_L4_RUNS:-}" -e "AIPBOT_L4_STRICT=${AIPBOT_L4_STRICT:-}" \
  -e "AIPBOT_L4_REPORT=/out/$rep" -v "$root":/w:ro -v "$t":/t -v "$C":/corpus:ro -v /mnt/data/forgeaip-play/t26/out:/out -w /w/rust/aipbot rust:1-bookworm \
  cargo test --offline -q --release --test pit_l4 "$@" -- --nocapture
echo "report: /mnt/data/forgeaip-play/t26/out/$rep"

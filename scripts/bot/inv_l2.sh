#!/usr/bin/env bash
# L2 of client::inv on the corpus (docs/proposed/bot-rust/inv.md): replays every FORMAT 2 connection file through the Rust inventory and prints
# per-file counts and the first mismatch with its context. INV_L2_RUNS=tags,container_b limits the runs (substring of the run directory).
# Same container and mounts as scripts/bot/test.sh (KEEP_TARGET=1 keeps the build dir); the corpus at /corpus read-only.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
mkdir -p /mnt/data/forgeaip-play/tmp
if [ "${KEEP_TARGET:-0}" = 1 ]; then t=/mnt/data/forgeaip-play/tmp/aipbot-target-$(echo "$root" | md5sum | cut -c1-8); mkdir -p "$t"; else t=$(mktemp -d /mnt/data/forgeaip-play/tmp/aipbot-XXXXXX); trap 'rm -rf "$t"' EXIT; fi
C=${CORPUS:-/mnt/data/forgeaip-play/corpus}
docker run --rm --network none --name "aipbot-inv-l2-$$" -e CARGO_TARGET_DIR=/t -e AIPBOT_CORPUS=/corpus -e INV_L2_RUNS="${INV_L2_RUNS:-}" \
    -v "$root/rust":/w/rust:ro -v "$root/tools/sim":/w/tools/sim:ro -v "$t":/t -v "$C":/corpus:ro -w /w/rust/aipbot rust:1-bookworm \
    cargo test --offline -q --release --test inv_l2 -- --nocapture "$@"

#!/usr/bin/env bash
# L4 of nav (rust/aipbot/src/nav/l4.rs, tests/nav_l4.rs; docs/proposed/bot-rust/nav-experts.md) on the FORMAT 5 corpus: every recorded top-level walker
# command runs as the Rust walker on a fork of the recorded bot; plus the recorded expert decisions on their inputs. SLICES=whole runs every slice of a plan on
# the world of its start even where the file records the slice boundaries (FORMAT 6 `turn`: the negative control). Release build in the rust
# container, the repository read-only (the models), the corpus read-only at /corpus. RUNS=a,b limits the runs, STRICT=1 fails on any divergence.
# The report is kept in $OUT (default /mnt/data/forgeaip-play/tmp/nav_l4-<time>.txt). Target dir as scripts/bot/test.sh (KEEP_TARGET=1 keeps it).
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
mkdir -p /mnt/data/forgeaip-play/tmp
if [ "${KEEP_TARGET:-0}" = 1 ]; then t=/mnt/data/forgeaip-play/tmp/aipbot-target-$(echo "$root" | md5sum | cut -c1-8); mkdir -p "$t"; else t=$(mktemp -d /mnt/data/forgeaip-play/tmp/aipbot-XXXXXX); trap 'rm -rf "$t"' EXIT; fi
C=${CORPUS:-/mnt/data/forgeaip-play/corpus}
out=${OUT:-/mnt/data/forgeaip-play/tmp/nav_l4-$(date +%m%d-%H%M%S).txt}
rc=0
docker run --rm --network none -e CARGO_TARGET_DIR=/t -e AIPBOT_CORPUS=/corpus -e AIPBOT_L4_RUNS="${RUNS:-}" ${STRICT:+-e AIPBOT_L4_STRICT=$STRICT} ${SLICES:+-e AIPBOT_NAV_SLICES=$SLICES} \
    -e AIPBOT_L4_REPORT=/t/nav_l4.txt -v "$root":/w:ro -v "$t":/t -v "$C":/corpus:ro -w /w/rust/aipbot rust:1-bookworm \
    cargo test --offline -q --release --test nav_l4 -- --nocapture || rc=$?
[ -f "$t/nav_l4.txt" ] && cp "$t/nav_l4.txt" "$out" && echo "report: $out"
exit $rc

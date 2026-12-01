#!/usr/bin/env bash
# L3 of rust/aipbot/src/{nav,experts} (docs/proposed/bot-rust/nav-experts.md) with the repository mounted read-only, so that the tests read the
# shipped models (models/experts/*.json) and the golden files: tests/experts_l3.rs and tests/nav_l3.rs (args: other cargo test arguments).
# fmt and clippy are scripts/bot/test.sh's; this runs only the tests. Target dir as scripts/bot/test.sh (KEEP_TARGET=1 keeps it).
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
mkdir -p /mnt/data/forgeaip-play/tmp
if [ "${KEEP_TARGET:-0}" = 1 ]; then t=/mnt/data/forgeaip-play/tmp/aipbot-target-$(echo "$root" | md5sum | cut -c1-8); mkdir -p "$t"; else t=$(mktemp -d /mnt/data/forgeaip-play/tmp/aipbot-XXXXXX); trap 'rm -rf "$t"' EXIT; fi
docker run --rm --network none -e CARGO_TARGET_DIR=/t -v "$root":/w:ro -v "$t":/t -w /w/rust/aipbot rust:1-bookworm \
    cargo test --offline -q --test experts_l3 --test nav_l3 "$@"

#!/usr/bin/env bash
# Build the bot's Rust core (rust/aipcore) to wasm32 and install it as src/core/aipcore.wasm with its source stamp (docs/proposed/CORE-RUST-v1.md).
# The host's cargo with the wasm32-unknown-unknown target (rust-lld: no C linker needed). The target dir is temporary and deleted after the build
# (the SSD: owner 2026-12-01); KEEP_TARGET=1 keeps it in rust/aipcore/target for repeated builds.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
crate="$root/rust/aipcore"
if [ "${KEEP_TARGET:-0}" = 1 ]; then tdir="$crate/target"; else tdir=$(mktemp -d "${TMPDIR:-/tmp}/aipcore-XXXXXX"); trap 'rm -rf "$tdir"' EXIT; fi
CARGO_TARGET_DIR="$tdir" cargo build --manifest-path "$crate/Cargo.toml" --release --target wasm32-unknown-unknown --quiet
install -m 644 "$tdir/wasm32-unknown-unknown/release/aipcore.wasm" "$root/src/core/aipcore.wasm"
"$root/scripts/core/stamp.sh" > "$root/src/core/aipcore.stamp"
echo "src/core/aipcore.wasm $(stat -c %s "$root/src/core/aipcore.wasm") bytes, stamp $(cat "$root/src/core/aipcore.stamp")"

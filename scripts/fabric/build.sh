#!/usr/bin/env bash
# scripts/fabric/build.sh   build rust/aipserver (std only, offline, rust container) -> rust/aipserver/bin/aipserver (gitignored).
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
t=$(mktemp -d /mnt/data/forgeaip-play/tmp/aipserver-XXXXXX); trap 'rm -rf "$t"' EXIT
docker run --rm --network none -e CARGO_TARGET_DIR=/t -v "$root/rust/aipserver":/w:ro -v "$t":/t -w /w rust:1-bookworm cargo build --release --offline -q
mkdir -p "$root/rust/aipserver/bin" && install -m 755 "$t/release/aipserver" "$root/rust/aipserver/bin/aipserver"
echo "$root/rust/aipserver/bin/aipserver"

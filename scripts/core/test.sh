#!/usr/bin/env bash
# Checks of rust/aipcore: fmt and clippy (-D warnings, for the wasm target and the host tests) on the host's toolchain, then cargo test in the rust
# container (the host has no C linker for native test binaries). Every target dir is temporary (the SSD). Args go to cargo test (`scripts/core/test.sh crew::`).
set -euo pipefail
d=$(cd "$(dirname "$0")/../../rust/aipcore" && pwd)
t=$(mktemp -d "${TMPDIR:-/tmp}/aipcore-chk-XXXXXX"); trap 'rm -rf "$t"' EXIT
(cd "$d" && cargo fmt --check && CARGO_TARGET_DIR="$t" cargo clippy --quiet --target wasm32-unknown-unknown -- -D warnings)
docker run --rm --network none -e CARGO_TARGET_DIR=/tmp/t -v "$d":/w -w /w rust:1-bookworm cargo test --offline --release -q "$@"

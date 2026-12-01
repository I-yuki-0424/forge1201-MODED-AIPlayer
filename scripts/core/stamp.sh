#!/usr/bin/env bash
# The source stamp of rust/aipcore: sha256 over every Cargo.toml and *.rs file (paths from the repo root, byte order), each as "path\n" + its bytes.
# tests/test_core_wasm_pure.js computes the same and fails when src/core/aipcore.wasm was not rebuilt after a source change.
set -euo pipefail
cd "$(dirname "$0")/../.."
find rust/aipcore -path rust/aipcore/target -prune -o -type f \( -name '*.rs' -o -name Cargo.toml \) -print | LC_ALL=C sort | while read -r f; do printf '%s\n' "$f"; cat "$f"; done | sha256sum | cut -c1-64

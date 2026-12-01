#!/usr/bin/env bash
# Regenerates the codec parity fixtures (scripts/bot/codec_fixtures.js, Node in docker) -> rust/aipbot/tests/fixtures/codec-767.jsonl.gz
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
nm=${NODE_MODULES:-$root/node_modules}
[ -d "$nm/minecraft-data" ] || nm=$(git -C "$root" worktree list --porcelain | awk 'NR==1{print $2}')/node_modules
mkdir -p "$root/rust/aipbot/tests/fixtures"
docker run --rm --network none -v "$root":/w -v "$nm":/w/node_modules:ro -w /w node:20-slim \
  node scripts/bot/codec_fixtures.js 1.21.1 rust/aipbot/tests/fixtures/codec-767.jsonl.gz "${SEED:-1}" "${PER:-8}"

#!/usr/bin/env bash
# Regenerates rust/aipbot/src/proto/v767/gen.rs from minecraft-data's 1.21.1 protocol.json (scripts/bot/gen_proto.js, Node in docker), then rustfmt.
# node_modules: NODE_MODULES (default: this checkout's, else the main checkout's).
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
nm=${NODE_MODULES:-$root/node_modules}
[ -d "$nm/minecraft-data" ] || nm=$(git -C "$root" worktree list --porcelain | awk 'NR==1{print $2}')/node_modules
docker run --rm --network none -v "$root":/w -v "$nm":/w/node_modules:ro -w /w node:20-slim \
  node scripts/bot/gen_proto.js node_modules/minecraft-data/minecraft-data/data/pc/1.21.1/protocol.json rust/aipbot/src/proto/v767/gen.rs 767 1.21.1
rustfmt --edition 2021 "$root/rust/aipbot/src/proto/v767/gen.rs"

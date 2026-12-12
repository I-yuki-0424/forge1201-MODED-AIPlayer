#!/usr/bin/env bash
# scripts/bot/stamp.sh   the source stamp of the bot host binary rust/aipbot/bin/aipbot: sha256 over every file the release build reads (the Cargo files and src/ of
# rust/aipbot and rust/aipcore, tools/sim's Cargo files, src/ and data/: the simulator is linked in), paths from the repo root in byte order, each as "path\n" + its bytes.
# scripts/bot/build.sh writes it next to the binary (aipbot.stamp); scripts/bot/ensure.sh rebuilds when the two differ (as scripts/core/stamp.sh for src/core's wasm).
set -euo pipefail
cd "$(dirname "$0")/../.."
find rust/aipbot/Cargo.toml rust/aipbot/Cargo.lock rust/aipbot/src rust/aipcore/Cargo.toml rust/aipcore/Cargo.lock rust/aipcore/src \
     tools/sim/Cargo.toml tools/sim/Cargo.lock tools/sim/src tools/sim/data rust/aipbot/data -type f -print | LC_ALL=C sort | while read -r f; do printf '%s\n' "$f"; cat "$f"; done | sha256sum | cut -c1-64

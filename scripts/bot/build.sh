#!/usr/bin/env bash
# Build the bot host (rust/aipbot) in the rust container (std only, offline) -> rust/aipbot/bin/aipbot (bookworm; runs in the node image and on the host).
# The target dir is temporary on /mnt/data and deleted (KEEP_TARGET=1 keeps /mnt/data/forgeaip-play/tmp/aipbot-target). Writes the sources' stamp (scripts/bot/stamp.sh,
# taken before the build) to rust/aipbot/bin/aipbot.stamp: scripts/bot/ensure.sh rebuilds only when it differs.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
mkdir -p /mnt/data/forgeaip-play/tmp "$root/rust/aipbot/bin"
if [ "${KEEP_TARGET:-0}" = 1 ]; then t=/mnt/data/forgeaip-play/tmp/aipbot-target-$(echo "$root" | md5sum | cut -c1-8); mkdir -p "$t"; else t=$(mktemp -d /mnt/data/forgeaip-play/tmp/aipbot-XXXXXX); trap 'rm -rf "$t"' EXIT; fi
stamp=$("$root/scripts/bot/stamp.sh")
docker run --rm --network none -e CARGO_TARGET_DIR=/t -v "$root/rust":/w/rust:ro -v "$root/tools/sim":/w/tools/sim:ro -v "$t":/t -w /w/rust/aipbot rust:1-bookworm cargo build --release --offline -q
install -m 755 "$t/release/aipbot" "$root/rust/aipbot/bin/aipbot"
echo "$stamp" > "$root/rust/aipbot/bin/aipbot.stamp"

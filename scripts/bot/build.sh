#!/usr/bin/env bash
# Build the bot host (rust/aipbot) in the rust container (std only, offline) -> rust/aipbot/bin/aipbot (bookworm; runs in the node image and on the host);
# AIP_NATIVE=1 (scripts/env.sh) builds with this host's cargo instead. The target dir is temporary in $AIP_DATA/tmp and deleted (KEEP_TARGET=1 keeps $AIP_DATA/tmp/aipbot-target-*). Writes the sources' stamp (scripts/bot/stamp.sh,
# taken before the build) to rust/aipbot/bin/aipbot.stamp: scripts/bot/ensure.sh rebuilds only when it differs.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
. "$root/scripts/env.sh"
mkdir -p "$AIP_DATA/tmp" "$root/rust/aipbot/bin"
if [ "${KEEP_TARGET:-0}" = 1 ]; then t=$AIP_DATA/tmp/aipbot-target-$(echo "$root" | md5sum | cut -c1-8); mkdir -p "$t"; else t=$(mktemp -d "$AIP_DATA/tmp/aipbot-XXXXXX"); trap 'rm -rf "$t"' EXIT; fi
stamp=$("$root/scripts/bot/stamp.sh")
if [ "$AIP_NATIVE" = 1 ]; then (cd "$root/rust/aipbot" && CARGO_TARGET_DIR=$t cargo build --release --offline -q)
else docker run --rm --network none -e CARGO_TARGET_DIR=/t -v "$root/rust":/w/rust:ro -v "$root/tools/sim":/w/tools/sim:ro -v "$t":/t -w /w/rust/aipbot rust:1-bookworm cargo build --release --offline -q; fi
install -m 755 "$t/release/aipbot" "$root/rust/aipbot/bin/aipbot"
echo "$stamp" > "$root/rust/aipbot/bin/aipbot.stamp"

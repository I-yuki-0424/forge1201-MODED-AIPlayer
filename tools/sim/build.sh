#!/usr/bin/env bash
# Build the simulator (std only, offline): tools/sim/target/bookworm/release/forgeaip-sim, in the rust container, or with this host's cargo when
# AIP_NATIVE=1 (scripts/env.sh: the default where docker is missing)
set -euo pipefail
d=$(cd "$(dirname "$0")" && pwd)
. "$d/../../scripts/env.sh"
if [ "$AIP_NATIVE" = 1 ]; then cd "$d" && CARGO_TARGET_DIR=$d/target/bookworm exec cargo build --release --offline --quiet "$@"; fi
docker run --rm --network none -e CARGO_TARGET_DIR=/w/target/bookworm -v "$d":/w -w /w rust:1-bookworm cargo build --release --offline --quiet "$@"

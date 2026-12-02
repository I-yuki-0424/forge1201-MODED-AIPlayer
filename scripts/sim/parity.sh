#!/usr/bin/env bash
# scripts/sim/parity.sh RUN [SIM_SPEED=20]   parity of the Rust server with the real one on a recorded run (TASK-20261130-085, docs/proposed/SIM-SERVER-v1.md section 3):
# every command of /mnt/data/forgeaip-play/t26/out/simrec/RUN re-played by the real bot code on the packet front end from its recorded state (scripts/sim/play.js,
# teacher forcing), recorded again, then `forgeaip-sim compare` pairs the two runs command by command (pairs whose surroundings differed at the start are left out).
# Output: simrec/RUN-sim (the re-play) and simrec/RUN-sim.parity.txt.
set -euo pipefail
RUN=${1:?recorded run under simrec/}; [[ $RUN =~ ^[A-Za-z0-9._-]{1,80}$ ]] || { echo "bad RUN" >&2; exit 2; }
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd); OUT=/mnt/data/forgeaip-play/t26/out; REC=$OUT/simrec
. "$HERE/scripts/t26/profile.sh"
rm -rf "$REC/$RUN-sim"
docker run --rm --name "sim-parity-$RUN" --network none --cpus 1 --memory 2g -v "$HERE":/app:ro -v "$HERE/node_modules":/app/node_modules:ro -v "$OUT":/out -w /app -e BOT_RUNTIME=js \
  -e "TRACE=/out/simrec/$RUN" -e "SIMREC_DIR=/out/simrec/$RUN-sim" -e CAPTURE=/out/simrec/capture-1.21.1.jsonl -e "SIM_SPEED=${SIM_SPEED:-20}" -e MC_PLATFORM=fabric \
  -e "MC_VERSION=$TW_BOT" -e BOT_REGISTRY=vanilla -e TEMP_BLOCK=pumpkin -e SYNCMATICA=0 -e DISPLAY=0 \
  "$NODE_IMG" node --require ./scripts/sim/record.js --require ./scripts/sim/front.js scripts/sim/play.js > "$REC/$RUN-sim.log" 2>&1 || true
grep -h '^\[play\] done' "$REC/$RUN-sim.log" | tee "$REC/$RUN-sim.parity.txt"
"$HERE/tools/sim/target/bookworm/release/forgeaip-sim" compare "$REC/$RUN" "$REC/$RUN-sim" | tee -a "$REC/$RUN-sim.parity.txt"

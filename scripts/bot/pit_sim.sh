#!/usr/bin/env bash
# scripts/bot/pit_sim.sh LABEL RUNTIME [VAR=value ...]: mine_b (scripts/ci/plan.txt's seed and arguments) on the simulator from THIS checkout with extra environment
# (e.g. AIPBOT_DEBUG_NOTES=1: the host's debug notes, every unit's end; WHERE=1), the container of scripts/bot/work_simci.sh's `one()` (named pitsim-<label>-<runtime>,
# killed by name). Log: /mnt/data/forgeaip-play/t26/out/pitsim-<label>-<runtime>.log. RUNTIME rust needs rust/aipbot/bin/aipbot (scripts/bot/build.sh).
set -uo pipefail
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd); MAIN=/home/coder/projects/forge1201-MODED-AIPlayer
LABEL=${1:?label}; RT=${2:?rust|js}; shift 2
[[ $LABEL =~ ^[a-z0-9-]{1,24}$ && $RT =~ ^(rust|js)$ ]] || { echo "bad LABEL or RUNTIME" >&2; exit 2; }
. "$HERE/scripts/t26/profile.sh"
OUTROOT=/mnt/data/forgeaip-play/t26/out; SPEED=${SIM_SPEED:-20}
l=$(grep -v '^\s*#' "$HERE/scripts/ci/plan.txt" | awk '$1 == "mine_b"' | head -1); read -r _ sc seed cap args <<< "$l"
w=/mnt/data/forgeaip-play/sim/worlds/$seed
[ -f "$w/meta.json" ] || { echo "no simulated world $seed" >&2; exit 1; }
spawn=$(python3 -c 'import json,sys; print(",".join(str(v) for v in json.load(open(sys.argv[1]))["spawn"]))' "$w/meta.json")
rad=$(python3 -c 'import json,sys; print(int(json.load(open(sys.argv[1])).get("r", 16)))' "$w/meta.json")
env=(-e MC_PLATFORM=fabric -e "MC_VERSION=$TW_BOT" -e BOT_REGISTRY=vanilla -e TEMP_BLOCK=pumpkin -e T26_WORLD=0 -e "TW_PROFILE=$TW_PROFILE" -e RCON_PASSWORD=sim
     -e REGIONS=/world/region -e "SIM_SPAWN=$spawn" -e "SIM_SEED=$seed" -e "SIM_SPEED=$SPEED" -e "SIM_R=$rad"
     -e CAPTURE=/out/simrec/capture-1.21.1.jsonl -e "RUN=pitsim-$LABEL-$RT" -e REPLAY=0)
if [ "$RT" = rust ]; then env+=(-e AIPBOT_BIN=/app/rust/aipbot/bin/aipbot -e RCON_PORT=25575 -e BOT_RUNTIME=rust); cmd=(bash scripts/bot/sim_run.sh "scripts/t26/$sc")
else [ -x "$HERE/tools/sim/target/bookworm/release/forgeaip-sim" ] || "$HERE/tools/sim/build.sh" || exit 1
  env+=(-e SIM_BIN=/app/tools/sim/target/bookworm/release/forgeaip-sim -e BOT_RUNTIME=js); cmd=(node --require ./scripts/sim/front.js "scripts/t26/$sc"); fi
for a in $args "$@"; do env+=(-e "$a"); done
cn="pitsim-$LABEL-$RT"; log=$OUTROOT/pitsim-$LABEL-$RT.log
timeout --kill-after=30 "$((cap * 60))" docker run --rm --name "$cn" --network none --cpus 1 --memory 2g \
  -v "$HERE":/app:ro -v "$MAIN/node_modules":/app/node_modules:ro -v "$w":/world:ro -v "$OUTROOT":/out -w /app "${env[@]}" \
  "$NODE_IMG" "${cmd[@]}" > "$log" 2>&1; rc=$?
docker kill "$cn" >/dev/null 2>&1
echo "pitsim $LABEL $RT exit $rc: $(grep -hE 'trials passed|PASS|FAIL' "$log" | tail -1 | cut -c1-200)"

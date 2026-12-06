#!/usr/bin/env bash
# scripts/bot/builder_sim.sh RUNTIME LABEL [TEST=place_c] [NAME=value ...]: one station-builder test of scripts/ci/plan.txt (place_c: seed 8905895637385764084,
# BOTS=3 LIMIT_MIN=15) on the simulator from THIS checkout, as scripts/sim/ci.sh runs it, with BOT_RUNTIME=js (the JS bots on scripts/sim/front.js) or rust (the
# Rust host, `aipbot sim serve` through scripts/bot/sim_run.sh, with the loopback game port for place_c's own sharing bot: SIM_GAME_PORT and `sim` -> 127.0.0.1
# inside the container). Builds nothing: tools/sim/build.sh and scripts/bot/build.sh first. The container is named builder-sim-<label> and killed by that name;
# the log goes to /mnt/data/forgeaip-play/t26/out/builder-ab/<label>.log. NAME=value pairs are passed to the test (BUILD_TRACE=1 ...). NODE_MODULES: a checkout's
# node_modules (a worktree has none of its own).
set -uo pipefail
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
# node_modules: NODE_MODULES, else this checkout's, else the main checkout's (a worktree has none of its own, or an empty one)
NM=${NODE_MODULES:-$HERE/node_modules}
[ -n "${NODE_MODULES:-}" ] || [ -d "$NM/mineflayer" ] || NM=$(git -C "$HERE" worktree list --porcelain | awk 'NR==1{print $2}')/node_modules
[ -d "$NM/mineflayer" ] || { echo "no usable node_modules at $NM (npm ci in the main checkout, or NODE_MODULES=)" >&2; exit 2; }
RT=${1:?js|rust}; LABEL=${2:?label}; shift 2
TEST=place_c; [[ ${1:-} == TEST=* ]] && { TEST=${1#TEST=}; shift; }
[[ $RT =~ ^(js|rust)$ && $LABEL =~ ^[a-z0-9-]{1,40}$ && $TEST =~ ^[a-z_]{1,20}$ ]] || { echo "bad RUNTIME, LABEL or TEST" >&2; exit 2; }
. "$HERE/scripts/t26/profile.sh"
read -r _ script seed cap args < <(grep -E "^$TEST\s" "$HERE/scripts/ci/plan.txt")
[ -n "${seed:-}" ] || { echo "no $TEST in scripts/ci/plan.txt" >&2; exit 2; }
W=${SIM_WORLDS:-/mnt/data/forgeaip-play/sim/worlds}/$seed; OUT=/mnt/data/forgeaip-play/t26/out/builder-ab; mkdir -p "$OUT"
[ -f "$W/meta.json" ] || { echo "no cached world for $seed (scripts/sim/regions.sh)" >&2; exit 2; }
spawn=$(python3 -c 'import json,sys; print(",".join(str(v) for v in json.load(open(sys.argv[1]))["spawn"]))' "$W/meta.json")
rad=$(python3 -c 'import json,sys; print(int(json.load(open(sys.argv[1])).get("r", 16)))' "$W/meta.json")
SPEED=${SIM_SPEED:-20}
env=(-e MC_PLATFORM=fabric -e "MC_VERSION=$TW_BOT" -e BOT_REGISTRY=vanilla -e TEMP_BLOCK=pumpkin -e T26_WORLD=0 -e "TW_PROFILE=$TW_PROFILE" -e RCON_PASSWORD=sim
     -e REGIONS=/world/region -e "SIM_SPAWN=$spawn" -e "SIM_SEED=$seed" -e "SIM_SPEED=$SPEED" -e "SIM_R=$rad"
     -e CAPTURE=/out/simrec/capture-1.21.1.jsonl -e "RUN=builder-$LABEL" -e REPLAY=0)
extra=()
if [ "$RT" = rust ]; then
  env+=(-e AIPBOT_BIN=/app/rust/aipbot/bin/aipbot -e RCON_PORT=25575 -e "SIM_PACE=${SIM_PACE:-follow}" -e SIM_GAME_PORT=127.0.0.1:25565 -e BOT_RUNTIME=rust)
  extra=(--add-host sim:127.0.0.1)
  cmd=(bash scripts/bot/sim_run.sh "scripts/t26/$script")
else
  env+=(-e SIM_BIN=/app/tools/sim/target/bookworm/release/forgeaip-sim -e BOT_RUNTIME=js)
  cmd=(node --require ./scripts/sim/front.js "scripts/t26/$script")
fi
# shellcheck disable=SC2086
for a in $args "$@"; do env+=(-e "$a"); done
name=builder-sim-$LABEL
t0=$(date +%s)
timeout --kill-after=30 "$(( cap * 60 + 300 ))" docker run --rm --name "$name" --network none --cpus 1 --memory 2g "${extra[@]}" \
  -v "$HERE":/app:ro -v "$NM":/app/node_modules:ro -v "$W":/world:ro -v /mnt/data/forgeaip-play/t26/out:/out -w /app "${env[@]}" \
  "$NODE_IMG" "${cmd[@]}" > "$OUT/$LABEL.log" 2>&1; rc=$?
docker kill "$name" >/dev/null 2>&1
echo "$LABEL $RT $TEST seed $seed: exit $rc, $(( $(date +%s) - t0 )) s: $(grep -h "trials passed" "$OUT/$LABEL.log" | tail -1 | cut -c1-160)"
exit $rc

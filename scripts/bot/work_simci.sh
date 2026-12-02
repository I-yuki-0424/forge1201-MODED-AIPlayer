#!/usr/bin/env bash
# scripts/bot/work_simci.sh LABEL RUNTIME [TESTS...]: the plan tests of scripts/ci/plan.txt on the simulator from THIS checkout (a worktree, read-only; scripts/sim/ci.sh
# runs a clone of origin, a branch that is not pushed cannot be tested there), each in its own container (wsimci-<label>-<test>, killed by name), JOBS at a time.
# RUNTIME rust: scripts/bot/sim_run.sh with the Rust host (rust/aipbot/bin/aipbot of this checkout: scripts/bot/build.sh first); js: the JS bot on scripts/sim/front.js.
# The same containers, environment and grading as ci.sh's `one()`. Logs and the summary in /mnt/data/forgeaip-play/t26/out/wsimci-<label>-<runtime>/.
set -uo pipefail
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd); MAIN=/home/coder/projects/forge1201-MODED-AIPlayer
LABEL=${1:?label}; RT=${2:?rust|js}; shift 2
[[ $LABEL =~ ^[a-z0-9-]{1,24}$ && $RT =~ ^(rust|js)$ ]] || { echo "bad LABEL or RUNTIME" >&2; exit 2; }
OUTROOT=/mnt/data/forgeaip-play/t26/out; WORLDS=/mnt/data/forgeaip-play/sim/worlds; JOBS=${JOBS:-3}; SPEED=${SIM_SPEED:-20}
OUT=$OUTROOT/wsimci-$LABEL-$RT; mkdir -p "$OUT"; : > "$OUT/tests.txt"
. "$HERE/scripts/t26/profile.sh"
[ -x "$HERE/tools/sim/target/bookworm/release/forgeaip-sim" ] || "$HERE/tools/sim/build.sh" || exit 1
[ "$RT" = rust ] && { [ -x "$HERE/rust/aipbot/bin/aipbot" ] || { echo "no rust/aipbot/bin/aipbot (scripts/bot/build.sh)" >&2; exit 1; }; }
one() {
  local name=$1 script=$2 seed=$3 cap=$4; shift 4
  local w=$WORLDS/$seed t0; t0=$(date +%s)
  [ -f "$w/meta.json" ] || { echo "noworld $name $seed" >> "$OUT/tests.txt"; return; }
  local spawn rad; spawn=$(python3 -c 'import json,sys; print(",".join(str(v) for v in json.load(open(sys.argv[1]))["spawn"]))' "$w/meta.json")
  rad=$(python3 -c 'import json,sys; print(int(json.load(open(sys.argv[1])).get("r", 16)))' "$w/meta.json")
  local env=(-e MC_PLATFORM=fabric -e "MC_VERSION=$TW_BOT" -e BOT_REGISTRY=vanilla -e TEMP_BLOCK=pumpkin -e T26_WORLD=0 -e "TW_PROFILE=$TW_PROFILE" -e RCON_PASSWORD=sim
             -e REGIONS=/world/region -e "SIM_SPAWN=$spawn" -e "SIM_SEED=$seed" -e "SIM_SPEED=$SPEED" -e "SIM_R=$rad"
             -e CAPTURE=/out/simrec/capture-1.21.1.jsonl -e "RUN=wsimci-$LABEL-$RT" -e REPLAY=0)
  local cmd
  local xh=()
  if [ "$RT" = rust ]; then env+=(-e SIM_BIN_UNUSED=1 -e AIPBOT_BIN=/app/rust/aipbot/bin/aipbot -e RCON_PORT=25575 -e BOT_RUNTIME=rust -e "SIM_PACE=${SIM_PACE:-follow}" -e SIM_GAME_PORT=127.0.0.1:25565); cmd=(bash scripts/bot/sim_run.sh "scripts/t26/$script"); xh=(--add-host sim:127.0.0.1)
  else env+=(-e SIM_BIN=/app/tools/sim/target/bookworm/release/forgeaip-sim -e BOT_RUNTIME=js); cmd=(node --require ./scripts/sim/front.js "scripts/t26/$script"); fi
  local a; for a in "$@"; do env+=(-e "$a"); done
  local cn="wsimci-$LABEL-$RT-$name"
  timeout --kill-after=30 "$((cap * 60))" docker run --rm --name "$cn" --network none --cpus 1 --memory 2g "${xh[@]}" \
    -v "$HERE":/app:ro -v "$MAIN/node_modules":/app/node_modules:ro -v "$w":/world:ro -v "$OUTROOT":/out -w /app "${env[@]}" \
    "$NODE_IMG" "${cmd[@]}" > "$OUT/$name.log" 2>&1; local rc=$?
  docker kill "$cn" >/dev/null 2>&1
  local v; v=$(grep -hE "trials passed|PASS|FAIL|not_ported" "$OUT/$name.log" | tail -1 | cut -c1-160)
  echo "$name exit $rc $(( $(date +%s) - t0 ))s: $v" | tee -a "$OUT/tests.txt"
}
mapfile -t LINES < <(grep -v '^\s*#' "$HERE/scripts/ci/plan.txt" | grep -v '^\s*$')
for l in "${LINES[@]}"; do
  read -r n sc seed cap args <<< "$l"
  [ $# -gt 0 ] && [[ " $* " != *" $n "* ]] && continue
  while [ "$(jobs -rp | wc -l)" -ge "$JOBS" ]; do wait -n; done
  # shellcheck disable=SC2086
  one "$n" "$sc" "$seed" "$cap" $args &
done
wait
echo "summary: $OUT/tests.txt"

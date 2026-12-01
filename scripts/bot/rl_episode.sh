#!/usr/bin/env bash
# scripts/bot/rl_episode.sh SLOT [SEED]   the RL episode check of docs/proposed/bot-rust/rl.md: the same scripted action sequence (scripts/bot/rl_policy.py)
# through the JS control-level env (node src/rl/run_env.js, MC_PLATFORM=fabric) and the Rust one (`aipbot rl env`), one after the other on ONE NEW test
# world SLOT (fixed seed, game speed 1), then the Rust skill-level env (`aipbot rl skills`, 1 bot, short episodes) on the same world. The envs run in
# containers on the world's network (named rl-ep-*-SLOT), the policy on the host; the exchange files go to /mnt/data/forgeaip-play/tmp/rl-ep-SLOT/
# (js, rs, sk; TAG=x appends to the directory; SKIP_SK=1 skips the skill level) with each process's cgroup CPU at the end (cpu.txt). The world is purged afterwards. Compare: scripts/bot/rl_compare.py.
set -uo pipefail
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
. "$HERE/scripts/t26/profile.sh"
SLOT=${1:?slot}; SEED=${2:-20261202}
tw_names "$SLOT"
BIN=$HERE/rust/aipbot/bin/aipbot; [ -x "$BIN" ] || { echo "no $BIN: run scripts/bot/build.sh" >&2; exit 2; }
NM=${NODE_MODULES:-/home/coder/projects/forge1201-MODED-AIPlayer/node_modules}
X=/mnt/data/forgeaip-play/tmp/rl-ep-$SLOT${TAG:-}; rm -rf "$X"; mkdir -p "$X/js" "$X/rs" "$X/sk"
SPEED=1 "$HERE/scripts/t26/up.sh" "$SLOT" --new --seed "$SEED" || exit 1
. "$TW_HOME/.env"
for _ in $(seq 1 150); do [ "$(docker inspect -f '{{.State.Health.Status}}' "$TW_SERVER" 2>/dev/null)" = healthy ] && break; sleep 4; done
echo "world $SLOT seed $SEED: $(docker inspect -f '{{.State.Health.Status}}' "$TW_SERVER")"
GOALS='[{"v":1,"type":"reach","offset":[5,-3],"max_steps":40},{"v":1,"type":"collect","item":"oak_log","count":1,"max_steps":40},{"v":1,"type":"reach","offset":[-6,4],"max_steps":40}]'
ARGS=(--run-id e1 --root /x --spec full --ticks 4 --episodes 3 --seed 7 --goal "$GOALS")
ENVV=(-e MC_HOST=mc -e MC_PORT=25565 -e RCON_HOST=mc -e RCON_PORT=25575 -e RCON_PASSWORD="$RCON_PASSWORD" -e RL_GROUND_Y=120 -e RL_ORIGIN_X=0.5 -e RL_ORIGIN_Z=0.5)
HASH=f085fbadb8ed23177e47c3fa326a975f92b6137fb0c23bbba34ed61d9501be50
run() {  # name dir image cmd...
  local name=$1 dir=$2; shift 2
  python3 "$HERE/scripts/bot/rl_policy.py" "$X/$dir" e1 "$HASH" "${POLICY_ARGS[@]}" > "$X/$dir/policy.log" 2>&1 & local pp=$!
  local t0; t0=$(date +%s.%N)
  docker run --rm --name "rl-ep-$name-$SLOT" --network "$TW_NET" "${ENVV[@]}" -v "$X/$dir":/x "$@" > "$X/$dir/env.log" 2>&1; local rc=$?
  echo "$name: exit $rc, wall $(python3 -c "import sys; print(round(float(sys.argv[2]) - float(sys.argv[1]), 1))" "$t0" "$(date +%s.%N)") s" | tee -a "$X/summary.txt"
  [ "$rc" = 0 ] || kill "$pp" 2>/dev/null; wait "$pp"
}
# warm-up: the world spawn at the arena (a new player logs in there: no teleport ahead of its chunks), its chunks forceloaded and filled once
# (a first fill on fresh terrain can outlast run_env.js's 5 s RCON timeout). Collect goals ask for one log: with two, both can floor into one cell
# on a diagonal heading and the second setblock fails (a JS scenario defect, kept)
docker run --rm --name "rl-ep-warm-$SLOT" --network "$TW_NET" -e RCON_PASSWORD="$RCON_PASSWORD" -v "$HERE":/w:ro -w /w node:20-slim node -e '
const { Rcon } = require("/w/src/rl/rcon"); (async () => { const r = new Rcon({ host: "mc", port: 25575, password: process.env.RCON_PASSWORD, timeoutMs: 60000 }); await r.connect();
for (const c of ["forceload add -32 -32 32 32", "gamerule spawnRadius 0", "setworldspawn 0 121 0", "fill -12 121 -12 12 126 12 air", "fill -12 119 -12 12 119 12 dirt", "fill -12 120 -12 12 120 12 grass_block"]) console.log(c, "->", await r.command(c)); r.close(); })();' | tee -a "$X/summary.txt"
POLICY_ARGS=()
ENVV+=(-e RL_BOT_NAME=RlJs); run js js -v "$HERE":/w:ro -v "$NM":/w/node_modules:ro -w /w -e MC_PLATFORM=fabric -e MC_VERSION=1.21.1 -e CORE_RUST=0 node:20-slim \
  sh -c 'node src/rl/run_env.js "$@"; rc=$?; cat /sys/fs/cgroup/cpu.stat > /x/cpu.txt 2>/dev/null; exit $rc' sh "${ARGS[@]}"
ENVV[-1]=RL_BOT_NAME=RlRs; run rs rs -v "$BIN":/aipbot:ro debian:bookworm-slim \
  sh -c '/aipbot rl env "$@"; rc=$?; cat /sys/fs/cgroup/cpu.stat > /x/cpu.txt 2>/dev/null; exit $rc' sh "${ARGS[@]}"
if [ "${SKIP_SK:-0}" != 1 ]; then
# the skill level: one bot, three sites around spawn, episodes of 0.05 day (1 200 ticks)
printf '{"seed":%s,"sites":[[0,0,70],[600,0,70],[0,600,70],[600,600,70],[-600,0,70],[0,-600,70]]}\n' "$SEED" > "$X/sk/cands.json"
POLICY_ARGS=(--skills --timeout 1200)
python3 "$HERE/scripts/bot/rl_policy.py" "$X/sk" @sk.s0.current "18d6d5c401a4c695c1f6b4229c2dec4da1413917680db86934d170ef5fde87ed" --skills --timeout 1200 > "$X/sk/policy.log" 2>&1 & SKP=$!
docker run --rm --name "rl-ep-sk-$SLOT" --network "$TW_NET" "${ENVV[@]}" -e RL_BOT_PREFIX=RlSk -v "$X/sk":/x -v "$BIN":/aipbot:ro debian:bookworm-slim \
  sh -c 'timeout 900 /aipbot rl skills --root /x --base sk --bots 1 --days 0.05 --min-logs 0 --candidates /x/cands.json --act-timeout 120; rc=$?; cat /sys/fs/cgroup/cpu.stat > /x/cpu.txt; exit $rc' > "$X/sk/env.log" 2>&1
echo "sk: exit $?" | tee -a "$X/summary.txt"
kill "$SKP" 2>/dev/null; wait "$SKP" 2>/dev/null
fi
docker logs "$TW_SERVER" 2>&1 | grep -E "RlJs|RlRs|RlSk|moved too quickly|moved wrongly" | tail -40 > "$X/server.txt"
"$HERE/scripts/t26/down.sh" "$SLOT" --purge >/dev/null 2>&1
echo "done: $X"

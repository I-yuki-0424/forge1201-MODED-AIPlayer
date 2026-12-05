#!/usr/bin/env bash
# scripts/bot/sim_run.sh <script.js> [args...]: one JS test with BOT_RUNTIME=rust on the simulator (docs/proposed/bot-rust/sim.md), inside the test container
# of scripts/sim/ci.sh (no network). Starts the Rust host against the in-process simulated server (`aipbot sim serve`: the world from REGIONS, SIM_SPAWN,
# SIM_SEED, SIM_R, the captured login of CAPTURE, the game clock at SIM_SPEED), with RCON answered by the simulated server on 127.0.0.1:RCON_PORT
# (password RCON_PASSWORD), waits for its socket, then runs the test with the harness clock of scripts/bot/sim_clock.js and AIPBOT_SOCKET set (remote.js
# connects to this host instead of starting one; its svc.stop() stops it). The host's log goes to stdout with the prefix [aipbot].
set -uo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
BIN=${AIPBOT_BIN:-$here/rust/aipbot/bin/aipbot}
[ -x "$BIN" ] || { echo "sim_run: no host binary $BIN (scripts/bot/build.sh)" >&2; exit 2; }
[ -n "${RCON_PASSWORD:-}" ] || { echo "sim_run: RCON_PASSWORD is required" >&2; exit 2; }
port=${RCON_PORT:-25575}
d=$(mktemp -d /tmp/aipbot-sim-XXXXXX); sock=$d/host.sock
# one fixed epoch for the host's dates and the harness's (follow.js): no date, limit or random seed of a run depends on when it started (unit SIMDET)
export SIM_EPOCH_MS=${SIM_EPOCH_MS:-1767225600000}
# the experts' models of this checkout (the binary's default is a path of the tree it was compiled in)
AIPBOT_MODELS=${AIPBOT_MODELS:-$here/models/experts} "$BIN" sim serve --socket "$sock" --data "$d/data" --rcon "127.0.0.1:$port" --max-bots 64 --view-ms "${VIEW_MS:-50}" > >(sed -u 's/^/[aipbot] /') 2>&1 &
hp=$!
for _ in $(seq 1 1200); do [ -S "$sock" ] && break; kill -0 "$hp" 2>/dev/null || { echo "sim_run: the host exited before its socket" >&2; exit 1; }; sleep 0.1; done
[ -S "$sock" ] || { echo "sim_run: no host socket after 120 s" >&2; kill "$hp"; exit 1; }
AIPBOT_SOCKET=$sock RCON_HOST=127.0.0.1 RCON_PORT=$port BOT_RUNTIME=rust MC_HOST=${MC_HOST:-sim} MC_PORT=${MC_PORT:-25565} \
  node --require "$here/scripts/bot/sim_clock.js" "$@"
rc=$?
# remote.js's stop() asks the host to stop; a test that exits without it (container_b) leaves it running: ask it here (protocol v1 `stop`),
# give it 10 s, then end it
if kill -0 "$hp" 2>/dev/null && [ -S "$sock" ]; then
  node -e 'const s = require("net").createConnection(process.argv[1]); s.on("connect", () => s.write(JSON.stringify({ v: 1, id: 1, m: "stop", a: {} }) + "\n")); s.on("data", () => s.end()); s.on("error", () => {});' "$sock"
fi
for _ in $(seq 1 100); do kill -0 "$hp" 2>/dev/null || break; sleep 0.1; done
kill "$hp" 2>/dev/null
wait "$hp" 2>/dev/null
rm -rf "$d"
exit $rc

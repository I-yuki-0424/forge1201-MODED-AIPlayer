#!/usr/bin/env bash
# scripts/sim/seed_run.sh LABEL REF "name test seed x,z [NAME=value ...]"...   T26 tests on the simulated server on ARBITRARY seeds, with the tests' own defaults (the T26
# parameters), through scripts/sim/ci.sh (TASK-20261208-094, docs/proposed/sim-real/unit-base.md). No real server and no region cache: each world is a level.dat with the seed
# and an empty region folder, the Rust server generates the chunks as the bots need them. x,z = the world spawn (NOT the `spawn` of a real result JSON: that is the first bot's scattered join cell, up to spawnRadius 10 away; unit-spawn.md).
# test = move_a | mine_a | ... (scripts/t26/<test>.js, wrapped by seed_probe.js). Env: CAP (wall minutes per test, 9), JOBS, CI_CPUS, CI_MEM, START_TIME (set per line).
set -euo pipefail
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
. "$HERE/scripts/env.sh"
LABEL=${1:?label}; REF=${2:?ref}; shift 2
[[ $LABEL =~ ^[a-z0-9-]{1,24}$ ]] || { echo "bad LABEL" >&2; exit 2; }
OUTROOT=$AIP_DATA/t26/out; BASE=$OUTROOT/simci-seed-$LABEL
mkdir -p "$BASE/worlds"; cp "$HERE/scripts/sim/seed_probe.js" "$BASE/probe.js"; : > "$BASE/plan.txt"
for line in "$@"; do
  read -r name test seed xz args <<< "$line"
  [[ $name =~ ^[A-Za-z0-9_-]{1,40}$ && $test =~ ^[a-z_]{1,24}$ && $seed =~ ^-?[0-9]{1,20}$ && $xz =~ ^-?[0-9]+,-?[0-9]+$ ]] || { echo "bad line: $line" >&2; exit 2; }
  # one world folder per line: the plan names a world by its seed, so a seed has one spawn per run
  w=$BASE/worlds/$seed; mkdir -p "$w/region"
  python3 -I - "$w" "$seed" "$xz" <<'PY'
import gzip, struct, sys
w, seed, (x, z) = sys.argv[1], int(sys.argv[2]), sys.argv[3].split(',')
def tag(t, name, payload): return bytes([t]) + struct.pack('>H', len(name)) + name.encode() + payload
comp = lambda *kids: b''.join(kids) + b'\0'
settings = comp(tag(4, 'seed', struct.pack('>q', seed)), tag(1, 'generate_features', b'\x01'))
open(f'{w}/level.dat', 'wb').write(gzip.compress(tag(10, '', comp(tag(10, 'Data', comp(tag(10, 'WorldGenSettings', settings))))), mtime=0))
open(f'{w}/meta.json', 'w').write('{"seed": %d, "spawn": [%d, NaN, %d], "r": 16, "version": "1.21.1", "made": "generated"}\n' % (seed, int(x), int(z)))
PY
  echo "$name ../../../out/simci-seed-$LABEL/probe.js $seed ${CAP:-9} PROBE_TEST=$test.js $args" >> "$BASE/plan.txt"
done
PLAN=$BASE/plan.txt SIM_WORLDS=$BASE/worlds REF=$REF LABEL=$LABEL CI_HOME=${CI_HOME:-$BASE/ci} "$HERE/scripts/sim/ci.sh"

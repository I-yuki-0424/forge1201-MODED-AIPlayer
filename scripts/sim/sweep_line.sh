#!/usr/bin/env bash
# scripts/sim/sweep_line.sh BASE LINEDIR NAME SCRIPT SEED X,Z|auto CAP CNAME [NAME=value ...]: ONE line of scripts/sim/sweep.sh on this host (the VPS, or the owner's
# PC in WSL, where sweep.sh ships this file next to the tree), in its own container CNAME (docs/proposed/sim-real/unit-sweep.md).
# BASE holds the commit's tree (tree/, prebuilt rust/aipbot/bin/aipbot inside), node_modules (nm/), the login capture (capture.jsonl) and the fixed container
# environment (env.list, the same on every host, so the [det] hashes compare); NODE_IMG names the node image. The line gets a generated world (level.dat with
# the seed, empty region folder: the Rust server generates what the bots need) and its own /out (= LINEDIR/out), so its result JSON can collide with no other line.
# Writes LINEDIR/log (test + host output) and LINEDIR/status (`rc=<exit> wall_s=<n> cap_s=<n>`). Never builds anything.
# Env: SWEEP_MEM (container memory, default 2g), SWEEP_GENCACHE (a folder mounted as /gencache with SIM_GEN_CACHE=/gencache, the per-seed world-generation cache of
# scripts/sim/ci.sh; safe for parallel writers; empty = none), SWEEP_CPUS (the container's --cpus, default 1; 2+ starts the server's world-generation workers:
# unit fast-gen, the outputs do not depend on it).
set -uo pipefail
BASE=$1 L=$2 name=$3 script=$4 seed=$5 xz=$6 cap=$7 cname=$8; shift 8
: "${NODE_IMG:?NODE_IMG}"
[[ $name =~ ^[A-Za-z0-9_-]{1,40}$ && $script =~ ^[A-Za-z0-9_./-]{1,60}\.js$ && $seed =~ ^-?[0-9]{1,20}$ && $xz =~ ^(-?[0-9]{1,8},-?[0-9]{1,8}|auto)$ && $cap =~ ^[0-9]{1,4}$ && $cname =~ ^sweep-[a-z0-9-]{1,24}-[A-Za-z0-9_-]{1,40}$ ]] || { echo "sweep_line: bad arguments" >&2; exit 2; }
for a in "$@"; do [[ $a =~ ^[A-Z][A-Z0-9_]{0,40}=[A-Za-z0-9._/,:-]{0,200}$ ]] || { echo "sweep_line: bad argument $a" >&2; exit 2; }; done
[[ ${SWEEP_MEM:-2g} =~ ^[0-9]{1,3}[gm]$ ]] || { echo "sweep_line: bad SWEEP_MEM" >&2; exit 2; }
[[ ${SWEEP_CPUS:-1} =~ ^[1-8]$ ]] || { echo "sweep_line: bad SWEEP_CPUS" >&2; exit 2; }
[[ ${SWEEP_GENCACHE:-} =~ ^(/[A-Za-z0-9_.-]+){1,8}$|^$ ]] || { echo "sweep_line: bad SWEEP_GENCACHE" >&2; exit 2; }
gc=(); if [ -n "${SWEEP_GENCACHE:-}" ]; then mkdir -p "$SWEEP_GENCACHE" && gc=(-v "$SWEEP_GENCACHE":/gencache -e SIM_GEN_CACHE=/gencache); fi
rm -rf "$L"; mkdir -p "$L/world/region" "$L/out/simrec"
python3 -I - "$L/world" "$seed" <<'PY'
import gzip, struct, sys
w, seed = sys.argv[1], int(sys.argv[2])
def tag(t, name, payload): return bytes([t]) + struct.pack('>H', len(name)) + name.encode() + payload
comp = lambda *kids: b''.join(kids) + b'\0'
settings = comp(tag(4, 'seed', struct.pack('>q', seed)), tag(1, 'generate_features', b'\x01'))
open(f'{w}/level.dat', 'wb').write(gzip.compress(tag(10, '', comp(tag(10, 'Data', comp(tag(10, 'WorldGenSettings', settings))))), mtime=0))
PY
: > "$L/out/simrec/capture-1.21.1.jsonl"   # mount point of the capture (read-only below)
x=${xz%,*} z=${xz#*,}
sp="$x,nan,$z"; [ "$xz" = auto ] && sp=auto   # auto: the vanilla initial world spawn (unit-worldspawn.md)
env=(-e "SIM_SPAWN=$sp" -e "SIM_SEED=$seed" -e "PROBE_TEST=$script")
for a in "$@"; do env+=(-e "$a"); done
t0=$(date +%s)
( timeout --kill-after=30 "$((cap * 60))" docker run --rm --name "$cname" --network none --cpus "${SWEEP_CPUS:-1}" --cpu-shares 256 --memory "${SWEEP_MEM:-2g}" --add-host sim:127.0.0.1 \
  -v "$BASE/tree":/app:ro -v "$BASE/nm":/app/node_modules:ro -v "$L/world":/world:ro -v "$L/out":/out -v "$BASE/capture.jsonl":/out/simrec/capture-1.21.1.jsonl:ro "${gc[@]}" \
  -w /app --env-file "$BASE/env.list" "${env[@]}" "$NODE_IMG" bash scripts/bot/sim_run.sh scripts/sim/seed_probe.js > "$L/log" 2>&1 ) 2>/dev/null   # (no "Killed" job notice from this shell at the wall cap)
rc=$?
docker kill "$cname" >/dev/null 2>&1
rm -rf "$L/world" "$L/out/simrec"
echo "rc=$rc wall_s=$(( $(date +%s) - t0 )) cap_s=$((cap * 60))" > "$L/status"
exit 0

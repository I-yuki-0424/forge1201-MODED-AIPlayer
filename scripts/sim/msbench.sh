#!/usr/bin/env bash
# scripts/sim/msbench.sh   THE THROUGHPUT BENCH of the builder on the owner's main storage blueprint, on the Rust server (TASK-20261212-097, docs/proposed/sim-real/unit-msbench.md).
# One number judges every builder change: blocks placed correctly per bot-minute of GAME time (`stats.placed` / (bots x game minutes); the last real run, 12 bots, did 0.66; target 25).
# build_t.js runs on a SUPERFLAT world on the simulated server (`aipbot sim serve`, bots and server in lockstep), through scripts/sim/ci.sh (its own CI home, so it never waits for
# or disturbs the regression CI): the working tree of THIS checkout (committed or not: a snapshot commit of it, nothing is pushed and no branch is made) is fetched into the bench's own clone,
# built there, and run in a container. No real server, no world of scripts/t26 is touched.
# Env:
#   MS_LITEMATIC  REQUIRED  host path of the blueprint (a file of the owner's; NOT in the repository: the repository is public). It is copied to $OUTROOT/msbench/bp/main.litematic.
#   BOTS=12       crew size (1..64; the real run: 12)
#   GAME_MIN=30   game minutes the build runs (LIMIT_MIN; the survey and the first trips are part of it)
#   REGION=       a sub-box of the blueprint, x0,y0,z0,x1,y1,z1 in blueprint cells (inclusive, from the enclosing box's minimum corner; scripts/sim/msb_crop.js), so a run finishes in minutes of
#                 wall time; default the whole blueprint (369 x 57 x 369: 300 650 non-air cells; the dense core is e.g. REGION=96,0,96,271,56,271)
#   CAP=25        wall-minute cap of the run (the container is killed then; the result is the last progress line, exit 4)
#   CI_CPUS=2 CI_MEM=<4g + 0.25g per bot>   the container's cpus and memory (outputs do not depend on the cpus)
#   MS_VIEW=32    the simulated server's view distance (the site is 24 chunks wide: the chest search and the survey read what the bots' chunks hold; ci.sh's default 10 finds no chest)
#   BENCH_ENV="A=b C=d"   more NAME=value settings for build_t.js (e.g. SIM_FAST=1; PROGRESS_MS=15000 samples the progress lines more often)
# Output: ONE last line
#   MSBENCH bots=N game_min=M placed=P right=R rate=<placed per bot-minute> trip_s=.. idle_s=.. walk_s=.. climb_s=.. place_s=.. wall_s=.. speed=<game min per wall min> state=..
#       steady=<blocks per bot-minute after the first placement> startup_s=<game s to the first placement, to the sample> temps_per_block=<temporaries placed / placed>   (appended: the start-up is the read and the survey, not builder speed)
# taken from the run's last [progress] line (build_t.js prints one when the time is up: MSBENCH=1). *_s are bot-seconds summed over the crew (walk = level + downhill, climb = uphill).
# Runs with different BOTS or REGION may go side by side (own lock, CI home, run id); a second run with the same BOTS and REGION exits 75. (They share one clone and one tree: do not edit the tree
# between their starts; the clone is prepared by one run at a time.)
# Exit: 0 = the run reached GAME_MIN (or the job finished) | 1 = crashed (host exit, panic, no progress line, build failure) | 2 = bad setup | 4 = the wall cap stopped it (the line has the
# game minutes reached) | 75 = a run with this BOTS and REGION is going.
set -uo pipefail
# the whole script is one function, called last: bash reads a script while it runs, so an edit of this file during a run (a second checkout, a new snapshot) cannot break a run that is going
main() {
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
[ -n "${MS_LITEMATIC:-}" ] || { echo "msbench: MS_LITEMATIC is not set: it must be the host path of the owner's main storage .litematic (kept out of the repository, which is public)" >&2; exit 2; }
[ -f "$MS_LITEMATIC" ] || { echo "msbench: MS_LITEMATIC=$MS_LITEMATIC is not a file" >&2; exit 2; }
BOTS=${BOTS:-12}; GAME_MIN=${GAME_MIN:-30}; REGION=${REGION:-}; CAP=${CAP:-25}; BENCH_ENV=${BENCH_ENV:-}
[[ $BOTS =~ ^[0-9]{1,2}$ && $BOTS -ge 1 && $BOTS -le 64 ]] || { echo "msbench: BOTS must be 1..64" >&2; exit 2; }
[[ $GAME_MIN =~ ^[0-9]{1,4}$ && $GAME_MIN -ge 1 && $CAP =~ ^[0-9]{1,4}$ && $CAP -ge 1 ]] || { echo "msbench: bad GAME_MIN or CAP" >&2; exit 2; }
[[ $REGION =~ ^([0-9]+(,[0-9]+){5})?$ ]] || { echo "msbench: REGION must be x0,y0,z0,x1,y1,z1" >&2; exit 2; }
for a in $BENCH_ENV; do [[ $a =~ ^[A-Z][A-Z0-9_]{0,40}=[A-Za-z0-9._/,:-]{0,100}$ ]] || { echo "msbench: bad BENCH_ENV entry $a" >&2; exit 2; }; done
OUTROOT=/mnt/data/forgeaip-play/t26/out; BENCH=$OUTROOT/msbench; SEED=88088; FLATW=/mnt/data/forgeaip-play/sim/worlds/$SEED
[ -f "$FLATW/level.dat" ] || { echo "msbench: no superflat level.dat at $FLATW (the build_ci world of scripts/ci/plan.txt)" >&2; exit 2; }
  KEY=b$BOTS${REGION:+-r$(printf %s "$REGION" | md5sum | cut -c1-4)}          # one run per (BOTS, REGION) at a time
  mkdir -p "$BENCH/bp" "$BENCH/worlds/$SEED/region" "$BENCH/ci-$KEY"
  exec 7>"$BENCH/msbench-$KEY.lock"; flock -n 7 || { echo "msbench: a bench run with BOTS=$BOTS REGION=${REGION:-whole} is going" >&2; exit 75; }   # runs with different BOTS may go side by side (one tree: do not edit it meanwhile)

# the blueprint, the superflat world (level.dat of the CI's flat world, no region files: the Rust server generates the flat chunks as they are needed)
cmp -s "$MS_LITEMATIC" "$BENCH/bp/main.litematic" || cp "$MS_LITEMATIC" "$BENCH/bp/main.litematic" || exit 2
cp "$FLATW/level.dat" "$BENCH/worlds/$SEED/level.dat"
printf '{"seed": %s, "spawn": [0, -60, 0], "r": 16, "version": "1.21.1", "made": "msbench"}\n' "$SEED" > "$BENCH/worlds/$SEED/meta.json"

# the tree under test: a snapshot commit of the working tree (tracked + untracked, not ignored) in a private ref, fetched into the bench's clone (ci.sh builds and runs THAT, as for any REF)
COMMON=$(git -C "$HERE" rev-parse --path-format=absolute --git-common-dir) || exit 2
TAG=$(printf '%s' "$HERE" | md5sum | cut -c1-8); TMPIDX=$(mktemp -u "$BENCH/idx.XXXXXX")
GIT_INDEX_FILE=$TMPIDX git -C "$HERE" read-tree HEAD && GIT_INDEX_FILE=$TMPIDX git -C "$HERE" add -A && TREE=$(GIT_INDEX_FILE=$TMPIDX git -C "$HERE" write-tree) || { rm -f "$TMPIDX"; exit 2; }
rm -f "$TMPIDX"
if [ "$TREE" = "$(git -C "$HERE" rev-parse 'HEAD^{tree}')" ]; then SNAP=$(git -C "$HERE" rev-parse HEAD); else SNAP=$(git -C "$HERE" commit-tree "$TREE" -p HEAD -m "msbench snapshot of the working tree") || exit 2; fi
git -C "$HERE" update-ref "refs/msbench/$TAG" "$SNAP" || exit 2
export GIT_LFS_SKIP_SMUDGE=1; SRC=${MS_SRC:-/mnt/data/forgeaip-play/simci/repo-msbench}
# the bench's clone is shared by runs with different BOTS: one run at a time prepares it (ci.sh fetches, checks out and builds in it, up to its "simulated CI run" line), then the next one may
exec 6>"$BENCH/src.lock"; flock 6
[ -d "$SRC/.git" ] || git clone -q --no-checkout "$COMMON" "$SRC" || exit 2
git -C "$SRC" fetch -q "$COMMON" "+refs/msbench/$TAG:refs/msb/snap" || exit 2
SHORT=$(git -C "$SRC" rev-parse --short=8 refs/msb/snap)

# build_t.js arguments: the real run's (RESTART.cmd: FLAT=1 JUDGE=0 TOURS=0 TEMP_BLOCK=packed_mud AIPBOT_VIEW_DISTANCE=32 TOOL_VOL=<non-air cells>) (the bench leaves TOURS at its default, on: the builder as shipped), a time limit in game minutes, no wrap-up, no judge
ARGS="LITEMATIC=/out/msbench/bp/main.litematic FLAT=1 JUDGE=0 TEMP_BLOCK=packed_mud AIPBOT_VIEW_DISTANCE=32 SIM_VIEW=${MS_VIEW:-32} BOTS=$BOTS LIMIT_MIN=$GAME_MIN WRAP_MIN=0 MSBENCH=1 BUDGET_WALL_X=20 PROGRESS_MS=30000 $BENCH_ENV"
if [ -n "$REGION" ]; then ARGS="$ARGS REGION=$REGION"; else ARGS="$ARGS TOOL_VOL=300650"; fi
PLAN=$BENCH/plan-$SHORT-$KEY.txt; echo "msbench build_t.js $SEED $CAP $ARGS" > "$PLAN"
export CI_CPUS=${CI_CPUS:-2}; export CI_MEM=${CI_MEM:-$(( 4 + (BOTS + 3) / 4 ))g}
RUNLOG=$BENCH/run-$SHORT-$KEY-$(date +%H%M%S).log
echo "msbench: $SHORT bots=$BOTS game_min=$GAME_MIN region=${REGION:-whole} cap=${CAP}m cpus=$CI_CPUS mem=$CI_MEM" >&2
CI_SRC=$SRC REF=refs/msb/snap LABEL=msb${KEY//[^a-z0-9-]/} JOBS=1 PLAN=$PLAN SIM_WORLDS=$BENCH/worlds CI_HOME=$BENCH/ci-$KEY WHY=manual "$HERE/scripts/sim/ci.sh" > "$RUNLOG" 2>&1 6>&- &
CIPID=$!
until grep -q '^simulated CI run' "$RUNLOG" 2>/dev/null || ! kill -0 "$CIPID" 2>/dev/null; do sleep 2; done
exec 6>&-          # the clone is prepared (or the run failed): the next bench run may prepare it
wait "$CIPID"; CIRC=$?
[ "$CIRC" = 75 ] && { echo "msbench: the bench's CI home is locked" >&2; exit 75; }
ID=$(sed -n 's/^simulated CI run \([^:]*\):.*/\1/p' "$RUNLOG" | head -1)
LOG=$OUTROOT/simci-$ID/msbench-fixed.log
[ -n "$ID" ] && [ -f "$LOG" ] || { echo "msbench: the run did not start (ci.sh exit $CIRC; $RUNLOG)" >&2; tail -5 "$RUNLOG" >&2; exit 1; }
WALL=$(awk '$1=="ran" && $2=="msbench" {print $5}' "$OUTROOT/simci-$ID/tests.txt" | tail -1); TRC=$(awk '$1=="ran" && $2=="msbench" {print $6}' "$OUTROOT/simci-$ID/tests.txt" | tail -1)
echo "msbench: log $LOG (wall ${WALL:-?} s, test exit ${TRC:-?})" >&2

python3 -I - "$LOG" "$BOTS" "$GAME_MIN" "${WALL:-0}" "${TRC:-1}" <<'PY'
import json, re, sys
log, bots, game_min, wall, trc = sys.argv[1], int(sys.argv[2]), int(sys.argv[3]), int(sys.argv[4]), int(sys.argv[5])
text = open(log, errors='replace').read()
crash = re.search(r"^\[work\] error.*|panicked at.*|bot host exited.*|^\[build_t\] .*no dry site.*", text, re.M)
lines = [l for l in text.splitlines() if l.startswith('[progress ')]
def js(l, key):
    i = l.find(' ' + key + ' ')
    return json.JSONDecoder().raw_decode(l[i + len(key) + 2:])[0] if i >= 0 else {}
if not lines:
    print('msbench: no [progress] line in the log' + (f' ({crash.group(0)[:160]})' if crash else ''), file=sys.stderr); sys.exit(1)
l = lines[-1]
m = re.search(r' right (\d+)/(\d+) ', l); right = int(m.group(1)) if m else 0
gm = re.search(r' gameMs (\d+)', l); gms = int(gm.group(1)) if gm else 0
st, tm = js(l, 'stats'), js(l, 'time')
placed = int(st.get('placed', 0)); gmin = gms / 60000.0 if gms else 0.0
final = gms >= game_min * 60000 - 4000
ts = re.search(r'^\[build_(?:t|ci)[^\]]*\] (?:PASS|FAIL) \S+ .*?"state":"(\w+)"', text, re.M)
tstate = ts.group(1) if ts else 'none'
finished = tstate == 'finished'
rate = placed / (bots * gmin) if gmin > 0 else 0.0
# start-up and steady state (the whole-run rate averages the survey and the supply read, with no placement, into the builder's speed): the samples are
# [progress] lines (PROGRESS_MS apart, some printed twice); the first with placed > 0 ends the start-up, the steady rate counts what was placed after it
samples = sorted({int(g.group(1)): int(js(x, 'stats').get('placed', 0)) for x in lines for g in [re.search(r' gameMs (\d+)', x)] if g}.items())
first = next(((t, n) for t, n in samples if n > 0), None)
startup_s = first[0] / 1000.0 if first else gms / 1000.0
steady = (placed - first[1]) / (bots * (gms - first[0]) / 60000.0) if first and gms > first[0] else 0.0
temps_pb = int(js(l, 'temps').get('placed', 0)) / placed if placed else 0.0
capped = trc in (124, 137) and not final
line = (f"MSBENCH bots={bots} game_min={gmin:.1f} placed={placed} right={right} rate={rate:.2f} trip_s={tm.get('trip', 0):.0f} idle_s={tm.get('idle', 0):.0f} "
        f"walk_s={tm.get('walk', 0) + tm.get('walk_down', 0):.0f} climb_s={tm.get('walk_up', 0):.0f} place_s={tm.get('place', 0):.0f} wall_s={wall} "
        f"speed={(gmin / (wall / 60.0)) if wall else 0:.2f} state={'capped' if capped else 'done' if final else 'finished' if finished else 'ended'} "
        f"steady={steady:.2f} startup_s={startup_s:.0f} temps_per_block={temps_pb:.2f}")
print(line)
sys.exit(1 if crash and not (final or finished) else 4 if capped or not (final or finished) else 0)
PY
}
main "$@"

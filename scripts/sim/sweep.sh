#!/usr/bin/env bash
# scripts/sim/sweep.sh LABEL PLAN   a seed sweep on the Rust server over every core of the VPS AND the owner's PC, aggregated into ONE table
# (TASK-20261208-094, docs/proposed/sim-real/unit-sweep.md). PLAN lines (# comments):
#   name test seed x,z [NAME=value ...] [@vps|@pc]    one line on that seed, x,z = the world spawn (scripts/sim/seed_run.sh's format; `auto` = vanilla's); @host pins it
#   test xN [NAME=value ...] [@vps|@pc]               N lines on seeds drawn from SWEEP_SEED (deterministic: the same SWEEP_SEED gives the same seeds), spawn SWEEP_XZ
#                                                     (default auto: the vanilla initial world spawn of the seed, SIM_SPAWN=auto, docs/proposed/sim-real/unit-worldspawn.md)
# test = a scripts/t26/<test>.js, a name of scripts/ci/plan.txt (tags -> ../ci/tags.js), or a path ending in .js relative to scripts/t26/; CAP=<wall minutes> per line
# (default: the CI plan's cap for that test, else CAP, else 9; an explicit CAP env beats the plan's cap, a CAP=n on the line beats both). Every line runs in its own container (LINE_CPUS cpus, LINE_MEM), wrapped by scripts/sim/seed_probe.js, with its own
# /out, so its result JSON is its own: OUT/lines/<name>/{log,status,out/sweep/<test>-w0.json}. OUT = /mnt/data/forgeaip-play/t26/out/sweep-LABEL (replaced).
# Env: REF (origin/main; the commit is fetched and built in the simulated CI's clone, as scripts/sim/ci.sh does, under its lock, then copied, so a CI run can go on
# meanwhile), JOBS (VPS containers, nproc-3), PC_JOBS (14), SWEEP_PC=0 (VPS only), MEM_FLOOR_GB (12: a VPS line starts only while MemAvailable stays above it after
# its own memory), LINE_MEM (a container's memory, e.g. 3g: default 2g, but 4g for move_a and mine_a, which reached 1.6-2 GB; set, it applies to every line),
# SWEEP_SEED (1), SWEEP_XZ (auto, or x,z), CAP (9), LINE_CPUS (1: a line container's --cpus; JOBS and PC_JOBS stay counted in cores, so a host runs
# JOBS / LINE_CPUS lines at a time; with 2+ cpus the server starts LINE_CPUS - 1 world-generation workers, outputs unchanged: docs/proposed/sim-real/unit-fast-gen.md). The PC takes lines only while its WSL MemAvailable stays 3 GB above the line's memory, and no more slots than (its MemTotal - 3 GB)
# / the mean line memory. SIM_GEN_CACHE_DIR (/mnt/data/forgeaip-play/sim/gencache, empty = none): the per-seed world-generation cache, mounted as /gencache as scripts/sim/ci.sh
# does (the PC: $PCGEN = /root/aip-sweep/gencache in WSL). The PC (WSL2, docker) gets the tree with its prebuilt binaries, node_modules and the capture once per commit
# (never builds); when it cannot be reached everything runs on the VPS and summary.txt says so. Result: OUT/summary.txt, last line
# `SWEEP-OK results=<lines with a result> vps=<n> pc=<n> wall_s=<n>` (SWEEP-INCOMPLETE when a line did not run at all).
set -uo pipefail
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
LABEL=${1:?label}; PLANF=${2:?plan file}
[[ $LABEL =~ ^[a-z0-9-]{1,24}$ ]] || { echo "bad LABEL" >&2; exit 2; }
[ -f "$PLANF" ] || { echo "no plan file $PLANF" >&2; exit 2; }
REF=${REF:-origin/main}; [[ $REF =~ ^[A-Za-z0-9._/-]{1,80}$ ]] || { echo "bad REF" >&2; exit 2; }
JOBS=${JOBS:-$(( $(nproc) - 3 ))}; PC_JOBS=${PC_JOBS:-14}; USE_PC=${SWEEP_PC:-1}; FLOOR=${MEM_FLOOR_GB:-12}
LCPU=${LINE_CPUS:-1}; [[ $LCPU =~ ^[1-8]$ ]] || { echo "bad LINE_CPUS (1-8)" >&2; exit 2; }
[[ ${LINE_MEM:-2g} =~ ^[0-9]{1,3}[gm]$ ]] || { echo "bad LINE_MEM (like 3g or 1536m)" >&2; exit 2; }
GENC=${SIM_GEN_CACHE_DIR-/mnt/data/forgeaip-play/sim/gencache}; [[ $GENC =~ ^(/[A-Za-z0-9_.-]+){1,8}$|^$ ]] || { echo "bad SIM_GEN_CACHE_DIR" >&2; exit 2; }
PCGEN=/root/aip-sweep/gencache
[[ $JOBS =~ ^[0-9]{1,2}$ && $PC_JOBS =~ ^[0-9]{1,2}$ && $USE_PC =~ ^[01]$ && $FLOOR =~ ^[0-9]{1,3}$ && $JOBS -ge 1 ]] || { echo "bad JOBS, PC_JOBS, SWEEP_PC or MEM_FLOOR_GB" >&2; exit 2; }
# unit fast-gen: JOBS and PC_JOBS are cores; a line takes LINE_CPUS of them
JOBS=$(( JOBS / LCPU )); [ "$JOBS" -ge 1 ] || JOBS=1; PC_JOBS=$(( PC_JOBS / LCPU ))
OUTROOT=/mnt/data/forgeaip-play/t26/out; OUT=$OUTROOT/sweep-$LABEL
SIMCI=/mnt/data/forgeaip-play/simci; SRC=${CI_SRC:-$SIMCI/repo}; CI_HOME=${CI_HOME:-$OUTROOT/simci}; URL=https://github.com/I-yuki-0424/forge1201-MODED-AIPlayer.git
CAPTURE=$OUTROOT/simrec/capture-1.21.1.jsonl
HOST=${FORGEAIP_PC:-sigure@100.120.92.113}; KEY=${FORGEAIP_PC_KEY:-$HOME/.ssh/vps-to-pc}; PCROOT=/root/aip/sweep
SSH=(ssh -T -o BatchMode=yes -o IdentitiesOnly=yes -o ConnectTimeout=20 -o ServerAliveInterval=30 -o ServerAliveCountMax=6 -i "$KEY" "$HOST")
PCSH=("${SSH[@]}" 'wsl.exe -d Ubuntu-24.04 -- bash -s')   # a script on stdin, run as root in WSL
NM=${NODE_MODULES:-$HERE/node_modules}
[ -n "${NODE_MODULES:-}" ] || [ -d "$NM/mineflayer" ] || NM=$(git -C "$HERE" worktree list --porcelain | awk 'NR==1{print $2}')/node_modules
[ -d "$NM/mineflayer" ] || { echo "no usable node_modules at $NM" >&2; exit 2; }
T0=$(date +%s)
rm -rf "$OUT"; mkdir -p "$OUT/lines"; cp "$PLANF" "$OUT/plan.in"
log() { echo "[sweep $(date +%H:%M:%S)] $*" | tee -a "$OUT/sweep.log" >&2; }

# 1. the commit: fetched, checked out and built in the simulated CI's clone under its lock (as ci.sh), then copied to SIMCI/sweep/<sha> (no .git, the release binaries only)
export GIT_LFS_SKIP_SMUDGE=1
mkdir -p "$CI_HOME" "$SIMCI/sweep"
(
  flock -w 3600 9 || { echo "the simulated CI's clone stays locked" >&2; exit 1; }
  [ -d "$SRC/.git" ] || git clone -q --no-checkout "$URL" "$SRC" || exit 1
  git -C "$SRC" fetch -q --prune origin '+refs/heads/*:refs/remotes/origin/*' || exit 1
  sha=$(git -C "$SRC" rev-parse --verify "$REF^{commit}") || exit 1; echo "$sha" > "$OUT/sha"
  B=$SIMCI/sweep/$sha; [ -f "$B/.ok" ] && exit 0
  git -C "$SRC" checkout -q --detach --force "$sha" && git -C "$SRC" clean -qfdx -e node_modules -e tools/sim/target -e rust/aipbot/bin || exit 1
  "$SRC/tools/sim/build.sh" || { echo "forgeaip-sim did not build" >&2; exit 1; }
  if [ -x "$SRC/scripts/bot/ensure.sh" ]; then "$SRC/scripts/bot/ensure.sh"; else "$SRC/scripts/bot/build.sh"; fi || { echo "aipbot did not build" >&2; exit 1; }
  rm -rf "$B"; mkdir -p "$B/tree/node_modules" "$B/tree/tools/sim/target/bookworm/release"
  tar -C "$SRC" --exclude=./.git --exclude=./node_modules --exclude=./tools/sim/target -cf - . | tar -C "$B/tree" -xf - || exit 1
  cp -p "$SRC/tools/sim/target/bookworm/release/forgeaip-sim" "$B/tree/tools/sim/target/bookworm/release/" || exit 1
  [ -x "$B/tree/rust/aipbot/bin/aipbot" ] || { echo "no aipbot binary in the tree" >&2; exit 1; }
  # seed_run.sh's ci.sh runs take another lock (their own CI_HOME) on the same clone: the copy counts only if the clone did not move under it
  [ "$(git -C "$SRC" rev-parse HEAD)" = "$sha" ] && "$SRC/scripts/bot/ensure.sh" --check >/dev/null || { echo "the clone changed during the copy (another CI run): try again" >&2; rm -rf "$B"; exit 1; }
  touch "$B/.ok"
) 9>"$CI_HOME/lock" || { log "the commit could not be prepared"; echo "SWEEP-FAIL prepare" > "$OUT/summary.txt"; exit 1; }
SHA=$(cat "$OUT/sha"); B=$SIMCI/sweep/$SHA
find "$SIMCI/sweep" -mindepth 1 -maxdepth 1 -type d -mtime +3 ! -name "$SHA" -exec rm -rf {} + 2>/dev/null
touch "$B"
# the base dir of a host: tree/, nm/, capture.jsonl, env.list (identical everywhere); on the VPS ($B/vps) and the PC nm and the capture are links
. "$B/tree/scripts/t26/profile.sh"
cat > "$B/env.list" <<EOF
MC_PLATFORM=fabric
MC_VERSION=$TW_BOT
BOT_REGISTRY=vanilla
TEMP_BLOCK=pumpkin
T26_WORLD=0
TW_PROFILE=$TW_PROFILE
RCON_PASSWORD=sim
REGIONS=/world/region
SIM_SPEED=20
SIM_R=16
SIM_BIN_UNUSED=1
CAPTURE=/out/simrec/capture-1.21.1.jsonl
RUN=sweep
REPLAY=0
RUN_SHA=$SHA
SIM_VIEW=10
SIM_TICKETS=1
SIM_SIM_DIST=8
AIPBOT_BIN=/app/rust/aipbot/bin/aipbot
RCON_PORT=25575
SIM_PACE=follow
SIM_GAME_PORT=127.0.0.1:25565
EOF
cp "$HERE/scripts/sim/sweep_line.sh" "$B/sweep_line.sh"
# 2. the plan, expanded: name script seed x,z cap pin args...
python3 -I "$HERE/scripts/sim/sweep.py" expand "$B/tree" "$OUT/plan.in" "${SWEEP_SEED:-1}" "${SWEEP_XZ:-auto}" "${CAP:-9}" ${CAP:+force} > "$OUT/lines.txt" || { echo "SWEEP-FAIL plan" > "$OUT/summary.txt"; exit 2; }
NL=$(wc -l < "$OUT/lines.txt")
# memory: a line's container gets linemem <script> (LINE_MEM, else 4g for move_a and mine_a, else 2g); no more slots than the mean line fits above the floor now (each VPS start checks again, with its own)
mem_gb() { awk -v m="$1" 'BEGIN { n = m + 0; print (m ~ /m$/ ? n / 1024 : n) }'; }
linemem() { local s=${1##*/}; s=${s%.js}; if [ -n "${LINE_MEM:-}" ]; then echo "$LINE_MEM"; else case $s in move_a|mine_a) echo 4g;; *) echo 2g;; esac; fi; }
MEAN_GB=$(while read -r _ sc _; do mem_gb "$(linemem "$sc")"; done < "$OUT/lines.txt" | awk '{ t += $1 } END { printf "%.2f", NR ? t / NR : 2 }')
MEMJ=$(awk -v f="$FLOOR" -v m="$MEAN_GB" '/^MemAvailable:/ { j = int(($2 / 1048576 - f) / m); print (j < 1 ? 1 : j) }' /proc/meminfo)
[ "$MEMJ" -lt "$JOBS" ] && { echo "$JOBS -> $MEMJ (MemAvailable above the $FLOOR GB floor, mean line $MEAN_GB GB)" > "$OUT/jobs.cut"; JOBS=$MEMJ; }
awk '{print "sweep-'"$LABEL"'-" $1}' "$OUT/lines.txt" > "$OUT/containers"
log "commit ${SHA:0:8} ($REF), $NL lines (mean $MEAN_GB GB each), VPS $JOBS jobs, PC ${PC_JOBS} jobs (SWEEP_PC=$USE_PC), $LCPU cpu(s) per line"
: > "$OUT/claimed"; echo pending > "$OUT/pc.state"

# 3. the PC: reachable? image, tree, node_modules, capture once per commit / lock hash
pc_setup() {
  local nmh; nmh=$(sha256sum "$NM/.package-lock.json" | cut -c1-16)
  local P=$PCROOT/$SHA
  if ! echo 'docker info >/dev/null && echo pc-ok' | timeout 60 "${PCSH[@]}" 2>/dev/null | tr -d '\r' | grep -q pc-ok; then echo "down: no ssh or no docker" > "$OUT/pc.state"; return; fi
  printf '%s\n' "docker image inspect $NODE_IMG >/dev/null 2>&1 || docker pull -q $NODE_IMG >/dev/null" "mkdir -p $PCROOT/runs" \
    "find $PCROOT -mindepth 1 -maxdepth 1 -type d -mtime +3 ! -name runs ! -name $SHA ! -name nm-$nmh -exec rm -rf {} + ; true" | timeout 900 "${PCSH[@]}" >/dev/null 2>&1
  ship() {   # ship <remote dir> <local dir> [tar args]: unless <remote dir>/.ok exists
    local r=$1 d=$2; shift 2
    echo "test -f $r/.ok && echo have" | timeout 60 "${PCSH[@]}" 2>/dev/null | tr -d '\r' | grep -q have && return 0
    tar -C "$d" -cf - "$@" | gzip -1 | timeout 1800 "${SSH[@]}" "wsl.exe -d Ubuntu-24.04 -- bash -c \"rm -rf $r && mkdir -p $r && tar xzf - -C $r && touch $r/.ok\"" >/dev/null 2>&1
  }
  ship "$P" "$B" tree || { echo "down: shipping the tree failed" > "$OUT/pc.state"; return; }
  # env.list and sweep_line.sh come from THIS checkout: sent on every sweep (a cached tree keeps no stale copy)
  tar -C "$B" -cf - env.list sweep_line.sh | timeout 120 "${SSH[@]}" "wsl.exe -d Ubuntu-24.04 -- bash -c \"tar xf - -C $P\"" >/dev/null 2>&1 || { echo "down: shipping sweep_line.sh failed" > "$OUT/pc.state"; return; }
  ship "$PCROOT/nm-$nmh" "$(dirname "$NM")" node_modules || { echo "down: shipping node_modules failed" > "$OUT/pc.state"; return; }
  ship "$PCROOT/cap" "$(dirname "$CAPTURE")" "$(basename "$CAPTURE")" || { echo "down: shipping the capture failed" > "$OUT/pc.state"; return; }
  # the PC's base: nm and capture linked in; the check: the aipbot binary's hash on both sides
  local want; want=$(sha256sum "$B/tree/rust/aipbot/bin/aipbot" | cut -c1-64)
  local got; got=$(printf '%s\n' "cd $P && ln -sfn $PCROOT/nm-$nmh/node_modules nm && ln -sfn $PCROOT/cap/$(basename "$CAPTURE") capture.jsonl && touch . && sha256sum tree/rust/aipbot/bin/aipbot | cut -c1-64" | timeout 120 "${PCSH[@]}" 2>/dev/null | tr -d '\r' | tail -1)
  [ "$got" = "$want" ] || { echo "down: the tree on the PC does not match (aipbot ${got:0:12} vs ${want:0:12})" > "$OUT/pc.state"; return; }
  # the WSL memory: slots = (MemTotal - 3 GB) / the mean line memory, at most PC_JOBS (each start also waits for 3 GB + its memory of MemAvailable)
  local tot; tot=$(echo "awk '/^MemTotal:/ { print int(\$2 / 1048576) }' /proc/meminfo" | timeout 60 "${PCSH[@]}" 2>/dev/null | tr -d '\r' | tail -1)
  [[ $tot =~ ^[0-9]{1,4}$ ]] || { echo "down: no MemTotal from WSL" > "$OUT/pc.state"; return; }
  PCN=$(awk -v t="$tot" -v m="$MEAN_GB" -v j="$PC_JOBS" 'BEGIN { n = int((t - 3) / m); n = n > j ? j : n; print (n < 1 ? 1 : n) }'); echo "$PCN" > "$OUT/pc.slots"
  echo ok > "$OUT/pc.state"
}

# 4. the queue: a slot claims the first unclaimed line it may run (pins), under a lock
claim() {   # claim <host>: prints the line or nothing (none left for this host); exit 3 = only lines waiting for the PC
  local host=$1 pc; pc=$(cat "$OUT/pc.state")
  (
    flock 8
    [ -e "$OUT/stop" ] && exit 0
    local l n pin waiting=0
    while read -r l; do
      n=${l%% *}; grep -qxF "$n" "$OUT/claimed" && continue
      pin=$(awk '{print $6}' <<< "$l")
      if [ "$host" = vps ] && [ "$pin" = pc ]; then [ "$pc" = pending ] && { waiting=1; continue; }; [ "$pc" = ok ] && continue; fi
      if [ "$host" = pc ] && [ "$pin" = vps ]; then continue; fi
      echo "$n" >> "$OUT/claimed"; echo "$l"; exit 0
    done < "$OUT/lines.txt"
    exit $((waiting ? 3 : 0))
  ) 8>"$OUT/queue.lock"
}
memok() { awk -v f="$FLOOR" -v m="$1" '/^MemAvailable:/ { exit !($2 / 1048576 - m >= f) }' /proc/meminfo; }
run_vps() {   # run_vps <line>: starts once MemAvailable stays above the floor after its own memory
  local name script seed xz cap pin args mem; read -r name script seed xz cap pin args <<< "$1"
  mem=$(linemem "$script")
  while ! memok "$(mem_gb "$mem")"; do [ -e "$OUT/stop" ] && return; sleep 15; done
  # shellcheck disable=SC2086
  NODE_IMG=$NODE_IMG SWEEP_MEM=$mem SWEEP_GENCACHE=$GENC SWEEP_CPUS=$LCPU bash "$B/sweep_line.sh" "$B/vps" "$OUT/lines/$name" "$name" "$script" "$seed" "$xz" "$cap" "sweep-$LABEL-$name" $args
  echo vps > "$OUT/lines/$name/host"
}
run_pc() {   # run_pc <line>: one ssh per line; the line dir comes back as a base64 tar on stdout (wsl.exe's stdout is not binary-safe)
  local name script seed xz cap pin args mem; read -r name script seed xz cap pin args <<< "$1"
  mem=$(linemem "$script")
  local d=$OUT/lines/$name r=$PCROOT/runs/$LABEL/$name; mkdir -p "$d"
  # the line waits (at most 20 min, then goes anyway) until WSL's MemAvailable holds its memory plus 3 GB
  printf '%s\n' "for i in \$(seq 1 80); do awk -v m=$(mem_gb "$mem") '/^MemAvailable:/ { exit !(\$2 / 1048576 - m >= 3) }' /proc/meminfo && break; sleep 15; done" \
    "NODE_IMG=$NODE_IMG SWEEP_MEM=$mem SWEEP_GENCACHE=$PCGEN SWEEP_CPUS=$LCPU bash $PCROOT/$SHA/sweep_line.sh $PCROOT/$SHA $r $name $script $seed $xz $cap sweep-$LABEL-$name $args >/dev/null 2>&1" \
    "tar -C $r -cf - . | gzip -1 | base64 -w0; rm -rf $r" | timeout $((cap * 60 + 1500)) "${PCSH[@]}" 2>/dev/null | tr -d '\r\n' | base64 -d 2>/dev/null | tar -xzf - -C "$d" 2>/dev/null
  if [ -f "$d/status" ]; then echo pc > "$d/host"; return 0; fi
  # one such line at a time on the VPS (beyond its JOBS slots)
  log "line $name: no answer from the PC, run on the VPS instead"; ( flock 7; run_vps "$1" ) 7>"$OUT/fallback.lock"; echo "vps (PC failed)" > "$d/host"
}
slot() {   # slot <host> <index>
  local host=$1 i=$2 l rc
  [ "$host" = pc ] && sleep $((i * 2))
  for (( ; ; )); do
    l=$(claim "$host"); rc=$?
    if [ -z "$l" ]; then [ $rc = 3 ] && { sleep 10; continue; }; return 0; fi
    if [ "$host" = vps ]; then run_vps "$l"; else run_pc "$l"; fi
    log "$host: ${l%% *} $(cat "$OUT/lines/${l%% *}/status" 2>/dev/null)"
  done
}
cleanup() {   # this sweep's containers, by their exact names (never a prefix: sweep `b2` must not end sweep `b2-night`)
  docker ps --format '{{.Names}}' | grep -xF -f "$OUT/containers" | xargs -r docker kill >/dev/null 2>&1
  [ "$(cat "$OUT/pc.state" 2>/dev/null)" = ok ] && { printf '%s\n' "cat > /tmp/sweep-$LABEL.names <<'NAMES'"; cat "$OUT/containers"; printf '%s\n' NAMES \
    "docker ps --format '{{.Names}}' | grep -xF -f /tmp/sweep-$LABEL.names | xargs -r docker kill >/dev/null 2>&1; rm -f /tmp/sweep-$LABEL.names; true"; } | timeout 60 "${PCSH[@]}" >/dev/null 2>&1
}
# a stopped sweep: no slot claims another line, the running containers are killed
trap 'touch "$OUT/stop"; cleanup; exit 143' INT TERM HUP
# the VPS base: the real paths (docker binds them)
mkdir -p "$B/vps"; ln -sfn "$B/tree" "$B/vps/tree"; ln -sfn "$(readlink -f "$NM")" "$B/vps/nm"; ln -sfn "$(readlink -f "$CAPTURE")" "$B/vps/capture.jsonl"; cp "$B/env.list" "$B/vps/"
pids=()
if [ "$USE_PC" = 1 ] && [ "$PC_JOBS" -ge 1 ]; then
  ( pc_setup; log "PC: $(cat "$OUT/pc.state")"
    if [ "$(cat "$OUT/pc.state")" = ok ]; then for i in $(seq 1 "$(cat "$OUT/pc.slots")"); do slot pc "$i" & done; wait; fi ) &
  pids+=($!)
else echo "down: SWEEP_PC=0" > "$OUT/pc.state"; fi
for i in $(seq 1 "$JOBS"); do slot vps "$i" & pids+=($!); done
wait "${pids[@]}"
[ -e "$OUT/stop" ] || cleanup
echo "$(( $(date +%s) - T0 ))" > "$OUT/wall_s"
python3 -I "$HERE/scripts/sim/sweep.py" report "$OUT" > "$OUT/summary.txt"
cat "$OUT/summary.txt"

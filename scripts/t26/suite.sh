#!/usr/bin/env bash
# scripts/t26/suite.sh TEST [WORLDS] [NAME=value ...]   the owner's standard run (2026-11-14): WORLDS (default 3) test worlds of the current profile, each regenerated with a NEW random seed,
# TEST run on all of them in parallel, then graded together (suite.js: success only at the test's required rate; 80 % or below = failure, 90 % = WIP, 100 % = success).
# TEST = move_a | move_b | mine_a | mine_b | place_a | place_b, or any name of scripts/ci/plan.txt (tags, place_c, build_t, container_b: their plan script). SEEDS="s1 s2 s3" gives world k the k-th seed instead of a random one (an equal-box comparison of two settings: run the
# suite twice with the same SEEDS). FIRST=k uses worlds k..k+WORLDS-1 (two suites side by side). KILL_WORLD=k passes a KILL_AT_END=1 argument to world k only. KEEP=1 reuses the running worlds (a debugging run: never evidence).
# TW_PROFILE=<name> runs it on another version. Logs and results: /mnt/data/forgeaip-play/t26/out/<RUN>/.
set -uo pipefail
. "$(dirname "${BASH_SOURCE[0]}")/profile.sh"
TEST=${1:?test}; shift; WORLDS=${1:-3}; [[ $WORLDS =~ ^[1-9]$ ]] && shift || WORLDS=3
# the script: scripts/t26/TEST.js, else the plan's script of that name (scripts/ci/plan.txt: tags -> ../ci/tags.js, container_b -> ../native/container_b.js)
SCRIPT=$TEST.js; [ -f "$TW_REPO/scripts/t26/$SCRIPT" ] || SCRIPT=$(awk -v t="$TEST" '$1 == t { print $2 }' "$TW_REPO/scripts/ci/plan.txt")
[[ $TEST =~ ^[a-z_]{1,24}$ && -n $SCRIPT && -f $TW_REPO/scripts/t26/$SCRIPT ]] || { echo "no test $TEST (scripts/t26/$TEST.js or a scripts/ci/plan.txt name)" >&2; exit 2; }
export SPEED=${SPEED:-$(tw_speed "$TEST")}             # the test's game speed (profile, SPEED-v1.md); up.sh sets it on every new world
RUN=${RUN:-$TEST-$TW_TAG-$(date +%m%d-%H%M)}; F=${FIRST:-1}; LIST=$(seq "$F" $((F + WORLDS - 1))); OUT=$TW_HOME/out/$RUN; mkdir -p "$OUT"
echo "$TW_PROFILE" > "$OUT/profile.txt"; echo "$SPEED" > "$OUT/speed.txt"
if [ "${KEEP:-0}" != 1 ]; then i=0; read -ra SD <<< "${SEEDS:-}"; for N in $LIST; do S=(); [ -n "${SD[$i]:-}" ] && S=(--seed "${SD[$i]}"); i=$((i + 1)); "$TW_REPO/scripts/t26/up.sh" "$N" --new "${S[@]}" > "$OUT/up-w$N.log" 2>&1 & done; wait; fi
UP=""; for N in $LIST; do if [ "${KEEP:-0}" = 1 ] || grep -q " up " "$OUT/up-w$N.log" 2>/dev/null; then grep -h " up " "$OUT/up-w$N.log" 2>/dev/null; UP="$UP $N"; else echo "world $N did not come up: $(tail -n 1 "$OUT/up-w$N.log" 2>/dev/null)"; fi; done
for N in $UP; do A=(); for X in "$@"; do [[ $X == KILL_AT_END=* && -n "${KILL_WORLD:-}" && $N != "$KILL_WORLD" ]] || A+=("$X"); done          # KILL_WORLD=3: KILL_AT_END reaches that world only
  "$TW_REPO/scripts/t26/run.sh" "$N" "$SCRIPT" RUN="$RUN" "${A[@]}" > "$OUT/$TEST-w$N.log" 2>&1 & done; wait
docker run --rm --network none -v "$TW_REPO":/app:ro -v "$TW_HOME/out":/out -w /app "$NODE_IMG" node scripts/t26/suite.js "/out/$RUN" "$TEST" | tee "$OUT/verdict.txt"

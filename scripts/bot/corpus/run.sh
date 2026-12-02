#!/usr/bin/env bash
# scripts/bot/corpus/run.sh SLOT NAME [NAME ...]   record corpus runs (docs/proposed/bot-rust/corpus.md) on test world SLOT, one after the other, each on a NEW world of its fixed seed.
# NAME: a test of scripts/ci/plan.txt (its script, seed, cap and arguments from there, at the profile's game speed for it), or `ironfarm` (build_t.js, iron-farm-34, 8 bots,
# LIMIT_MIN=20, seed -4836043745211547969, SITE_BOX=14,76,8: BUILD-v2's fixed situation). The bots run this checkout with the recorder; each run ends in
# /mnt/data/forgeaip-play/corpus/<run>/ (the bot files, harness.log, the harness's report) and one line of README.txt there. The world is purged afterwards.
# CORPUS_DEST=dir: record into another directory (a branch's recordings go to /mnt/data/forgeaip-play/corpus-pending/<label>: BOT-RUST-v1 section 8).
# Every run also loads cpu.js (the process's CPU and wall time at exit, in harness.log). NOREC=1: the same run without the recorder (a control for its overhead; README rec=off).
set -uo pipefail
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")/../../.." && pwd)
. "$HERE/scripts/t26/profile.sh"
SLOT=${1:?slot}; shift
C=${CORPUS_DEST:-/mnt/data/forgeaip-play/corpus}; OUT=/mnt/data/forgeaip-play/t26/out; mkdir -p "$C/logs"
SHA=$(git -C "$HERE" rev-parse --short=8 HEAD)
kill_runs() { for c in $(docker ps --format '{{.Names}}' | grep "^live-$TW_TAG-$SLOT-"); do docker kill "$c" >/dev/null 2>&1; done; }
for NAME in "$@"; do
  if [ "$NAME" = ironfarm ]; then sc=build_t.js; seed=-4836043745211547969; cap=35; args="BOTS=8 LIMIT_MIN=20 SITE_BOX=14,76,8"; sp=$(tw_speed build_t)
  else
    l=$(grep -v '^\s*#' "$HERE/scripts/ci/plan.txt" | awk -v n="$NAME" '$1 == n' | head -1); [ -n "$l" ] || { echo "no test $NAME in plan.txt" >&2; continue; }
    read -r _ sc seed cap args <<< "$l"; sp=$(tw_speed "$NAME")
  fi
  RUN=corpus-$(date +%m%d-%H%M)-$NAME; NA=--require=./scripts/bot/corpus/record.js
  # the crew claims' sampling (FORMAT 8, record.js hookCrews): CREW_FIRST, CREW_EVERY, CREW_MAX from this environment to the harness
  for v in CREW_FIRST CREW_EVERY CREW_MAX; do [ -n "${!v:-}" ] && args="$args $v=${!v}"; done
  if [ "${NOREC:-0}" = 1 ]; then RUN=control-$(date +%m%d-%H%M)-$NAME; NA=; fi
  if ! SPEED=$sp "$HERE/scripts/t26/up.sh" "$SLOT" --new --seed "$seed" > "$C/logs/up-$RUN.log" 2>&1; then echo "$NAME: world $SLOT did not come up" >&2; continue; fi
  t0=$(date +%s)
  # shellcheck disable=SC2086
  timeout --kill-after=30 "$((cap * 60))" env REPO="$HERE" "$HERE/scripts/t26/run.sh" "$SLOT" "$sc" BOT_RUNTIME=js RUN="$RUN" "NODE_ARGS=--require=./scripts/bot/corpus/cpu.js $NA" $args > "$C/logs/$RUN.log" 2>&1; rc=$?
  kill_runs
  wall=$(( $(date +%s) - t0 ))
  D=$C/$RUN; rm -rf "$D"; mv "$OUT/corpus/$RUN" "$D" 2>/dev/null || mkdir -p "$D"
  cp "$C/logs/$RUN.log" "$D/harness.log"; [ -d "$OUT/$RUN" ] && cp -r "$OUT/$RUN" "$D/report"
  verdict=$(grep -hE "trials passed|PASS|FAIL|verdict" "$D/harness.log" | tail -1 | tr -s ' \t' ' ' | cut -c1-140)
  fmt=$(python3 -I -c 'import gzip, json, sys; print(json.loads(gzip.open(sys.argv[1], "rt").readline())["format"])' "$D/@process.evl.gz" 2>/dev/null || echo -)
  cpu=$(grep -ho 'cpuMs=[0-9]*' "$D/harness.log" | tail -1)
  bots=$(find "$D" -name '*.evl.gz' ! -name '@process.evl.gz' | wc -l); size=$(du -sh "$D" | cut -f1)
  { flock 9; printf '%s\ttest=%s\tseed=%s\tspeed=x%s\targs=%s\texit=%s\twall=%ss\tconnections=%s\tsize=%s\tcommit=%s\tformat=%s\trec=%s\t%s\tverdict=%s\n' "$RUN" "$NAME" "$seed" "$sp" "$args" "$rc" "$wall" "$bots" "$size" "$SHA" "$fmt" "$([ -n "$NA" ] && echo on || echo off)" "${cpu:-cpuMs=?}" "${verdict:-?}" >> "$C/README.txt"; } 9>"$C/.lock"
  echo "$RUN exit $rc ${wall}s $size: $verdict"
done
"$HERE/scripts/t26/down.sh" "$SLOT" --purge >/dev/null 2>&1

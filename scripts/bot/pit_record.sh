#!/usr/bin/env bash
# scripts/bot/pit_record.sh SLOT LABEL [VAR=value ...]: one mine_b corpus run (scripts/ci/plan.txt's seed and arguments, plus VAR=value: METHOD=sweep|rows|expert, DEPTH ...)
# with the FORMAT 8 recorder (scripts/bot/corpus/record.js) on test world SLOT, a NEW world of the seed at the profile's speed for mine_b, into
# /mnt/data/forgeaip-play/corpus-pending/pits2/corpus-<time>-mine_b-<label>/ (BOT-RUST-v1 section 8: a branch's recordings stay pending) with a README.txt line
# as scripts/bot/corpus/run.sh writes it. The world is purged afterwards; the harness container is killed by name.
set -uo pipefail
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
. "$HERE/scripts/t26/profile.sh"
SLOT=${1:?slot}; LABEL=${2:?label}; shift 2
[[ $SLOT =~ ^[1-9]$ && $LABEL =~ ^[a-z0-9-]{1,16}$ ]] || { echo "bad SLOT or LABEL" >&2; exit 2; }
C=${CORPUS_DEST:-/mnt/data/forgeaip-play/corpus-pending/pits2}; OUT=/mnt/data/forgeaip-play/t26/out; mkdir -p "$C/logs"
SHA=$(git -C "$HERE" rev-parse --short=8 HEAD)
l=$(grep -v '^\s*#' "$HERE/scripts/ci/plan.txt" | awk '$1 == "mine_b"' | head -1); read -r _ sc seed cap args <<< "$l"; sp=$(tw_speed mine_b)
RUN=corpus-$(date +%m%d-%H%M)-mine_b-$LABEL
SPEED=$sp "$HERE/scripts/t26/up.sh" "$SLOT" --new --seed "$seed" > "$C/logs/up-$RUN.log" 2>&1 || { echo "world $SLOT did not come up" >&2; exit 1; }
t0=$(date +%s)
# shellcheck disable=SC2086
timeout --kill-after=30 "$((cap * 60))" env REPO="$HERE" "$HERE/scripts/t26/run.sh" "$SLOT" "$sc" BOT_RUNTIME=js RUN="$RUN" "NODE_ARGS=--require=./scripts/bot/corpus/cpu.js --require=./scripts/bot/corpus/record.js" $args "$@" > "$C/logs/$RUN.log" 2>&1; rc=$?
for c in $(docker ps --format '{{.Names}}' | grep "^live-$TW_TAG-$SLOT-"); do docker kill "$c" >/dev/null 2>&1; done
wall=$(( $(date +%s) - t0 ))
D=$C/$RUN; rm -rf "$D"; mv "$OUT/corpus/$RUN" "$D" 2>/dev/null || mkdir -p "$D"
cp "$C/logs/$RUN.log" "$D/harness.log"; [ -d "$OUT/$RUN" ] && cp -r "$OUT/$RUN" "$D/report"
verdict=$(grep -hE "trials passed|PASS|FAIL" "$D/harness.log" | tail -1 | tr -s ' \t' ' ' | cut -c1-140)
bots=$(find "$D" -name '*.evl.gz' ! -name '@process.evl.gz' | wc -l); size=$(du -sh "$D" | cut -f1)
{ flock 9; printf '%s\ttest=mine_b\tseed=%s\tspeed=x%s\targs=%s\texit=%s\twall=%ss\tconnections=%s\tsize=%s\tcommit=%s\tformat=8\trec=on\tverdict=%s\n' "$RUN" "$seed" "$sp" "$args $*" "$rc" "$wall" "$bots" "$size" "$SHA" "${verdict:-?}" >> "$C/README.txt"; } 9>"$C/.lock"
"$HERE/scripts/t26/down.sh" "$SLOT" --purge >/dev/null 2>&1
echo "$RUN exit $rc ${wall}s $size: $verdict"

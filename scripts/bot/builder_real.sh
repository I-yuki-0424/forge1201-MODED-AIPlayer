#!/usr/bin/env bash
# scripts/bot/builder_real.sh SLOT LABEL [TEST=place_c]: a builder test, default place_c (scripts/ci/plan.txt: seed 8905895637385764084, BOTS=3 LIMIT_MIN=15) with BOT_RUNTIME=rust on a NEW world of its
# seed on test world SLOT (at the profile's game speed for place_c), this checkout's host binary (scripts/bot/build.sh first); the log to
# /mnt/data/forgeaip-play/t26/out/builder-ab/<label>.log. The world is purged afterwards (scripts/t26/down.sh SLOT --purge). The JS side of the A/B is
# scripts/bot/corpus/run.sh SLOT place_c (a corpus recording, CORPUS_DEST=/mnt/data/forgeaip-play/corpus-pending/builder2).
set -uo pipefail
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
. "$HERE/scripts/t26/profile.sh"
SLOT=${1:?slot}; LABEL=${2:?label}; TEST=${3:-place_c}
[[ $SLOT =~ ^[1-9]$ && $LABEL =~ ^[a-z0-9-]{1,40}$ && $TEST =~ ^[a-z_]{1,20}$ ]] || { echo "bad SLOT or LABEL" >&2; exit 2; }
read -r _ sc seed cap args < <(grep -E "^$TEST\s" "$HERE/scripts/ci/plan.txt")
OUT=/mnt/data/forgeaip-play/t26/out/builder-ab; mkdir -p "$OUT"
SPEED=$(tw_speed "$TEST") "$HERE/scripts/t26/up.sh" "$SLOT" --new --seed "$seed" > "$OUT/$LABEL-up.log" 2>&1 || { echo "world $SLOT did not come up" >&2; exit 1; }
t0=$(date +%s)
# shellcheck disable=SC2086
timeout --kill-after=30 "$((cap * 60))" env REPO="$HERE" "$HERE/scripts/t26/run.sh" "$SLOT" "$sc" BOT_RUNTIME=rust RUN="builder-$LABEL" $args > "$OUT/$LABEL.log" 2>&1; rc=$?
for c in $(docker ps --format '{{.Names}}' | grep "^live-$TW_TAG-$SLOT-"); do docker kill "$c" >/dev/null 2>&1; done
"$HERE/scripts/t26/down.sh" "$SLOT" --purge > "$OUT/$LABEL-down.log" 2>&1
echo "$LABEL slot $SLOT: exit $rc, $(( $(date +%s) - t0 )) s: $(grep -h "trials passed" "$OUT/$LABEL.log" | tail -1 | cut -c1-160)"
exit $rc

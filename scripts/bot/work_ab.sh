#!/usr/bin/env bash
# scripts/bot/work_ab.sh SLOT RUNTIME TEST [TEST ...]: plan tests (scripts/ci/plan.txt: script, fixed seed, cap, arguments) on test world SLOT, each on a NEW world of its
# seed at the profile's speed for it, with BOT_RUNTIME=RUNTIME (rust: this checkout's rust/aipbot/bin/aipbot, scripts/bot/build.sh first; js: the JS bot of this
# checkout). The A/B of docs/proposed/bot-rust/work-bot.md section 8. Logs: /mnt/data/forgeaip-play/t26/out/wab-<runtime>-<test>-<time>.log, one summary line each
# in /mnt/data/forgeaip-play/t26/out/wab-summary.txt. The world is purged afterwards; the harness containers are killed by name.
set -uo pipefail
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
. "$HERE/scripts/t26/profile.sh"
SLOT=${1:?slot}; RT=${2:?rust|js}; shift 2
[[ $SLOT =~ ^[1-9]$ && $RT =~ ^(rust|js)$ ]] || { echo "bad SLOT or RUNTIME" >&2; exit 2; }
OUT=/mnt/data/forgeaip-play/t26/out
kill_runs() { for c in $(docker ps --format '{{.Names}}' | grep "^live-$TW_TAG-$SLOT-"); do docker kill "$c" >/dev/null 2>&1; done; }
for NAME in "$@"; do
  l=$(grep -v '^\s*#' "$HERE/scripts/ci/plan.txt" | awk -v n="$NAME" '$1 == n' | head -1); [ -n "$l" ] || { echo "no test $NAME" >&2; continue; }
  read -r _ sc seed cap args <<< "$l"; sp=$(tw_speed "$NAME")
  log=$OUT/wab-$RT-$NAME-$(date +%m%d-%H%M%S).log
  if ! SPEED=$sp "$HERE/scripts/t26/up.sh" "$SLOT" --new --seed "$seed" > "$log.up" 2>&1; then echo "$NAME: world $SLOT did not come up" >&2; continue; fi
  t0=$(date +%s)
  # shellcheck disable=SC2086
  timeout --kill-after=30 "$((cap * 60))" env REPO="$HERE" "$HERE/scripts/t26/run.sh" "$SLOT" "$sc" "BOT_RUNTIME=$RT" REPLAY=0 $args > "$log" 2>&1; rc=$?
  kill_runs
  v=$(grep -hE "trials passed|PASS|FAIL" "$log" | tail -1 | tr -s ' \t' ' ' | cut -c1-200)
  line="$(date +%m%d-%H%M) $NAME $RT slot=$SLOT seed=$seed exit=$rc wall=$(( $(date +%s) - t0 ))s commit=$(git -C "$HERE" rev-parse --short=8 HEAD) $v"
  echo "$line" | tee -a "$OUT/wab-summary.txt"
  "$HERE/scripts/t26/down.sh" "$SLOT" --purge > /dev/null 2>&1
done

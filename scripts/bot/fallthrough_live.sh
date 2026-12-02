#!/usr/bin/env bash
# scripts/bot/fallthrough_live.sh SLOT LABEL TEST [TEST ...]   the JS fall-through's live check (docs/proposed/bot-rust/act.md "The JS fall-through"): each TEST of
# scripts/ci/plan.txt on a NEW world of its fixed seed at the profile's speed for it, with the corpus recorder, written to /mnt/data/forgeaip-play/tmp/fallthrough/<LABEL>-<TEST>/
# (NOT the corpus: the act L2 test reads every file there). Then per bot file: the server's teleports (inbound `position` after the spawn's) and its ticks.
# The world is purged afterwards. The bots run REPO (default this checkout; the "before" run: a copy holding the old src/core/aipcore.wasm); the world and harness
# scripts and node_modules come from the main checkout (a worktree has no node_modules).
set -uo pipefail
HERE=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
MAIN=${MAIN:-$(dirname "$(cd "$HERE" && cd "$(git rev-parse --git-common-dir)" && pwd)")}
BOTS=${REPO:-$HERE}
# NOREC=1: without the recorder (the place_a x4 flake shows mostly without it: corpus README control-* runs); then only the verdict and the reflex falls are counted
NA=--require=./scripts/bot/corpus/record.js; [ "${NOREC:-0}" = 1 ] && NA=
. "$HERE/scripts/t26/profile.sh"
SLOT=${1:?slot}; LABEL=${2:?label}; shift 2
C=/mnt/data/forgeaip-play/tmp/fallthrough; OUT=/mnt/data/forgeaip-play/t26/out; mkdir -p "$C"
kill_runs() { for c in $(docker ps --format '{{.Names}}' | grep "^live-$TW_TAG-$SLOT-"); do docker kill "$c" >/dev/null 2>&1; done; }
for NAME in "$@"; do
  l=$(grep -v '^\s*#' "$HERE/scripts/ci/plan.txt" | awk -v n="$NAME" '$1 == n' | head -1); [ -n "$l" ] || { echo "no test $NAME in plan.txt" >&2; continue; }
  read -r _ sc seed cap args <<< "$l"; sp=$(tw_speed "$NAME")
  RUN=ft-$LABEL-$(date +%m%d-%H%M%S)-$NAME
  if ! SPEED=$sp "$MAIN/scripts/t26/up.sh" "$SLOT" --new --seed "$seed" > "$C/up-$RUN.log" 2>&1; then echo "$NAME: world $SLOT did not come up" >&2; continue; fi
  t0=$(date +%s)
  # shellcheck disable=SC2086
  timeout --kill-after=30 "$((cap * 60))" env REPO="$BOTS" "$MAIN/scripts/t26/run.sh" "$SLOT" "$sc" BOT_RUNTIME=js RUN="$RUN" "NODE_ARGS=$NA" $args > "$C/$RUN.log" 2>&1; rc=$?
  kill_runs
  D=$C/$RUN; rm -rf "$D"; mv "$OUT/corpus/$RUN" "$D" 2>/dev/null || mkdir -p "$D"; cp "$C/$RUN.log" "$D/harness.log"
  verdict=$(grep -hE "trials passed|PASS|FAIL|verdict" "$D/harness.log" | tail -1 | tr -s ' \t' ' ' | cut -c1-140)
  echo "$RUN speed=x$sp exit=$rc wall=$(( $(date +%s) - t0 ))s verdict: $verdict"
  grep -hE "reflex fall \(|\] FAIL " "$D/harness.log" | sed -E 's/"said".*//; s/^/  /' | cut -c1-200
  python3 -I - "$D" <<'EOF'
import gzip, json, os, sys
d = sys.argv[1]
for f in sorted(os.listdir(d)):
    if not f.endswith('.evl.gz') or f.startswith('@'): continue
    tp = ticks = 0; first = None
    try:
        for line in gzip.open(os.path.join(d, f), 'rt'):
            e = json.loads(line)
            if e['e'] == 'in' and e.get('n') == 'position': tp += 1
            elif e['e'] == 'tick': ticks += 1
    except (EOFError, OSError, ValueError) as x: print(f'  {f}: read stopped ({x})')
    print(f'  {f}: server teleports after the spawn {max(tp - 1, 0)}, ticks {ticks}')
EOF
done
"$MAIN/scripts/t26/down.sh" "$SLOT" --purge >/dev/null 2>&1

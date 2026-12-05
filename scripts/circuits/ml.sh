#!/usr/bin/env bash
# scripts/circuits/ml.sh <label> <blueprint.litematic>... [-- run.py args, e.g. --leave-out d02]
# The learned classifier (docs/proposed/CIRCUIT-CLASSES-v1.md section 6) on a label's samples: `aipbot circuits cells` turns the samples, the
# background (the non-storage blueprints in tests/fixtures) and each target into normalised cells under /mnt/data/forgeaip-play/labels/cells,
# then circuits_ml.run trains, calibrates and reports per target (JSON on stdout, also cells/<label>.report.json). Python stdlib only.
# Use AIPBOT=<static binary> to skip a VPS build (scripts/circuits/label.sh does the same).
set -euo pipefail
R=$(cd "$(dirname "$0")/../.." && pwd); L=${1:?label}; shift
OUT=/mnt/data/forgeaip-play/labels; C=$OUT/cells; mkdir -p "$C"
B=${AIPBOT:-$R/rust/aipbot/bin/aipbot}; [ -n "${AIPBOT:-}" ] || "$R/scripts/bot/ensure.sh" >&2
[ -f "$OUT/$L.jsonl" ] || "$R/scripts/circuits/label.sh" extract "$L" >&2
"$B" circuits cells "$OUT/$L.jsonl" > "$C/$L.samples.jsonl"
# the background is rebuilt when the binary changes (the cells format follows it)
stamp=$(sha256sum "$B" | cut -c1-16); [ "$(cat "$C/bg.stamp" 2>/dev/null)" = "$stamp" ] || { rm -f "$C"/bg-*.jsonl; echo "$stamp" > "$C/bg.stamp"; }
bg=()
for f in iron-farm-34 easy-ironfarm-fixd iron-farm-34-nether-side-main; do   # not CI-build: it holds a D3 (owner 2026-12-06)
  [ -s "$C/bg-$f.jsonl" ] || "$B" circuits cells "$R/tests/fixtures/$f.litematic" > "$C/bg-$f.jsonl"; bg+=("$C/bg-$f.jsonl")
done
targets=()
while [ $# -gt 0 ] && [ "$1" != -- ]; do
  n=$(basename "$1" .litematic | tr -c 'A-Za-z0-9._\n-' _); "$B" circuits cells "$1" > "$C/t-$n.jsonl"; targets+=("$n=$C/t-$n.jsonl"); shift
done
[ "${1:-}" = -- ] && shift
cd "$R" && python3 -m circuits_ml.run --samples "$C/$L.samples.jsonl" --extract "$OUT/$L.jsonl" --bg "${bg[@]}" --target "${targets[@]}" --out "$C/$L.report.json" "$@"

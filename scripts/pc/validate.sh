#!/usr/bin/env bash
# validate.sh [FILTER MIN] : the merge gate of main's working tree (run from the repo root): tools/sim gate, the world generation oracles,
# host_sim, the whole differential catalogue in strict mode. Prints the evidence lines and ONE final line `VERDICT: OK` or `VERDICT: FAIL <what>`.
set -uo pipefail
export NAME=${NAME:-main-merge}; f=${1:-dt}; n=${2:-20}; bad=""
out=$(scripts/pc/gate.sh "$f" "$n" 2>&1); echo "$out" | tail -6; echo "$out" | grep -q 'GATE: ok' || bad="$bad gate"
out=$(DIRTY=1 scripts/pc/rust.sh run 'cd tools/sim; cargo +1.99.1 test --release -q wg6_oracle -- --nocapture 2>&1 | grep "^ORACLE served 42" || true; cargo +1.99.1 test --release -q wg7_oracle -- --nocapture 2>&1 | grep "ORACLE wg-all total" || true; cd ../../rust/aipbot; cargo +1.99.1 test -q --test host_sim 2>&1 | tail -3' 2>&1); echo "$out" | grep -q 'test result' || { sleep 90; out=$(DIRTY=1 scripts/pc/rust.sh run 'cd tools/sim; cargo +1.99.1 test --release -q wg6_oracle -- --nocapture 2>&1 | grep "^ORACLE served 42" || true; cargo +1.99.1 test --release -q wg7_oracle -- --nocapture 2>&1 | grep "ORACLE wg-all total" || true; cd ../../rust/aipbot; cargo +1.99.1 test -q --test host_sim 2>&1 | tail -3' 2>&1); }
echo "$out" | cut -c1-110
echo "$out" | grep -q 'ORACLE served 42 25/25 chunks exact' || bad="$bad served-overworld"
echo "$out" | grep -q 'ORACLE served 42 9/9 chunks exact (42-nether' || bad="$bad served-nether"
echo "$out" | grep -Eq 'ORACLE wg-all total ([0-9]+)/\1 \(([0-9]+)/\2\) 100' || bad="$bad wg-all"
echo "$out" | grep -q 'test result: ok. 2 passed' || bad="$bad host_sim"
out=$(STRICT=1 scripts/dt/run.sh --all 2>&1 | grep -E "DIFF|scenarios behave" | cut -c1-200); echo "$out" | tail -1
# every differing scenario must be listed in tools/sim/dt/KNOWN_DIFF.txt (ids, # comments); listed ones that are identical now are named
known=$(grep -v '^#' tools/sim/dt/KNOWN_DIFF.txt 2>/dev/null | awk 'NF{print $1}' | sort -u); diff=$(echo "$out" | awk '/ DIFF /{print $1}' | sort -u)
new=$(comm -13 <(echo "$known") <(echo "$diff") | xargs); gone=$(comm -23 <(echo "$known") <(echo "$diff") | xargs)
echo "$out" | grep -q "scenarios behave the same" || bad="$bad dt-run"
[ -n "$new" ] && { echo "DT unexpected differences: $new"; echo "$out" | grep -E "^($(echo $new | tr ' ' '|')) " ; bad="$bad dt"; }
[ -n "$gone" ] && echo "DT now identical (remove from KNOWN_DIFF.txt): $gone"
[ -z "$bad" ] && echo "VERDICT: OK" || echo "VERDICT: FAIL$bad"

#!/usr/bin/env bash
# scripts/pc/gate.sh FILTER MIN: the acceptance gate of an engine unit, run on the owner's PC from a worktree: tools/sim builds without warnings, its tests pass, at least MIN tests match FILTER, rust/aipbot builds.
set -euo pipefail
f=$1; n=$2
DIRTY=1 scripts/pc/rust.sh run "cd tools/sim
if cargo +1.99.1 build --release -q 2>&1 | grep -E '^(warning|error)'; then echo GATE: build warnings or errors; exit 1; fi
cargo +1.99.1 test --release -q > /tmp/gate-\$\$.log 2>&1 || { grep -E 'FAILED|panicked|error' /tmp/gate-\$\$.log | head -30; echo GATE: tests fail; exit 1; }
k=\$(cargo +1.99.1 test --release -q -- --list 2>/dev/null | grep -c -- '$f.*: test' || true)
[ \"\$k\" -ge $n ] || { echo GATE: only \$k tests match $f, need $n; exit 1; }
cd ../../rust/aipbot && cargo +1.99.1 build -q 2>&1 | tail -5
echo GATE: ok \$k tests match $f"

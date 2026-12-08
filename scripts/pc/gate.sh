#!/usr/bin/env bash
# scripts/pc/gate.sh FILTER MIN: the acceptance gate of an engine unit, run on the owner's PC from a worktree: tools/sim builds without warnings, its tests pass, at least MIN tests match FILTER, rust/aipbot builds.
# Tests of rust/aipbot's lib whose names contain FILTER are run and counted too (TASK-20261208-094: units of the bot host).
set -euo pipefail
f=$1; n=$2
DIRTY=1 scripts/pc/rust.sh run "cd tools/sim
if cargo +1.99.1 build --release -q 2>&1 | grep -E '^(warning|error)'; then echo GATE: build warnings or errors; exit 1; fi
cargo +1.99.1 test --release -q > /tmp/gate-\$\$.log 2>&1 || { grep -E 'FAILED|panicked|error' /tmp/gate-\$\$.log | head -30; echo GATE: tests fail; exit 1; }
k=\$(cargo +1.99.1 test --release -q -- --list 2>/dev/null | grep -c -- '$f.*: test' || true)
cd ../../rust/aipbot && cargo +1.99.1 build -q 2>&1 | tail -5
# rust/aipbot's lib tests whose names contain FILTER count too, and must pass (a unit of the bot host, e.g. clock094)
kb=0; if grep -rqF -- '$f' src; then kb=\$(cargo +1.99.1 test -q --lib -- --list 2>/dev/null | grep -c -- '$f.*: test' || true); fi
if [ \"\$kb\" -gt 0 ]; then cargo +1.99.1 test -q --lib -- '$f' > /tmp/gate-bot-\$\$.log 2>&1 || { grep -E 'FAILED|panicked|error' /tmp/gate-bot-\$\$.log | head -30; echo GATE: rust/aipbot $f tests fail; exit 1; }; fi
k=\$((k + kb))
[ \"\$k\" -ge $n ] || { echo GATE: only \$k tests match $f, need $n; exit 1; }
echo GATE: ok \$k tests match $f \(rust/aipbot: \$kb\)"

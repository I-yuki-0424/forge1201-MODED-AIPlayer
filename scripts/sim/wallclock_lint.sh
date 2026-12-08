#!/usr/bin/env bash
# scripts/sim/wallclock_lint.sh: no wall clock on the simulated path (TASK-20261208-094, unit clock, docs/proposed/sim-real/unit-clock.md).
# Fails (exit 1, listing file:line) on every Instant::now / SystemTime::now / thread::sleep in rust/aipbot/src or tools/sim/src outside
# test and bench code that is neither the host's clock abstraction (rust/aipbot/src/host/sched.rs: Clocks, sched::now_real / now_wall)
# nor marked `// wall: <reason>` on the same line or in the three lines above it (rustfmt moves trailing comments), nor in a file marked
# `//! wall-file: <reason>` in its first 40 lines (a file that never runs on the simulated path: printed).
# Skipped as test/bench code: files named tests.rs, *_tests.rs, *_test.rs, *bench*.rs, anything under a tests/ or benches/ directory, and
# the rest of a file from its first `#[cfg(test)]` that marks a `mod` (the test module at the end).
set -euo pipefail
root=$(git -C "$(dirname "$0")" rev-parse --show-toplevel)
cd "$root"
# the clock abstraction itself
ABSTRACTION=(rust/aipbot/src/host/sched.rs)
# listed exceptions: path|why (each is printed; owned by another unit for now)
EXCEPT=("rust/aipbot/src/net/mod.rs|net/mod.rs batch_start (unit chunks)")
skip() {
  local f=$1 a e
  for a in "${ABSTRACTION[@]}"; do [ "$f" = "$a" ] && return 0; done
  for e in "${EXCEPT[@]}"; do [ "$f" = "${e%%|*}" ] && return 0; done
  case "$f" in
    */tests/*|*/benches/*|*/tests.rs|*_tests.rs|*_test.rs|*bench*.rs) return 0 ;;
  esac
  return 1
}
bad=0
while IFS= read -r f; do
  skip "$f" && continue
  # a whole file off the simulated path (a live-server command, an old file-IPC runner): `// wall-file: <reason>` in its first 40 lines
  wf=$(head -40 "$f" | grep -m1 -oE '//!? wall-file: .+' || true)
  if [ -n "$wf" ]; then echo "wallclock_lint: file ${f#*/src/} (${wf#*wall-file: })"; continue; fi
  out=$(awk -v F="$f" '
    # the test module: `#[cfg(test)]` (other attributes may follow) and then `mod`; a `#[cfg(test)]` on any other item stops nothing
    pend && /^[[:space:]]*#\[/ { h[NR % 4] = $0; next }
    pend && /^[[:space:]]*(pub(\([a-z]+\))? )?mod / { exit }
    { pend = 0 }
    /^[[:space:]]*#\[cfg\(test\)\][[:space:]]*$/ { pend = 1; h[NR % 4] = $0; next }
    { h[NR % 4] = $0 }
    /(Instant::now|SystemTime::now|thread::sleep)[[:space:]]*\(/ {
      code = $0; sub(/^[[:space:]]*\/\/.*/, "", code); if (code == "") next
      ok = ($0 ~ /\/\/ wall: [^ ]/)
      for (k = 1; k <= 3 && !ok; k++) if (NR - k > 0 && h[(NR - k) % 4] ~ /\/\/ wall: [^ ]/) ok = 1
      if (!ok) print F ":" NR ": " $0
    }' "$f")
  if [ -n "$out" ]; then printf '%s\n' "$out"; bad=1; fi
done < <(git ls-files -co --exclude-standard -- 'rust/aipbot/src/*.rs' 'tools/sim/src/*.rs' | sort)
for e in "${EXCEPT[@]}"; do echo "wallclock_lint: exception ${e#*|}"; done
if [ $bad = 1 ]; then
  echo "wallclock_lint: FAIL: wall clock above outside the host's clock (host/sched.rs) and without a '// wall: <reason>' mark"
  exit 1
fi
echo "wallclock_lint: ok"

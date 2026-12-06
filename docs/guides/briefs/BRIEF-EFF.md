# Rules for the efficiency units (owner 2026-12-06: "review the entire source, find inefficient code, fix it"; efficiency = load, speed, behaviour)

Read BRIEF-COMMON.md in this folder first for how builds and tests run (ONLY on the owner's PC through scripts/pc/rust.sh and
scripts/pc/gate.sh, never cargo on this VPS; foreground only; commit on your own branch; no progress messages). You are not porting
vanilla code: you make existing code cheaper WITHOUT changing what it computes.

- Measure first. Before changing anything, build a repeatable measurement for your scope (a `#[test] #[ignore]` bench or a small CLI
  subcommand that prints one line starting with `BENCH ` per case: name, iterations, ns or ms per unit, allocations or peak RSS where
  cheap to get) and record the baseline. On the PC `perf` may be missing: use timers around phases, counters, and
  `cargo +1.99.1 build --release` with debug symbols plus `perf record`/`perf report --stdio` if `perf` exists (check with `which perf`).
  Fix what the numbers say is hot, largest first; re-measure after each fix; keep a fix only if it wins measurably. Report before/after.
- What to look for: work repeated every tick that could be done on change (whole-level or whole-inventory scans, rebuilding maps or
  strings, sorting, re-parsing data tables, cloning large structures, formatting in hot paths), O(n^2) where n grows with bots, mobs,
  chunks or blueprint size, HashMap with String keys in hot paths, Vec<Vec<..>> where a flat array fits, needless heap allocation per
  call, locks held across work, unbounded growth of logs or caches (memory), busy waiting or short sleeps (idle CPU), and behavioural
  waste (an agent redoing work it just did, re-planning with unchanged inputs, walking to recompute what it knew).
- HARD RULES: results must not change. Every existing test passes unchanged; the bot host's determinism test
  rust/aipbot/tests/host_sim.rs (byte-identical run) and, for tools/sim, the world generation oracle test (`wg7_oracle`, prints
  `ORACLE wg-all total ... 100 %`) stay green. Random draws keep their order and count: never reorder iteration that feeds a random
  or a packet order. No `unsafe`, no new dependencies (both crates are std only), no speculative rewrites: small, local, readable.
- Do not touch files outside your scope (your brief lists it): other units edit tools/sim/src/serve/** and others in parallel; keep your
  diffs small and local so they merge cleanly. Do not reformat.
- Write docs/proposed/efficiency/unit-<id>.md: the measurement method, the table before/after per fix, what you looked at and left
  alone and why, and a list of further candidates you did not have time for (file:line, expected gain). Commit it.
- Commit format `TASK:20261206-093 perf: <what> (unit <id>): <measured gain>` ending with
  `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`. Return once, with: commits, the before/after table, tests run, what is left.

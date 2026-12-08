# Unit b4tool: live CI next to simulated CI, test by test (TASK-20261208-094, item B4)

`scripts/ci/b4.js` is one command that prints, for each test, whether a real-server CI run and a simulated CI run used the same seed, gave the same verdict, and how their numbers differ.

## Usage

```bash
O=/mnt/data/forgeaip-play/t26/out
docker run --rm --network none -v "$PWD":/w:ro -v $O:/out:ro -w /w node:20-slim node scripts/ci/b4.js /out/ci-<id> /out/simci-<id>
```

- First argument: the folder of a `scripts/ci/regress.sh` run. Second: the folder of a `scripts/sim/ci.sh` run. Each holds `run.env` and `tests.txt`; the results are read from
  `ci-<id>-fixed/` (and `-random/`) next to it, for both kinds of run (a simulated run writes there too, as world 0).
- It is a report: exit 0 whatever it says. Exit 2 when an input cannot be read (no run folder, no `run.env` or `tests.txt`, a cut result file, wrong arguments).
  A test that ran but wrote no result file is `no_result`, not an error.
- Test: `tests/test_b4_compare_pure.js`, on small extracts of real runs in `tests/fixtures/b4/` (only the keys the tool reads).

## What is compared

Rows are paired by test name and seed; a test whose seeds differ is paired by name and kind and marked `OTHER`. Verdicts are `history.js`'s: `pass` (ran, every trial ok), `fail`,
`no_result`, `skipped`, `no_world`. `B4: N/M tests same verdict` counts only rows with the same seed that ran on both sides; one-sided rows, other seeds, skipped tests and rows with
no report on either side are listed and counted in the `not counted` line.

Each number is `real|sim`, summed over the test's trials; `-` or a missing column means the test does not report it.

| column | source in the result file (per trial `detail`) |
|---|---|
| `passed` | trials ok / trials |
| `fails` | one reason per failed trial: `said.reason`, a failed step, `run.ended`, the build `state`, else what was left over (`dirty_layers`, `wrong_cells`, ...) |
| `deaths` | `deaths`, builds: `status.stats.deaths` |
| `wrong` | sum of `wrongBy`, else `wrong` (history.js's rule) |
| `contents_wrong` | `contents.wrong` of `contents.checked` |
| `temps_left` | `temps.left`, else `tempScanLeft` |
| `temps_placed` | temporary blocks the crew put down (`status.temps.n.placed`) |
| `placed` | blocks of the build the crew placed (`status.stats.placed`) |
| `dirty_layers` | `mine_b` |
| `done_s` | arrival or finish time of the PASSED trials (`sec`, else `minutes` x 60), shortest..longest; `place_b` reports none |
| `test_s` | the whole test (`sec` at the top of the file) |

Times are game seconds. A real world at `/tick rate 20k` does k game seconds in one harness second, so the real side is multiplied by the tick rate of `tests.txt` (the report's own
`speed` field says 1 under the Rust host). The simulator's harness clock is the game clock, and the `20` in its `tests.txt` is pacing, not a tick rate. `test_s` includes setup waits,
some of which have a wall-time floor, so on a world above x1 it is a rough figure; `done_s` is the comparable one.

## The A4 pairs as the tool prints them today (2026-12-09, `build_ci`, seed 88088)

The live runs hold `build_ci` only, so the simulated runs' other tests are one-sided rows. The simulated runs are of neighbouring commits, not the identical ones (the pairs of
`unit-base.md`); nothing was run for this page.

```
real 1207-1752-71a97106-a4-first (71a97106, rust bots, real server)
sim  1207-1456-efc89f5f-a2-int (efc89f5f, rust bots, sim x20 rust-host pace-follow)   NOTE: not the same commit
test               seed   real      sim       agree  numbers real|sim (*_s = game seconds)
build_ci           equal  fail      fail      yes    passed 0/1|0/1  fails timeoutx1|timeoutx1  deaths 2|3  wrong 781|727  contents_wrong 22of23|23of23  temps_left 1|0  temps_placed 2672|3123  placed 1127|1162  test_s 1123|1082
not counted: 9 of 10 rows (run on one side only, another seed, or no report on either)
B4: 1/1 tests same verdict
```

```
real 1208-0647-c61ea975-a4-after-b2 (c61ea975, rust bots, real server)
sim  1208-0517-5f4413d6-b2-nw (5f4413d6, rust bots, sim x20 rust-host pace-follow)   NOTE: not the same commit
test               seed   real      sim       agree  numbers real|sim (*_s = game seconds)
build_ci           equal  fail      fail      yes    passed 0/1|0/1  fails timeoutx1|timeoutx1  deaths 3|3  wrong 774|727  contents_wrong 23of23|23of23  temps_left 16|0  temps_placed 3398|3123  placed 1124|1162  test_s 1111|1082
not counted: 9 of 10 rows (run on one side only, another seed, or no report on either)
B4: 1/1 tests same verdict
```

(The one-sided rows are cut from the two blocks above; the tool prints them.) Same verdict on both pairs; the real server leaves 47 to 54 more wrong cells (6 to 7 %), and on the
second pair 16 temporaries against 0.

## Open

- **No B4 figure for the whole plan yet.** The only live CI runs with Rust bots on disk are the two `build_ci` ones. It needs one live CI run of the full plan next to a simulated run of
  the same commit (the task's single real run).
- **T26 suite against `scripts/sim/seed_run.sh` on equal seeds is not implemented.** A suite folder has no `run.env` / `tests.txt` (its seeds are in each world's result file), and every
  `seed_run.sh` line of one test writes the same `<test>-w0.json`, so only the last survives: per-line results are in `<line>-fixed.log`, as `PASS` / `FAIL` lines cut at 700
  characters. It needs its own loader beside `loadRun` (the pairing and the printing take any run of that shape), or a different `REPORT=` per line of `seed_run.sh` (of the T26 scripts only `move_a.js` takes it today).

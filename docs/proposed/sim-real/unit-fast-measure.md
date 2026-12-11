# Fast mode and the exact speedups measured: Rust-server speed and SIM_FAST fidelity on the B2 tests (TASK-20261211-095, 2026-12-11)

This page measures what the three server units of TASK-095 (unit-fast-act.md, unit-fast-spawn.md, unit-fast-gen.md) gained on full T26 test
lines, and whether `SIM_FAST=1` keeps the B2 verdicts. The answer: the exact server runs 15 % faster with byte-identical results. Fast mode
runs move_a 38 % and mine_a 29 % faster than the old server and keeps the rates of five B2 tests. Its move_b result is not yet trusted (see below).

## Speed: the same 12 lines on three servers

Plan `/mnt/data/forgeaip-play/t26/out/t095-speed-base.txt`: the 6 move_a and 6 mine_a lines on the real B2 seeds (`real-mva-m1..m6`, `real-mna-a1..a6`),
all pinned to the VPS with `SIM_PROF=1`. Settings: `JOBS=6`, `CAP=60`, generation cache off (`SIM_GEN_CACHE_DIR=`), so every arm generates its
worlds cold. The three arms ran one after another (`/mnt/data/forgeaip-play/t095/measure.sh`). During all three, the VPS also carried another
project's process (about 4 cores) and one line of a PC-side sweep.

| server | commit | sweep wall | total wall of the 12 lines | game s / wall s, all | move_a | mine_a |
| --- | --- | --- | --- | --- | --- | --- |
| old | eb4fcebe (stage-t095-base) | 2607 s | 10494 s | 2.36x | 1.19x | 4.91x |
| new, exact | fa36159f (same bots) | 2243 s | 9104 s | 2.72x (+15 %) | 1.35x (+13 %) | 5.86x (+19 %) |
| new, `SIM_FAST=1` | fa36159f | — | 7379 s | 2.97x | 1.64x (+38 %) | 6.31x (+29 %) |

- **Old vs new exact:** all 12 lines give the same final `[det]` hash, game seconds and verdict. The gain is the exact spawn fixes of
  fast-spawn: column heights are forgotten per chunk instead of all at once, and the height scan skips empty sections.
- **Further proof of identity:** eb4fcebe and fa36159f also give equal `[det]` on 10 mine_b lines (sweeps t095-bis-stage-t095-base and t095-bis-fa36159f).
- **Fast mode changes outcomes:** a different random stream gives different game times and verdicts per line. The line `real-mna-a1`
  reached its end at game 3956 s instead of 6899 s, so the all-tests ratio mixes in different work.
- **Per-line wall on mine_a lines that run the same game time:** a2 524 -> 312 s, a3 257 -> 182 s, a4 294 -> 200 s, a5 324 -> 224 s (1.4-1.7x).

**Whole sweeps (VPS + PC, 152 lines):** the B2 plan on de4eb725 took 6197 s wall exact (t095-b2ex) and 3831 s with `SIM_FAST=1` (t095-b2fast),
1.6x the throughput. Per test, game/wall:

| test | exact | fast |
| --- | --- | --- |
| move_a | 1.3x | 2.1x |
| mine_a | 3.7x | 5.1x |
| mine_b | 23x | 30x |
| move_b | 6.3x | 9.9x |
| place_a | 1.4x | 3.0x |
| place_b | 2.6x | 6.8x |

## Fidelity: SIM_FAST vs exact on the same commit and the same 152 lines

Plan `b2plan-1210b.txt` (the 40 real B2/B1 seeds plus 112 drawn seeds, `SWEEP_SEED` 1), commit de4eb725, `CAP=60`:

| test | exact (t095-b2ex) | fast (t095-b2fast) | failure classes |
| --- | --- | --- | --- |
| mine_a | 108/120, 90 % (83-94) | 110/120, 92 % (85-95) | the same: unreachable ore and wood |
| mine_b | 17/30, 57 % (39-73) | 19/30, 63 % (46-78) | the same: dirty layers, timeouts, falls, temp blocks |
| move_a | 98/120, 82 % (74-88) | 98/120, 82 % (74-88) | the same: deaths to drowned, skeleton, creeper, zombie; segment timeouts |
| move_b | 25/30, 83 % (66-93) | 21/30, 70 % (52-83) | fast: 6 mob deaths (creeper 3, skeleton 3) vs exact 1 |
| place_a | 64/64 | 64/64 | none |
| place_b | 16/16 | 16/16 | none |

**Verdict:**
- **Usable for B2 iteration:** `SIM_FAST=1` on move_a, mine_a, mine_b, place_a and place_b. The rates are inside each other's intervals and the failure classes are the same.
- **move_b, not yet:** keep it exact until more seeds show whether fast mode raises mob encounters near a cave start. 6 vs 1 deaths in 30 trials is p ≈ 0.1: not conclusive, but it is the class the activation range could change.
- **Exact mode stays the reference.** Verdicts for the record and the differential test run in exact mode.

## Mistakes found while measuring (so they are not repeated)

- **The VPS must be quiet for a speed run.** A first measurement ran while four B2 agents built and tested Rust on the VPS (load 39-75). The move_a lines hit their wall cap, so the run was discarded.
- **Rust test builds fill the disk.** `scripts/bot/test.sh` needs about 32 GB of debug target per run. Together with stale `aip/target/<unit>` dirs (120 GB), the root fs reached 98 %.
  The knowledge-DB record of 2026-12-11 says what to delete.
- **Old sweeps are not equal-seed baselines.** sweep-b2b (12-10) drew its `test xN` seeds differently: its `mine_b-s008` is seed 7151203315788761633, today's is 6964735193559161442.
  Comparing b2b's drawn lines with today's compared different worlds. Equal-seed comparisons need both arms swept with the same plan expansion (t095-b2pre vs t095-b2ex below).
- **Cancelling a sweep leaves its PC containers running.** They keep their names, so a restarted sweep with the same label collides with them. Kill them by name on the PC (`sweep-<label>-*`) before restarting.

## B2 status after the four B2 units (equal seeds, exact mode)

The pre-B2 commit fa36159f (t095-b2pre) and the merged de4eb725 (t095-b2ex), same 152 lines:

| test | before | after | required |
| --- | --- | --- | --- |
| move_a | 93/120, 78 % | 98/120, 82 % | 100 % |
| move_b | 25/30, 83 % | 25/30, 83 % | 80 % |
| mine_a | 107/120, 89 % | 108/120, 90 % | 90 % |
| mine_b | 14/30, 47 % | 17/30, 57 % | 100 % |
| place_a | 64/64 | 64/64 | 100 % |
| place_b | 14/16, 88 % | 16/16, 100 % | 100 % |

mine_b line by line: s000, s013, q5 and q6 now pass. s007 now fails, from the b2minea merge step (bisect sweeps t095-bis-*).

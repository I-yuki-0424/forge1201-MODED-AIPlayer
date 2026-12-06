# Unit E7: the aquifer's computeSubstance with its location scan cached (tools/sim world generation)

Unit E7 of TASK-20261206-093 makes Aquifer.NoiseBasedAquifer.computeSubstance (`NoiseChunk::compute_substance` in
`tools/sim/src/wg/chunk.rs`) cheaper, which cuts the overworld NOISE stage by about 21 % of its instructions, with bit-identical results.
The world generation oracle, the served-chunk oracle, E6's digests and the bot host's byte-identical run are unchanged.
Branch `e7-aquifer`, base d7c2d49b (after unit E6). All edits are in `tools/sim/src/wg/`: chunk.rs, mod.rs and the new e7_tests.rs.

## Measurement

The bench is unit E6's `e6_bench_noise` (docs/proposed/efficiency/unit-E6.md). It runs a 4 x 4 chunk grid of seed 1082013240725284109
per dimension and prints `BENCH e6 noise <dim> ms_per_chunk=... digest=...`. The digest is an FNV hash of every block and every
post-processing mark, which includes the positions where the aquifer schedules a fluid update.

Instructions: `perf stat -x, -e instructions:u` (/usr/lib/linux-tools/6.8.0-151-generic/perf on the PC). The NOISE stage alone is
(full run - `E6_NOFILL=1` run) / 16 chunks. Each candidate's test binary was copied aside and run alternately with the one before it,
3 rounds. Counts vary by less than 0.01 % between rounds. Wall time is the minimum of the 3 rounds on a shared PC, so treat it as
indicative only. Profiles used `perf record -e instructions:u` on a build with symbols, debug info and frame pointers
(`CARGO_PROFILE_RELEASE_STRIP=false CARGO_PROFILE_RELEASE_DEBUG=2 RUSTFLAGS="-C force-frame-pointers=yes"`), and
`perf annotate` summed by source line.

Per binary, dimension and round:

```bash
E6_DIMS=$d perf stat -x, -e instructions:u ./forgeaip_sim-<hash> e6_bench_noise --ignored --nocapture --test-threads 1   # and with E6_NOFILL=1
```

## Result

BENCH e6 (NOISE stage alone, millions of instructions per chunk, 4 x 4 grid, digests equal before and after:
overworld 779a5892d8362d4a, the_nether fba1d3dcfdc4f95f, the_end 312dc79efdfcbbf1):

| dimension | before (d7c2d49b) | after (test build) | change | after, test hooks removed | change | wall ms before | after |
|---|---:|---:|---:|---:|---:|---:|---:|
| overworld | 136.57 | 106.53 | -22.0 % | 108.29 | -20.7 % | 9.37 | 7.46 |
| the_nether | 13.81 | 14.03 | +1.7 % | 13.67 | -1.0 % | 0.87 | 0.88 |
| the_end | 13.71 | 13.94 | +1.7 % | 13.58 | -0.9 % | 0.79 | 0.79 |

The bench is a test, so it is built with cfg(test). E7's test hooks are compiled into it:

- `aq_old`, a branch at the top of compute_substance.
- `aq_log`, a branch per block in interpolated_state.

These hooks cost the_nether and the_end about 2 instructions per block, because those dimensions have no aquifer. The column "test hooks
removed" is the same build with the two branches removed, which is what non-test code compiles. Inlining also moves by about 2 M
instructions in the overworld between the two builds. Either way the overworld gain is above 20 %.

Steps (overworld NOISE stage, millions of instructions per chunk; each step measured against the one before, 3 interleaved rounds):

| commit | step | instructions | change |
|---|---|---:|---:|
| d7c2d49b | base (after E6) | 136.57 | |
| 443a6edd | the 12-cell location scan (aquiferLocationCache reads) once per grid cell (l, m, n) instead of per block | 116.06 | -15.0 % |
| 92e4c07d | four scan slots by the parity of l and n, so a 4-block cell column crossing a grid line (x or z = 5 mod 16) does not rescan per row | 109.83 | -5.4 % |
| 214412c5 | dx*dx + dy*dy per (x, y) row and slot, the nearest three read by `& 15` into 16-entry arrays (no bounds checks) | 106.53 | -3.0 % |

## Design (chunk.rs)

- **What vanilla caches, and the port.** Before E7 the port already matched vanilla's two caches with flat arrays: `Aq::loc` is
  aquiferLocationCache and `Aq::cache` is aquiferCache, both indexed by getIndex. Statuses (computeFluid / getAquiferStatus, with the
  surface sampling, floodedness and spread noises) were computed once per grid cell. The barrier noise was already lazy (the NaN
  `mutableDouble`), and the early returns were vanilla's.
- **Where the cost was.** The profile showed that about 30 % of the NOISE stage was the per-block scan. For each block with density
  <= 0, vanilla walks 2 x 3 x 2 grid cells. For each cell it computes getIndex, loads the cached centre, computes the squared distance
  and runs the nearest-three insertion. That is close to 100 % of all air blocks.
- **`Scan`.** For a grid cell (l, m, n), a `Scan` stores the 12 centres in vanilla's loop order (u, v, w) as x, y, z arrays, together
  with the index each one was read from. That index is also its centre's aquiferCache index, because a centre lies in its own grid cell:
  `rand(10) < 16` and `rand(9) < 12`.
  - A centre that is not cached yet is drawn exactly as before, at the first block that needs it. The positional random is per cell,
    so no other draw moves.
  - `loc` entries never change once they are set, so a scan stays valid for the life of the NoiseChunk. This also holds for the
    clamped `.max(0)` index the port uses outside the grid.
- **Four slots.** `Aq::scans` holds four Scans, picked by `(l & 1) * 2 + (n & 1)`. A 4 x 4 cell column that crosses a grid line
  alternates between two keys in every row, and a single slot would rescan twice per row.
- **Row partial sums.** `Scan::dxy` holds ad*ad + ae*ae for the last (x, y) row. Per block only af*af is added, which is the same left
  to right sum as vanilla's `ad*ad + ae*ae + af*af` in i32.
- **Selection and status.** The insertion with `>=` is unchanged, so ties resolve the same way. `status_at` reads aquiferCache by the
  stored index instead of recomputing gridX/Y/Z and getIndex.
- **The old path stays for the test.** `compute_substance_old` and `aquifer_status` are kept under cfg(test).
  `NoiseChunk::set_old_aquifer(true)` selects the old path and turns on a log of every block's substance and shouldScheduleFluidUpdate.

## Tried and dropped

| candidate | measured | why dropped |
|---|---|---|
| branch-free nearest three (keys distance * 16 + (15 - c), min/max network) | +0.8 % instructions (vs the row partial sums) | vanilla's branchy insertion rejects most centres after 3 compares; the min/max network always costs 5 ops |
| the insertion's tests in reverse order (q >= ag first; most centres fail it) | -1.1 % | below 2 % of the NOISE stage |
| hash map lookups to flat arrays for getPreliminarySurfaceLevel (`prelim` FxMap) | not built | 13 lookups per aquifer cell status, a few thousand per chunk: < 0.1 %. Its 4.5 % share of the stage is the density evaluation of initial_density_without_jaggedness on misses (vanilla's work, per NoiseChunk as in vanilla) |
| barrier noise sampled lazily, surface level and floodedness per cell, the early returns | already as in vanilla | `pressure` (barrier noise included) is 0.3 % of the run; computeFluid runs once per grid cell |

## What is left (overworld, after E7)

| where | share | note |
|---|---:|---|
| `compute_substance` self | about 20 % of the stage | about 40 % of that is the per-block nearest-three loop (12 centres). The rest is the tail: similarity, the status reads, set_schedule, global_fluid. Vanilla's arithmetic, little left without vectorising |
| `preliminary_surface_level` misses | about 4.5 % | top-down density probes per quart column, per NoiseChunk. Sharing them between neighbouring chunks (the values depend only on the position) would cut most of it. That needs a WorldGen-level cache and a proof that the probes do not depend on the chunk's FlatCache region |
| `fill` (doFill loop) self | about 4 % | the per-block bookkeeping (the schedule test, the block store) |

## Tests

- New: `wg::e7_tests::e7_aquifer_equal`. For three seeds (1082013240725284109, 0, -4172144997902289642) and four overworld chunks each,
  it compares the old and the new computeSubstance:
  - Every block doFill computes: substance and shouldScheduleFluidUpdate, 1,179,648 blocks.
  - The NOISE blocks, the fluid-update marks (16,095 scheduled positions) and both aquifer caches after the fill.
  - 20,000 single points per chunk in random order with random densities, as the carvers call it, followed by the caches.
- E6's digests of `e6_bench_noise` are equal before and after for all three dimensions (table above).
- `scripts/pc/gate.sh e7 1`, `wg7_oracle` (ORACLE wg-all total, every block of 986 chunks against the real server), `wg6_oracle`
  (ORACLE served 42 25/25 chunks exact) and `rust/aipbot` `cargo test --test host_sim` (2 passed) were run as the unit's finish check.

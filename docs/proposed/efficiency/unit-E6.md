# Unit E6: the density functions of world generation's NOISE stage evaluated with fewer instructions (tools/sim)

Unit E6 of TASK-20261206-093 makes the Rust server's NOISE stage (NoiseChunk.fill: the density functions, the cell interpolation, the
aquifer and the ore veins) about 27 % cheaper in instructions in every dimension, with bit-identical results. The world generation oracle
stays at 94339072/94339072 cells (986/986 chunks), every tools/sim test passes (888), and the bot host's byte-identical run passes.
Branch `e6-density-flat`, base 6ca7ad46. All edits are in `tools/sim/src/wg/` (chunk.rs, plus the bench and test files).

## Measurement

`tools/sim/src/wg/e6_bench.rs` (`e6_bench_noise`, ignored) runs NoiseChunk + BIOMES + `fill` on a 4 x 4 chunk grid of seed
1082013240725284109 per dimension. It prints `BENCH e6 noise <dim> ms_per_chunk=... digest=...`, where the digest is an FNV hash of every
block and every post-processing mark. Every run below had the same digest before and after.

```bash
DIRTY=1 scripts/pc/rust.sh run 'cd tools/sim && cargo +1.99.1 test --release -q e6_bench -- --ignored --nocapture --test-threads 1'
#   E6_N=4 (grid side)   E6_DIMS=overworld,the_nether,the_end   E6_REPS=1   E6_NOFILL=1 (biomes only)
```

Instructions: `perf stat -e instructions:u` (the real perf at /usr/lib/linux-tools/6.8.0-151-generic/perf). The figure for the NOISE stage
alone is (full run - E6_NOFILL run) / 16 chunks. Before and after binaries were run alternately, 3 rounds; counts vary by less than
0.01 %. Wall time is the minimum of the 3 rounds; the PC was shared (load average 14), so treat wall figures as indicative. Profiles
used `perf record -e instructions:u --call-graph fp` on a frame-pointer build, aggregated by self symbol and nearest NoiseChunk caller.

## Result

BENCH e6 (NOISE stage alone, per chunk, 4 x 4 grid, digests equal):

| dimension | instructions before | after | change | wall ms before | after |
|---|---:|---:|---:|---:|---:|
| overworld | 188.0 M | 136.7 M | -27.3 % | 17.7 | 12.3 |
| the_nether | 19.50 M | 13.84 M | -29.0 % | 1.79 | 1.16 |
| the_end | 19.38 M | 13.74 M | -29.1 % | 1.62 | 0.98 |

BENCH wg (unit E2's `e2_bench_wg`, overworld and the_nether, minimum of 2 alternated runs; the machine was loaded, so these are noisy):

| BENCH line | before | after | change |
|---|---:|---:|---:|
| wg noise overworld cold / warm | 28.8 / 31.9 | 18.4 / 17.8 | -36 / -44 % |
| wg to_carvers overworld cold / warm (NOISE..CARVERS with beards) | 51.0 / 48.5 | 26.8 / 27.8 | -48 / -43 % |
| wg base_height overworld (a NoiseChunk per column) | 1.86 | 1.34 | -28 % |
| wg noise the_nether cold / warm | 3.57 / 4.27 | 1.57 / 1.47 | -56 / -66 % |
| wg to_carvers the_nether cold / warm | 11.7 / 12.3 | 10.7 / 10.6 | -9 / -13 % |

The surface and carver lines moved by up to +-20 % between runs although E6 does not touch them: that is the size of the noise on the
loaded machine. The instruction counts above are the figures to compare.

Steps (whole bench process incl. BIOMES, overworld, millions of instructions per chunk; each step measured against the one before):

| commit | step | instructions | change |
|---|---|---:|---:|
| base | 6ca7ad46 + bench | 206.2 | |
| 6ebf67b7 | interpolators and pure subtrees filled array-wise inside a cell | 189.4 | -8.1 % |
| 773ab5b2 | interpolator updates recorded, values computed when read | 171.5 | -9.5 % |
| 5b3b8c9b | RangeChoice's branch reuses its pure input's value | 162.7 | -5.1 % |
| 6752f140 | the beardifier joins the array-wise cell fill | 157.8 | -3.0 % |
| 73fa4939 | per-block reads of the cell cache and interpolators skip the dispatch | 154.9 | -2.1 % (of the NOISE stage alone) |

## Design (chunk.rs)

The evaluator stays the recursive `Ev::compute` / `Ev::fill` over the wrapped graph. Profiles showed that the cost was not where E2
and E5 expected (tree dispatch spread over the whole stage). It was in a few places where vanilla computes the same values many times:

1. **Cell fill array-wise** (`Ev::fill_pure`).
   - At select_cell_yz the cell cache (cacheAllInCell of finalDensity + beardifier) is filled for 4 x 8 x 4 positions. Before, each
     interpolator value went through compute: lerp3 with three divisions per position.
   - `Ev::pure_cell` marks the nodes whose value inside a cell is a pure function of the position and costs no noise: constants, y
     gradients, interpolators, the chunk's beardifier, and arithmetic, clamp, mapped and RangeChoice over them.
   - Such a node is filled for the whole cell in one pass. lerp3's lerps that depend on x only are done 4 times, those that depend on
     (x, y) 32 times, and only the last lerp is done per position. The operands are the same, so the values are the same. The fractions
     `i / cellWidth` come from tables that hold the same divisions.
   - Mul, Min, Max and RangeChoice over a pure operand take it from an array. Vanilla computes that operand only where it does not
     short-circuit, but computing a pure node at extra positions changes nothing.
2. **Lazy interpolator updates** (`St::ver_y`, `ver_x`, `ver_v`, `interp_value`, `materialize`).
   - updateForY/X/Z ran over all 8 overworld interpolators for every block, though per block at most `vein_toggle` and `vein_ridged`
     are read (finalDensity comes from the cell cache).
   - Now the updates only record their fraction together with the version of the cell's corners. A read computes valueXZ, valueZ and
     value with the same lerps from the corners of that version (`n`, or `np` from before the last select_cell_yz).
   - A select_cell_yz that would drop corners a record still refers to (calls out of doFill's order) makes every value real and
     switches to vanilla's eager updates from then on. The test covers this case.
3. **RangeChoice input memo** (`Ev::pure_at`, `range_memo`, `St::pm`).
   - Vanilla's overworld finalDensity chooses on `sloped_cheese` and computes `sloped_cheese` again in either branch, at every cell
     corner. That means the old blended noise twice: 8 + 16 + 16 ImprovedNoise samples.
   - `pure_at` proves a node a function of the position alone: no CacheOnce below it (keyed by counters, and its first value is 0),
     no interpolator, no cell cache, and a Cache2D only over a y-free node.
   - The proof holds at positions inside the FlatCaches' arrays (`in_flat`). There a FlatCache returns its stored value and never
     reaches what it wraps; vanilla wraps a CacheOnce of blend_alpha there, which would otherwise break purity.
   - While the branch is computed, compute returns the memo for that node at that position.
4. **Direct per-block reads** (`Ev::read`). doFill's reads of the cell cache (`final_fill`), `vein_toggle` and `vein_ridged` do what
   chunk_compute does for those wrappers, without the dispatch.

**Identity.**
- The NOISE outputs are bit-identical. All tests above pass.
- Every new path checks `St::fast()`. In test builds `NoiseChunk::set_old_evaluator(true)` turns all of them off, which gives the old
  evaluator compiled under cfg(test).
- One state difference: the position fields a cell fill leaves behind are not the old ones. No caller reads them before
  updateForY/X/Z set them again (doFill, iterateNoiseColumn, the aquifer).

## Tried and dropped

| candidate | measured | why dropped |
|---|---|---|
| y-free noise memo by (x, z): noises with y scale 0 (e.g. `jagged`, 16 octaves) sampled once per column instead of per corner | -1.2 % of the whole bench | below 2 %: `jagged` sits under mul(jaggedness, ...), which short-circuits where jaggedness is 0, almost everywhere |
| RangeChoice memo without the FlatCache rule | +0.7 % (never hit) | the blend_alpha CacheOnce under every FlatCache made sloped_cheese impure; fixed by `in_flat` (kept as step 3) |
| a flat post-order instruction list for `compute` | not built | after steps 1-5 the dispatch (prologue, match, bounds) is about 8 % of the NOISE stage's instructions, spread over the slice fill, the per-block reads and the aquifer's point samples. A non-recursive evaluator with conditional jumps (Mul/Min/Max/Range short-circuits, CacheOnce counters, cache wrappers) would save part of it, at the cost of a second evaluator |

## What is left (largest first, instruction shares of the NOISE stage after E6)

| where | share | note |
|---|---:|---|
| `chunk.rs` `compute_substance` (Aquifer.NoiseBasedAquifer.computeSubstance) | about 30 % self | Not density evaluation (out of this unit's scope). It runs for every block with density <= 0 (all air above ground), including the 12-cell location scan. Candidates: hoist the scan's cell lookups per 16 x 12 x 16 cell; skip work where vanilla's result is decided by the global fluid alone |
| `noise.rs` `Improved::noise` + `Perlin::get_value` | about 13 % | vanilla's arithmetic. `Blended::compute` divides by the octave factor `o` (a power of two), which could be a multiplication by `1/o` (exact). That saves cycles, not instructions |
| `Ev::compute` dispatch | about 8 % | see the flat instruction list above |
| `fill_pure` | about 8 % | the noodle's RangeChoice fills both branches. Filling the out-of-range branch only where the toggle needs it would save part of it |

## Tests

- New: `wg::e6_tests::e6_density_equal`. For three seeds (1082013240725284109, 0, -4172144997902289642) and the overworld, the_nether
  and the_end, it compares the old and the new evaluator bit for bit. Four chunks each (one with a Beardifier of rigid pieces and a
  junction) cover:
  - `fill_trace`: every cell cache after select_cell_yz, compute(final_fill) at every block, and every router function in the chunk's
    context at every 61st block.
  - `odd_trace`: updates out of doFill's order, which makes a record real.
  - The full `fill()` (blocks and post marks).
  - Every router function at 1000 random single points.
  - In total 4.55 million values.
- `scripts/pc/gate.sh e6 1` steps: build without warnings, `cargo test --release -q` 888 passed, 3 tests match e6, rust/aipbot builds.
- `wg7_oracle`: ORACLE wg-all total 94339072/94339072 (986/986) 100.0000 %. `wg6_oracle`: ORACLE served 42 25/25 chunks exact
  (nether 9/9, end 9/9). The W1 density oracles (`wg1_oracle_density_*`) pass.
- `rust/aipbot` `cargo test --test host_sim`: 2 passed.

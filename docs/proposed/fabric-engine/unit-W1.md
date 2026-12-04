# Unit W1: world generation up to NOISE and BIOMES (terrain shape, aquifers, ore veins, biome sources)

Unit W1 of TASK-20261203-089 ports vanilla 1.21.1's terrain shape and biomes into `tools/sim/src/wg/` as a library: a chunk of any seed and
dimension through ChunkStatus BIOMES and NOISE, bit-exact against the real Fabric 1.21.1 server (the oracle, `wg-oracle.md`).

## What is ported

| file | vanilla |
|---|---|
| `wg/rand.rs` | LegacyRandomSource (BitRandomSource), XoroshiroRandomSource (over `rsupport::Xoro`), both PositionalRandomFactories (`at`, `fromHashOf` with String.hashCode or the MD5 seed, `fromSeed`), WorldgenRandom's decoration, feature and large-feature seeds, Mth.getSeed |
| `wg/noise.rs` | ImprovedNoise, PerlinNoise (modern positional and legacy sequential octaves, `skipOctave`), NormalNoise (incl. the legacy nether biome form), SimplexNoise, PerlinSimplexNoise, BlendedNoise; Mth lerps, clamps, Java's Math.min/max (NaN, signed zero) |
| `wg/density.rs` | every DensityFunctions type of 1.21.1 (constant, noise, shifted_noise, shift_a/shift_b/shift, add/mul/min/max with MulOrAdd, the six mapped ops, clamp, range_choice, y_clamped_gradient, spline with CubicSpline, blend_alpha/offset/density, beardifier, end_islands, old_blended_noise, weird_scaled_sampler, the five markers; `find_top_surface` does not exist in 1.21.1), minValue/maxValue by the same rules (they steer the min/max shortcut), RandomState's wiring (noises by key, "minecraft:terrain", end islands, legacy nether noises, "aquifer"/"ore" randoms), the NoiseRouter |
| `wg/chunk.rs` | NoiseChunk: the router mapped to FlatCache, Cache2D, CacheOnce (with both counters), CacheAllInCell and NoiseInterpolator, the slice and cell fills in vanilla's order (the cell cache's lerp3 differs in rounding from the y-x-z interpolation; `ds[arrayIndex++] = compute()` increments first), the Beardifier, NoiseBasedAquifer with the global fluid picker (lava below -54) and the disabled aquifer, OreVeinifier, `doFill`, `iterateNoiseColumn` (getBaseHeight) |
| `wg/biome.rs` | Climate (Parameter, quantizeCoord, the RTree with its build, bucketize and last-result search), Climate.Sampler, MultiNoiseBiomeSource (overworld and nether presets), TheEndBiomeSource, `fillBiomesFromNoise` through the NoiseChunk's cached sampler |
| `wg/mod.rs` | `WorldGen::new(seed, dim, settings)`, `generate(cx, cz, beard)` = BIOMES + NOISE on one NoiseChunk, `climate`, `biome_at`, `base_height` |

Data: `tools/sim/data/wg-1.21.1.json` (812 kB) by `tools/sim/gen_wg.py SERVER_JAR BIOME_PARAMETERS_JSON`: worldgen/noise, density_function
and noise_settings from the jar (surface rules and spawn targets left out for the surface unit), and the biome parameter presets (7593 overworld
entries = OverworldBiomeBuilder's list in order, 5 nether) dumped by the oracle mod (`"biomeParameters": true`, `/mnt/data/forgeaip-play/wg/w1params/1/`).
The script checks that every spline float reads the same through a double as Float.parseFloat does. Settings: overworld, nether, end,
large_biomes, amplified, caves and floating_islands load; only the first three are checked against the oracle.

The Beardifier needs the structures' pieces. The oracle mod now dumps its inputs per chunk (`beard.json`: rigid boxes, adaptation, ground
delta, jigsaw junctions, in `forStructuresInChunk`'s order); `generate` takes them as a `Beard`. The structures unit must produce the same
list (`// UNIT structures` in chunk.rs). The CI seed's chunks 999..1001 × 999..1001 hold a trial chambers start (encapsulate) and need it.

## Results (oracle fixed set, 2026-12-05)

| set | density.json (15 router fields bit-exact, biome, 6 climate longs) | NOISE stage (every block and every quart biome) | ms per chunk (PC, release) |
|---|---|---|---|
| 1082013240725284109 overworld | 1666/1666 | 34/34 chunks | 27-35 (with the trial chambers beard) |
| 42 overworld | 1666/1666 | 34/34 chunks | 16-22 |
| 42 nether | 297/297 | 9/9 chunks | 2-4 |
| 42 end | 594/594 | 18/18 chunks (island and outer islands) | 3-4 |

No difference remains on these sets. Not covered by the oracle yet: large_biomes and amplified, blending with old chunks (the blender is
always empty, as for a new world), `iterateNoiseColumn`, and the aquifer's fluid-update scheduling flag (computed, not used; only
postprocessing marks depend on it). The RTree keeps one last result per parameter list where vanilla keeps one per worker thread; the result
differs only on an exact fitness tie.

## Tests

`cargo test --release -q wg1 -- --nocapture --test-threads 1` in tools/sim (16 tests): Java Random values, String.hashCode, Mth.getSeed,
the positional factories, Java min/max/clamp, the data file and all seven settings, the End centre, the Beardifier, and eight `wg1_oracle_*`
tests that read `SIM_WG_ORACLE` (`scripts/pc/rust.sh wgfx` copies the oracle to the PC) and print `ORACLE noise|density NAME exact/total`.

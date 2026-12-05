# Unit W2: world generation SURFACE and CARVERS (surface rules, surface system, carvers)

Unit W2 of TASK-20261203-089 ports vanilla 1.21.1's ChunkStatus SURFACE and CARVERS into `tools/sim/src/wg/` on top of unit W1 (NOISE and
BIOMES): a chunk of any seed and dimension through CARVERS, block-exact against the real Fabric 1.21.1 server (the oracle, `wg-oracle.md`).

## What is ported

| file | vanilla |
|---|---|
| `wg/surface.rs` | the chunk under generation (`Proto`: ProtoChunk's blocks, the BIOMES grid, WORLD_SURFACE_WG kept by Heightmap.update on every setBlockState), BiomeManager.getBiome (the zoom with the SHA-256 seed and the fiddled distance) over the region's chunk grids (quart y clamped as ChunkAccess.getNoiseBiome) or over the biome source (the carvers' manager), Biome.getTemperature (height adjustment, the FROZEN modifier, the three PerlinSimplex noises), every SurfaceRules source (sequence, condition, block, bandlands; biome, noise_threshold, vertical_gradient with its positional random, y_above, water, temperature, steep, hole, above_preliminary_surface, not, stone_depth with the secondary depth noise) with vanilla's lazy memo where it matters (steep reads the heightmap), SurfaceSystem (surface depth, clay bands from `generateBands`, getBand with Java's Math.round, buildSurface, erodedBadlandsExtension, frozenOceanExtension, the minimum surface level from NoiseChunk.preliminarySurfaceLevel, topMaterial) |
| `wg/carver.rs` | configured carvers (probability, UniformHeight y, yScale, lava level, replaceable resolved from the block tags, radius multipliers, floor level, the canyon shape), Float providers (constant, uniform, trapezoid), WorldCarver.carveEllipsoid / carveBlock / canReach, CaveWorldCarver (rooms, tunnels with branches), NetherWorldCarver (bound 10, thickness, yScale 5, lava below min + 31, cave air), CanyonWorldCarver (width factors, vertical radius), the carving mask, the grass/mycelium top material through the surface rule, applyCarvers's order (17 x 17 chunks, setLargeFeatureSeed(seed + index, x, z), the carver biome at quart y 0) |
| `wg/chunk.rs` (hook) | `NoiseChunk::carve_substance`: Aquifer.computeSubstance(SinglePointContext, 0.0), the barrier noise sampled at the point |
| `wg/mod.rs` | `WorldGen` holds the surface system and the carvers; `generate_to(cx, cz, beard, Status::Noise / Surface / Carvers)` keeps one NoiseChunk through the stages as ProtoChunk does |

Data: `tools/sim/data/wg-1.21.1.json` by `tools/sim/gen_wg.py` (now also `surface_rule` per noise settings, `carvers` = configured_carver
with `replaceable` resolved from `tags/block`, `biomes` = temperature, modifier and air carvers). The script checks the carver floats read the
same through a double as Float.parseFloat. All seven settings' rules apply; overworld, nether and end are checked against the oracle.

One finding: the biome a surface rule sees must come from the chunks' BIOMES grids, not from asking the biome source again. The climate
RTree keeps a last result and breaks fitness ties in its favour, so the same quart can give another biome when queried in another order
(it did: 3 chunks differed by mud/dirt and sandstone/stone). The surface's biome manager therefore reads the chunk's own grid and fills a
neighbour's grid with fill_biomes on the neighbour's own NoiseChunk, as the region's BIOMES chunks are made. The carvers' manager asks the
source directly, as vanilla does.

## Results (2026-12-05)

| set | SURFACE (every block, WORLD_SURFACE_WG) | CARVERS | ms per chunk through the stage (PC, release, incl. NOISE) |
|---|---|---|---|
| 1082013240725284109 overworld (fixed set) | 34/34 | 34/34 | 40-50 |
| 42 overworld (fixed set) | 34/34 | 34/34 | 29-35 |
| 42 nether | 9/9 | 9/9 | 10-15 |
| 42 end | 18/18 | 18/18 | 3-5 |
| `w2/42` overworld: eroded badlands -401..-399 x 121..123, badlands -401..-399 x 157..159, frozen ocean 355..357 x 61..63, deep frozen ocean 391..393 x 85..87, mushroom fields -113..-111 x -311..-309, frozen peaks -173..-171 x 73..75 | 54/54 | 54/54 | 29 |

The `w2/42` set (`OUT_ROOT=/mnt/data/forgeaip-play/wg/oracle/w2 scripts/wg/oracle.sh 42 overworld ...`) covers the clay bands, the
iceberg extension (packed ice, snow block), mycelium and the temperature condition. No difference remains on these sets. SURFACE and
CARVERS themselves cost a few ms; most of the time is NOISE and the neighbours' biome grids (up to 8 NoiseChunks; a server that keeps
its BIOMES chunks can pass their grids instead).

Remaining differences and limits:
- The carvers' biome manager (top material under carved grass) asks the RTree in this process's query order; vanilla's order is a
  per-worker-thread last result. A tie there could pick another biome; none was seen.
- Not covered by the oracle: large_biomes, amplified, caves and floating_islands rules (they parse and apply), carver debug mode (not
  ported: never on in data), height providers other than uniform/constant and float providers other than constant/uniform/trapezoid
  (not used by 1.21.1's carvers), old-chunk blending (Blender's carving-mask filter: new worlds have no old chunks).
- Postprocessing marks (fluids set by the surface and carvers) are not recorded; they matter only for the `post` stage.

## Tests

`cargo test --release -q wg2 -- --nocapture --test-threads 1` in tools/sim (18 tests): Java's Math.round, vertical anchors, all seven
surface rules, the carver data and biome carver lists, the clay bands, the heightmap updates, biome temperature, float providers, and ten
`wg2_oracle_*` tests that read `SIM_WG_ORACLE` (`scripts/pc/rust.sh wgfx`) and print `ORACLE surface|carvers NAME exact/total`.

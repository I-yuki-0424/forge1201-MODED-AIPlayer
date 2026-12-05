# Unit W8: the server's chunks through the library's one generation pipeline (structures, block entities, entities, POI, workers)

Unit W8 of TASK-20261203-089 makes the chunks tools/sim's server generates (unit W6: `serve/wgen.rs`) the same as the library's (units W1-W7,
`wg/`), which the real 1.21.1 server's dumps confirm cell for cell, and carries what generation makes beside the blocks into the level.

## What now matches vanilla

| file | vanilla |
|---|---|
| `serve/wgen.rs` (`Gen::init`, `gen_noise`) | One pipeline: the decorator owns the structure `Placer` (unit W5) as wg7's oracle test drives it, so the beards, the pieces' postProcess, Structure.afterPlace, the chunk's references and the saved starts all come from the same starts. W6 kept a second `Structures` beside a decorator without one, so no piece was placed (mineshafts, fortresses). The chunks made FULL are at CARVERS before the first decoration of the batch (the oracle's procedure, wg-oracle.md "Stages"). |
| `serve/wgen_w8.rs` `w8_side_shapes` | LevelChunk.postProcessGeneration's Block.updateFromNeighbourShapes for fences, iron bars and panes (FenceBlock / IronBarsBlock.updateShape through the library's `tmpl::update_shape`; the server's redstone.rs rules have no fence shapes). A neighbour the tile does not hold yet is read from the decorator (level.getBlockState would bring it to FULL with the decorated blocks). |
| `serve/wgen_w8.rs` `w8_full` | ChunkStatusTasks.full: the block entities pieces and features left (chests with LootTable and LootTableSeed, spawners with SpawnData, the template block entities with their NBT; a later one at a cell replaces the earlier; dropped when the cell no longer holds a block entity block) are kept per chunk and written by ChunkSerializer (`save.rs`); the entities pieces add (elder guardians, witches, the template entities' types) join the level with setPersistenceRequired and finalizeSpawn(STRUCTURE); a type the server does not model (chest minecarts, allays) is left out. |
| `serve/wgen_w8.rs` `w8_poi` | PoiManager.ensureLoadedAndValid / updateFromSection: a generated section without POI data that holds a POI state is added to the level's POI manager (vanilla fills it at the first query near it; here when the chunk is FULL, as poi::build does for the chunks a level opens with). |
| `wg/feature/{region,features2,w3b}.rs` | The features' block entities: the monster room's chest (`chests/simple_dungeon`, the seed it already drew) and spawner (`Util.getRandom(MOBS)`, the draw it already made), the bonus chest (`chests/spawn_bonus_chest`), into `World.bes`. |
| `serve/wgen_w8.rs` `w8_diff`, `w8_write_saved` | WorldGenRegion.setBlock into a FULL LevelChunk: a new chunk's decoration writes into saved neighbours of its 3 x 3. The cells the decorated copy changed are set with flags 16 (LevelChunk.setBlockState with heightmaps, light check, onRemove / onPlace, onBlockStateChange; no neighbour or shape updates, nothing sent to clients). Their block entities are saved with that chunk; their entities are dropped (LevelChunk.addEntity does nothing). |
| `serve/wgen.rs` `spawn_original_mobs`, `wgen_w8.rs` `w8_spawn_biome`, `jrand.rs` `swap_alt` | NaturalSpawner.spawnMobsForChunkGeneration reads WorldGenRegion.getBiome: BiomeManager's fiddled zoom over the region's noise biomes (the level's, else the decorator's BIOMES grids, else the source), not the level's quart. checkSpawnRules and finalizeSpawn draw on the WorldGenRegion's random: RandomState.getOrCreateRandomFactory("minecraft:worldgen_region_random").at(the chunk's world position), which stands in for the level's JRandom while the chunk's packs spawn (`JRandom::swap_alt`; its nextGaussian value is kept apart). |
| `serve/wgen_pool.rs` | CARVERS on worker threads (SIM_GEN_THREADS, default parallelism - 1 up to 4; `Gen.threads`), each with its own WorldGen. A batch asks for every CARVERS chunk it will need and takes each where `ensure` would make it (which chunks exist decides what a feature sees two chunks away, so none goes in early); after each tick the missing chunks within the generation radius + 2 of the players are asked ahead. Results never depend on timing. |
| `tools/wg-oracle-mod`, `scripts/wg` | `entities.json`: the entities generation put into each requested chunk (wg-oracle.md). Added to the `42` and `42-nether` sets. |

## Results (PC, release, 2026-12-06)

`cargo test --release -q wg6_oracle -- --nocapture` (the served comparison, unit W6's test, with the entity lines added):

| run | before (W6) | now |
|---|---|---|
| overworld 42, player at 0, 0 (25 FULL chunks) | 9/25 chunks exact | 25/25 (full 2457600/2457600, post 2457600/2457600 cells; the 33 cells the oracle's post-processing changed: 33/33) |
| Nether arrival (3 x 3) | 0/9 | 9/9 (full and post 589824/589824; 121/121 post-processed fence cells) |
| End arrival (3 x 3 of the arena) | 9/9 | 9/9 |
| generated mobs, overworld | not compared | 5/5 by type, position, yaw and rider; 5/5 with the same finalizeSpawn draws (follow-range bonus, sheep colour) |
| generated mobs, Nether | not compared | 2/2 (a strider with a baby strider rider); 2/2 draws |
| saved and reopened; next ring after reopening | 25/25; 24/24 | 25/25; 24/24 |
| `wg7_oracle` (library) | 58294272/58294272 | unchanged |

Time (the same test): overworld batch carvers + features 2083 ms without workers, 671 ms with 3; Nether 1197 -> 199 ms. The one-time
structure cost of a world (stronghold rings, the starts within 8 chunks: about 5 s in the overworld) stays at the first generation (the
join, as vanilla's prepareLevels). A player walking over a fresh Nether at 0.4 blocks a tick, radius 2, one FULL chunk a tick
(`wg8_workers_change_nothing_walking`, 36 chunks): the slowest tick 141 ms without workers, 75 ms with 3; total 703 -> 298 ms.

## Differences that remain

- **Template entities' NBT**: a piece's entity carries its type and position only (the sink has no NBT): a village's villagers lose their
  profession and level, the template's other entity fields are not applied. The mansion's vindicators / evokers / allays and the end cities'
  shulkers are not produced by the library (unit W7's open list), so nothing reaches the level for them. No oracle set with structure
  mobs has an entities.json yet (w4b's monuments would need a rerun: `OUT_ROOT=... scripts/wg/oracle.sh --request <w4b request>` and the
  served test generating there).
- **Block entities**: opened chests do not unpack their LootTable (the server never did for saved chests either); a template block
  entity is saved with the template's NBT as the sink carries it. A block entity in a saved neighbour is kept only where the stored list
  has none at that cell.
- **Writes into saved neighbours** are the final state of each changed cell in (y, z, x) order, not the features' call order: onPlace /
  onRemove of intermediate states and their order differ (a cell written twice runs its hooks once). Post-processing marks a decoration
  puts into a FULL neighbour are not kept (vanilla would process them when that chunk is next loaded from disk).
- **POI timing**: added when the chunk is FULL (vanilla: at the first ensureLoadedAndValid that reaches the section).
- **Flat worlds**: FlatLevelSource with `features`, `lakes` or `structure_overrides` is not decorated. The decorator and the structure
  state are built over a noise WorldGen (NoiseRouter heights, the multi-noise biome source); flat needs a WorldGen over FixedBiomeSource
  with the flat layers as the height source, the biome's generation settings filtered as FlatLevelGeneratorSettings.adjustGenerationSettings
  (features off: only the layers; lakes: lake_lava underground and surface added to step LAKES), and a Structures over the overrides'
  structure sets. Not contained; the default flat preset has none of these.
- **Light at the border**: a generated chunk lights itself (light::add_chunk: sources, section statuses, lightChunk); the light of saved
  neighbours is not re-propagated into it beyond what its own propagation reaches. No light oracle exists to measure it.
- **Outside the window**: the level is a fixed tile of `2 r + 1` chunks (serve::open `--r`); chunks outside stay unloaded. Generating there
  needs a tile that grows (tile.rs: `cx0, cz0, w, h` and `chunks` as a map or a re-allocated grid, the light engine's `present` / layers
  grid and `cx0/cz0/w/h` in light.rs, poi.rs's sections, every `(c - t.cx0)` index in serve and redstone), and region saving of chunks the
  tile did not open with; the generator itself already works at any chunk. Not done (the brief: do not rewrite the tile).
- **Ticket levels, order between chunks, proto chunk entities**: as unit W6 lists them.

## Tests

`cargo test --release -q wg8 -- --nocapture` in tools/sim (8 tests): the block entity types; a piece's chest saved with the chunk (the later
of two at one cell, none on a block without one); structure entities joining the level as persistent mobs (a chest minecart left out, a
chunk not FULL kept waiting); POI of a generated chunk; one structure pipeline (the decorator's Placer with features, none without);
fence side shapes in the post-processing; decoration writes into a saved neighbour (cells, block entity saved, entities dropped); the
CARVERS workers changing nothing over a 120-tick walk (every cell equal with 0 and 3 workers). The oracle lines come from `wg6_oracle`
(`ORACLE served 42 25/25 ...`, `ORACLE served 42 9/9 chunks exact (42-nether ...`, `ORACLE served-entities ...`).

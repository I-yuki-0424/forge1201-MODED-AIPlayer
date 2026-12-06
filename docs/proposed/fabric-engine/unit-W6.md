# Unit W6: world generation inside the server (missing chunks generated through every status, the level's generator from level.dat)

Unit W6 of TASK-20261203-089 makes tools/sim's server generate the chunks it needs and no region file holds, with the world generation
library of units W1-W4 (`tools/sim/src/wg/`), as the real 1.21.1 server generates them, instead of leaving them unloaded (the overworld)
or making levels of air (dims.rs for the Nether and the End).

## What now matches vanilla

| file | vanilla |
|---|---|
| `serve/wgen.rs` `settings` | WorldGenSettings of level.dat: `seed`, `generate_features`, the dimension's generator: `minecraft:noise` with its settings id (overworld, large_biomes, amplified, nether, end ...), `minecraft:flat` with its layers and biome, `minecraft:debug`. Without level.dat: the server's seed and the default preset (each dimension's own noise settings). |
| `serve/wgen.rs` `gen_chunks` | A chunk the level needs and its window holds, but no region gave, goes through STRUCTURE_STARTS / STRUCTURE_REFERENCES (W4 `Structures`: the Beardifier input of NOISE from the starts within 8 chunks), BIOMES, NOISE, SURFACE, CARVERS (`WorldGen::generate_carved_post`), FEATURES (W3 `Decorator`: every chunk of the 3 x 3 decorated, sorted by (cz, cx)), INITIALIZE_LIGHT / LIGHT (`light::add_chunk`: the sections, the sky sources, the section statuses, setLightEnabled(false), lightChunk; before the level's light is built its build lights the chunk), SPAWN, FULL (the chunk into the tile; its biome grid into the level's biomes; its structure starts and references into `saved.structs`, so the spawner's structure overrides and saving see them) and the post-processing. |
| `serve/wgen.rs` `spawn_original_mobs` | NoiseBasedChunkGenerator.spawnOriginalMobs (not with disable_mob_generation: the End) and NaturalSpawner.spawnMobsForChunkGeneration: a WorldgenRandom over a LegacyRandomSource with setDecorationSeed(seed, minX, minZ), the biome at the chunk's corner at the top of the build height, `nextFloat() < creature_spawn_probability`, WeightedRandomList.getRandom, the pack size, getTopNonCollidingPos (MOTION_BLOCKING_NO_LEAVES as generation left it, the ceiling walk, ON_GROUND's adjustSpawnPosition), isSpawnPositionOk, noCollision of the spawn box, checkSpawnRules(CHUNK_GENERATION), moveTo with the yaw draw, Mob.checkSpawnRules and checkSpawnObstruction, finalizeSpawn, the pack's walk `nextInt(5) - nextInt(5)` kept inside the chunk. Data: `data/wg6-1.21.1.json` by `gen_wg6.py` from the server jar (creature_spawn_probability per biome, disable_mob_generation per noise settings). |
| `serve/wgen.rs` `post_process` | LevelChunk.postProcessGeneration: the marks section by section in their call order (ProtoChunk's ShortLists, repeats kept); a cell with a fluid runs FluidState.tick (`fluid::tick_at`), a cell that is not a LiquidBlock gets Block.updateFromNeighbourShapes (`redstone::shaped`), set with flags 20. |
| `wg/chunk.rs`, `wg/carver.rs` | The marks of NoiseBasedChunkGenerator.doFill (a fluid the aquifer wants updated: shouldScheduleFluidUpdate) and WorldCarver.carveBlock (the carved fluid with the aquifer's last answer, which the lava level does not renew; the fluid top material). `FChunk.post` keeps the call order (it was a set). |
| `serve/wgen.rs` flat, debug | FlatLevelSource.fillFromNoise (the layers from the bottom of the dimension), its fixed biome; DebugLevelSource.getBlockStateFor (every state in registry order on the odd x and z at y 70, GRID_WIDTH = ceil(sqrt(states)), barrier at y 60). |
| `serve/wgen.rs` `save_protos`, `load_protos` | ChunkSerializer.write / read of the generated ProtoChunks below FULL (Status features or carvers): sections, Heightmaps, PostProcessing (packOffsetCoordinates), CarvingMasks.AIR (BitSet.toLongArray), structures; saved next to the FULL chunks (`save.rs` calls it), read into the decorator before the level's first generation. |
| hooks | the level's tick (`tick_level`: the players' chunks, nearest first, at most `per_tick` a tick, as vanilla's worker threads deliver them over the next ticks; forced chunks; the End's TicketType.DRAGON arena, radius 9 at 0, 0, while a player is there), a client's `chunk` request, a player's `join` (the spawn area, as prepareLevels), a nether portal's destination (radius 3 around the target before the portal search and createPortal), the End arrival's platform. dims.rs makes a new level's window unloaded (not air) when the world generates, so the Nether and the End are generated where a player goes; the End's spikes and gateways come from W3's features, its exit portal from the dragon fight (unit U16). Saving (`save.rs`) writes a generated chunk's structure starts (id, ChunkX, ChunkZ, Children with id, BB, O, GD) and References. |

A world opened from a folder (`serve::open`) gets a level generator (`Server.wgen`); nothing is read or made until a chunk is missing: the
WorldGen, the decorator and the structure state are made at the first missing chunk. A world whose every chunk the run touches is saved
(the CI worlds) runs as before: `rust/aipbot` host_sim and every tools/sim test pass unchanged. `SIM_WORLDGEN=0` turns generation off;
in-memory worlds (tests, traces) never generate. `SIM_GEN_RADIUS` (default `SIM_VIEW`, default 4) is the square around a player that is
made FULL, `SIM_GEN_PER_TICK` (default 1) how many of those a tick makes.

## Results (PC, release, 2026-12-05, `cargo test --release wg6_oracle -- --nocapture`)

A server on a fresh world folder (no regions, no level.dat) with seed 42, generation radius 2 (the oracle's 5 x 5 FULL chunks and their
7 x 7 ring decorated row by row, as `done.json` featuresOrder), a player joining at 0, 0; the chunks it holds are compared cell by cell
with the oracle's `full` dump (the tile as FULL left it) and `post` dump (the level after the post-processing).

| run | chunks exact (full and post) | full cells | post cells | outside structure pieces |
|---|---|---|---|---|
| overworld 42, player at 0, 0 | 9/25 | 2451506/2457600 | 2451508/2457600 | 2450191/2454633 cells, 14/25 chunks |
| Nether arrival at 0, 0 (radius 1: the oracle's 3 x 3, 5 x 5 decorated) | 0/9 | 581526/589824 | 581526/589824 | 574491/575996 cells |
| End arrival (the arena generated: 289 chunks; the oracle's 3 x 3 compared) | 9/9 | 589824/589824 | 589824/589824 | all |
| the overworld saved (`save-all flush`) and opened again | 25/25 chunks equal (blocks and biomes) | | | |
| the next ring (24 chunks) generated after reopening and in the server that saved | 24/24 chunks equal | | | |

The differences outside structure pieces are exactly the library's (unit W3b's `ORACLE features-nostruct`: 4442 cells in 42's overworld
set, 574491/575996 in the Nether set): the server reproduces the library's decoration and adds none of its own. They are the structures'
part (unit W5, not merged here: the mineshaft's and the fortress's blocks, and features reading them: lush cave patches, cave vines,
crimson plants on fortress bricks). The post-processing: of the 33 cells the oracle's postProcessGeneration changed in the overworld
(water flowing from the aquifer's and the carvers' marks, fence shapes) the server reproduces 23 and changes no other cell; the 10 it
misses are the mineshaft's oak fences, and the Nether's 121 the fortress's nether brick fences (unit W5 places them). Initial mobs: 5
in the overworld's 25 chunks (the oracle dumps no entities: not compared).

Time (one batch): overworld 25 FULL chunks: setting up 121 ms, structure starts and beards 3509 ms (once per world: the stronghold rings'
biome search and the starts within 8 chunks of each chunk), CARVERS + FEATURES 2296 ms (81 chunks to CARVERS, 49 decorated), FULL,
light, spawn and post 55 ms: about 94 ms per FULL chunk after the one-time structure cost. Nether 57 ms, End 3.4 ms per FULL chunk.
A walking player crosses a chunk about every 60 ticks and needs 2r + 1 new chunks; one chunk a tick (`SIM_GEN_PER_TICK`) keeps the tick
under about 100 ms.

## Differences that remain

Unit W8 (unit-W8.md) closed the structure, block entity, POI, mixed-world and SPAWN random items below and made the served chunks exact; what remains is listed there.

- **Window**: only the chunks of the level's window (serve::open's `--r`, default 16; the End at least 7) are generated: the tile is a
  fixed window. Outside it chunks stay unloaded as before.
- **Ticket levels**: the server makes FULL the square of `SIM_GEN_RADIUS` around a player (what the front end serves) and decorates one ring
  more; vanilla's player tickets load FULL up to the view distance + 2, the spawn chunks always, and the chunks around in between at lower
  statuses. The post-processing runs when a chunk becomes FULL (vanilla: when it becomes block-ticking, its neighbours FULL); a neighbour
  read then that is not FULL reads as unloaded (vanilla's level.getBlockState would load it); no cell of the oracle sets shows it.
- **Order**: the chunks decorated in one batch go by (cz, cx), the oracle's order; vanilla's order is a race between worker threads
  (wg-oracle.md: two vanilla servers differ in 1.5 % of feature cells). Splitting by `per_tick` changes the batches, deterministically.
- **Proto chunks**: the generated chunks that are not FULL (the decorated ring: Status features; the chunks at CARVERS with their
  CarvingMasks.AIR) are saved with their sections, the heightmaps they keep, PostProcessing and structures, and read back before the
  first generation of a reopened level, so generation goes on as in the server that saved them (`ORACLE served-continue`). Not saved
  with them: proto chunk entities, block ticks, blending data. A region chunk at an earlier status (noise, surface) is generated again.
- **Mixed worlds**: a new chunk's decoration does not change saved FULL neighbours (vanilla would write into them).
- **Structures**: `feature::place_structures` stays W5's hook; a saved generated start holds only its pieces' id, box, orientation and
  depth (not the pieces' own fields). With `generate_features` false no structures are made at all.
- **Block entities and POI**: features place blocks only; the block entities of chests, spawners and bee nests are not made, and the
  level's points of interest (poi.rs, built when the level is made) do not learn the generated chunks' (bee nests).
- **SPAWN**: checkSpawnRules and finalizeSpawn draw from the level's random (vanilla: the WorldGenRegion's random, RandomState's
  positional `worldgen_region_random` at the chunk); a creature type the server does not model is skipped without its yaw draw.
  isPathfindable(LAND) is read as "not a full collision cube" (the blocks' own overrides are not modelled).
- **Flat**: the layers and the biome only (no features, lakes or structure overrides: the default preset has none). FlatLevelSource has no
  initial mobs (ChunkGenerator.spawnOriginalMobs is empty), as here.
- **Light**: a generated chunk lights itself (lightChunk); the light already in its saved neighbours is not checked again at the border.
- **Entities** do not load chunks (vanilla's do not either: they stop at unloaded chunks); mobs that travel by portal use the same
  destination search as players (`nether_destination_for`) and get its generation.

## Tests

`cargo test --release -q wg6 -- --nocapture --test-threads 1` in tools/sim (7 tests): the generator settings from level.dat (flat, noise
with large_biomes, debug, a dimension level.dat does not name, no level.dat), DebugLevelSource's grid, a saved world that never makes a
generator, a flat world generated on join and by the tick budget then saved and opened again (the same blocks, nothing generated again),
the post-processing marks of NOISE and CARVERS, a new level unloaded (not air) when the world generates, and `wg6_oracle_served_chunks`
(also saving the overworld, reopening it and generating the next ring in both servers)
(reads `SIM_WG_ORACLE`, `scripts/pc/rust.sh wgfx`), which prints the `ORACLE served` lines above last.

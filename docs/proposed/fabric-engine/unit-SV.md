# Unit SV: the Rust server saves the world as vanilla 1.21.1 does

Unit SV of TASK-20261203-089 makes tools/sim's server (`serve`) write the world it holds into files vanilla 1.21.1 loads: region, entity and
POI files, level.dat, playerdata and the saved data (FILTER `svsave`: 12 tests in tools/sim).

## When it saves (the CI never does)

Saving happens only when a save directory is set: `SIM_SAVE=DIR` or `forgeaip-sim serve --save DIR` (the world folder written to; it may
be the folder read). Then `save-all [flush]` (forced, as SaveAllCommand), `save-off` / `save-on` (ServerLevel.noSave, vanilla's answers),
`stop` (saves, answers "Stopping the server"; the process is left to the front end) and, only with `SIM_AUTOSAVE=1`, the autosave every
6000 ticks (computeNextAutosaveInterval at 20 TPS; with save-off the players and level.dat are saved, the levels are not). Without a save
directory these commands answer as before (empty) and nothing is read or written: the reading paths, the CI and `host_sim` are unchanged.
With one, opening a world also reads what the CI does not: level.dat's Time, DayTime, GameRules, Difficulty and spawn, the containers'
Items, furnace times and hopper cooldowns from `block_entities`, the `block_ticks` / `fluid_ticks` (due at game time + delay), and a
joining player's `playerdata/<uuid>.dat`.

## What now matches vanilla

- **Formats** (`nbt.rs` writer, `deflate.rs`, `anvil_save.rs`): NbtIo.write (modified UTF-8, END-typed empty lists); zlib (type 2) for
  chunks and gzip for .dat files (one fixed-Huffman block: valid streams, not Deflater's bytes); RegionFile's 4 KiB location and timestamp
  tables, whole sectors, `c.X.Z.mcc` external files for chunks of 256 sectors or more; files written through a .tmp and renamed.
- **Chunks** (ChunkSerializer.write, `serve/save.rs`): DataVersion 3955, xPos/yPos/zPos, LastUpdate, InhabitedTime, Status, sections over
  the light section range of the dimension (the nether and the end: Y 0..15), block_states and biomes as PalettedContainer.pack writes
  them (palette rebuilt in first-occurrence order, Strategy.calculateBitsForSerialization: 0 / 4 / ceillog2 for states, ceillog2 for
  biomes), BlockLight/SkyLight from the light engine when it has run (else the stored arrays), isLightOn, block_entities, block_ticks /
  fluid_ticks with delay and priority, PostProcessing, the four Heightmaps of FULL (WORLD_SURFACE, OCEAN_FLOOR, MOTION_BLOCKING,
  MOTION_BLOCKING_NO_LEAVES, 9 bits), structures. A chunk is rewritten only when it changed (edited cell, container, waiting tick,
  gateway) or has no stored copy; an unchanged chunk keeps its stored bytes (vanilla never saves a chunk not marked unsaved). A rewritten
  chunk keeps the stored copy's other fields (InhabitedTime, structures, PostProcessing, a light mod's keys, block entities the server does
  not model whose block is unchanged); containers are written over the stored tag (Items, BurnTime/CookTime/CookTimeTotal,
  TransferCooldown), end gateways with Age, ExactTeleport, exit_portal.
- **Entities** (EntityStorage, `serve/save_ents.rs`): {DataVersion, Position, Entities} per chunk; Entity, LivingEntity, Mob, AgeableMob,
  Animal fields and every family's own fields, field by field the inverse of `saved.rs` and the `*_read` functions (cave, water, nether,
  pet incl. fox/bee/goat/armadillo/panda, amphibians, shulker, bosses incl. the dragon's phase, horses and llamas, raiders and vex,
  villagers with offers, gossip and inventory), end crystals, item entities (Item, Age, PickupDelay); stored entities of types the server
  does not load stay; an empty chunk is removed.
- **POI** (SectionStorage): {DataVersion, Sections: {y: {Valid, Records: [{pos, type, free_tickets}]}}}.
- **Saved data**: data/random_sequences.dat (salt, flags, each stream's [lo, hi]), raids.dat (raids_end.dat in the End), chunks.dat (the
  forced chunks), scoreboard.dat (objectives and scores) in the overworld; DIM-1 / DIM1 folders for the other levels.
- **level.dat** (PrimaryLevelData): the stored one updated (Time, DayTime, weather, GameRules, Difficulty, spawn, the wandering trader
  spawner, the End's DragonFight, WorldGenSettings' seed, Version 1.21.1), else a new one with vanilla's three noise dimensions.
- **playerdata** (ServerPlayer.saveWithoutId): position, rotation, Dimension, health, food (level, saturation, exhaustion, timer), the
  inventory in Inventory's slot numbers (0-35, 100-103, -106), the selected slot, effects, game mode and abilities, fire, fall, the
  respawn point, seenCredits; read back on join.

## Differences that remain

- Not modelled, written as a new entity has them: XP (XpLevel, XpP, XpTotal 0), the ender chest (EnderItems empty), the recipe book,
  attributes other than max health and speed (and a horse's jump), brains' memories, HurtByTimestamp of players, Invulnerable,
  PortalCooldown. Arrows, primed TNT, falling blocks, leash knots and passengers are not saved.
- The reader takes no attributes but a horse's (saved.rs, unchanged so the CI reads as before): a weak panda's max health does not come
  back from its file; POI free tickets are rebuilt from the blocks, not read; raids_end.dat is written but the End reads raids.dat (as
  before); a player saved in another level than the one it joins keeps everything but its position.
- Compressed bytes differ from Java's Deflater (the data do not); CompoundTag order on disk follows the server's insertion order, not
  Java's HashMap order (no reader depends on it). Heightmaps are recomputed from the blocks of a rewritten chunk.
- The CI world (Fabric with Lithium) stores palettes in generation order; vanilla and this writer rebuild them in first-occurrence order:
  the tests compare decoded cells, not palette order.

## Tests (`serve/save_tests.rs`, `anvil_save.rs`, `deflate.rs`; `cargo test svsave`)

NBT writer round trip and map-wise comparison; typed SNBT; deflate/zlib/gzip through the crate's inflater with reference checksums;
section packing (bits, palettes) and region files (timestamps, an external chunk) read back by anvil.rs; item stacks with components;
36 mob kinds saved, loaded and saved again to the same tag; a world saved and opened again (blocks, a chest's items, waiting ticks, a
sheep, seed and random sequences, weather, time, rules, the player on join, a second save giving the same trees); the commands only with
a directory and the autosave countdown; DIM-1 / DIM1 and their data with the levels coming back; stored entities kept, untouched region
files copied, a composter's POI; heightmaps; three chunks of the CI world written back equal to the stored tree but for LastUpdate and the
palette order, also when written from scratch.

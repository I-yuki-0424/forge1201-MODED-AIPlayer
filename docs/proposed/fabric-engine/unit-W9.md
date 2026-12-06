# Unit W9: generated containers' loot, structure mobs and treasure maps as the real 1.21.1 server makes them

Unit W9 of TASK-20261203-089 takes the leftovers of unit W8 (unit-W8.md "Differences that remain"): the loot of generated containers,
the entities structure pieces add, and the maps and minecarts that come with them. The real server's dumps confirm them key by key.

## What now matches vanilla

| file | vanilla |
|---|---|
| `serve/loot_fill.rs` | RandomizableContainer.unpackLootTable -> LootTable.fill: the seeded LegacyRandomSource (else the table's RandomSequence, else the level's random), getRandomItems, getAvailableSlots (Util.shuffle), shuffleAndSplitItems (Mth.nextInt, nextBoolean), the stacks into the last free slots. The chest-only functions set_stew_effect, set_instrument, set_ominous_bottle_amplifier, set_name, set_enchantments. Unpacked on first access: opening, the hopper's container access, breaking (Containers.dropContents); a comparator peeks without unpacking. Only generator tags (`Gen.bes`) unpack: saved regions keep their old behaviour. Chest, dispenser and pot tables come from the jar through `gen_loot.py`. |
| `serve/loot_map.rs` | ExplorationMapFunction (chests/shipwreck_map's buried treasure map): ChunkGenerator.findNearestMapStructure over the tag's random-spread placements (getNearestGeneratedStructure ring by ring, getPotentialStructureChunk, a valid start via the level's `Structures::starts_in`, tryAddReference when skip_existing_chunks), the nearest of the first ring with a hit, StructurePlacement.getLocatePos (chunk corner + locate_offset); MapItem.create (map_id from idcounts "map" + 1), addTargetDecoration (`map_decorations {"+": {type, x, z, rotation 180}}`, map_color for the types with one). Nothing found: the empty map stays. The tag `worldgen/structure/on_treasure_maps` comes from the jar (`gen_loot.py`). |
| `serve/wgen_w9.rs` | StructureTemplate.placeEntities: the template's tag with Pos, no UUID, the rotated / mirrored yaw, finalizeSpawn(STRUCTURE) for jigsaw pieces (villagers keep type and profession and get AssignProfessionWhenSpawned, cats roll their variant, golems and animals their draws); SwampHutPiece's witch and all-black persistent cat; the monument's elder guardians; ocean ruins' drowned; WoodlandMansionPiece's markers (evoker, vindicator, nextInt(3) + 1 allays); EndCityPiece's sentry shulkers (setPos only). All draws on the chunk's WorldGenRegion random. MineShaftCorridor.createChest's MinecartChest joins as a vehicle with its loot table and seed: it saves LootTable / LootTableSeed instead of Items (ContainerEntity.addChestVehicleSaveData) and unpacks (unpackChestVehicleLootTable, ORIGIN = the cart's position) when opened, broken or read by a hopper. |
| `serve/mob/horse/mod.rs`, `serve/save_more.rs` | The horses' attribute instances are made where vanilla calls getAttribute (randomizeAttributes: a horse's max health, speed, jump; a donkey's, mule's or llama's max health; a skeleton or zombie horse's jump; setOffspringAttribute), not always: a camel or a template camel saves only what it touched (also the cause of the DT rows n2_camel / n2_llama "attributes only in rust"; their DT rerun is left to the DT units). |
| `wg/mod.rs` (`Flat`, `new_flat`), `serve/wgen_w9.rs` `Gen::init_flat` | FlatLevelSource with structure_overrides (features and lakes off, generate_features on): fillFromNoise's layers, getBaseHeight / getBaseColumn over the layers, FixedBiomeSource, sea level -63, ChunkGeneratorStructureState.createForFlat (only the overrides' sets, those with a structure of the biome), applyBiomeDecoration with structure pieces only (adjustGenerationSettings: no features), no beards, no spawnOriginalMobs (FlatLevelSource does not override it). The chunks go through the noise path's decoration (`gen_noise`) without CARVERS workers. Classic flat (villages) is exact against the oracle. |
| `wg/structure/mspieces.rs`, `tmpl.rs` | The pieces hand the server the entities with how vanilla makes them (`How`: Plain, Template with the tag, Marker, Bare); the minecart carries its LootTable and seed. |

## Oracle (real Fabric 1.21.1 server, `tools/wg-oracle-mod`: containers.json after unpackLootTable(null), structure_entities.json)

```
ORACLE loot all 81/81 containers equal            (9 sets: w4/42, w4/42-end, w4b/42, w5/1082013240725284109, w5/42, w7j/42, w7m/1, w7v/1, w7v/42)
ORACLE structure-entities w7v/1 14/14, w7m/1 24/24, w5/42 7/7, w4/42 2/2, w7v/42 43/43, flat/42 12/12   (types not modelled: 0)
ORACLE loot all 83/83 containers equal            (with flat/42)
ORACLE flat 42 25/25 chunks exact (classic flat with villages, chunks 7..11 x 9..13; full 2457600/2457600 cells, post 2457600/2457600)
```

The flat set (`w9/flat/42`) is the real server with `level-type=minecraft:flat` and the classic flat settings (scripts/wg/oracle.sh's new
`levelType` / `generatorSettings` request keys) around the village it starts at chunk 9, 11 for seed 42.

Every slot's ItemStack.save tag is compared (two buried treasure maps included: id, map_id, item_name, map_decorations); every root
entity by type, position, yaw and each key the server saves (villagers, cats, golems, horses, camel, cows, sheep, pigs, witches, chest
minecarts, mansion mobs, elder guardians). The structure-entities test runs the server at game time 0 as the oracle generated at startup
(a camel's LastPoseTick is max(0, t - 53)). Generation ms per chunk are unchanged (no per-tick scan: the unpack is a map lookup on access).

## Differences that remain

- **Maps' saved data**: data/map_N.dat (renderBiomePreviewMap's colours, centre, scale) and idcounts.dat are not written; the id counter
  is read from idcounts.dat once and kept in memory. The chunks the search loads to STRUCTURE_STARTS are not saved as proto chunks, and a
  start's references (skip_existing_chunks) live in memory only. Concentric-ring placements are not searched (no loot table names one).
- **Chest minecarts** from saved regions with a LootTable are not unpacked (only generated ones); a detector rail's comparator does not peek.
- **Flat worlds**: only settings with structure_overrides and features and lakes off are decorated. A flat level without
  structure_overrides (vanilla: every structure set whose structures fit the biome) keeps the plain layers, so the existing flat test
  worlds (no key) keep their expectations; `features: true` (the biome's features plus adjustGenerationSettings' layer handling) and
  `lakes: true` (lake_lava underground and surface in step LAKES) are not done.
- **Post-processing marks in saved neighbours**: nothing to do. W8's note was wrong: WorldGenRegion.markPosForPostprocessing on a FULL
  neighbour reaches ImposterProtoChunk.markPosForPostprocessing, which does nothing (ChunkAccess's default only logs), so vanilla drops
  those marks as the server does. A FULL chunk generated in the session never takes writes (ImposterProtoChunk(levelChunk, false); every
  neighbour of a FULL chunk is decorated before it, here as in vanilla); only chunks read from disk (allowWrites true) do (W8).
- **Light across the saved / new border** (part 3), **POI timing** and **chunks outside the fixed window** (part 5): not done; no light
  oracle exists to show a difference. unit-W8.md's notes on them stand.

## Tests

`cargo test --release -q wg9 -- --nocapture` in tools/sim (11 tests): fill keeps items and is seeded, Util.shuffle order, the chest
functions, the server unpacking on first access, the exploration map (marked, never saved, filled_map ids 0 and 1, the decoration at the
chunk corner + (9, 0, 9), skip_existing_chunks passes a referenced start), the template yaw, structure entities joining, the chest
minecart (saved LootTable/LootTableSeed, unpacked once to the same stacks), and the three oracle tests (`wg9_oracle_loot`,
`wg9_oracle_structure_entities`, `wg9_oracle_flat`). `wg6_oracle` (served 42 25/25), `wg7_oracle` (wg-all 94339072/94339072) and rust/aipbot host_sim stay green.

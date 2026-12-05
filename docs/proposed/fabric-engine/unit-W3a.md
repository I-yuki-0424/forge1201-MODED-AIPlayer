# Unit W3a: world generation FEATURES (the feature engine and the non-tree features)

Unit W3a of TASK-20261203-089 ports vanilla 1.21.1's ChunkStatus FEATURES into `tools/sim/src/wg/feature/` on top of units W1 (NOISE, BIOMES)
and W2 (SURFACE, CARVERS): the decoration of a chunk and its writes into the 3 x 3 around it, every placement modifier, and every
feature type of the overworld, the nether and the End except trees, huge mushrooms and huge fungi (unit W3b) and structure pieces (unit W4).

## What is ported

| file | vanilla |
|---|---|
| `feature/mod.rs` | ChunkGenerator.applyBiomeDecoration (the biomes of the 3 x 3's sections, the decoration seed from the chunk origin, per step the structures hook then the features of the step's index set in ascending order, setFeatureSeed(seed, index, step)), FeatureSorter.buildFeaturesPerStep over BiomeSource.possibleBiomes() in its order (first-seen indices, the (step, index) TreeMap and TreeSets, Graph.depthFirstSearch, reversed), BiomeGenerationSettings.hasFeature, ChunkStatusTasks.generateFeatures (the 3 x 3 at CARVERS, the four final heightmaps primed), `Decorator` (chunks brought to CARVERS on demand, decorated in a given order) |
| `feature/region.rs` | ProtoChunk at CARVERS/FEATURES: setBlockState (the all-air-section shortcut, the final heightmaps as heightmapsAfter(CARVERS) = FINAL_HEIGHTMAPS: primed when missing, then Heightmap.update; the worldgen heightmaps stay as CARVERS left them), Heightmap.primeHeightmaps (a column without a match keeps its value), getHeight priming lazily, the carving mask, markPosForPostprocessing; WorldGenRegion (ensureCanWrite with blockStateWriteRadius 1: writes outside the 3 x 3 are refused and counted, setBlock with the hasPostProcess marks, getHeight + 1), LevelChunkSection writes without heightmaps (BulkSectionAccess), BiomeManager.getBiome over the chunks' BIOMES grids (quart y clamped), the biome source for quarts of chunks the region does not hold |
| `feature/place.rs` | IntProvider (constant, uniform, biased_to_bottom, clamped, clamped_normal, weighted_list), FloatProvider (constant, uniform, clamped_normal, trapezoid), HeightProvider (constant, uniform, biased_to_bottom, very_biased_to_bottom, trapezoid, weighted_list) with VerticalAnchor against the WorldGenerationContext, every BlockPredicate (matching_blocks, matching_block_tag, matching_fluids, solid, replaceable, would_survive, has_sturdy_face, inside_world_bounds, all_of, any_of, not, true), RuleTest (always_true, block_match, blockstate_match, tag_match, random_block_match, random_blockstate_match), every BlockStateProvider (simple, weighted, randomized_int, rotated_block, noise, noise_threshold, dual_noise, rule_based), every PlacementModifier (count, count_on_every_layer, rarity_filter, in_square, biome, height_range, heightmap, surface_relative_threshold_filter, surface_water_depth_filter, block_predicate_filter, environment_scan, random_offset, noise_based_count, noise_threshold_count, fixed_placement, carving_mask), the configured and placed feature registries (inline holders parsed in place) |
| `feature/features.rs` | PlacedFeature.place / placeWithBiomeCheck (each position through the remaining modifiers before the next, as the lazy streams run; every getPositions computes its positions when called), Feature.place's ensureCanWrite on the origin, ore (OreFeature with the BitSet, section writes, air exposure), scattered_ore, disk, lake (the deprecated LakeFeature with barrier and freezing), spring_feature, random_patch / flower / no_bonemeal_flower, simple_block (canSurvive, DoublePlantBlock.placeAt with copyWaterloggedFrom), block_column (truncate), random_selector, simple_random_selector, random_boolean_selector, vegetation_patch and waterlogged_vegetation_patch (java.util.HashSet<BlockPos> iteration order), multiface_growth (MultifaceBlock.getStateForPlacement, MultifaceSpreader with the default spread config), seagrass, kelp, coral_tree / coral_claw / coral_mushroom (tag order of the jar for getRandomElementOf), sea_pickle, freeze_top_layer (Biome.shouldFreeze / shouldSnow, SnowLayerBlock.canSurvive), `trees_w3b` (the stub W3b replaces) |
| `feature/features2.rs` | geode, monster_room (StructurePiece.reorient for the chest, the loot-table and spawner draws), dripstone_cluster, large_dripstone (wind offsetter), pointed_dripstone (DripstoneUtils, Column.scan), bamboo, forest_rock (BlockBlobFeature), underwater_magma, vines, end_spike (SpikeFeature.getSpikesForLevel, iron bar cages, bedrock and fire of the crystal), end_island, netherrack_replace_blobs (BlockPos.withinManhattan), glowstone_blob, nether_forest_vegetation, twisting_vines, weeping_vines, basalt_pillar, delta_feature, basalt_columns (BlockPos.randomBetweenClosed), blue_ice, iceberg, ice_spike, desert_well |
| `feature/survive.rs` | BlockState.canSurvive of the blocks the features place (BushBlock and subclasses, DoublePlantBlock, tall seagrass, small dripleaf, azalea, mangrove propagule, roots and fungi, dead bush, mushrooms, lily pad, seagrass, kelp, sea pickle, spore blossom, moss carpet, sugar cane, cactus, fire, soul fire) |
| `feature/bs.rs` | block states as 1.21.1 state ids (data/data-1.21.1.json and its per-state facts): isAir, the fluid state, liquid, blocksMotion, canBeReplaced, the legacy isSolid (calculateSolid from the collision shape, forceSolidOn/Off), isSolidRender, isFaceSturdy, LeavesBlock, block tags in the jar's order, the oracle's state strings |
| `rand.rs` (W1, extended) | WorldgenRandom over XoroshiroRandomSource (`Rng::W`): BitRandomSource's methods over next(bits), LegacyRandomSource's Marsaglia gaussian whose cached value survives setSeed |

Data: `tools/sim/gen_wg.py` now also writes `configured` and `placed` (the jar's configured_feature and placed_feature, verbatim),
`biome_features` (each biome's 11 step lists) and `block_tags` (every block tag resolved in the tag's own order, which getRandomElementOf
draws from). Float fields are checked to read the same through a double. The structure hook is `feature::place_structures` (unit W4
fills it: the pieces of the step's structures intersecting the chunk, each structure seeded with setFeatureSeed(seed, its index, step)).
Postprocessing marks are kept per chunk (`FChunk::post`); scheduled fluid ticks of springs and lakes are not (they matter for `post`).

## Results (oracle fixed set and w2/42, 2026-12-05, decorated in done.json's featuresOrder)

`ORACLE features-nontree SEED exact/cells (chunks exact/chunks) SET DIM`: every block of every requested chunk except the cells of trees
(oracle cells holding a log, wood, stem, hyphae, leaves, mushroom block, wart block, shroomlight, vine, bee nest, cocoa, mangrove roots,
moss carpet, weeping vines, podzol, and dirt under a log). The second number counts only chunks whose 3 x 3 has no structure start
referenced in the oracle's structures.json.

| set | all requested chunks | chunks without structures in their 3 x 3 | ms per decorated chunk (PC, release, incl. generation to CARVERS) |
|---|---|---|---|
| 42 overworld | 3323704/3331642 cells, 9/34 chunks | 884726/884736 cells, 6/9 chunks | 50 |
| 1082013240725284109 overworld | 3273900/3316906 cells, 0/34 chunks | none (mineshafts everywhere, trial chambers) | 54 |
| 42 nether | 580585/588716 cells, 0/9 chunks | none (a fortress) | 22 |
| 42 End | 1179648/1179648 cells, 18/18 chunks | 18/18 | 7 |
| w2/42 overworld | 5297516/5307609 cells, 11/54 chunks | 2062544/2063912 cells, 1/21 chunks | 56 |

## Remaining differences and their causes

- **Structures (unit W4)**: mineshafts (cave air, oak planks and fences, cobwebs, rails, torches) in almost every overworld chunk of the
  fixed set, the trial chambers of the CI seed (tuff bricks, copper, air), the nether fortress (nether bricks, fences), the ancient city
  of w2/42. Structure pieces are placed in their step before the features, so the features of later steps that read those blocks differ
  too: the lush cave moss and clay patches, cave vines and dripleaves of seed 42 (environment_scan finds other floors and ceilings), the
  glow lichen and pointed dripstone near the corridors. The ring chunks around 999..1001 of the CI seed also lack their trial chambers
  beard (beard.json covers only the requested chunks), so their terrain differs at NOISE.
- **Trees (unit W3b)**: the masked cells, plus what reads them: grass and ferns where a trunk or leaves stood, bamboo podzol and bamboo
  in the CI seed's jungle (the WORLD_SURFACE heightmap includes the canopy), snow on leaves, rooted dirt and hanging roots of
  root_system (it places its azalea tree first, so it is listed with W3b's types), huge mushrooms of the mushroom fields.
- **sculk_patch** (deep dark of w2/42, about 3000 cells of sculk, sculk veins, sensors, shriekers and catalysts): not ported (SculkSpreader
  with its charge cursors and SculkBlock / SculkVeinBlock behaviours); sculk_vein's multiface_growth uses the default spreader instead of
  SculkVeinBlock's.
- **glow lichen** in structure-free chunks (about 100 cells in w2/42, 10 in 42): more single-face lichens than vanilla in places; the cause
  is not found yet (candidates: MultifaceBlock.canAttachTo's collision-shape alternative, approximated by isFaceSturdy).
- **Not ported**: fossil (structure templates with processors), chorus_plant, end_gateway, end_platform, void_start_platform, block_pile
  (villages), bonus_chest; none occurs in the sets above. The legacy isSolid uses Blocks.java's forceSolidOn/Off lists for the blocks
  features meet; mushrooms and lakes see no block light (chunks are not lit during FEATURES).

## Tests

`cargo test --release -q wg3a -- --nocapture --test-threads 1` in tools/sim (13 tests): the WorldgenRandom over Xoroshiro (bits, the
gaussian across setSeed), the decoration and feature seeds, block states and facts, value and height providers, FeatureSorter's order
against every biome's lists, java.util.HashSet<BlockPos> order, the region (refused writes, heightmaps, section writes), canSurvive, and
five `wg3a_oracle_features_*` tests that read `SIM_WG_ORACLE` (`scripts/pc/rust.sh wgfx`), decorate in done.json's order and print the
`ORACLE features-nontree` line with the most frequent differences (`W3A_DEBUG_CHUNK="cx,cz;..."` lists a chunk's differing cells).

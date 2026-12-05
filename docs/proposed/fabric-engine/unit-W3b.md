# Unit W3b: world generation FEATURES (trees, huge plants, the remaining feature types)

Unit W3b of TASK-20261203-089 completes vanilla 1.21.1's ChunkStatus FEATURES in `tools/sim/src/wg/feature/` on top of unit W3a's feature
engine: trees with all their placers and decorators, huge mushrooms, huge fungi, root_system, sculk_patch and the End and spawn features,
plus three fixes to W3a's code that the oracle showed. With them, every chunk without a structure in its 3 x 3 matches the oracle except
2 chunks of dripstone caves and one cell (below).

## What is ported

| file | vanilla |
|---|---|
| `feature/tree.rs` | TreeFeature.place / doPlace / getMaxFreeTreeHeight (FeatureSize two_layers, three_layers, min_clipped_height); TrunkPlacer (getTreeHeight, setDirtAt through the trunk's setter, placeLog with the axis function, placeLogIfFree, isFree, validTreePos) and every type: straight, forking, giant, mega_jungle (Mth.sin/cos table), dark_oak, fancy (treeShape, makeLimb, makeBranches, trimBranches, getLogAxis), bending, upwards_branching (can_grow_through), cherry (two branch offset providers); FoliagePlacer (offset per attachment, placeLeavesRow, shouldSkipLocationSigned, placeLeavesRowWithHangingLeavesBelow, tryPlaceExtension, tryPlaceLeaf with waterlogging) and every type: blob, bush, fancy, spruce, pine (radius + nextInt), acacia, jungle (MegaJungleFoliagePlacer), mega_pine, dark_oak (its own shouldSkipLocationSigned), random_spread, cherry; MangroveRootPlacer (trunk offset, simulateRoots, potentialRootPositions, muddy roots, AboveRootPlacement, getPotentiallyWaterloggedState); every TreeDecorator: beehive (the nest's block entity draws), cocoa, trunk_vine, leave_vine, alter_ground, attached_to_leaves (Util.shuffledCopy); TreeDecorator.Context (the sets as lists in java.util.HashSet order, stable-sorted by y); updateLeaves (the bucket queue over seven java.util.HashSets with iterator().next() + remove(): a leaf can be set twice and end farther than its true distance, as vanilla's trees show); StructureTemplate.updateShapeAtEdge (DiscreteVoxelShape.forAllFaces order) with BlockState.updateShape of the blocks met there (snowy dirt, vines, cocoa, multiface blocks, bushes, double plants, carpets) |
| `feature/w3b.rs` | huge_brown_mushroom / huge_red_mushroom (AbstractHugeMushroomFeature: isValidPosition with each type's getTreeRadiusForHeight, makeCap, placeTrunk), huge_fungus (planted or not, the 6 % huge ones, placeStem, placeHat, placeHatBlock, placeHatDropBlock, weeping vines 23..25), root_system (placeDirtAndTree through the placed tree, spaceForTree, rooted dirt, hanging roots), sculk_patch (SculkPatchFeature, SculkSpreader.createWorldGenSpreader: ChargeCursor.update, SculkBlock.attemptUseCharge with growths, SculkVeinBlock attemptPlaceSculk / onDischarged / regrow / hasSubstrateAccess, the vein's MultifaceSpreader with SculkVeinSpreaderConfig, post-processing marks; ported from serve/mob/sculk.rs's level-side port, which is bound to the server's level and random), chorus_plant (ChorusFlowerBlock.generatePlant, ChorusPlantBlock.getStateWithConnections), end_gateway, end_platform, void_start_platform, block_pile, bonus_chest (the loot seed draw, torches) |
| `feature/features.rs` (W3a, fixed) | MultifaceGrowthFeature.place: the search loop calls `mutableBlockPos.setWithOffset(blockPos, direction)`, so every round tests the cell next to the origin again, never farther (W3a walked out to search_range: about 100 extra glow lichens in w2/42, and through the lichens the lush cave patches and vines of many chunks); MultifaceBlock.canAttachTo with the collision-shape alternative; the sculk vein's growth uses SculkVeinSpreaderConfig |
| `feature/features2.rs`, `bs.rs`, `survive.rs` (W3a, fixed) | MonsterRoomFeature tries both chests (W3a's `break` left both loops after the first); isSolidRender for blocks that do not use their shape for light occlusion (the dumped faces are LightEngine's and empty for them, so cobblestone counted as not solid-render: StructurePiece.reorient turned every dungeon chest north); the vines feature attaches as VineBlock.isAcceptableNeighbour (the collision shape counts, so vines hang on leaves); mushrooms survive at FEATURES only on #mushroom_grow_block (the light read there is 13 or more: the oracle has no mushroom on stone or under snow) |
| `feature/place.rs` (W3a, fixed) | CarvingMaskPlacement with `step: liquid` yields nothing: ChunkGenerator.applyCarvers runs only GenerationStep.Carving.AIR in 1.21.1, so seagrass_simple never places (W3a used the AIR mask: extra seagrass in underwater caves shifted the seagrass and kelp of later attempts) |

Feature types are routed by `w3b::KINDS` (features.rs `Cfg::W3b`); W3a's `trees_w3b` stub is gone.

## Results (PC, release; decorated in each set's done.json featuresOrder; 2026-12-05)

`ORACLE features-nostruct SEED exact/cells (chunks exact/chunks) SET DIM`: every block of every requested chunk except the cells inside a
structure piece's box (every piece of every start in the set's structures.json; unit W4). The second column counts only chunks without a
structure start referenced in their 3 x 3. Set w3b is new (scripts/wg/oracle.sh with OUT_ROOT .../oracle/w3b): one chunk in each
tree-bearing overworld biome of seed 42 (bamboo jungle, birch forest, cherry grove, desert, flower forest, grove, jungle, lush caves,
mangrove swamp, meadow, mushroom fields, old growth pine and spruce taiga, savanna, snowy taiga, sparse jungle, swamp, windswept forest,
wooded badlands) and nether chunks in the crimson and warped forests; seed 42's fixed set holds the dark forest (dark oaks, huge mushrooms).

| set | all requested chunks, piece boxes masked | chunks without structures in their 3 x 3 | ms per decorated chunk (incl. generation to CARVERS) |
|---|---|---|---|
| 42 overworld | 3334927/3339369 cells, 23/34 chunks | 884736/884736 cells, 9/9 chunks | 38 |
| 1082013240725284109 overworld | 3304278/3306914, 12/34 | none (mineshafts, trial chambers) | 40 |
| 42 nether | 574491/575996, 0/9 | none (a fortress) | 17 |
| 42 End | 1179648/1179648, 18/18 | 18/18 chunks exact | 6 |
| w2/42 overworld | 5303223/5304772, 41/54 | 2064384/2064384, 21/21 | 48 |
| w4/42 overworld | 4006329/4008103, 27/41 | 2260991/2260992, 22/23 | 74 |
| w3b/42 overworld | 1866096/1866687, 12/19 | 1375895/1376256, 12/14 | 80 |
| w3b/42 nether forests | 655360/655360, 10/10 | 4/4 | 17 |

W3a's numbers for comparison (trees masked as well): 42 free chunks 6/9, w2/42 free chunks 1/21 with about 3000 sculk and 100 lichen cells.

## Remaining differences and their causes

- **Structures (unit W4)**, all in chunks with a structure in their 3 x 3: blocks structures write outside their own piece boxes (the
  mineshaft's oak planks and the fortress's nether bricks written by fillColumnDown below the box: 151 planks in the CI seed, about 1200
  nether bricks in 42 nether), and the features of later steps that read structure blocks: the lush cave moss and clay patches, cave vines,
  dripleaves and moss carpets beside mineshafts (environment_scan meets corridors), ores and glow lichen beside corridors, crimson fungi and
  roots on the fortress's bricks (42 nether), the trees next to the jungle temple of w3b 84,80. The CI seed's ring chunks around 999..1001
  also lack their trial chambers' beard (W3a). These need W4's pieces; they are not counted as W3b differences.
- **Dripstone caves of w3b/42 212,-304 (259 cells) and -140,-128 (102 cells)**: vanilla has a few more dripstone blocks and pointed dripstone
  (and the water pools of a cluster) than the port, never fewer, so a large_dripstone or a dripstone_cluster (unit W3a) is missing there.
  A stalagmite of a large_dripstone stands at 3399, 21..26, -4857 in vanilla; in the port no large_dripstone origin near it passes the
  column scan. The ports of DripstoneClusterFeature, LargeDripstoneFeature and Column.scan were checked against the Java line by line, the
  chunks' CARVERS blocks and biomes equal the oracle's; the cause is not found (candidates: the 3-D biome filter at an origin in a ring
  chunk, which the oracle does not dump).
- **One cave vine head** (w4/42 0,12 at z = 207, beside the unrequested chunk 0,13): the port places it, vanilla does not; not resolved.
- **Bee nests**: BeehiveDecorator shuffles its candidate cells with `Collections.shuffle(list)`, i.e. java.util.Collections' own unseeded
  Random: which side of the trunk vanilla takes is not reproducible. The port takes the first candidate of the list in its order (the
  occupant draws on the feature's random are made as vanilla makes them). No set above holds a bee nest.
- **Not ported**: fossil. It is StructureTemplate.placeInWorld with processors (block_rot with the settings' random, protected_blocks, rule)
  and the template files: the template placement that structure pieces need as well; it belongs with that port. No set above holds a fossil
  (fossils lie under deserts and swamps; w3b's desert and swamp chunks have none). The planted huge fungus's destroyBlock drops nothing.

## Tests

`cargo test --release -q wg3b -- --nocapture --test-threads 1` in tools/sim (10 tests): java.util.HashSet order with removals, every
configured tree's configuration, an oak on grass (dirt, log, leaf distances never nearer than the true distance), every configured tree on
flat ground (logs, leaf distances), huge mushrooms (the brown cap without corners) and fungi (the base block), the end gateway, the end
platform, the chorus plant, the void start platform, sculk_patch and block_pile, BlockState.updateShape at the tree's edge, isSolidRender of full blocks, and
`wg3b_oracle_features_all_sets`, which reads `SIM_WG_ORACLE` (`scripts/pc/rust.sh wgfx`), decorates each set in done.json's order and prints the
`ORACLE features-nostruct` lines last (a run of only this test ends right after them, and tools/sim has no doc or binary tests, so
`| tee | grep -q` cannot get SIGPIPE), the chunks whose CARVERS stage or biomes already differ (none), the most frequent differences and
`W3B_DEBUG_CHUNK="cx,cz;..."`'s cell list.

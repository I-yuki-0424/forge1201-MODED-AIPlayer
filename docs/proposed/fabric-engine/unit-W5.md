# Unit W5: world generation STRUCTURE BLOCKS (structure pieces placed in the features stage)

Unit W5 of TASK-20261203-089 places the structure pieces of unit W4's starts in vanilla 1.21.1's features stage (unit W3a): every
StructurePiece.postProcess it ports writes its blocks in its GenerationStep.Decoration slot, in vanilla's order, and the result is checked cell
by cell against the real Fabric 1.21.1 server inside every piece box of every oracle set with structures.

## What is ported

| file | vanilla |
|---|---|
| `structure/place.rs` (`place_step`, `Placer`) | ChunkGenerator.applyBiomeDecoration's structure part: per step the structures in registry order (sorted by id; no set shows a difference from it), `setFeatureSeed(decorationSeed, index, step)`, StructureManager.startsForStructure in the chunk's reference set order (a fastutil LongOpenHashSet filled in createReferences' order: `long_set_order` replays its hashing, probing and rehash), StructureStart.placeInChunk (a fresh writable area per start, the reference position from the first piece's box, each piece meeting the area, then Structure.afterPlace). A piece's postProcess changes (heightPosition, template position, box, placed-once flags) are written back into the cached start, as vanilla keeps the piece object. |
| `feature/mod.rs` (hook only) | `Decorator.structures: Option<Placer>`; `place_structures` calls `place_step` before each step's features. `None` (W3a's tests) places nothing. |
| `structure/tmpl.rs` | StructureTemplate: the jar's 1180 templates (`data/wgt-1.21.1.bin`), load order (full blocks, other blocks, block entities, each by y, x, z), StructurePlaceSettings (random per position or shared, palette pick), placeInWorld (processBlockInfos and finalizeProcessing, the box clip, the barrier before a block entity, LootTableSeed drawn for every RandomizableContainer, waterlogging with the LiquidBlockContainer loop, updateShapeAtEdge and Block.updateFromNeighbourShapes when the shape is not known, entities), filterBlocks, BlockState.rotate / mirror (facing, connections, axis, 16-step rotation, rail shapes, StairBlock.mirror, chest type, door hinge). Processors: block_ignore, rule (block, blockstate, tag, random block and random blockstate tests; always_true, linear_pos and axis_aligned_linear_pos; the append_loot, clear, append_static and passthrough modifiers), block_rot, gravity, block_age, blackstone_replace, lava_submerged_block, protected_blocks, capped (positional random, shuffled indices), jigsaw_replacement, nop. |
| `structure/post.rs` | The dispatch over piece types; TemplateStructurePiece types with their makeSettings and postProcess: igloo (lowered to the surface per call, the snow block, the chest marker), shipwreck (average or beached height per call), ocean ruin (OCEAN_FLOOR_WG and getHeight, integrity per brick / cracked / mossy, the suspicious block capped rule, chest and drowned markers), ruined portal (the encapsulated area, its rules, age, protection, lava submersion, blackstone), nether fossil (encapsulated area), end city (overwrite flag, chest marker). PoolElementStructurePiece: single, legacy (STRUCTURE_AND_AIR last), list, feature (the placed feature without the biome check) and empty elements with the element's processors (gen_wgs.py names inline lists `<pool>#<n>`), jigsaw replacement, terrain matching gravity, the structure's liquid settings. |
| `structure/pieces.rs` | StructurePiece's helpers (getWorldX/Y/Z, placeBlock with the orientation's mirror and rotation and the shape-check marks, getBlock, isInterior, generateBox with and without selector, generateMaybeBox, maybeGenerateBlock, generateUpperHalfSphere, fillColumnDown, createChest with reorient); SwampHutPiece (updateAverageGroundHeight), BuriedTreasurePiece, DesertPyramidPiece (updateHeightPositionToLowestGroundHeight, chests once per direction, the cellar with WorldGenRegion's random, the collapsed roof) and DesertPyramidStructure.afterPlace (suspicious sand); RuinedPortalPiece's netherrack spread, drip columns, vines and leaves. |
| `structure/mspieces.rs` | MineshaftPieces: canBeReplaced, isInInvalidLocation (mineshaft_blocking biome, liquids on the faces), corridor (air, cobwebs, supports and torches, chest minecarts, cave spider spawner once, planks, pillars or chains, rails), crossing, room with its entrances (now moved with the start), stairs. |
| `structure/nfpieces.rs` | NetherFortressPieces: all 14 piece classes (the end filler with its own seeded random, corridor chests once, the throne's blaze spawner once, the entrance's lava). |
| `structure/shpieces.rs` | StrongholdPieces: SmoothStoneSelector, the four small doors, all 13 piece classes (room crossing types, five-way crossing openings, library short and tall, portal room with its twelve eye draws, portal and silverfish spawner). |
| `structure/simple.rs`, `templates.rs`, `jigsaw.rs`, `mineshaft.rs` (W4, small edits) | The piece fields placement reads: `K::Template.x` (end city overwrite, ocean ruin integrity / large / warm, ruined portal placement and properties with `cold` from Biome.coldEnoughToSnow at the stub, shipwreck beached), `K::Scattered.hpos / flags`, `K::Pool.elem`, the corridor's hasPlacedSpider. |

Data: `gen_wgs.py` now also writes `processor_lists` and each single element's processors into `wgs-1.21.1.json`, and the templates
themselves into `data/wgt-1.21.1.bin` (3.4 MB: per template its NBT as raw deflate, read with the crate's inflate and NBT reader). All
templates of 1.21.1 are DataVersion 3955: no data fixing is needed.

## Results (2026-12-05, PC, release; `ORACLE structure-blocks <set> <type> <exact cells>/<cells>`)

Every cell of the requested chunks that lies in a piece box of a start referencing the chunk (after placement), counted for the first such
structure, compared with the oracle's FEATURES dump. The sets are decorated in the oracle's own `featuresOrder` with our own beard.

| set | type: exact / cells |
|---|---|
| 1082013240725284109 | mineshaft 9233/9276, trial_chambers 26134/26146 |
| 42 | mineshaft 2943/2967 |
| 42-nether | fortress 13828/13828 |
| w4/42 | mineshaft 1613/1617, ocean_ruin_cold 7/7, pillager_outpost 97/120, ruined_portal 859/864, ruined_portal_ocean 72/72, ruined_portal_swamp 419/432, stronghold 4092/4094, swamp_hut 437/441, trail_ruins 417/417, trial_chambers 11115/11122, village_plains 3114/3175 |
| w4/42-nether | bastion_remnant 6144/6144, fortress 9933/9957, nether_fossil 21/21, ruined_portal_nether 1026/1026 |
| w4/42-end | end_city 7611/7611 |
| w4b/42 | mineshaft 5824/5834, monument 6273/11776 (not ported), shipwreck 2895/2895, trial_chambers 8491/8494 |
| w5/42 (new) | buried_treasure 3/3, desert_pyramid 19845/19845, mineshaft 3117/3121, shipwreck_beached 2268/2268, swamp_hut 1303/1323 |
| w5/1082013240725284109 (new, three igloos without basement) | igloo 822/840, mineshaft 4513/4513 |

Total 154469/160249 cells; without the monument 148196/148473 (99.81 %). Exact: fortress, bastion, end city, trail ruins, desert pyramid,
shipwrecks, nether fossil, ocean ruin, buried treasure, the nether and ocean ruined portals.

Every remaining difference, by cause:

- Trees and huge fungi (unit W3b, `features::trees_w3b` places none): the leaves and logs in the village (61 cells, with the dandelions a
  tree's absence lets the flower feature put elsewhere), the outpost (23), the overgrown and swamp ruined portals' oak leaves (5) and vines
  next to them (13), the swamp huts' vines and leaves (24: TreeFeature's leave_vine decorator), the fortress's crimson fungi and weeping vines
  in w4/42-nether (24).
- W3a's cave features inside mineshafts and trial chambers: glow lichen, moss blocks / carpets, short and tall grass, azalea, cave vines
  (mineshaft 43 + 24 + 4 + 10 + 4 cells, trial chambers 12 + 7 + 3). These appear in W3a's own comparison too; the structure's blocks around
  them match.
- Stronghold: 2 glow lichen cells (W3a).
- Igloo: 18 cells at the edge of one igloo (x 1552..1558, the start chunk's west border) where we have a snow layer on snowy grass and
  vanilla has air on plain grass: SnowAndFreezeFeature (top_layer_modification, W3a) snowed there in our run and not in vanilla's. The
  igloo's own blocks match; the cause (the freeze feature's shouldSnow / heightmap at those columns after the template) is not found yet.
- Ocean monument: not ported (5503 cells; the building's room graph is drawn by its constructor, which W4 did not port either).

No set holds a jungle temple or woodland mansion start (`wg5_find_starts` found none within 250 chunks of seed 42's origin nor within 200 of
seeds 1082013240725284109 and 7); igloos were found for the CI seed (set `w5/1082013240725284109`), none with a basement.

Timing: decorating a chunk with its structures takes about 100 ms in the overworld sets (W3a's features and W1/W2's generation of the ring
included; the overworld start search for the references dominates), 20 to 27 ms in the nether, 13 ms in the End.

## What remains

- Not ported: OceanMonumentPieces (with the building's room graph), JungleTemplePiece, WoodlandMansionPieces and the mansion's start
  (MansionGrid with its random walk; W4 skips the structure), the woodland mansion's afterPlace. No oracle set with a mansion was made.
- Shape updates of TemplateStructurePiece placements (`known_shape` false: igloo, shipwreck, ocean ruin, ruined portal, fossil, end city):
  updateShape is modelled for fences, iron bars and panes and stairs only; walls, plants that cannot survive and the rest keep their
  state. No difference shows in the sets.
- Entities are recorded in `Placer.sink` (template entities with their position, the witch, chest minecarts), not spawned; finalizeSpawn's
  draws (drowned, template mobs) do not use the piece's random. Block entity NBT (loot tables, seeds, spawn data) is recorded beside the
  blocks; the oracle dump has no block entities to compare.
- The data marker chests' loot seed draws (`RandomizableContainer.setBlockEntityLootTable`) are taken when a chest stands below the marker.
- WorldGenRegion's random is created per call of the desert pyramid (its only user here); a feature using `level.getRandom()` earlier in the
  same chunk would share it in vanilla.
- bs's `F_SOLID_RENDER` (unit W3a, `feature/bs.rs`) misses blocks whose occlusion faces are not dumped (stone, planks): W5 uses its own
  `tmpl::solid_render`. W3a's `survive.rs` reads the flag; left to W3a/W3b to avoid a conflict there.
- Template pieces that read heights outside the 3 x 3 region (a shipwreck's height loop) get the bottom of the world where vanilla would
  have the chunk; none happened in the sets.

## Tests

`cargo test --release wg5` (13 tests, 12 run by default): every template loads with its size and its block entities last, every palette
state is a known block, rotate / mirror of stairs, fences, rails, signs, logs and chests, every processor list parses, every pool element
carries its processor list, StructurePiece coordinates per orientation, template boxes equal W4's boxes, one step per structure in id order,
fastutil's reference set order, isSolidRender, `wg5_oracle_structure_blocks` (needs `SIM_WG_ORACLE`; the `ORACLE structure-blocks` lines;
`W5_VERBOSE=1` prints the most frequent differences and timings, `W5_DEBUG=<structure id>` its differing cells, `W5_CELL=x,y,z` the starts and pieces there), and `wg5_find_starts` (ignored: lists
start chunks of the structures without a set; `W5_RADIUS`).

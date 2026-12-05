# Unit W4: world generation STRUCTURE_STARTS and STRUCTURE_REFERENCES (structure placement, starts, pieces, Beardifier input)

Unit W4 of TASK-20261203-089 ports vanilla 1.21.1's structure starts into `tools/sim/src/wg/structure/` on top of units W1 and W2: for any
seed and dimension, which structures start in a chunk, every piece with its type, box, orientation and genDepth, the starts a chunk
references, and the Beardifier input of W1's NOISE stage, checked piece by piece against the real Fabric 1.21.1 server (`wg-oracle.md`).

## What is ported

| file | vanilla |
|---|---|
| `structure/mod.rs` | BoundingBox (constructor sorting, orientBox, intersects, encapsulate, getCenter), StructurePiece.makeBoundingBox, StructurePiecesBuilder (offsetPiecesVertically, moveBelowSeaLevel, moveInsideHeights), Structure.GenerationContext (setLargeFeatureSeed), getBaseHeight / getFirstOccupiedHeight / getBaseColumn / getLowestY / onTopOfChunkCenter through W1's NoiseChunk column, Structure.generate (findGenerationPoint, the biome check at the stub, an empty start is invalid), adjustBoundingBox (+12 when adapting the terrain), StructurePlacement (random_spread linear and triangular, concentric_rings, the four frequency reducers, exclusion zones), ChunkGeneratorStructureState (the sets whose biomes the source can make; ring positions with findBiomeHorizontal and the forked randoms, cached), ChunkGenerator.createStructures (the weighted pick among a set's structures, setLargeFeatureSeed), createReferences (starts within 8 chunks whose box meets the chunk), Beardifier.forStructuresInChunk (rigid pieces with ground level delta, jigsaw junctions) |
| `structure/mineshaft.rs` | MineshaftStructure (normal, mesa with its surface height draw), MineshaftPieces' generation (room, corridor with rails and spider flags, crossing incl. two floors, stairs; depth 8, 80 blocks) |
| `structure/fortress.rs` | NetherFortressStructure, NetherFortressPieces (bridge and castle weights with place counts and in-row rule, 5 tries then the end filler, 112 blocks, depth 30, pending children drawn at random, moveInsideHeights 48..70) |
| `structure/stronghold.rs` | StrongholdStructure (retries with seed + i until a portal room), StrongholdPieces (weights incl. the library and portal room depth rules, the imposed five-way crossing, filler corridors, the constructors' draws, depth 50, 112 blocks, moveBelowSeaLevel) |
| `structure/jigsaw.rs` | JigsawStructure.findGenerationPoint (start height providers, heightmap projection, start jigsaw name), JigsawPlacement.addPieces and the Placer (SequencedPriorityIterator by placement priority, free-space shapes as boxes minus placed boxes, the inside/outside free space, the expansion hack, rigid and terrain-matching heights, ground level delta, junctions, max depth and max distance, dimension padding), StructureTemplatePool (weights, fallback, getRandomTemplate, shuffled templates, getMaxSize), the single, legacy single, list, feature and empty elements (jigsaw blocks shuffled then sorted by selection priority, boxes), JigsawBlock.canAttach, pool aliases (direct, random, random_group with PoolAliasLookup's positional random) |
| `structure/simple.rs` | BuriedTreasureStructure, SwampHutStructure, SinglePieceStructure (desert pyramid, jungle temple), IglooStructure / IglooPieces, OceanMonumentStructure (getBiomesWithin 29 against #required_ocean_monument_surrounding, the MonumentBuilding box), StructureTemplate.transform and getBoundingBox (rotation, mirror, pivot) |
| `structure/templates.rs` | NetherFossilStructure (height provider, base column search), ShipwreckStructure (beached / ocean lists, pivot 4,0,15), OceanRuinStructure (warm / cold, large and cluster probabilities, the cluster positions), RuinedPortalStructure (setups by weight, air pocket, giant portals, mirror, findSuitableY for all six placements), EndCityStructure (lowest y in the rotated 5 x 5 box, y >= 60) and EndCityPieces (the four section generators, recursiveChildren with its random genDepth and collision rule, the bridges' depth -1, one ship) |
| `structure/place.rs` | the structure part of ChunkGenerator.applyBiomeDecoration: per GenerationStep.Decoration the structures in registry order with setFeatureSeed(decorationSeed, index, step), StructureStart.placeInChunk's pieces meeting the writable area (getWritableArea: minBuildHeight + 1 .. maxBuildHeight - 1). `place_structures(structures, cx, cz, step, decoration_seed, each)` is the hook unit W3a calls from its features stage |

Data: `tools/sim/data/wgs-1.21.1.json` by `tools/sim/gen_wgs.py` from the server jar: the 34 structures (biome tags resolved), the 20 structure
sets (rings' preferred biomes resolved), the size of all 1180 templates, the jigsaw blocks of the 973 templates that have any (per palette, in
StructureTemplate's order: blocks with block entity data sorted by y, x, z), and the 186 template pools (elements without their processors).
677 KB.

## Results (2026-12-05, PC, release)

Every start, piece and reference is compared with the oracle's `structures.json` (structure id and start chunk; per piece the type, box,
orientation, genDepth and, for jigsaw pieces, the element), the Beardifier input with `beard.json`, and the NOISE stage generated with our
own beard with the oracle's noise dump wherever the beard is not empty.

| set (seed 42 unless named) | starts exact | references (chunks) | beard (chunks) | NOISE with our beard | ms for the set's starts |
|---|---|---|---|---|---|
| 1082013240725284109 overworld (fixed set) | 4/4 (mineshaft 3, trial chambers 1) | 34/34 | 34/34 | 9/9 | 3800-4700 |
| 42 overworld (fixed set) | 1/1 (mineshaft) | 34/34 | 34/34 | (no beard) | 3800-11000 |
| 42 nether (fixed set) | 1/1 (fortress) | 9/9 | 9/9 | (no beard) | 10 |
| 42 end (fixed set) | 0/0 | 18/18 | 18/18 | (no beard) | 10 |
| `w4/42` overworld (41 chunks) | 18/19: mineshaft 5, pillager outpost 1, ruined portal 1, ruined portal ocean 1, ruined portal swamp 1, stronghold 2, swamp hut 1, trail ruins 1, trial chambers 3, village plains 2; cold ocean ruin equal but for y | 41/41 | 41/41 | 8/8 | 5300 |
| `w4/42-nether` (10 chunks) | 10/10: bastion 1, fortress 5, nether fossil 2, ruined portal nether 2 | 10/10 | 10/10 | 2/2 | 100 |
| `w4/42-end` (16 chunks, outer islands) | 1/1: end city (104 pieces) | 16/16 | 16/16 | (no beard) | 80 |
| `w4b/42` overworld (62 chunks) | 35/38: ancient city 1, mineshaft 23, monument 2, trial chambers 8, village plains 1; 3 shipwrecks equal but for y | 62/62 | 62/62 | 7/7 | 5800 |

Total: 70/74 starts exact, the other 4 equal in everything but the y that postProcess sets (below); 224/224 chunks' references and beard
equal; 26/26 chunks with a structure beard give the oracle's NOISE blocks exactly. W1's `wg1_oracle_noise_*` now take the beard from these
starts instead of `beard.json` and stay 95/95 chunks exact. The largest jigsaw starts (trial chambers with up to 278 pieces, villages with
186, the ancient city) match piece for piece, as do the stronghold's 97 and 121 pieces and the end city's 104 with their random genDepths.

The ocean ruin and the shipwrecks differ only in y: the oracle dumps the starts after FEATURES, and their postProcess moves the template
(OceanRuinPiece by its getHeight, ShipwreckPiece by the heightmap) and recomputes the box. The swamp hut, desert pyramid and jungle temple
do the same (ScatteredFeaturePiece.updateAverageGroundHeight); the one swamp hut in the sets kept y 64. The test counts these separately.

Oracle sets made for this unit (`OUT_ROOT=/mnt/data/forgeaip-play/wg/oracle/w4` and `.../w4b`, `scripts/wg/oracle.sh --request`): the
placement chunks `wg4_locate` lists for villages, outposts, trail ruins, ancient cities, trial chambers, strongholds (the first ring
positions), monuments, mansions, swamp huts, desert pyramids, jungle temples, igloos, shipwrecks, ocean ruins, buried treasure and ruined
portals in the overworld; fortresses, a bastion, fossils and ruined portals in the nether; end city placement chunks at x 62..125 in the
End. No mansion, desert pyramid, jungle temple, igloo or buried treasure start happened to fall on the requested chunks.

Cost: a chunk's references need the starts of the 17 x 17 chunks around it (cached per `Structures`); the overworld sets take about 4 to 6 s
for 34 to 62 chunks, including the 128 stronghold ring positions (each a 57 x 57 quart biome search) computed once. That cost now shows in
W1's NOISE timing (about 130 ms per overworld chunk in `wg1_oracle_noise_*`, which builds the starts for the beard).

## What remains

- Piece placement (STRUCTURE pieces' postProcess, StructureTemplate.placeInWorld with the processors, chests' loot tables, spawners,
  entities): not ported. `place::place_structures` gives each piece in vanilla's order with the random vanilla seeds for it; nothing is
  written yet. The oracle's features dump can check it once it is.
- Woodland mansion: not ported (its placement runs; `generate` reports the type as not ported and makes no start). No oracle set has one.
- Ocean monument: the start (the MonumentBuilding piece with its box) is ported; its room graph (the building's own children, drawn after
  the box) is part of the placement step.
- Shipwrecks too big for a world generation region (x or y > 32): vanilla moves their template position (not the box) at start; left to
  the placement step since it is the last draw and does not change the box.
- Ruined portal `cold` and the other piece properties that only placement reads are not kept.
- The order of several starts of one structure in a chunk (StructureManager.startsForStructure iterates a hash set of references) and
  the order of the Beardifier's pieces: the test compares the beard as sorted lists; the Beardifier sums the contributions, so another order
  can change the last bit of a density.
- Registry order of structures within a decoration step: taken as sorted by id (RegistryDataLoader lists the JSON sorted). Not checked
  against the oracle (it needs the placement port).

## Tests

`cargo test --release wg4` (9 tests, 8 run by default): data, box and template transforms, spread and reducers, direction order, fortress and mineshaft piece
rules, `wg4_oracle_starts` (needs `SIM_WG_ORACLE`; prints `ORACLE starts <set> exact/total`, `ORACLE beard <set>`), `wg4_locate` (ignored:
lists placement chunks to choose oracle requests).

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
| `structure/simple.rs` | BuriedTreasureStructure, SwampHutStructure, SinglePieceStructure (desert pyramid, jungle temple), IglooStructure / IglooPieces, StructureTemplate.transform and getBoundingBox (rotation, mirror, pivot) |
| `structure/templates.rs` | NetherFossilStructure (height provider, base column search), ShipwreckStructure (beached / ocean lists, pivot 4,0,15), OceanRuinStructure (warm / cold, large and cluster probabilities, the cluster positions), RuinedPortalStructure (setups by weight, air pocket, giant portals, mirror, findSuitableY for all six placements), EndCityStructure (lowest y in the rotated 5 x 5 box, y >= 60) and EndCityPieces (the four section generators, recursiveChildren with its random genDepth and collision rule, the bridges' depth -1, one ship) |
| `structure/place.rs` | the structure part of ChunkGenerator.applyBiomeDecoration: per GenerationStep.Decoration the structures in registry order with setFeatureSeed(decorationSeed, index, step), StructureStart.placeInChunk's pieces meeting the writable area (getWritableArea: minBuildHeight + 1 .. maxBuildHeight - 1). `place_structures(structures, cx, cz, step, decoration_seed, each)` is the hook unit W3a calls from its features stage |

Data: `tools/sim/data/wgs-1.21.1.json` by `tools/sim/gen_wgs.py` from the server jar: the 34 structures (biome tags resolved), the 20 structure
sets (rings' preferred biomes resolved), the size of all 1180 templates, the jigsaw blocks of the 973 templates that have any (per palette, in
StructureTemplate's order: blocks with block entity data sorted by y, x, z), and the 186 template pools (elements without their processors).
677 KB.

## Results (2026-12-05, PC, release)

RESULTS

## What remains

- Piece placement (STRUCTURE pieces' postProcess, StructureTemplate.placeInWorld with the processors, chests' loot tables, spawners,
  entities): not ported. `place::place_structures` gives each piece in vanilla's order with the random vanilla seeds for it; nothing is
  written yet. The oracle's features dump can check it once it is.
- Ocean monument and woodland mansion: not ported (their placement and biome checks run, `generate` reports the type as not ported and
  makes no start). The oracle sets have none of either near the requested chunks.
- Shipwrecks too big for a world generation region (x or y > 32): vanilla moves their template position (not the box) at start; left to
  the placement step since it is the last draw and does not change the box.
- Ruined portal `cold` and the other piece properties that only placement reads are not kept.
- The order of several starts of one structure in a chunk (StructureManager.startsForStructure iterates a hash set of references) and
  the order of the Beardifier's pieces: the test compares the beard as sorted lists; the Beardifier sums the contributions, so another order
  can change the last bit of a density.
- Registry order of structures within a decoration step: taken as sorted by id (RegistryDataLoader lists the JSON sorted). Not checked
  against the oracle (it needs the placement port).

## Tests

`cargo test --release wg4` (9 tests): data, box and template transforms, spread and reducers, direction order, fortress and mineshaft piece
rules, `wg4_oracle_starts` (needs `SIM_WG_ORACLE`; prints `ORACLE starts <set> exact/total`, `ORACLE beard <set>`), `wg4_locate` (ignored:
lists placement chunks to choose oracle requests).

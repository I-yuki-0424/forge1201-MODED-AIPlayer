# Unit W7: world generation, the remaining structures and the exact FEATURES stage

Unit W7 of TASK-20261203-089 ports the structures and features that W1-W6 left unported. It finds and fixes the causes of every remaining
difference. Every oracle set's FEATURES stage, structures included, now matches the real Fabric 1.21.1 server cell for cell.

## What is ported

| file | vanilla |
|---|---|
| `structure/monument.rs` | OceanMonumentPieces: MonumentBuilding (the room graph its constructor draws: RoomDefinition connections and openings, the core, the source room, the scan), the wings, entrance archs and walls, the roof, the lower, middle and upper walls, every room class (core, double X / XY / Y / YZ / Z, entry, penthouse, simple, simple top, wing room), spawnElder (elder guardians into the sink). Post-processing goes through `post.rs` (`minecraft:omb`). |
| `structure/mansion.rs` | WoodlandMansionStructure.findGenerationPoint (getLowestYIn5by5BoxOffset7Blocks, y >= 60) and afterPlace (the cobblestone under the pieces). WoodlandMansionPieces: MansionGrid (SimpleGrid, recursiveCorridor, cleanEdges, identifyRooms with Util.shuffle, setupThirdFloor), MansionPiecePlacer (entrance, traverseOuterWalls with its turns, createRoof, corridors and carpets, inner walls and doors, the 1x1, 1x2 and 2x2 rooms of the three floor collections), WoodlandMansionPiece (template, settings, the chest markers with their facing and loot seed; the Mage, Warrior and allay markers clear their cell). |
| `structure/jungle.rs` | JungleTemplePiece.postProcess: updateAverageGroundHeight, MossStoneSelector boxes, stairs, the tripwire, the dispensers (createDispenser with its loot seed), the lever puzzle with sticky pistons and repeater, both chests, the placed-once flags. |
| `feature/fossil.rs` | FossilFeature.place: rotation and template pick, the region-wide box, the OCEAN_FLOOR_WG scan, the depth draw, getZeroPositionWithTransform, countEmptyCorners, both templates placed with the processor lists and the feature's random as the settings' random. |
| `feature/jhash.rs` | java.util.HashSet<BlockPos> as JDK 21's HashMap keeps it: the resize split, treeifyBin (a resize below 64, else a red-black tree bin), putTreeVal and moveRootToFront (a tree bin's iteration order follows its `next` links, not the insertion order), TreeNode.split / untreeify, and removal through Iterator.remove (removeTreeNode with balanceDeletion). `features::hash_order` (vegetation patches) and `tree::JSet` / `PSet` (the leaves' distances) use it. |
| `structure/tmpl.rs` (update_shape) | WallBlock.updateShape (connections, `tall` from the face shape of the block above against the side test boxes, shouldRaisePost). Other blocks fall through to feature::tree's updateShape: snowy dirt, vines, cocoa, multifaces, double plants, and bushes that cannot survive. |
| `structure/pieces.rs` | RuinedPortalPiece.maybeAddVines tests Block.isFaceFull of the collision shape, so leaves carry vines (W5 tested isFaceSturdy). |
| `feature/features2.rs` (W3a) | The dripstone tag is `dripstone_replaceable_blocks`. With W3a's name the tag read as empty, so no dripstone cluster or pointed dripstone found its stone (w3b/42 212,-304 and -140,-128). |
| `tools/wg-oracle-mod` (FeatureTrace mixin), `scripts/wg/oracle.sh` | `TRACE=x0,z0,x1,z1 scripts/wg/oracle.sh ...` writes `trace.txt`: every ConfiguredFeature.place with its origin in the box (the decorated chunk, feature type, origin, result), in call order. `W7_TRACE=x0,z0,x1,z1` makes the Rust port print the same lines. The first line that differs shows the feature where a divergence starts; the HashSet order was found this way. |

## Results (2026-12-05, PC, release, `cargo test --release -q wg7_oracle -- --nocapture --test-threads 1`)

The whole FEATURES stage of every requested chunk of every oracle set (structures, their afterPlace, every feature), decorated in the
set's recorded featuresOrder with our own beard and starts, compared cell by cell with the oracle's dump. Nothing is masked.

| set | exact cells / cells | chunks | ms per decorated chunk |
|---|---|---|---|
| 1082013240725284109 | 3342336/3342336 | 34/34 | 116 |
| 42 | 3342336/3342336 | 34/34 | 105 |
| 42-end | 1179648/1179648 | 18/18 | 7 |
| 42-nether | 589824/589824 | 9/9 | 21 |
| w2/42 | 5308416/5308416 | 54/54 | 85 |
| w3b/42 | 1867776/1867776 | 19/19 | 115 |
| w3b/42-nether | 655360/655360 | 10/10 | 22 |
| w4/42 | 4030464/4030464 | 41/41 | 108 |
| w4/42-end | 1048576/1048576 | 16/16 | 19 |
| w4/42-nether | 655360/655360 | 10/10 | 39 |
| w4b/42 (ocean monuments) | 6094848/6094848 | 62/62 | 140 |
| w5/1082013240725284109 (igloos) | 2654208/2654208 | 27/27 | 147 |
| w5/42 | 3538944/3538944 | 36/36 | 140 |
| w7j/42 (jungle temple) | 884736/884736 | 9/9 | 292 |
| w7m/1 (woodland mansion) | 7962624/7962624 | 81/81 | 108 |
| w7s/42 (warm ocean ruins, desert / jungle / mountain ruined portals, two fossils) | 5308416/5308416 | 54/54 | 101 |
| w7v/42 (desert, savanna, taiga villages; an ancient city) | 7372800/7372800 | 75/75 | 98 |
| w7v/1 (snowy village) | 2457600/2457600 | 25/25 | 150 |
| **total** | **58294272/58294272** | **614/614** | |

The ms column is from W7_VERBOSE runs (most taken before the last fixes) and includes the ring chunks' generation and the structure start search. The
w7j figure is high because its 3 × 3 lies 180 chunks out and the start search there is not cached. A full run of all sets takes about 63 s on the PC (16 threads; the sets run on up to 8 worker threads, W7_THREADS; 290 s on one).

The new sets now give every structure type an oracle set: jungle pyramid, mansion, warm ocean ruin, ruined portals desert / jungle / mountain,
villages desert / savanna / snowy / taiga. With these, every structure type of 1.21.1 is covered. W5's `wg5_find_starts` had found no
jungle temple because it searched by the type name. `wg7_find_starts` (W7_SEEDS, W7_RADIUS, W7_WANT) searches by structure id, and
`wg7_find_fossils` lists where the port places fossils. The sets were made with
`OUT_ROOT=/mnt/data/forgeaip-play/wg/oracle/w7m scripts/wg/oracle.sh 1 overworld 114..122,11..19`, `w7j ... 42 overworld -86..-84,179..181`,
`w7s ... 42 overworld -78..-76,-150..-148 -100..-98,-118..-116 46..48,96..98 -80..-78,-72..-70 -54..-52,-24..-22 -47..-45,-20..-18`,
`w7v ... 42 overworld -102..-98,-114..-110 12..16,138..142 51..55,-57..-53` and `w7v ... 1 overworld -85..-81,-121..-117`.
`wg4_oracle_starts` reads w7m, w7j, w7s and w7v too.

### The causes found (each was a difference before)

- **HashSet<BlockPos> order** (all the lush-cave moss, clay, grass, azalea and cave-vine cells in 42, w4b, w4 and the mansion set, and the leaf
  distance in the CI seed): BlockPos hashes bunch into a few buckets. A ninth entry in a bin resizes the table below 64 and makes a tree bin
  above it, and a tree bin iterates in its own linked order. The port had kept insertion order inside a bucket. The model is checked against
  the JDK in `wg7_java_hashset_order`: 40 adds, 300 adds and 120 adds with removals, compared with what JDK 21's HashSet printed.
- **Wall shapes** (the mansion's cobblestone walls), **snowy grass** (the 7 cells at an igloo's edge, which W5 put at 18), **template
  mushrooms** and **tall seagrass** (warm ocean ruin): StructureTemplate's updateShapeAtEdge and updateFromNeighbourShapes ran only
  fences, panes and stairs.
- **Jungle ruined portal vines**: isFaceFull against isFaceSturdy (leaves).
- **Mansion afterPlace** was keyed by the type name, not the id `minecraft:mansion`.
- **Dripstone** (W3b's open chunks): the tag name.

## Non-determinism in vanilla (proven from the Java; nothing in the sets needed masking)

- **Bee nest side**: BeehiveDecorator.place calls `Collections.shuffle(list3)` (line 52). That overload uses java.util.Collections' own
  static `new Random()`, seeded from the clock and shared across the JVM, not the feature's random. So which side of the trunk a nest takes is
  not reproducible between two vanilla runs. The port takes the list's own order and makes the occupant draws on the feature's random as
  vanilla does. No set holds a bee nest.
- **Equal hashes in a tree bin**: HashMap.putTreeVal and treeify order equal hashes by tieBreakOrder, which falls back to
  System.identityHashCode: BlockPos is not Comparable for comparableClassFor (only Vec3i declares Comparable<Vec3i>). Two positions
  with equal Vec3i hashes lie 31 blocks apart in y, at the same x and 961 apart in z. No feature's set spans that, so this does not occur in
  practice. `jhash` orders such pairs by (y, z, x).
- **Decoration order between chunks**: in a running server a chunk's features read what its neighbours' features already wrote, and the
  order is a race between worker threads (ChunkMap's generation tasks, wg-oracle.md "Checked against saved worlds": two vanilla servers
  differ in 1.5 % of feature cells). The oracle fixes the order by requesting chunks one by one, and the tests replay it.

## What remains

- **Entities**: the mansion's evokers, vindicators and allays are not made (their markers clear the cell as vanilla does). The allays' count
  and every mob's finalizeSpawn draw on the WorldGenRegion's random are not made. No block reads that random after them in a decoration
  step, and the oracle dumps no entities. Elder guardians go to the sink. The monument's ordinary guardians are natural spawns
  (OceanMonumentStructure's spawn overrides, unit W6/spawn), not generation.
- **Server integration (unit W6's list), not done in W7**: features make no block entities (a dungeon's spawner and chests, bee nests);
  generated chunks do not add POI to poi.rs; checkSpawnRules / finalizeSpawn draw from the level's random, not the region's; decoration writes
  into saved FULL neighbours are dropped; flat worlds have layers and the biome only; light at the border with saved chunks is not
  rechecked; generation is limited to the level's window. Structures do place their block entities into the sink.
- The oracle compares FEATURES. The NOISE, SURFACE and CARVERS stages are W1-W2's and exact there; `post` (post-processing) is W6's.

## Tests

`cargo test --release -q wg7 -- --nocapture --test-threads 1` in tools/sim (7 tests, 2 ignored):
- `wg7_oracle_all_sets` (SIM_WG_ORACLE; prints the `ORACLE wg-all` lines above. W7_VERBOSE gives the most frequent differences and the chunks;
  W7_DEBUG=<set>:<cx>,<cz>[;...] gives the cells; W7_ONLY restricts the sets; W7_TRACE prints the feature trace).
- `wg7_java_hashset_order` (the HashMap model against JDK 21's output, `src/wg/wg7_jhash.txt`).
- `wg7_wall_shapes` (low / tall sides, topUpdate, snowy grass).
- `wg7_mansion_pieces` (the entrance's position per rotation, determinism, template pieces).
- `wg7_every_block_tag_named_in_code_exists`.
- ignored: `wg7_find_starts`, `wg7_find_fossils`.

The bot host's determinism test `rust/aipbot/tests/host_sim.rs` passes. Worlds with saved regions do not generate.

# World generation oracle: the real Fabric 1.21.1 server's output, stage by stage

The oracle dumps what the real Fabric 1.21.1 server generates for a seed and a set of chunks: NoiseRouter values at block positions, each
chunk's blocks after each generation stage (noise, surface, carvers, features, full), heightmaps, biomes and structure starts. The port
of vanilla world generation into tools/sim (TASK-20261203-089) is checked against it stage by stage.

Parts: the server-only Fabric mod `tools/wg-oracle-mod` (Mojang names, built like `tools/aipserver-mod`), the runner `scripts/wg/oracle.sh`,
and `scripts/wg/region_compare.py` (a saved chunk from a region file against a dump). Data: `/mnt/data/forgeaip-play/wg/oracle/` (not in git).

## Running it

```bash
scripts/wg/oracle.sh SEED DIM CHUNK...        # DIM overworld|nether|end; CHUNK = CX,CZ or X0..X1,Z0..Z1 (inclusive)
scripts/wg/oracle.sh 42 overworld -2..2,-2..2 1000,1000
scripts/wg/oracle.sh --request FILE           # a request file (below); "seed" is required there
scripts/wg/oracle.sh --fixed                  # rebuilds the fixed set (below), about 2.5 minutes
OUT_ROOT=/some/dir scripts/wg/oracle.sh ...   # another output root
```

Each run builds the mod if its sources changed (`tools/wg-oracle-mod/build.sh`, JDK 21 container, Gradle cache volume `forgeaip-gradle`),
copies the server bundle `/mnt/data/forgeaip-play/fabric/1.21.1/base` into a temp dir under `/mnt/data/forgeaip-play/wg/tmp/`, adds Fabric API
and the mod (nothing else: no Lithium, no Carpet), writes `server.properties` (the seed, the default world type, structures on), and runs
the server in `eclipse-temurin:21-jdk` with `--network none` (no port at all) in a container named `wgoracle-<pid>-<tag>`. The mod does its
work once the server has started, before the first tick, and then stops the server. The container and temp dir are removed afterwards; the
output goes to `OUT_ROOT/<seed>` (overworld), `<seed>-nether` or `<seed>-end`, replacing an older one. A run takes 20 to 40 s.

With `-Dwgoracle.request` set, the mod's mixin (`NoSpawnPrep`) turns off the spawn search (`MinecraftServer.setInitialSpawn`, which loads
full chunks near the origin) and the start region (`prepareLevels`). The server therefore generates no chunk on its own, and a requested
chunk is never already past the stage being copied. Spawn is set to (0, 80, 0) as in a debug world, and nothing else changes.

### Request file

```json
{"seed": 42, "dimension": "minecraft:overworld", "chunks": [[0, 0], [1, 0]],
 "featuresOrder": [[0, 0]], "samples": [[0, 64, 0], [16, 64, 0]], "quarts": [[0, 16, 0]]}
```

`dimension`: `minecraft:overworld`, `minecraft:the_nether` or `minecraft:the_end` (default overworld). `chunks`: chunks to dump.
`samples`: block positions for density.json. `quarts`: extra quart positions (x/4, y/4, z/4) for biomes only. `featuresOrder` (optional) lists
chunks to decorate first, in that order (see "Stages"). The CLI form samples every chunk corner (x = 16 cx, z = 16 cz) at every 8th y from the
bottom of the dimension to its top (overworld −64..320, nether and end 0..256).

## The fixed set

`/mnt/data/forgeaip-play/wg/oracle/` (made 2026-12-05 with `--fixed`):

| dir | seed, dimension | chunks | density samples |
|---|---|---|---|
| `1082013240725284109/` | the CI seed, overworld | −2..2 × −2..2 and 999..1001 × 999..1001 (34) | 1666 |
| `42/` | 42, overworld | the same 34 | 1666 |
| `42-nether/` | 42, the nether | −1..1 × −1..1 (9) | 297 |
| `42-end/` | 42, the End | −1..1 × −1..1 (the island) and 99..101 × −1..1 (outer islands) (18) | 594 |

Density samples cover every chunk corner of these areas: every 16 blocks horizontally and every 8 vertically.

Unit W2 added `w2/42/` (seed 42, overworld, 54 chunks in eroded badlands, badlands, frozen and deep frozen oceans, mushroom fields and
frozen peaks; the list is in `unit-W2.md`), made with `OUT_ROOT=/mnt/data/forgeaip-play/wg/oracle/w2`.

Unit W4 added `w4/42`, `w4/42-nether`, `w4/42-end` and `w4b/42` (seed 42: chunks on structure placement positions, made with
`OUT_ROOT=/mnt/data/forgeaip-play/wg/oracle/w4` resp. `w4b` and `--request`; the chunk lists are each set's `request.json`, the structures
found are listed in `unit-W4.md`). These requests have no density samples.

Unit W5 added `w5/42` (seed 42, 36 chunks: three buried treasures, three desert pyramids, three swamp huts and a beached shipwreck, the starts
found by `wg5_find_starts`) and `w5/1082013240725284109` (the CI seed, 27 chunks around three igloos); `OUT_ROOT=/mnt/data/forgeaip-play/wg/oracle/w5`,
`--request`; the lists are their `request.json`.

## Output format

Each directory holds `request.json` (the request), `server.log`, `done.json` (`seed` as a string, `dimension`, counts, `featuresOrder` = the
order the features pass actually used, `seconds`), and:

**density.json**

```
{"seed": "42", "dimension": "minecraft:overworld",
 "fields": ["finalDensity", "initialDensityWithoutJaggedness", "temperature", "vegetation", "continents", "erosion", "depth", "ridges",
            "barrierNoise", "fluidLevelFloodedness", "fluidLevelSpread", "lava", "veinToggle", "veinRidged", "veinGap"],
 "climateFields": ["temperature", "humidity", "continentalness", "erosion", "depth", "weirdness"],
 "samples": [{"pos": [x, y, z], "v": [15 numbers in "fields" order], "biome": "minecraft:plains", "climate": [6 longs]}, ...],
 "quarts":  [{"q": [qx, qy, qz], "biome": "...", "climate": [6 longs]}, ...]}
```

`v`: `level.getChunkSource().randomState().router()`, each function's `compute(new SinglePointContext(x, y, z))`. That is the RandomState
the server builds from the level's noise settings and seed. Point-wise means no cell interpolation (at cell corners, i.e. x and z multiples
of 4 and y multiples of 8 in the overworld, the interpolated value equals this one), no blending, and the beardifier marker computing 0 (it is
replaced only inside NoiseChunk). Numbers use Java's `Double.toString` (shortest round-trip form, `1.0E-5` style; `"NaN"` and `"Infinity"` as
strings, none so far). `biome` and `climate` belong to the quart holding the sample (x>>2, y>>2, z>>2):
`biomeSource.getNoiseBiome(q, sampler)` and `sampler.sample(q)` as `Climate.TargetPoint` (quantized longs, value × 10000).

**STAGE/CX_CZ.json** for STAGE in `noise`, `surface`, `carvers`, `features`, `full`, `post`

```
{"chunk": [cx, cz], "stage": "noise", "status": "minecraft:noise", "minY": -64, "height": 384, "order": "...",
 "palette": ["minecraft:stone", "minecraft:water[level=0]", ...],
 "sections": [7, [0, 0, 3, ... 4096 ints], ...],
 "heightmaps": {"WORLD_SURFACE_WG": [256 ints], ...},
 "biomePalette": ["minecraft:river", ...], "biomes": [height/4 * 16 ints]}
```

- `palette`: block states as `BlockStateParser.serialize` writes them (`name[prop=value,...]`, the block's property order).
- `sections`: bottom-up, height/16 of them. An int means the whole section is that palette entry; otherwise 4096 palette indices,
  index = (y * 16 + z) * 16 + x with section-local coordinates (vanilla's own section order).
- `heightmaps`: every heightmap the chunk holds at that status (noise..carvers: `WORLD_SURFACE_WG`, `OCEAN_FLOOR_WG`; features adds the four
  final ones; full keeps only the final ones), 256 values, index z * 16 + x, value = `getFirstAvailable` (the y above the top block).
- `biomes`: the chunk's quart grid, index = (qy * 4 + qz) * 4 + qx, qy counted from the chunk's bottom, entries into `biomePalette`.

**beard.json** (unit W1): the Beardifier's inputs of each chunk's NOISE stage as `Beardifier.forStructuresInChunk` collects them, in its
order: `{"cx_cz": {"rigids": [[minX, minY, minZ, maxX, maxY, maxZ, "adaptation", groundLevelDelta], ...], "junctions": [[x, groundY, z], ...]}}`.
Added to the fixed set on 2026-12-05 (the other files of that run were byte-identical to the fixed set).

**biome_parameters.json** (only with `"biomeParameters": true` in the request): `MultiNoiseBiomeSourceParameterList.knownPresets()`, each
preset's entries in list order as `[tmin, tmax, hmin, hmax, cmin, cmax, emin, emax, dmin, dmax, wmin, wmax, offset, "biome"]` (quantized).
Input of `tools/sim/gen_wg.py`.

**structures.json**: `{"cx_cz": [start, ...], ...}`. One start for each structure start the chunk references (STRUCTURE_REFERENCES: every
start whose box reaches into the chunk, including the chunk's own starts):
`{"structure": "minecraft:mineshaft", "start": [cx, cz], "box": [minX, minY, minZ, maxX, maxY, maxZ], "pieces": [{"type":
"minecraft:mscorridor", "box": [...], "orientation": "west"|"none", "depth": genDepth, "element": "..." (jigsaw pieces only)}, ...]}`.
Starts are sorted by structure id, then by start chunk; pieces are in the start's own order.

**entities.json** (unit W8): `{"cx_cz": [{"id": "minecraft:sheep", "pos": [x, y, z], "rot": [yRot, xRot], "nbt": "<SNBT>"}, ...], ...}`. The
entities generation put into each requested chunk (structure pieces at FEATURES, spawnOriginalMobs at SPAWN), as the ProtoChunk holds them
at SPAWN, before FULL hands them to the level; a rider is inside its vehicle's `Passengers`. Written between the features and full stages
(getChunk(SPAWN) of each requested chunk, which also lights them). Sets made before 2026-12-06 lack it; `42` and `42-nether` got it from a
rerun of their request files whose full and post dumps were byte-identical to the old ones.

## Stages

Stages are taken breadth-first. Every requested chunk is brought to NOISE (`ServerChunkCache.getChunk(x, z, status, true)` on the server
thread, the vanilla ChunkMap and pyramid) and copied, then every chunk goes to SURFACE and is copied, then CARVERS. No step of the generation
pyramid needs a neighbour at its own status or a later one (ChunkPyramid: noise and surface need BIOMES at radius 1, features needs CARVERS at
radius 1, all need STRUCTURE_STARTS at 8), and noise, surface and carvers write only into their own chunk, so these three copies are exact and
independent of everything else.

FEATURES writes into the 3 × 3 around a chunk, and a feature reads what its neighbours' features already wrote there. For example, a tree
that does not fit consumes different random draws, and every later tree of the chunk changes with it. Its result therefore depends on the
order in which chunks are decorated. The oracle decorates the requested chunks and their one-chunk ring in a fixed order: `featuresOrder`
first, then the rest sorted by (cz, cx), so row by row from the north-west. It copies only afterwards, so every requested chunk holds its own
decoration and that of all eight neighbours, the state a saved world has. A Rust test must decorate the same chunks in the same order
(`done.json` `featuresOrder`). The ring chunks themselves are not dumped; the port generates them up to CARVERS itself.

`full` is `getChunk(FULL)` as the server hands it out (a LevelChunk; the same blocks as `features`, the final heightmaps only). `post` is
after `LevelChunk.postProcessGeneration`: the shape updates queued during generation, which vanilla runs when a chunk first becomes
block-ticking. Light is not dumped.

Runs are deterministic: the same request gave byte-identical files in two runs (all 34 chunks × 6 stages, density.json, structures.json).

## Reading it from Rust

tools/sim has a std-only JSON parser (`tools/sim/src/json.rs`, `json::parse`, `J::get/at/arr/f/i/s`). It accepts Java's `1.0E-5`. Read
seeds from the directory name or as the string in `done.json` / `density.json` (64-bit seeds do not fit an f64). A test can look like this:

```rust
let dir = "/mnt/data/forgeaip-play/wg/oracle/42";
let d = json::parse(&std::fs::read_to_string(format!("{dir}/density.json"))?)?;
let seed: i64 = d.get("seed").s().parse()?;
for s in d.get("samples").arr() {
    let (x, y, z) = (s.get("pos").at(0).i() as i32, s.get("pos").at(1).i() as i32, s.get("pos").at(2).i() as i32);
    let want = s.get("v").at(0).f();                                    // finalDensity
    assert_eq!(router.final_density(x, y, z), want, "{x} {y} {z}");
}
let c = json::parse(&std::fs::read_to_string(format!("{dir}/surface/0_0.json"))?)?;
let pal: Vec<&str> = c.get("palette").arr().iter().map(|p| p.s()).collect();
for (si, sec) in c.get("sections").arr().iter().enumerate() {
    for i in 0..4096 {
        let want = pal[if sec.arr().is_empty() { sec.i() } else { sec.at(i).i() } as usize];
        let (x, y, z) = (i as i32 & 15, c.get("minY").i() as i32 + si as i32 * 16 + (i as i32 >> 8), (i as i32 >> 4) & 15);
        // compare with the port's block at (x, y, z) after its surface stage
    }
}
```

Such tests read `/mnt/data` and skip when the directory is missing, as the corpus tests do (`CORPUS=`). Compare doubles exactly where the
port claims bit equality (Java and Rust share IEEE doubles; `Math.floor`, `Mth.lerp` and the noise code port literally). Use a tolerance
only for functions that go through `Math.pow`/`exp`, whose last bit may differ.

## Checked against saved worlds (2026-12-05)

The saved world is `/mnt/data/forgeaip-play/sim/worlds/1082013240725284109/region`, made by `scripts/sim/regions.sh` (test-world profile
mods, forceload, r 16, ticked about 1200 ticks, never visited: InhabitedTime 0). For the baseline, a plain server (Fabric API only, normal
spawn preparation, about 200 ticks) was run on the same seed. `scripts/wg/region_compare.py REGION CX CZ ORACLE_DIR [STAGE...]` compares
blocks, biomes, structure references and the pieces of the chunk's own starts.

- **Biomes**: 38,400 / 38,400 quart cells equal (the 5 × 5 around 0,0) against both worlds, and 4,608 / 4,608 in the three chunks below.
- **Structures**: the referenced starts are the same sets in all 25 chunks. The three chunks with a start of their own (mineshafts at
  −1,−9 and 15,−5 with 130 and 133 pieces, buried treasure at −11,−2) have every piece's type and box equal.
- **Terrain**: at the positions the oracle's features left alone (post equals carvers there, 2,248,720 of 2,457,600), 99.38 % equal the
  saved world. The rest are blocks that the saved world's own decoration put there (ore blobs, clay and moss patches, trees).
- **Blocks after features**: these depend on the order and are not equal. Oracle against the saved world: 35,778 of 2,457,600 positions
  differ in the 5 × 5 (1.5 %). Oracle against the plain server: 30,456. The plain server against the saved world: 15,797, with 0 to 2,234
  per chunk. Vanilla is therefore not repeatable either, because its decoration order is a race between worker threads. All differences are
  feature blocks: trees, vines, bamboo, ore and stone-variant blobs, clay and moss patches. With only chunk 0,0 requested (its 3 × 3
  decorated row by row), the oracle's features stage matched the saved chunk 0,0 except at 131 positions. Most of those were leaf distances
  one apart and bubble columns, which come from the saved world's ticks, not from generation. Requesting the 5 × 5 with the centre
  decorated first (as spawn preparation roughly does) was not closer (37,274).
- **Tick effects** in saved worlds (not generation): bubble columns over magma, flowing lava and water, leaf distances, and
  postProcessing that has not happened yet in chunks that never ticked.

So noise, surface, carvers, biomes and structures can be checked exactly against the oracle. Features can be checked exactly only by
replaying the oracle's decoration order, never against a saved world.

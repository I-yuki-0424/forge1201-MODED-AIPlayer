# Unit worldspawn: the Rust server computes vanilla's initial world spawn (TASK-20261208-094)

The Rust server now finds a new world's spawn the way vanilla 1.21.1 does (MinecraftServer.setInitialSpawn), equal to the real server's level.dat SpawnX/Y/Z on all 48 seeds checked, and sweep lines without an explicit x,z start there instead of at 0,0.

## Why

`tools/sim` took the world spawn from `SIM_SPAWN` or used 0,0. Seed sweeps (`scripts/sim/sweep.sh`, `test xN` lines) therefore started every drawn seed at 0,0,
which is often open ocean (`/mnt/data/forgeaip-play/t26/out/b2-gap-placeb-mineb.md`, "Facts common" point 3; D2 of [unit-base.md](unit-base.md)). Only the
per-player scatter around the spawn (join_spawn.rs, [unit-spawn.md](unit-spawn.md)) was ported.

## What is ported (`tools/sim/src/serve/world_spawn.rs`)

- `Climate.SpawnFinder` (`find_spawn_position`): fitness at the origin, then `radialSearch(2048, 512)` and `radialSearch(512, 32)` around the best point so far,
  over `OverworldBiomeBuilder.spawnTarget` (two parameter points: continentalness `span(inland, FULL)`, depth 0, weirdness [-1, -0.16] or [0.16, 1]) on
  `WorldGen::climate` (RandomState's climate sampler; the sampled depth replaced by 0), plus the distance penalty `1e8 * ((x² + z²) / 2500²)²`. Float
  arithmetic as in Java (`h` and `i` are floats, `sin`/`cos` in double, `(int)` truncation).
- `MinecraftServer.setInitialSpawn`: the spawn is the found chunk's (8, getSpawnHeight = 64, 8) until the 11 x 11 chunk spiral (the same j/k/l/m
  turn rule) finds a chunk where `PlayerRespawnLogic.getSpawnPosInChunk` gives a cell: per column (x, then z) MOTION_BLOCKING height k (getHeight =
  first available - 1), rejected when WORLD_SURFACE = k is above OCEAN_FLOOR (water on top), else scanned down from k + 1: a fluid stops the column, the
  first block whose collision shape covers its top face (`Block.isFaceFull(..., UP)`, from the data's collision boxes) gives the cell above it.
- Each chunk the spiral asks for is brought to FULL as serve's generation does (wgen.rs `gen_chunks`: the 3 x 3 decorated in (cz, cx) order, every chunk
  at CARVERS with its structures' Beardifier input, SIM_GEN_CACHE used), on a WorldGen of its own made before serve opens the world. Debug level and bonus
  chest are not ported (neither occurs in the tests); flat and debug overworlds keep the old default.
- `vanilla_spawn(root, seed)`: an initialized world (level.dat has `Data.SpawnX/Y/Z`) keeps its saved spawn, as vanilla loads it; a new world (sweep
  lines write a level.dat with only the seed) gets the computed one.

## How it is used

- `aipbot sim serve` (`rust/aipbot/src/host/sim.rs`, `WorldOpts::open`): an explicit `SIM_SPAWN=x,z` / `x,y,z` / `--spawn` is used as before (override).
  `SIM_SPAWN=auto` or SIM_SPAWN unset = the world's vanilla spawn; the log prints `[sim] vanilla world spawn x,y,z`. `scripts/sim/ci.sh`, host_sim and
  the aipbot tests all pass an explicit spawn, so their runs are unchanged.
- `scripts/sim/sweep.sh`: `SWEEP_XZ` defaults to `auto` (was 0,0), so `test xN` lines start at each seed's vanilla spawn; a fixed line may give
  `auto` in place of x,z; `SWEEP_XZ=x,z` and explicit x,z keep working (`sweep.py`, `sweep_line.sh` pass `SIM_SPAWN=auto`).

## Proof against the real server

`scripts/wg/spawn_oracle.sh SEED...` (new): per seed a throwaway real Fabric 1.21.1 server (docker, no network, the oracle's base install without mods,
default server.properties apart from the seed), stopped once Done, prints level.dat's SpawnX/Y/Z. Run 2026-12-10 on the 40 seeds of
`/mnt/data/forgeaip-play/t26/out/b2plan-1210.txt` and 8 others. The test `serve::world_spawn::tests::worldspawn_matches_real_server` holds the table and
compares the Rust result (about 34 s for all 48 in release; `WS_SEED=<seed>` runs one): **48 / 48 exact (x, y and z)**. Against the x,z of the 40 b2plan lines: 17 equal level.dat's spawn,
21 lie within 10 blocks of it (the bots' join scatter), and two carry 0,0 although the real spawn is far away: `real-pl-pa3`
(-7817549791644433260, real 416, 69, 480) and `real-pl-pb4` (-2127548840023625897, real 272, 97, -224, the "about 280,-234" of the task). Those two plan
entries are not the real spawns; they bear on the open place_a/place_b sim-vs-real gap.

| seed | b2plan line (its x,z) | real SpawnX, Y, Z | sim | |
|---|---|---|---|---|
| -1273358801984586228 | real-mva-m1 (-105,-24) | -112, 106, -32 | -112, 106, -32 | = |
| -2122723119857412842 | real-mvb-d05 (-4,2) | 0, 72, 0 | 0, 72, 0 | = |
| -2127548840023625897 | real-pl-pb4 (0,0) | 272, 97, -224 | 272, 97, -224 | = |
| -224369133467338658 | real-mvb-c04 (-29,51) | -32, 68, 48 | -32, 68, 48 | = |
| -2288347723189789748 | real-mva-m3 (2,-1) | 0, 68, 0 | 0, 68, 0 | = |
| -3217767375545668423 | real-mvb-b05 (-4,102) | 0, 64, 112 | 0, 64, 112 | = |
| -3787938015361664871 | real-mnb-q5 (16,0) | 16, 69, 0 | 16, 69, 0 | = |
| -4478838892722203142 | real-mva-m4 (9,5) | 0, 66, 0 | 0, 66, 0 | = |
| -4868116279633443435 | real-pl-pa9 (0,0) | 0, 74, 0 | 0, 74, 0 | = |
| -5280079951902735668 | real-pl-pa1 (0,0) | 0, 74, 0 | 0, 74, 0 | = |
| -5394121754121179656 | real-mnb-t4 (0,32) | 0, 64, 32 | 0, 64, 32 | = |
| -5453055785745549264 | real-mna-a1 (21,80) | 16, 81, 80 | 16, 81, 80 | = |
| -6260910299219824153 | real-mnb-t5 (-48,80) | -48, 67, 80 | -48, 67, 80 | = |
| -7817549791644433260 | real-pl-pa3 (0,0) | 416, 69, 480 | 416, 69, 480 | = |
| -8034250419589610173 | real-mva-m2 (-4,-4) | 0, 131, 0 | 0, 131, 0 | = |
| -8105238146665096906 | real-mnb-q4 (0,0) | 0, 93, 0 | 0, 93, 0 | = |
| -8515792169566397787 | real-pl-pb7 (0,0) | 0, 70, 0 | 0, 70, 0 | = |
| -8548706111282507099 | real-mna-a5 (23,-66) | 32, 88, -64 | 32, 88, -64 | = |
| -857048361871967149 | real-mvb-c06 (-3,-4) | 0, 156, 0 | 0, 156, 0 | = |
| -8623151481083366631 | real-mvb-b04 (3,-7) | 0, 71, 0 | 0, 71, 0 | = |
| 104826413787301492 | real-mva-m5 (-91,326) | -96, 67, 336 | -96, 67, 336 | = |
| 176112173816964294 | real-mvb-b06 (-9,4) | 0, 57, 0 | 0, 57, 0 | = |
| 2183260714802031086 | real-mnb-r4 (144,-224) | 144, 66, -224 | 144, 66, -224 | = |
| 2881319413658426512 | real-mvb-e06 (-3,24) | 0, 66, 32 | 0, 66, 32 | = |
| 3101525815118948855 | real-pl-pb6 (0,0) | 0, 76, 0 | 0, 76, 0 | = |
| 3466388674783428812 | real-mna-a4 (-5,5) | 0, 65, 0 | 0, 65, 0 | = |
| 492616077280625494 | real-mva-m6 (263,-6) | 272, 67, 0 | 272, 67, 0 | = |
| 5267211198458701401 | real-mvb-e05 (17,4) | 16, 87, 0 | 16, 87, 0 | = |
| 6197580434362453401 | real-mvb-d04 (-4,-2) | 0, 88, 0 | 0, 88, 0 | = |
| 6484167704111602101 | real-mna-a3 (2,4) | 0, 123, 0 | 0, 123, 0 | = |
| 6787335518947524859 | real-mnb-r5 (0,0) | 0, 132, 0 | 0, 132, 0 | = |
| 6911554112844058535 | real-mnb-r6 (-478,17) | -478, 68, 17 | -478, 68, 17 | = |
| 7108870174250507893 | real-mnb-s5 (16,-48) | 16, 67, -48 | 16, 67, -48 | = |
| 7231798053515843605 | real-mna-a6 (-4,7) | 0, 98, 0 | 0, 98, 0 | = |
| 7334367504543075630 | real-pl-pb5 (0,0) | 0, 75, 0 | 0, 75, 0 | = |
| 7429636410057809290 | real-mnb-t6 (-208,128) | -208, 70, 128 | -208, 70, 128 | = |
| 7537244530522855402 | real-mna-a2 (96,64) | 96, 72, 64 | 96, 72, 64 | = |
| 8538981767008857261 | real-mvb-c05 (29,-94) | 32, 102, -96 | 32, 102, -96 | = |
| 8947174757638454848 | real-pl-pa2 (0,0) | 0, 67, 0 | 0, 67, 0 | = |
| 9208748567382084859 | real-mnb-q6 (0,0) | 0, 70, 0 | 0, 70, 0 | = |
| -1 | random | 448, 72, 112 | 448, 72, 112 | = |
| -987654321987654321 | random | 0, 64, 32 | 0, 64, 32 | = |
| 1 | random | 112, 67, 176 | 112, 67, 176 | = |
| 1082013240725284109 | random | 0, 77, 0 | 0, 77, 0 | = |
| 123456789 | random | 64, 68, -48 | 64, 68, -48 | = |
| 42 | random | -32, 81, 0 | -32, 81, 0 | = |
| 7777777 | random | 0, 64, 0 | 0, 64, 0 | = |
| 9000000000000000000 | random | 0, 88, 0 | 0, 88, 0 | = |

Coverage: 23 of the 48 seeds spawn at x = z = 0 (the climate search kept the origin and its chunk's first column was land); the others moved by the
radial search or the spiral, or within a chunk (for example 6911554112844058535 at -478, 68, 17); spawn heights 57 to 156.

## Checks

- `scripts/pc/gate.sh sim 1`: tools/sim builds without warnings, every test passes (incl. the two `worldspawn_*` tests).
- `cargo fmt --check` and `cargo clippy --all-targets -D warnings` on rust/aipbot (the change in sim.rs).
- `sweep.py expand` on a plan with an `xN` line, a fixed x,z line and a fixed `auto` line: `auto` for the drawn seeds, the given x,z kept.

## Open

- The decoration order of the spawn chunks is serve's (sorted rows); vanilla's is a race between worker threads. A feature crossing into the first
  accepted column from a neighbour decorated in a different order could change a spawn; none of the 48 seeds shows it.
- The bonus chest (generate-bonus-chest) and the debug level are not ported.

# Unit fast-spawn: natural spawning made cheaper, exactly; a fast mode that turned out not to pay (TASK-20261211-095)

In a move_a run on the Rust server, natural spawning took 18 % of the server tick's wall time (`[prof]` spawn=118116 ms of srvTick 665748 ms,
unit speed). This unit measured where that time goes. It removed the waste without changing any draw or result: the move phase of the bench
lost about 60 % of its spawn cost. It also built the requested fast mode (`SIM_FAST=1` / `SIM_SPAWNCACHE=0|1`, off by default). The fast
mode is deterministic, but it gave no reliable gain on the two worlds measured, so leave it off.

## Where the time went

The new `SIM_PROF=1` counters in `serve/mob/spawn.rs` (`sp_add`/`sp_take`: time per category, attempts, refusals, pack tries, `mobs_at`
calls, WORLD_SURFACE column scans) show the following. The cost was not in the packs. It was in the attempts that vanilla refuses at once:
`getRandomPosWithin` reads the WORLD_SURFACE height of a random column (`surface`), and that cache (`Sim.cols`) was cleared for **every
column** each time a chunk came into or left the level (`w10_attach`, the unload pass, generation's `put_chunk`). So a moving run rescanned
column after column from y 319 down, cell by cell. In the bench's move phase this meant 216,869 scans per 1200 ticks on the move_a world and
455,934 on the CI world.

## Exact changes (always on; every draw, mob and packet unchanged)

1. **Per-chunk forgetting** (`spawn::forget_cols`, called at the three loader sites): a chunk that is put or taken forgets only its own 256
   columns. Both cached values (MOTION_BLOCKING top, WORLD_SURFACE) read only their own column, so the other columns keep valid values.
2. **Section skip in `surface`**: from the top, a section that is all air in the tile (uniform, or with a palette of only air) and that
   `Sim::set` never wrote is skipped whole. `Sim.fastsp.edit_secs` (fed by `Sim::set`, never shrunk, so it is a superset) records which
   sections were ever written. The cell loop then continues exactly as before.
3. **Pack loop without copies**: the picked entry's `Kind::of` is resolved once per pack. `canSpawnMobAt` borrows the biome's list
   (`with_mobs_at`: no `Vec<String>` clone, no biome `String`). On the try that picked the entry the lookup is skipped: the same position
   gives the same list, which holds the entry. `players_near` is fetched once per chunk instead of once per category.

Proof: `fastspawn_exact_digest_as_main` runs 1200 ticks of spawning (Normal, night) on a flat world with grass, a pool and a cave, then
checks the digest of every live mob (id, kind, position bits) plus one draw of the level random: `778ee51cf024e12f`, 97 mobs. That value
was recorded on main eb4fcebe's `spawn.rs` with only the counters added, and checked again on that tree. In the bench, every counter that
reflects behaviour (attempts per category, refusals, tries, mobs spawned, new mobs per category) is identical between main and this branch.
`fastspawn_surface_equals_full_scan` compares every column with a full top-down scan after fills, a block in an all-air section, removals
and a chunk replaced under the cache. The bench re-checks every cached column against a fresh scan after its moving phase (232,872 columns).
The full `gate.sh` passes.

## Fast mode (`SIM_FAST=1`, `SIM_SPAWNCACHE=0|1` overrides; off by default)

`fast.rs` holds the shared switch, `on()` and `feature(var)`, written identically to unit fast-act's so the two branches merge. `Sim.fastsp.fast`
reads the switch once per level and tests set it directly.

- (a) **No AMBIENT category** (bats).
- (b) **Water categories only where their water can be.** Each chunk gets bits from its section palettes: any water; water in the
  sections of y 48-79; water below y 32; a lush_caves biome. Any `set` in the chunk sets every bit. The bits are OR-ed over the chunks
  within 3, because a pack walks at most 8 tries x 5 blocks = 40 blocks, and are forgotten on load, unload and first edit (`chunk_changed`).
  WATER_CREATURE (squid, dolphin) needs sea-band water. WATER_AMBIENT needs sea-band water, or water plus lush caves (tropical fish). The
  underground category (glow squid, y <= 30) needs deep water. These follow `water::spawn_rules`. A pack keeps the start's y, so an attempt
  in a chunk without such water can never place a mob. The skip therefore changes only the random stream, not where or how often mobs appear.
  AXOLOTLS is **not** gated: this server places axolotls ON_GROUND on clay, out of water (vanilla registers them IN_WATER; see open points),
  so a water gate would change their count.
- (c) **A per-chunk cache of spawnable start positions was not built.** The only static check on a start position is "not a redstone
  conductor": the first try already walks away from the start. After the exact fixes, a refused attempt costs three draws, a cached height
  and one `bf`, so building the cache would cost more than it saves. In a moving run it must be built for every new chunk: 256 heights plus
  every cell's conductor test, whereas sampling touches only a few columns per tick.

Why the bots meet the same mobs: monsters, animals and the water mobs keep every live check (light, time, player distance, placement,
collision). Positions and rates follow the same distribution; only bats disappear. Measured new mobs per 1000 ticks (bench, same world,
same phases, exact / fast):

| world, phase | monster | creature | water_ambient | water_creature | underground | ambient |
| --- | --- | --- | --- | --- | --- | --- |
| move_a, day | 156.7 / 163.3 | 23.3 / 15.8 | 38.3 / 34.2 | 12.5 / 10.8 | 11.7 / 10.8 | 39.2 / 0 |
| move_a, night | 152.5 / 152.5 | 5.8 / 4.2 | 32.5 / 38.3 | 11.7 / 10.8 | 12.5 / 10.0 | 37.5 / 0 |
| move_a, move | 203.3 / 204.2 | 0 / 0 | 52.5 / 62.5 | 15.0 / 16.7 | 20.8 / 15.0 | 44.2 / 0 |
| CI, day | 155.8 / 167.5 | 10.0 / 13.3 | 47.5 / 46.7 | 10.0 / 10.8 | 11.7 / 10.8 | 32.5 / 0 |
| CI, move | 200.8 / 172.5 | 28.3 / 26.7 | 63.3 / 58.3 | 4.2 / 5.0 | 15.0 / 14.2 | 44.2 / 0 |

Determinism: `fastspawn_fast_is_deterministic_and_has_no_bats` (two runs give the same digest, and no bat ever appears).
`fastspawn_water_gate_follows_edits_and_loads` covers the gate.

## Before / after (spawn ms per game second, bench `fastspawn_bench`)

Setup: r 16, four players 240 blocks apart, Normal, 600 warm-up ticks, then 1200 ticks each of day, night, and day with the players moved 32
blocks every 100 ticks. `SIM_PROF=1`, so the figures include the timers' own cost. The VPS was shared, so the wall figures carry noise of
about 30 %; the counters do not.

| world, phase | main | exact | fast | surface scans main -> exact |
| --- | --- | --- | --- | --- |
| move_a seed, day | 9.78 | 9.50 | 7.94 | 36,793 -> 36,793 |
| move_a seed, night | 8.19 | 8.18 | 7.77 | 14,958 -> 14,958 |
| move_a seed, move | **22.77** | **9.19 (-60 %)** | 13.41 | 216,869 -> 100,960 |
| CI seed, day | 4.32 | 2.71 | 4.10 | 28,737 -> 28,737 |
| CI seed, night | 3.33 | 2.32 | 3.15 | 19,281 -> 19,281 |
| CI seed, move | **51.19** | **18.70 (-63 %)** | 19.20 | 455,934 -> 160,005 |

In the move phase spawning fell from about 16 % to about 7 % of the server tick (move_a world: 22.77 of 138.0 ms per game s on main,
9.19 of 125.0 on this branch). Fast mode does not beat exact. The bats it drops cost little. Both worlds have sea-band water within 3
chunks of almost every ticking chunk (rivers, oceans, aquifers), so (b) rarely closes a category. And once the random stream diverges,
the caps fill at other moments, so the attempt counts differ by more than the saving (for example water_creature attempts 42,231 exact
vs 147,992 fast in the move phase). Keep it off. It may pay on dry inland seeds; measure with `FS_CASES=exact,fast` before relying on it.

Run: `DIRTY=1 scripts/pc/rust.sh run 'cd tools/sim && SIM_PERF_WORLD=/mnt/data/forgeaip-play/sim/worlds/<seed> cargo +1.99.1 test --release -q fastspawn_bench -- --include-ignored --nocapture'`
(FS_WARM, FS_TICKS, FS_CASES).

## Open points

- Not run: the end-to-end `scripts/sim/ci.sh` `[det]` comparison with and without `CI_ENV="SIM_FAST=1"` (needs a push to a stage ref).
  With the switch off, the gate and the digest test hold the outputs.
- Axolotls: vanilla 1.21.1 registers AXOLOTL as `SpawnPlacementTypes.IN_WATER` (SpawnPlacements.java:80). This server has no water
  placement for them (`water::mine` excludes Axolotl), and `valid_position_for_mob` refuses them in liquid. A parity gap for the
  amphibian unit; fixing it changes exact outputs.
- What remains of spawning in a moving run: first scans of new columns (now section-skipping), the pack loop's biome zoom per try
  (`with_mobs_at`), and `spawn_state` (1.5-3 ms per game s).

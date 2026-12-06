# Efficiency unit E3: the per-tick game loop of the Rust server (tools/sim serve)

Unit E3 of TASK-20261206-093 made the server's tick (tools/sim/src/serve/**, ticking.rs, weather.rs, sim.rs, data.rs) cheaper without
changing a single answer: every bench case's tick answers are byte-identical before and after (digest below), random draws and packet order
untouched. Branch `e3-sim-serve-tick`.

## Method

`tools/sim/src/serve/e3_bench.rs`: ignored tests on the cached CI world (`AIPBOT_SIM_WORLD`, the bot host's world: centre chunk (0, 0),
radius 16, 1089 chunks), driven through `Server::handle({"op":"tick"})` as the front end does. One line per case:

    BENCH serve <case> ticks=N us_per_tick=.. packets=.. mobs=.. [digest=..]

- `idle players=1|50`: no mob spawning, players on the ground in a grid, 20 warm-up ticks, 400 ticks.
- `spawning players=1|50`: normal difficulty, night, natural spawning, 2000 ticks.
- `machines`: an observer clock driving wire and lamps, a chest emptied through 16 hoppers, water and lava poured; 1200 ticks.
- `E3_DIGEST=1` adds an FNV-1a digest of every tick answer's JSON (the equality check); `E3_PLAYERS` filters the player counts;
  `E3_TICKS=0` runs only the setup.

Run on the owner's PC (WSL2, 16 threads), `scripts/pc/rust.sh run`, the test binary of `cargo +1.99.1 test --release --no-run`:

    $B --ignored --nocapture --test-threads 1 e3_bench_<case>                     # BENCH lines (E3_DIGEST=1 for the digest)
    E3_PLAYERS=n perf stat -x, -e instructions:u $B --ignored --test-threads 1 e3_bench_<case>   # and again with E3_TICKS=0

(`/usr/bin/perf` there is the WSL stub; the working binary is `/usr/lib/linux-tools-6.8.0-151/perf`.) **Instructions per tick** =
(instructions of the case - instructions with `E3_TICKS=0`) / ticks: setup and world open cancel out. Wall time per tick is noisy on the
PC (it varies 20-50 % between runs) and is given only as a hint; instructions are the figure.

"Before" = `main` (after its merge into the branch, 2026-12-06) with only the bench file added; "after" = the branch head. Both on the same
code base, so the digests compare the same behaviour.

## Result (BENCH serve, instructions per tick, millions)

| case | before (main) | after | change | us/tick before -> after (hint) | digest before = after |
|---|---|---|---|---|---|
| idle players=1 | 7.19 | 3.45 | -52 % | 1331 -> 1288 | 623bdb211ccb37b0 |
| idle players=50 | 17.30 | 5.83 | -66 % | 2290 -> 1083 | 273ab487a4373ce2 |
| spawning players=1 | 20.31 | 12.87 | -37 % | 3224 -> 3144 | e8de2fb2e91fb025 |
| spawning players=50 | 45.85 | 21.89 | -52 % | 5878 -> 4880 | 601b5f7b468cdf92 |
| machines | 18.72 | 11.17 | -40 % | 2755 -> 1734 | bf50b25fe6234764 |

Packets and mob counts equal in every case (idle 446 / 18696 packets, spawning 112 / 136 mobs and 23961 / 1521667 packets, machines 9120).

## Per fix (instructions per tick, as measured at each commit against the commit before it)

| commit | fix | measured |
|---|---|---|
| f89f9fb0 | env reads once (`SIM_VIEW` per watcher per tick, `SIM_GEN_*`, `SIM_DATE`) in a `OnceLock`; `Sim.edits` (every `Sim::blk`) and ticking's random-tick section counters on `wg::fx::FxMap` | idle 1 -48 %, idle 50 -18 %, spawning -29 / -19 %, machines -37 % |
| 06bc026e | Fx maps for the NaturalSpawner state, `Ents.ix`, `Ents.sections`, `player_sections`, `Player.tracking`, game rules; `entities_in` looks up the sections of a small box instead of scanning every filed section (same set, same sort) | spawning 50 -27 %, idle 50 -15 % |
| 0de19d90 | Fx name maps of `Data` (`block_ix`, `props_of`, `item_ix`, `ent_ix`: every `redstone::pr` property read hashes a block name); the players' chunk box refuses far chunks before the per-player test of the random-tick loop | idle 50 -32 %, spawning 50 -13 % |
| 8da2e6de | spawn chunk count on a grid instead of a set of every player's 17 x 17; near-player lists shared (`Rc<[i32]>`), not copied; height cache on Fx; the last watcher gets the packet itself, not a clone; players refiled in entity sections only when moved | spawning 50 -8 %, idle 50 -12 % |
| e1154b06 | `entities_in` resolves a player entry by its filed index (was a scan of all players per entry); a section's entries read in place (already in stamp order); player chunks once per pairing pass; the own inventory compared in place, not cloned per tick | idle 50 -9 %, spawning 50 -4 % |
| bdd1728b | `weather::blocks_motion_or_fluid` returns early for air (the heightmap column scan's cells above the ground) | idle 1 -14 %, idle 50 -11 %, machines -5 %, spawning -4 / -3 % |

## Hasher review (determinism)

Every map moved to `wg::fx` was checked for iteration that reaches an ordered output (packets, ticks, saves, random draws). The standard
`HashMap`'s order is random per process, so any such iteration was already a determinism bug; found and fixed (commit 59ee1572):

- `scan.rs` `nearest`: the edited cells were pushed into the M nearest in the map's order, and a stable sort by distance kept the first
  of two equally near cells: which one depended on the hasher. The edits near the bot are now sorted first.
- `light.rs` build: the check queue of edited cells was filled in the map's order; now sorted (light values are order-independent, the
  queue order is now fixed too).

Checked and safe: `obs.rs` (sorted), `ticking.rs` section counts (sums), `poi.rs` (into a `BTreeSet`), `sculk.rs` (sorted after),
`save.rs` rules (sorted) and dirty chunks (set lookups), `entities_in` / villager section lists (sorted by `SectionPos.asLong`),
`portal.rs` / `wgen.rs` / `light.rs` (`any`), `Ents.ix` (lookups; rebuilt from `mobs`), `Player.tracking` (only `contains`), spawn state
(only looked up), `Data` maps (lookups; the one iteration is a test).

## Left alone

- `src/wg/**` (another unit), `rust/aipbot` (unit E1).
- The order-carrying containers (`Ents.order`, `mobs`, the tick queues): their order is the result.
- Wall time of world open (543-856 ms) and the first tick (725-1210 ms): one-off, not per tick.

## Further candidates (not done)

- `serve/tracking.rs:161`: each pairing packet cloned per watcher; the last watcher could take it (as `mob/track.rs` now does). Small, idle 50.
- `weather.rs:226-227`: the remaining non-air cells still compare the name and read `waterlogged` through `rs::pr`; a per-state bit
  (motion-or-fluid) built once in `Data` would make the heightmap scan one table read. Idle and machines, est. a few %.
- `serve/mob/mod.rs:835` `Ents::liv` / `Server::liv`: the player branch still scans `players` by eid where no filed index is at hand.
- `serve/containers.rs:594` `sync_menu` with a menu open still clones the menu's slots per tick (the in-place compare covers only the
  own inventory).
- `serve/mob/spawn.rs:77` `players_near` / `ticking.rs:178` `close_enough`: per chunk a scan of all players; a grid of the players' chunks
  (like the spawn chunk count) would make them O(1). Spawning 50.
- `perf record` on the PC gives no symbols for the test binary (release without debug info): a `[profile.release] debug = 1` build for
  profiling only would let the next unit read the hot functions directly instead of from the code.

## Tests

`scripts/pc/gate.sh e3 1` (build without warnings, all tools/sim tests), `wg7_oracle` (ORACLE wg-all total 100 %), rust/aipbot
`host_sim` (byte-identical run), `STRICT=1 scripts/dt/check.sh` over the differential-test scenarios not in `KNOWN_DIFF.txt`.

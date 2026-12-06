# Efficiency unit E5: the further candidates of units E1, E2 and E3, measured and taken where they win

Unit E5 of TASK-20261206-093 took the "Further candidates" lists of unit-E1.md (rust/aipbot), unit-E2.md (tools/sim world generation, load,
light) and unit-E3.md (tools/sim server tick), measured each one that a bench reaches, kept what wins and left the rest with the reason.
No output changed: every bench case's digest is equal before and after, the world generation oracle stays at 100 %, the bot host's
downstream bytes are equal. Branch `e5-further`.

## Method

As E1-E3 describe it, on the owner's PC (`scripts/pc/rust.sh run`, the test binaries of `cargo +1.99.1 test --release --no-run`):

- **Instructions** (`/usr/lib/linux-tools-6.8.0-151/perf stat -x, -e instructions:u`) are the figure of record; wall times are hints
  (the PC is shared, runs vary 20-50 %).
- **Server tick**: `e3_bench_{idle,spawning,machines}` per case (`E3_PLAYERS=1|50`), once with `E3_TICKS=0`; instructions per tick =
  (case - setup) / ticks. `E3_DIGEST=1` gives the digest of every tick answer.
- **World generation**: `e2_bench_wg` with `E2_DIMS=overworld|the_nether E2_REPS=1`, whole-process instructions; `wg7_oracle` for exactness.
- **Bot host**: `host_bench` per `BENCH_MODE`, whole-process instructions. The bench now runs with `--hash` and prints
  `BENCH host_sim_digest mode=.. digest=..`, a digest of every client's downstream hash (the equality check for front-end changes).
- Profiles: `perf record -e instructions:u --call-graph fp` on a frame-pointer build (`RUSTFLAGS=-C force-frame-pointers=yes`,
  `CARGO_PROFILE_RELEASE_DEBUG=1 CARGO_PROFILE_RELEASE_STRIP=false`, a separate target dir).

"Before" is the branch base (main at 2aec721f) with the bench changes only.

## Result

BENCH serve, instructions per tick (millions), every digest equal:

| case | before | after | change | digest |
|---|---:|---:|---:|---|
| idle players=1 | 3.44 | 3.21 | -6.7 % | 623bdb211ccb37b0 |
| idle players=50 | 5.84 | 5.20 | -11.0 % | 273ab487a4373ce2 |
| spawning players=1 | 12.62 | 12.38 | -1.9 % | e8de2fb2e91fb025 |
| spawning players=50 | 21.67 | 20.37 | -6.0 % | 601b5f7b468cdf92 |
| machines | 11.17 | 10.97 | -1.8 % | bf50b25fe6234764 |

BENCH wg (e2_bench_wg, whole process, G instructions): overworld 45.04 -> 43.08 (-4.4 %), the_nether 15.42 -> 14.71 (-4.6 %); the
biomes stage 1.29 -> 0.27 ms per chunk (overworld cold). ORACLE wg-all total 94339072/94339072 (986/986) 100 %.

BENCH host_sim (host_bench, whole process, G instructions), downstream digests equal (idle 18e0f79d14dfdfd7, walk 054dd4997dd82c47,
cmds 3a5c5abce3ef4de0):

| mode | before | after | change | deliver wall ms (hint) |
|---|---:|---:|---:|---|
| idle 50 bots | 31.32 | 30.39 | -3.0 % | 147 -> 107 |
| walk 50 bots | 39.03 | 36.99 | -5.2 % | 268 -> 186 |
| cmds 16 bots | 24.64 | 23.98 | -2.7 % | 83 -> 48 |

## Candidates, one by one (largest expected gain first within each area)

| candidate (source list) | measured before -> after | kept / dropped, why |
|---|---|---|
| spawn.rs `players_near` + ticking.rs `close_enough`: per chunk a scan of all players with two `floor` calls each (E3) | spawning 50: 21.67 -> 20.64 M/tick (-4.8 %), idle 50: 5.84 -> 5.47 (-6.4 %) | **kept** (96cde728): the players' chunks computed once per chunk loop (`NaturalSpawner` state `pl`, `Rt::near_cs`), same order, same tests. `floor` is a libc call on the x86-64 baseline, which made it count. A grid was not needed after that |
| weather.rs heightmap scan (E3: a per-state motion-or-fluid bit) | idle 1: 3.44 -> 3.21 (-6.7 %), machines -1.8 %, spawning -1.3 / -1.7 % | **kept** in another form (32e1b0bf): the cost was the ~250 air cells above the ground, not the name tests of the few solid ones. `motion_blocking` now skips a tile section held as one non-blocking state (the air above the ground) and reads only its edited cells, top down as before. The per-state bit would only have touched the first solid cell: not done |
| tracking.rs pairing packets cloned per watcher (E3) | idle 50: about -0.04 M/tick (-0.8 %) | **kept** (5a945475): the watchers found once per player, the last takes the packet |
| wg own BIOMES fill replaying the neighbour's record (E2) | wg overworld -4.4 %, nether -4.6 % of the whole bench; biomes stage -79 % | **kept** (f99a0275): `NoiseChunk::cache2d_y_free` checks the wrapped graph (every node below a Cache2D ignores y: noises with y scale 0, shift A/B, no y gradient, weird sampler, old blending or beard); then the NOISE stage cannot tell a Cache2D left by a real fill from an empty one, and `Recorded::replay_names` replays the record with the RTree's last result as E2's `replay`. Oracle 100 % |
| aipbot sim front end JSON path, `deliver` (E1) | walk -5.2 %, idle -3.0 %, cmds -2.7 %; deliver wall -30 to -42 % | **kept** (ad2bd414): the copies serve makes of one packet for each watcher arrive one after another; the last shaped, converted and encoded packet is reused when name and params are equal to the bit (`same_bits`: 0.0 and -0.0 told apart). Block changes are encoded once per change, not per client. The text round trip itself stays (it is the front end's design) |
| containers.rs `sync_menu` with a menu open cloning the slots (E3) | not reached by any bench (no menu open) | dropped: nothing to measure; the open-menu path builds `menu_items` per tick, which is a new list, not a plain clone |
| mob/mod.rs `Server::liv` player scan by entity id (E3) | below 0.5 % of every case's profile (not visible) | dropped: a scan of <= 50 ints; looking the mob up first would need player and mob ids to be disjoint, which nothing guarantees |
| `Section::from_blocks` linear palette at world load (E1, E2) | not on the world load path any more | dropped: E2 moved loading to `anvil::chunk_sections`; the remaining callers are flat/debug world chunks, `replay.rs` and `poi.rs` tests |
| wg density functions as a flat instruction list (E2: 3-5 ms per overworld chunk, the largest) | `Ev::compute` is 22.7 % self of e2_bench_wg | dropped: a rewrite of the evaluator (conditional evaluation of Mul/Min/Max/Range, caches with counters), not a small local edit as the brief requires. The largest item left |
| wg graph wrapped once per world (E2) | `NoiseChunk::new` 1.3 % of e2_bench_wg | dropped: about 1 %, and fewer NoiseChunks are made now that own fills replay |
| wg `base_height` cached by column (E2) | 1.4 % of e2_bench_wg | dropped: the stop predicate is a closure (no cache key), and the column cannot be resumed past an earlier stop; about 1 % |
| nbt.rs key strings, light.rs sky-source scan (E2) | load 0.08 ms per chunk, light 0.2 ms per lit chunk (E2's figures) | dropped: once per load / under 1 % of a generated chunk (~40 ms); not per tick |
| aipbot `world::Snapshot` per physics step (E1) | ~1 % of the bot step, which is 1.8 % of a walk run | dropped: under 0.1 % of the bench |
| aipbot `State::events` never drained (E1) | memory only | dropped: build/drive/feed.rs now drains it (`take_events`), so the events are read; build/ is out of this unit's scope. The queue stays bounded at `MAX_EVENTS` |

## What is left

- `wg/chunk.rs` `Ev::compute`: a flat instruction list per NoiseChunk (3-5 ms of an overworld chunk). A planned rewrite with its own
  oracle runs, not a local fix.
- `wg/chunk.rs` `compute_substance` (18.8 % self of e2_bench_wg) and `Improved::noise` (13 %) are vanilla's arithmetic.
- Server tick (spawning players=50, instructions share): `track_mobs` / `to_watchers` (10.7 % incl. the per-watcher packet clones the
  answer format needs), `entities_in` 4.6 %, `colliders_for` 4.2 %, `spawn_state` 4.8 %, `tick_chunk_rest` 5.7 % self (memory bound: the
  random section reads miss the cache, vanilla's random ticks do the same reads). None of them was on the lists; each needs its own look.
- `tick_chunk_rest`: `s.d.block(st).name == "lava"` per random tick could be a per-state flag; small.

## Tests

- `STRICT=1 scripts/dt/check.sh` over every differential-test scenario not in `tools/sim/dt/KNOWN_DIFF.txt`.
- `scripts/pc/gate.sh e3 1` (build without warnings, every tools/sim test).
- `cargo test --release -q wg7_oracle`: ORACLE wg-all total 100 %.
- rust/aipbot: `cargo fmt --check`, `clippy --all-targets -D warnings`, `cargo test --lib --bins --test host_sim --test host_service`
  (host_sim: byte-identical runs).
- The digests above (E3_DIGEST of every serve case, host_bench's downstream digest per mode) equal before and after each commit.

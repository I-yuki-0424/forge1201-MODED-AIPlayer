# Unit speed: where a full T26 test's wall time goes on the Rust server, and a persistent CARVERS cache per seed (TASK-20261208-094)

A full T26 test on a fresh seed ran at about 2.7x real time on one core (mine_a seed 7231798053515843605: 1794 game s in 666 wall s),
where the short CI tests on cached-region worlds run at 20-45x. This unit measured where the wall time goes, removed the largest cost
that can be removed without changing any output (world generation's NOISE, SURFACE and CARVERS stages, through a cache that is bit-identical
by construction), and lists what is left. Every output is unchanged: the same `[det]` hashes, verdicts and result JSON numbers.

## How it was measured

`SIM_PROF=1` (new; profiling only, no tick reads a clock without it) makes `aipbot sim serve` print a `[prof]` line with every minute
report: the lockstep's phase timers (`Prof`, the BENCH's), the time in `ls.step()` and in the service pass, the generation's own counters
(`Gen.ms` = [setup, structures + beards + CARVERS of the batch, CARVERS of the ring + FEATURES, FULL: tile, light, spawn, post], chunks
made FULL, cache hits and misses) and the server tick split by part (`tools/sim/src/tprof.rs`: w10, gen, the level's steps by kind,
fluid sweep, entity tracking, players). Runs: `CI_ENV="SIM_PROF=1" scripts/sim/seed_run.sh LABEL origin/stage-sim-speed
"mna mine_a 7231798053515843605 -4,7" "mva move_a -3948922381433624433 0,0 DIST=2000"` (two tests at a time, one core each; the VPS was
shared with other jobs (load 8-10 of 12), so wall seconds carry that noise; `perf` is not usable here, perf_event_paranoid = 4).

## Profile (before: no cache; ms of wall in the run, `aipbot sim serve` at 99 % of its core throughout)

`ls.step()` is 99 % of the host's wall: the harness (node) and the service pass cost almost nothing (svcPass < 1 s per run), the bots'
own thinking is small (poll + step + brain + rest about 2-4 % of the run).

| part (whole run; generation rows from the cold-cache run, which includes the cache writes: the uncached run had 143.8 s of generation in mine_a by wall 600 s, about 22 %) | mine_a (670 s wall) | move_a DIST=2000 (cold run, 1020 s wall, loaded box) |
| --- | --- | --- |
| world generation, total (`Gen.ms` sum; in the server tick's `gen` and in the front end's `deliver`) | 185 s (28 %) | 414 s (41 %) |
| ... of it NOISE + SURFACE + CARVERS (+ structures, beards) | about 145 s | about 330 s |
| ... of it FULL (tile, light, spawn, post) | 20 s | 53 s |
| server tick: mobs (`tick_mobs`) | 203-215 s (31 %) | 311 s (30 %) |
| server tick: natural spawning per chunk (`spawn_for_chunk`, incl. ambient/water categories every tick in peaceful) | 133-146 s (20 %) | 82 s |
| server tick: block ticks, fluid ticks, random ticks (`level::next` itself) | 90-96 s (14 %) | 73 s |
| server tick: spawn state, entity tracking, rest | 25 s | 32 s |
| exchange (joins: the spawn area made at join) | 18-23 s | 22 s |
| bots (poll, physics, brain, flush) | 28 s | 13 s |

Timeline: in mine_a the first 4 minutes are generation-bound (4 bots at 4 starts 2000 blocks apart: 1587 chunks FULL in the first 60 s,
14 game s), after that the run is server-tick bound (12-15 ms per tick: mobs, spawning and random ticks over about 1800 loaded chunks
whose entities all tick; nothing unloads). move_a keeps walking into new terrain: generation stays at 25-35 s of every minute.

## What changed

1. **Persistent CARVERS cache per seed** (`tools/sim/src/wg/gcache.rs`, `SIM_GEN_CACHE=dir`). A chunk at CARVERS is a pure function of
   the code, the seed, the dimension and its settings, the chunk and its Beardifier input (that is why unit W8 can make it on worker
   threads). The cache stores exactly what `Decorator::ensure` builds from `WorldGen::generate_carved_post` (block states, biome ids, carving
   mask, post-processing marks in order; zlib, about 8 KB per chunk) and a hit rebuilds the same `FChunk` (`FChunk::from_parts`, the same
   two heightmaps primed, the same marks). Keys: the folder by `SIM_SRC_HASH` (new `tools/sim/build.rs`: FNV over every file of
   `tools/sim/src` and `tools/sim/data`, so any server change starts a new cache), seed, dimension, settings hash; the file by chunk; the
   beard's hash inside, checked on read (a different beard, a short or damaged file = a miss, made fresh). Writes go to a temporary file and
   are renamed (parallel runs on one seed are safe). The worker pool (`wgen_pool.rs`) stores what its workers make and does not ask for a
   cached chunk. Only the CARVERS stage is cached: which chunks exist and are FULL, the decoration, its order, the loader's `saved` test
   and every random draw stay as they were (a FULL-chunk region cache would not be bit-identical: decoration reads neighbours by the
   order chunks are made, and the loader would see `load_ticks` instead of `gen_ticks`).
   `SIM_GEN_CACHE_CHECK=1` also makes every hit fresh and stops the process when the two differ.
2. **The simulated CI mounts it** (`scripts/sim/ci.sh`): `SIM_GEN_CACHE_DIR` (default `/mnt/data/forgeaip-play/sim/gencache`, empty =
   off) as `/gencache` with `SIM_GEN_CACHE=/gencache`, so every run of `ci.sh`, `seed_run.sh` and sweeps on the same seed reuses the chunks
   an earlier run made (B2's loop reruns the same seeds after each bot change: rust/aipbot is not part of the key). Folders nobody wrote to
   for 14 days are removed at the start of a run. Size: 125 MB after about 15,000 chunks (mine_a + move_a + three CI seeds).
3. **`SIM_PROF=1`** counters (above): `rust/aipbot/src/host/sim.rs` (serve's minute report), `tools/sim/src/tprof.rs`, marks in
   `serve/mod.rs` `tick_level`. Off by default; the timers only read the wall clock when it is set.

## After (same commit 8b604612, same load; cold = empty cache, warm = second run)

| run | mine_a wall (game 1794 s) | move_a wall (game 1384 s) | generation ms mine_a | generation ms move_a |
| --- | --- | --- | --- | --- |
| before (117a38cc, instrumentation only) | 652 s = 2.75x | 853 s = 1.62x | 143,767 (at wall 600 s) | (not in the log) |
| cold cache (writes it) | 770 s = 2.33x (box loaded by the gate) | 1026 s = 1.35x (same) | 184,991 | 413,999 |
| warm cache | 631 s = 2.84x | 692 s = 2.00x | 42,589 (-77 %) | 96,091 (-77 %) |

Game seconds per wall second: mine_a 2.75 -> 2.84 (+3 %, inside the load noise), move_a 1.62 -> 2.00 (+23 %) with a warm cache. The generation part itself falls
by 77 % in both (NOISE/SURFACE/CARVERS gone; FEATURES 20-38 s and FULL 18-51 s remain). mine_a gains little because after its first
minutes it is bound by the server tick, not generation (table above). Writing the cache costs a cold run CPU (zlib in tools/sim's own
deflater); the cold row was also measured while the 25-minute gate ran on 6 cores, so its excess over "before" is part load.

## Identity proof

- mine_a seed 7231798053515843605: `[det] t=33600 b54638fe4d9e67f9` and final `[det] 743067f2d502ab94 (ticks 35886)` equal in the
  baseline (main 6cfdbb9d, `simci-1210-0014-6cfdbb9d-b2fit-mna/a6`), before, cold, warm and the check run; the result JSON
  (`ci-1210-*-spd-{prof1,cold,warm}-fixed/mine_a-w0.json`) equal to the baseline's: sec 1794, passed 4, every bot's `have`
  (cobblestone 271 / 482 / 394 / 656 ...) and deaths 0.
- move_a DIST=2000 seed -3948922381433624433: final `[det] 7ee911793d16a8ca (ticks 27698)` in before, cold and warm; result JSON equal
  (sec 1384, passed 2 of 4, the same bots).
- `SIM_GEN_CACHE_CHECK=1` mine_a on the warm cache: 4718 hits, every one equal to a fresh chunk, `[det]` unchanged.
- Simulated CI `REF=origin/stage-sim-speed TESTS="move_a mine_b place_a" scripts/sim/ci.sh` (1210-0230-8b604612-spd-ci, cold for these
  seeds): 3/3 PASS, `[det]` move_a 3dc58176f8b69321, mine_b ad66fdf2f3fc888f, place_a 0a5609dc87ab9762, equal to
  1209-2336-6cfdbb9d-b2fit on main 6cfdbb9d. A warm rerun (`spd-ci2`) was broken by an in-place edit of ci.sh while it ran (bash read the changed file): not evidence, to be repeated.
- `scripts/pc/gate.sh sim 1`: ok (38 tests match `sim`, among them `sim_speed_gcache_roundtrip`: a stored chunk reads back with the same
  blocks, biomes, mask, marks and primed heightmaps; another beard and a damaged file are misses).
- The server bench digests (E3) and the oracles do not pass through `Decorator::ensure` with a cache (`SIM_GEN_CACHE` unset: `cache` None,
  the old code path).

## What is left (next candidates, by measured share)

- **Mobs (30 %)**: every mob of every chunk ever generated ticks (no unloading, no entity-ticking range), about 1800 chunks in mine_a.
  Needs a sampling profile of `mob_tick` (AI goals, navigation, collisions) on the PC or with callgrind; a modelling change (vanilla's
  entity-ticking range, chunk unloading) would change outputs and belongs to the sim-real units, not efficiency.
- **Natural spawning per chunk (20 %)**: `spawn_for_chunk` runs the ambient and water categories on every chunk every tick even in
  peaceful (vanilla does the same work; the cost is per chunk, about 2 us).
- **Random and scheduled ticks (14 %)**: about 21 ns per random tick, already tight (E3/E5).
- **Generation that remains**: FEATURES (decoration) and FULL (light, spawn, post) per chunk; the W8 worker pool cannot run in the CI's
  one-core containers (`--cpus 1` gives `available_parallelism` 1, so 0 workers). `CI_CPUS=4` would give 3 CARVERS workers on a first
  run (not measured here; it cuts wall, not CPU, and a warm cache already removes that stage).

## Not done / open

- A fresh seed (empty cache) is not faster: the cache helps reruns only. Fresh-seed speed needs CPUs (W8 workers with `CI_CPUS>1`).
  A check of the worker path with the cache (`CI_CPUS=4`, cache folder `gencache-pooltest`, then `SIM_GEN_CACHE_CHECK=1` on it: labels
  `spd-pool`, `spd-pchk`) was started at the end of this unit; its result was not read here. Until it is, the pool's cache writes
  (`wgen_pool.rs`) are unverified on a real run (the CI's one-core containers never start workers).
  **Closed 2026-12-11 by unit-fast-gen.md**: the pool's cache entries are bit-identical (10,456 checked hits), `[det]` does not depend on
  the CPUs, but the pool runs nearly serially (2 cpus = 1.07x), so sweeps stay at 1 cpu per line.
- mine_a's main cost, the server tick (about 65 %: mobs, spawning, random ticks), is unchanged.

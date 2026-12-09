# Unit unload: vanilla chunk ticket levels on the Rust server (entity ticking, chunk list, mob cap)

This unit (TASK-20261208-094) gives the Rust server vanilla 1.21.1's chunk ticket levels: only the chunks a player, the spawn or a
forceload holds now tick entities and blocks, count toward the mob cap, or join the shuffled chunk list. Far mobs no longer fill the cap.

## What the sim did before (found in the code)

- **Window:** `aipbot sim serve` opens the cached world's window, `SIM_R` = 16, which is 33 x 33 = 1089 chunks around the spawn. Units
  W10/W11 never unload it. Units W10/W11 load chunks beyond it around the players and unload them two chunks past the view
  (`wgen_w10.rs`, `wgen_w11.rs`). In mine_a (4 bots 2000 blocks apart) about 1800 chunks are loaded.
- **Entities:** `tick_mobs` ran checkDespawn and the tick for every entity of every loaded chunk. Only entities in a chunk that was not
  loaded at all were skipped (`w11_skip`). Items and falling blocks always ticked.
- **Chunk list:** `ServerChunkCache.tickChunks` (`ticking.rs chunks_begin`) shuffled *every* loaded chunk with Level.random. Vanilla
  shuffles only the BLOCK_TICKING chunks, so the number of Level.random draws per tick was wrong. Spawning and random ticks then ran for
  chunks within 8 of a player (`close_enough`). That part was right.
- **Mob cap:** `spawn_state` counted every non-persistent mob in any loaded chunk, the far window included. The spawnable chunk count
  (players' 17 x 17) was already vanilla's.

## Vanilla 1.21.1 (decompiled `/mnt/data/forgeaip-play/vanilla/1.21.1/src`)

- **Two trackers.** `DistanceManager` keeps the main `ticketTracker`, which decides FULL / BLOCK_TICKING / ENTITY_TICKING status and
  what is loaded. It also keeps `tickingTicketsTracker`, which answers `inEntityTickingRange` and `inBlockTickingRange`. A ticket of level
  L gives a chunk at Chebyshev distance d the level L + d, and a chunk takes its lowest level.
- **Player, main tracker:** `PlayerTicketTracker` adds a PLAYER ticket at level 31 on every chunk within `serverViewDistance`. The level
  is therefore 31 + max(0, d - view).
- **Player, ticking tracker:** one ticket at level `max(0, 31 - simulationDistance)` at the player's chunk.
- **START ticket** (`ServerLevel.setDefaultSpawnPos`): radius spawnChunkRadius + 1, level 33 - 3 = 30 by default, in both trackers.
- **FORCED ticket:** level 31, in both trackers.
- **Status levels:** 33 = FULL (entity sections TRACKED: in `getAllEntities`, so counted by `NaturalSpawner.createState`). 32 =
  BLOCK_TICKING (`getTickingChunk`, in tickChunks' list). 31 = ENTITY_TICKING (sections TICKING: in the `entityTickList`, and
  `isNaturalSpawningAllowed`).
- **`ServerLevel.tick` entity loop:** checkDespawn runs for every entity in the `entityTickList`. The tick itself runs only when
  `inEntityTickingRange` also holds. A mob in that ring can therefore despawn without moving.
- **`tickChunks`:** shuffles the BLOCK_TICKING list. For each chunk it requires `isNaturalSpawningAllowed` and
  `anyPlayerCloseEnoughForSpawning`; it then spawns, and runs tickChunk only if `shouldTickBlocksAt`.
- **Test worlds:** view-distance 10 and simulation-distance 8 (`docker/tw/compose.yaml`).
  - Entities tick within 8 chunks of a player.
  - Between 9 and 10 chunks they get checkDespawn only.
  - At 11 and 12 they are FULL: counted for the cap, but not ticked.
  - Beyond 12 chunks they are hidden.
  - At the spawn, entities tick in 3 x 3 chunks, and 7 x 7 chunks are FULL.

## What changed

- `tools/sim/src/tickets.rs` (new) holds the two trackers' levels from the players, the START ticket (overworld,
  `spawnChunkRadius`) and the forced chunks. `Server::tickets_refresh` runs at the start of each level tick, after W10's loading.
- **Entity loop** (`mob/mod.rs tick_mobs`):
  - An entity outside ENTITY_TICKING is skipped (`tickets_skip`).
  - A mob there gets checkDespawn and then ticks only within `inEntityTickingRange`.
  - Vehicles, arrows and primed TNT are skipped outside either range, because their checkDespawn does nothing.
  - Item entities (`fluid.rs items_next`) and falling blocks (`gravity.rs`) tick only in both ranges.
- **Chunk list** (`ticking.rs`): only BLOCK_TICKING chunks are shuffled. The spawning step needs ENTITY_TICKING and a near player;
  tickChunk needs `inBlockTickingRange`.
- **Mob cap** (`mob/spawn.rs spawn_state`): only mobs in FULL chunks count.
- **Switch:** `SIM_TICKETS=1` turns this on (default off in the code, so every unit test and the 372 older differential scenarios keep the
  fixed window). `scripts/sim/ci.sh` sets `SIM_TICKETS=1` and `SIM_SIM_DIST=8` for every simulated CI and seed run.
  - The view distance is `SIM_VIEW` (default 10, clamped 2..32).
  - `CI_ENV="SIM_TICKETS=0"` gives the old behaviour.
- **Unloading:** a window chunk without tickets is not taken out of memory. It becomes hidden: its entities neither tick nor count, and
  it leaves the chunk list. Vanilla with saving off keeps such chunks in memory in the same way (ChunkMap.tick skips processUnloads). With
  saving on, vanilla writes the entities and reads them back unchanged when a player returns, which is the same state. The chunks beyond
  the window still unload as in W10/W11.

## Proof against the real server (differential test)

- **New scenarios** `ul_border_frozen` and `ul_border_ring` (`scripts/dt/catalogue_unload.py`, key `wide`: 4):
  - **Setup:** the real side forceloads chunks -2..2, so chunks 3 and 4 are BLOCK_TICKING / FULL without entity ticking. The Rust dt world
    then loads -4..4 with the same tickets.
  - **What they check:** pigs in the air in chunks 3, -3, 4 and (-3, -3) hang there, while pigs in chunks 1 and 2 fall.
  - **Result:** `STRICT=1 scripts/dt/check.sh ul_border_frozen ul_border_ring` gives 2/2 identical (report-20261210-033942).
- **Not in the catalogue,** because the Rust `/summon` reads no TNT or arrow tags and `/tp` moves players only. On the real server, a
  primed TNT summoned with `fuse:3` in chunk 3 keeps its fuse, and an arrow shot from chunk 2 stops at x 48.06 as it enters chunk 3
  (real-20261210-032203).
- **Whole catalogue:** STRICT, 374 scenarios, 372 identical. The two that differ are `n3_dt13_mvs0` and `n3_dt13_swim`, exactly
  `KNOWN_DIFF.txt` (report-20261210-034219). Nothing got worse.
- **Unit tests:**
  - `tickets_player_view_and_simulation_distance` and `tickets_start_and_forced` check the level arithmetic.
  - `tickets_unload_freeze_and_mob_cap` checks a server with one player. Zombies 9 and 13 chunks away do not move. The one 9 away counts
    toward the cap, the one 13 away does not. With tickets off, all count.

## Speed and verdicts on the Rust server

A/B on the same commit (5567fd6e on `refs/heads/stage-sim-unload`), both runs at the same time. The off run used
`CI_ENV="SIM_PROF=1 SIM_TICKETS=0"`, the on run `SIM_TICKETS=1`. Command: `CAP=25 scripts/sim/seed_run.sh unl-t1|unl-t0
origin/stage-sim-unload "mna mine_a 7231798053515843605 -4,7" "mva move_a -3948922381433624433 0,0 DIST=2000"`. The VPS ran at load
13-14 on 12 cores because other sweeps were running. Runs: simci-1210-0408-5567fd6e-unl-t1 / -unl-t0.

| run | game s / wall s | verdict | deaths | mobs ms per game s (cumulative `[prof] mobs=` at a comparable game time) | `[det]` |
| --- | --- | --- | --- | --- | --- |
| mine_a, tickets off | 1794 / 666 = 2.69x | 4/4 | 0 | 139 (interpolated to game 1196 s) | 743067f2d502ab94 |
| mine_a, tickets on | 1293 / 508 = 2.55x | 4/4 | 0 | 95 at game 1196 s (-32 %) | 58d6afc160f4c507 |
| move_a DIST=2000, tickets off | 1385 / 756 = 1.83x | 2/4 (N, W fail) | 2 + 2 (N, W) | 231 at game 1100 s | 7ee911793d16a8ca (= unit speed's) |
| move_a DIST=2000, tickets on | 1670 / 959 = 1.74x | 2/4 (N, W fail) | 2 + 2 (N, W) | 178 at game 1076 s (-23 %) | 0c53c1794d400e64 |

Earlier references, measured under other load: unit speed's warm runs gave mine_a 2.84x and move_a 2.00x.

**The speed did not improve.** The mob tick costs 23-32 % less per game second (one seed each, VPS at load 13-14), but the overall game-per-wall rate is the same
within noise. The reason:
- Four bots 2000 blocks apart hold 4 x 17 x 17 = 1156 entity-ticking chunks at simulation distance 8. Vanilla ticks those too.
- Hiding the rest of the ~1800 loaded chunks therefore removes less than half of the mob work, and the spawning work (only near players)
  is unchanged.
- With tickets on, the move_a run also generated more chunks: 10929 against 8650, and 3835 cache misses against 1024, because the bots'
  paths differ.
- So the wall times compare different runs, not the same work.

**Verdicts and deaths did not change** in these two tests. The fidelity change shows in the outputs: the `[det]` hashes differ, and
mine_a needed 1293 game s instead of 1794 s.

**Whole simulated CI** (`REF=origin/stage-sim-unload LABEL=unl-ci scripts/sim/ci.sh`, tickets on by ci.sh's default):
- **Same as before or better:** move_b, place_b, build_t and build_ci better; tags, place_a, mine_b, move_a, container_b same.
- **Fails, as before:** place_c (1156 wrong cells, was 1159).
- **move_n:** 4/4, no baseline.
- Worse: none.

**Sweeps do not get the change yet.** `scripts/sim/sweep.sh` writes its own `env.list` (SIM_VIEW=10, ...) and does not go through
`ci.sh`'s environment. Its sweeps therefore still run with tickets OFF until `SIM_TICKETS=1` and `SIM_SIM_DIST=8` are added there. That
file is another unit's and was not edited here. `scripts/sim/human.sh` (the owner's play server) is unchanged too.

## Not done / open

- **Scheduled block and fluid ticks, block entities and block events** in hidden window chunks still run. Vanilla's LevelTicks checks
  `isPositionTickingWithEntitiesLoaded` and `shouldTickBlocksAt`. These are cheap and rare in the far window, but they are a fidelity gap.
- **Hidden entities are still in memory.** `@e` selectors and the tracking code still see them. Vanilla's `getEntities` would not, though
  no client is ever near them. Items in hidden chunks keep their age.
- **Not proven by the differential test:** the mob-cap count and the ring between simulation and view distance (checkDespawn without a
  tick). The dt runner has no real player with tickets, and its forced chunks put both trackers at the same level. Both are covered only
  by the unit test above and the source reading.
- **Entities still ticked without a ticket check:**
  - `Ent::Thrown`.
  - Everything ticked after the entity loop: llama spit, fireballs, shulker bullets, wither skulls, end crystals, leash knots, item
    frames and paintings, armor stands (`tick_hangs`).
- **The FULL ring is mostly missing.** W10 makes chunks only within the generation radius (`SIM_GEN_RADIUS`, default `SIM_VIEW`) and
  unloads them beyond radius + 2. The ring at view + 1 and view + 2, which vanilla holds FULL and counts toward the cap, exists here only
  where a player has been. Its animals are missing from the cap.
- **Two radii:** tickets use `SIM_VIEW`, while loading uses `SIM_GEN_RADIUS` when that is set.
- **No ticket timing:** the player ticket throttling (`ticketThrottler`) and the one-tick delay of a new player ticket are not modelled.
  Levels follow positions in the same tick.

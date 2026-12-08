# Unit fid: the server differences unit base found, fixed (TASK-20261208-094)

Unit fid fixes D2, D3, D4 and D6 of [unit-base.md](unit-base.md). It also addresses the mob-density remark in D7. The aim is a simulated run that starts and plays like the real test worlds.

## What changed

| item | before | now | where |
|---|---|---|---|
| D2 `spreadplayers` | Teleported to the top of the exact centre cell. No liquid check, no random spread, never failed, players only. | Vanilla SpreadPlayersCommand, ported line by line. Centre: Vec2Argument with centerCorrect (integer + 0.5), as floats. Area: centre ± maxRange. `under maxHeight`. createInitialPositions and spreadPositions (10000 rounds). Position.isSafe rejects water, lava, bubble column and fire under the spawn, and any spawn y at or above maxHeight. getSpawnY: the first non-air block under two air blocks. After 10000 rounds: "Could not spread N entity/entities around X, Z (... at most D)". Targets: players and mobs (armour stands included). Unloaded columns are generated first, as ServerLevel.getBlockState does. | `tools/sim/src/serve/spread.rs` |
| D3 day time | Every world started at 6000. | `serve::open` reads `level.dat` Data.DayTime. A world with no DayTime (a new world, e.g. `seed_run.sh`'s) starts at 0, as PrimaryLevelData does. Game time keeps 6000. `Server::new` (the DT runner, unit tests, the dry-build planner) is unchanged. | `serve/mod.rs` `world_day_time` |
| D4 entity selectors | `targets()` returned players only, so `execute if entity @e[type=zombie]` found nothing. | EntitySelector over players and mobs. Arguments: `type` (including `!type`), `distance`, `x/y/z`, `limit`, `sort`, `name`. Order: players by join, then mobs by insertion; then a stable sort and the limit. Used by `kill`, `execute if/unless entity`, `execute as/at` (which now fork once per entity as vanilla does; `as` a mob makes `@s` that mob) and `spreadplayers`. `targets()` stays for the player-only commands. | `serve/selector.rs`, `serve/commands.rs` |
| density (D7) | The simulated CI loaded and generated SIM_VIEW 4: 9 x 9 chunks per bot. The spawn cap counts 289 chunks per player (correct), but mobs only spawn in the 81 loaded ones: about 3.6 times denser near a bot. | `scripts/sim/ci.sh` passes `SIM_VIEW=10`, the test worlds' `VIEW_DISTANCE` (docker/tw/compose.yaml). Loaded and generated chunks are then 21 x 21. NaturalSpawner spawns in every chunk within Chebyshev 8 and < 128 blocks of a player, as vanilla does with simulation-distance 8. `CI_ENV="SIM_VIEW=4"` restores the old setting. | `scripts/sim/ci.sh` |
| D6 night | The CI's move_a ends before day time 13000. | Plan line `move_n`: move_a.js on move_a's seed, `DIST=300 LIMIT_MIN=15 START_TIME=13000`. A new harness argument `START_TIME` in `scripts/t26/move_a.js` runs `time set` after the world opens. The bot body is untouched. | `scripts/ci/plan.txt`, `scripts/t26/move_a.js` |

### The random of `spreadplayers`, and why it is not the level random

The brief asked for "the level random as vanilla draws them". The 1.21.1 source says otherwise: `spreadPlayers` uses `RandomSource.create()`. That is a NEW LegacyRandomSource seeded by `RandomSupport.generateUniqueSeed()` (seedUniquifier ^ System.nanoTime()). Level.random is never drawn, so this command shifts no later draw of the level.

It cannot be seeded on the real server without a mixin. The simulated path must not read wall time either. So the simulated server seeds the same LegacyRandomSource algorithm from the world seed, the game time and the centre. A run is reproducible and each draw has vanilla's distribution. The differential scenarios avoid the randomness through their geometry:
- exactly one safe cell in range (coast, under a roof), or
- none at all (sea).

### Checked and left as is

NaturalSpawner's spawnable-chunk count is DistanceManager.naturalSpawnChunkCounter (`FixedPlayerDistanceChunkTracker(8)`): every chunk within Chebyshev 8 of a player, 289 per isolated player, loaded or not. `spawn.rs` already counted exactly that.

The ticking side: entity ticking needs the TickingTracker level ≤ 31. The player ticket is at 31 − simulation-distance (8) = 23, so that means within 8 chunks. anyPlayerCloseEnoughForSpawning is ≤ 8 and < 128 blocks. With the real worlds' 8 the two coincide. The sim's chunk loop already applies the second test to every loaded chunk. What was missing was only loaded chunks out to 8, and SIM_VIEW 10 supplies them.

Known difference: the sim ticks mobs in loaded chunks 9-10 away; vanilla does not (they are not entity-ticking).

Not modelled: teams (every entity's team is null, so `respectTeams true` gives one position), item entities in the generic selector (they keep their own `type=item` path), `tp` of mobs, and the selector arguments dx/dy/dz, tag, scores, nbt, gamemode.

## Tests

- `scripts/pc/gate.sh fid094 5`: ok, 7 tests match:
  - `fid094_selector_parse`
  - `fid094_spread_refuses_the_sea`
  - `fid094_spread_finds_the_one_dry_cell`
  - `fid094_spread_moves_a_mob_and_counts_targets`
  - `fid094_selector_sees_mobs`
  - `fid094_execute_at_forks_over_mobs`
  - `fid094_new_world_day_time`
- host_sim (`rust/aipbot/tests/host_sim.rs`, the cached world): 2 passed, identical run to run.
- Differential test, `STRICT=1 scripts/dt/check.sh fid_spread_coast fid_spread_sea fid_spread_under_roof fid_select_mobs`: **4/4 identical** at every step (report `/mnt/data/forgeaip-play/dt/report-20261208-234243.json`). The existing scenarios that use `@e`, `execute as` or `execute at` (n1_plate_wood_item, n1_plate_weighted, n1_tripwire_item, n2_slime, n2_kill_drops) were rerun STRICT: 5/5 identical. Scenario source: `scripts/dt/catalogue_fid.py`. On the real side:
  - the coast stand goes from 3.5, 1, 3.5 to 9.5, 1, 9.5;
  - the sea stand stays;
  - the under-roof stand lands on the slab at y 2 and settles to 1.5;
  - the selector scenario kills the nearest stand, puts gold under the two others, and sets the diamond, emerald and glass markers.

## Simulated runs

All runs on the Rust bot host, at stage commits b7649049 and 7b422ccd. Run folders are under `/mnt/data/forgeaip-play/t26/out/`.

### mine_a at -5453055785745549264 (`scripts/sim/seed_run.sh`, spawn 21,86): D2 accepted

| run | Mn1 (spawn) | Mn2 (+2000, 0) | Mn3 (0, +2000) | Mn4 (+2000, +2000) |
|---|---|---|---|---|
| main 2972cbf3, control (`simci-1209-0028-2972cbf3-t094-fidctl`) | 21.5, 79, 86.5 | **2021.5, 61.09, 86.5 (sea)** | **21.5, 61.09, 2086.5 (sea)** | **2021.5, 61.09, 2086.5 (sea)** |
| fid (`simci-1209-0000-b7649049-t094-fidmn`, `-0013-…-fidmv` view 4 and 10, `-…-fidt6` day 6000) | 23.5, 81, 89.5 (random spread within ±3) | could not spread: stays at 21.5, 79, 86.5 | the same | the same |

The real run on this seed (unit base, Mn2-4 "no (D2)") left these bots at the spawn too. No bot goes into the sea any more.

**New difference (D8, server side, not in this unit's brief).**

What happens in the simulation: with all four bots now at the spawn, all four fail `obtain wood` (unreachable: `line_of_sight` unmet at 17, 70, 99 after three router moves; 3600 s timeout). The main control's Mn1, alone at that spot, got its wood in 17 s.

What happens on the real server: Mn2-4 got their wood in 62, 72 and 20 s. Real bots also start on DIFFERENT cells. The real result `mine_a-abA-1208-0502/mine_a-w2.json` records the starts 23,80,89 / 23,83,75 / 17,80,82 / 14,82,74.

The likely cause: the simulated server joins every player on the one spawn cell. `Server::world_spawn` says so: "ServerPlayer.adjustSpawnLocation spreads players within spawnRadius at random; here the spawn itself". Vanilla scatters each join within spawnRadius 10. A refused `spreadplayers` therefore leaves four simulated bots stacked on one cell, crowding one tree, where the real ones are spread out.

Ruled out:
- day time: the same failure with START_TIME=6000;
- view distance: the same at SIM_VIEW 4 and 10.

Next: port the join scatter with a seeded random, or have the harness give each bot its own start. Lone bots on land were not rerun on the fid commit.

### move_n (the CI's night journey): D6

`TESTS=move_n scripts/sim/ci.sh` was run twice, 1209-0011-b7649049-fid and 1209-0041-7b422ccd-fid:
- **4/4 passed** in 651 game s (13014 ticks from day time 13000, so the walk spans the whole night).
- `[det] 73a9502717f205e9` in both runs: repeatable.
- **Hostile contact at night: 1 bot of 4** (MvW0, 2 `reflex fight` starts). No deaths.
- The CI history counts it under its own name (`PASS move_n 4/4 in 650 s`).
- With SIM_VIEW 10 a full run took about 50 s wall.

Arrivals came at 605, 611, 615 and 632 s for 300 blocks. Base's daytime CI walk covered 500 blocks in about 310 s, so the bots again waited out most of the night and walked on near dawn: the same pattern unit base saw. The live CI runs the same plan line on test world 9, so the night is now covered on both sides.

### What the change does to existing simulated runs

- Every cached CI world (`/mnt/data/forgeaip-play/sim/worlds/*/level.dat`) now starts at its saved day time (335-2223; move_a 7562) instead of 6000. A new `seed_run.sh` world starts at 0.
- The CI's natural spawning covers 21 x 21 loaded chunks per bot.
- The `[det]` hashes of the other CI tests change once with this commit.

### Full simulated CI on the stage commit (1209-0045-430cda70-fidall: view 10, saved day times)

All 11 lines ran inside their caps; the longest was build_ci at 146 s wall. The comparison is with main's last two runs (1208-0137, 1208-0517).

| line | fid | main |
|---|---|---|
| mine_b | 1/1 | 1/1 |
| tags | 2/2 | 2/2 |
| place_a | 4/4 | 4/4 |
| place_b | 1/1 | 1/1 |
| move_a | 4/4 in 285 s | 4/4 |
| move_n (new) | 4/4 in 650 s | - |
| container_b | 1/1 | 1/1 |
| build_t | 1/1, 0 wrong | 1/1, 0 wrong |
| place_c | 0/1, 1156 wrong | 0/1, 1156 wrong |
| build_ci | 0/1, 727 wrong | 0/1, 727 wrong |
| move_b | **0/1** in 142 s | 1/1 |

Why move_b fails now: one temporary pumpkin is left at -70, -7, -4 (`tempScanLeft` 1). With `CI_ENV="SIM_VIEW=4"` the same commit passes (1/1 in 216 s, 1209-*-fidmb4). So the failure comes from the realistic view distance and mob density (more chunks loaded, more hostiles in reach), not from the D2-D4 code.

This is a bot-side finding that the real worlds' setting exposes. It is left open: the bot body is not this unit's to change. The setting stays at 10 because the brief asks for the real worlds' distances; `CI_ENV="SIM_VIEW=4"` gives the old CI.

## Open

- D8: the join scatter (spawnRadius), the cause of the crowding above.
- Teams for `respectTeams`.
- `tp` of mobs and the remaining selector arguments.
- Mobs ticking beyond simulation distance.

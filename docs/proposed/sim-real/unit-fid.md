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
- Differential test, `STRICT=1 scripts/dt/check.sh fid_spread_coast fid_spread_sea fid_spread_under_roof fid_select_mobs`: **4/4 identical** at every step (report `/mnt/data/forgeaip-play/dt/report-20261208-234243.json`). Scenario source: `scripts/dt/catalogue_fid.py`. On the real side:
  - the coast stand goes from 3.5, 1, 3.5 to 9.5, 1, 9.5;
  - the sea stand stays;
  - the under-roof stand lands on the slab at y 2 and settles to 1.5;
  - the selector scenario kills the nearest stand, puts gold under the two others, and sets the diamond, emerald and glass markers.

## Simulated runs

RESULTS_PLACEHOLDER

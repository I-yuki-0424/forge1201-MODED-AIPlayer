# Unit spawn: joins and respawns scatter around the world spawn (TASK-20261208-094)

The simulated server now places a joining or respawning player as vanilla does (D8 of [unit-fid.md](unit-fid.md)), and the wall-clock lint has no exceptions left.

## 1. The scatter (D8)

`tools/sim/src/serve/join_spawn.rs` ports `ServerPlayer.adjustSpawnLocation` and `PlayerRespawnLogic.getOverworldRespawnPos`:

- the `spawnRadius` game rule (10), one `nextInt(k)` for the start, then steps of the coprime (17) through all k = 441 columns;
- a column counts when no fluid covers its ground, a full upper face is found from MOTION_BLOCKING + 1 downward before any fluid, and the standing player box (0.6 x 1.8) collides with no block there;
- with no such column: the shared spawn, moved up out of blocks, then down onto ground.

Used wherever a player returns to the world spawn: the join without saved data, a death with no respawn point or with a missing bed, the respawn after the End's credits and the End's exit portal. A bed or `spawnpoint` is used as before. The shared spawn itself (compass packet, mob spawning, saving) is unchanged.

**Random source.** Vanilla uses `RandomSource.create()`: a new LegacyRandomSource seeded from `nanoTime`, not the level random. It cannot be matched. The sim seeds the same algorithm from the world seed, the player's name and the number of that name's earlier spawns. Runs repeat, timing changes move nobody, and each respawn draws again.

**Where it is on.** Worlds opened by `serve::open` (the bot host, CI, `seed_run.sh`, `builder_sim`, `pit_sim`, `work_simci`, the E3 bench). `Server::new` (DT runner, unit tests, dry-build planner) keeps the shared spawn cell. So no DT scenario covers the scatter; it is checked against the Java source by unit tests only.

**Not modelled:** world border (no effect at its default size), adventure game type, collisions with boats and shulkers.

Tests (`serve/join_spawn_tests.rs`): `spawn094_joins_scatter_within_the_radius_and_repeat`, `spawn094_search_refuses_water_slabs_and_blocked_cells`, `spawn094_without_a_safe_column_the_shared_spawn_is_moved_out_of_blocks`, `spawn094_respawn_scatters_again_and_a_bed_point_does_not`, `spawn094_a_death_in_the_nether_scatters_in_the_overworld` (the End's exit and the credits respawn go through the same `adjusted_spawn` but have no test of their own).

## 2. mine_a on seed -5453055785745549264

**The input was wrong too.** The `spawn` field of a real `mine_a` result (21,86) is not the world spawn: `mine_a.js` records bot Mn1's join cell there. (16, 80), a chunk corner, is used below: the join cells of all four real runs on this seed lie within radius 10 of it. The value is inferred, not read from a real level.dat.

| `seed_run.sh` spawn | wood, game s (4 bots) | rest of the run |
|---|---|---|
| unit fid, no scatter | none of 4 (unreachable, 3600 s) | - |
| **16,80** (`1209-0154-1726fc93-spawn16`) | 16, 17, 23, 51 | 2/4 passed; the two misses: raw_gold (both) and raw_iron (one) `unreachable` |
| 21,86 (`1209-0203-1726fc93-spawn21`) | 19, 20, 74, one `unreachable` | killed by the 9 min wall cap |
| real (`mine_a-abA-1208-0502`, world 2) | 9, 10, 31, 36 | 2/4 passed; misses: raw_gold (one), a cobblestone timeout (one) |

Real bots also miss wood on this seed: the 30 min timeout hit 2 of 4 in `mine_a-b2v-1208-0146`, 2 of 4 in `mine_a-abN-1208-0502` and 1 of 4 in `mine_a-abB-1208-0502`. The wood times quoted in unit-fid.md (62, 72, 20 s) are in none of these four result files.

## 3. Wall-clock lint

The two `Instant::now` calls in `rust/aipbot/src/net/mod.rs` are live-TCP only (with a batch model, i.e. simulated, the value is never read) and are marked `// wall:`. The third hit named in the brief is test code, which the lint skips. The exception list is removed from `scripts/sim/wallclock_lint.sh`.

## Checks

- `scripts/pc/gate.sh spawn094 3`: ok, 5 tests match. `wg6_oracle`: served chunks still exact. The E3 bench digests were not rerun (the bench teleports its players to a fixed grid after the join). `host_sim` (2), `b2fight_sim`, `build_climb_sim`, `build_mover_sim`: pass.
- Full simulated CI twice on 1726fc93 (`1209-0213-…-spawna`, `1209-0217-…-spawnb`): the same `[det]` for all 11 lines.

Against the CI of this branch's base (unit fid, `1209-0045-430cda70-fidall`):

| line | base | spawn |
|---|---|---|
| move_b | 0/1 | **1/1** |
| move_n | 4/4 | **3/4**: MvE0 died once at night (repeated fights) and still reached the target |
| move_a | 4/4, 285 s | 4/4, 306 s |
| place_b | 1/1, 129 s | 1/1, 69 s |
| build_ci | 0/1, 727 wrong | 0/1, 729 wrong |
| place_c | 0/1, 1156 wrong | 0/1, 1156 wrong |
| mine_b, tags, place_a, build_t, container_b | pass | pass |

Unit lat landed on main after this branch was made. The combination of lat and this unit has not been run.

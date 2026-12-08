# Unit deaths (TASK-20261208-094): monster deaths on move_a, simulated against real

This unit compares deaths on `move_a` between the Rust server and the real server, on the two seeds of the real B2 arm A run. On current main
the simulated server is **no longer gentler**: it gives 11 deaths before this unit's fixes and 9 after, against 7 real. The pass rate is 5/8
before, 6/8 after and 5/8 real. Four differential scenarios set a scripted player beside a zombie, a skeleton, a creeper and two zombies.
They found five server differences. All are fixed, and the scenarios are now identical in STRICT mode. Nothing was tuned towards the real
numbers.

## What was measured

- Real: `/mnt/data/forgeaip-play/b2/ab-move_a-1208-0412` (arm A, main 60363868; `A.log`, `deaths-w2.txt`, `deaths-w3.txt`), seeds
  -1273358801984586228 (w2) and -8034250419589610173 (w3). Both tests started at 19:18:13; the death times below are seconds from then.
- Simulated: `scripts/sim/seed_run.sh` with one line per seed: `move_a`, spawns -105,-24 and -4,-4 (unit base), T26 parameters, quiet
  profile. Main's defaults apply: `SIM_VIEW` 10, day time 0 for a new world (unit fid), no `START_TIME`, `SIM_DMG_TRACE=1`.
  - Before: `simci-1209-0232-eba10f03-d094a`, which is main plus the death line only.
  - After: `simci-1209-0310-ca2cf280-d094b`, which adds this unit's fixes.
  Both are under `/mnt/data/forgeaip-play/t26/out/`.
- A death line is new in the server (below), so every simulated death now has a killer, a day time and the hits taken since the last death.

### Per trial

| seed / bot | real | real deaths | sim before | before deaths | sim after | after deaths |
| :-- | :-- | :-- | :-- | :-- | :-- | :-- |
| w2 E | pass | 0 | fail `stuck` (1250 left) | 1 | pass (1297 s) | 0 |
| w2 W | pass | 0 | pass (1267 s) | 0 | pass (1270 s) | 0 |
| w2 S | pass | 0 | pass (1280 s) | 0 | fail `stuck` (1257 left) | 5 |
| w2 N | fail `stuck` | 4 | pass (1291 s) | 0 | pass (1291 s) | 0 |
| w3 E | pass | 0 | pass (1286 s) | 0 | pass (1286 s) | 0 |
| w3 W | fail `stuck` | 1 | pass (1323 s) | 0 | pass (1321 s) | 0 |
| w3 S | pass | 0 | fail `stuck` (1329 left) | **10** | pass (1269 s) | 0 |
| w3 N | fail `stuck` | 2 | fail `timeout` (248 left) | 0 | fail `died` at 586 s (2000 left) | 1 (+3 after its trial, idle at the spawn) |
| **total** | **5/8** | **7** | **5/8** | **11** | **6/8** | **6 in trials, 9 on the server** |

Unit lat's quiet run at view 4 and day time 1500 gave 4/8 with 2 deaths. The gap of unit base (D7) was closed by unit fid's view distance
10 and its day-0 start. Monsters now spawn in the real worlds' 21 x 21 loaded chunks and not denser in 9 x 9, and the night falls where it
falls on a new world. This unit's fixes did not close it.

### Killers and day time

Real day time is the start (about 0-1500, not recorded) plus 20 x the seconds.

| run | deaths: killer, when |
| :-- | :-- |
| real w2 | N: skeleton 981 s, zombie 1000 s, zombie 1016 s, zombie 1161 s (three within 35 s: a respawn loop) |
| real w3 | N: creeper 493 s (day time about 10 000-11 400: daylight), zombie 1089 s; W: creeper 1115 s |
| before w2 | E: skeleton at day 21 353 (6 arrows, 21 damage) |
| before w3 | S: skeleton 14 726; then 9 deaths at the spawn (-4, 127, -4) from 19 454 to 23 191: witch x4, creeper x1, zombie x4, the zombies 170-215 ticks apart |
| after w2 | S: skeleton 17 075, skeleton 20 546, creeper 21 148, skeleton 23 755, zombie 24 211 (day 211 of the next day); the last four near the spawn (-113..-70, 109, -22..7) |
| after w3 | N: skeleton 12 122 (in a cave at y 17); after its trial, zombie 21 744, 23 599, 23 890 at the spawn |

Both sides lose bots in nightly respawn loops at the world spawn. Real w2 N lost three lives in 35 s. In the sim, w3 S lost 9 before the
fixes, and w2 S 4 and w3 N 3 after them.

The killers on the real side are zombie x4, creeper x2, skeleton x1. The sim gives skeleton x2, witch x4, creeper x1, zombie x4 before, and
skeleton x4, zombie x4, creeper x1 after. Before the fixes, 5 of the 11 lines read "died (mob_attack)" or "blew up" with no name, because the
attacker is out of the table while it ticks; that is fixed. Skeletons kill more in the sim: 4 of 9 after, 1 of 7 real. With one run a side
and respawn loops that cascade, that is not separable from chance.

Damage taken per bot (after, from `SIM_DMG_TRACE`): w2 S 28 arrows (105), 13 zombie hits (38), 2 creepers (10); w3 N 11 arrows (42),
29 zombie hits (86). `reflex fight` lines:

| run | w2 | w3 |
| :-- | :-- | :-- |
| real (unit base) | 111 | 126 |
| before | 231 | 142 |
| after | 102 | 59 |

These swing with the paths the bots take.

## Differential scenarios (`scripts/dt/catalogue_deaths.py`, ids `dd_`)

A player `dtp` joins on Normal at day time 18000 and stands still for 61 ticks: the spawn protection. A move packet per tick ignores the
knockback, as a still client does. The mob is summoned after that wait. The dumps hold the player's Health, HurtTime, motion and food
fields and the mob.

| id | what | first run (main) | now |
| :-- | :-- | :-- | :-- |
| dd_zombie_player | a zombie 5 blocks away, until the player is at 5 hearts | differs from the first hit: the Rust zombie hit sooner and more often (5.33 against 8.33 health at one step, death one step earlier) | identical, strict |
| dd_two_zombies | two zombies at once | differs (the same causes) | identical, strict |
| dd_skeleton_player | a skeleton 8 blocks away | damage identical; arrow `Fire` 0 against -1, no `weapon` key | identical, strict |
| dd_creeper_player | a creeper 3 blocks away: swell, explosion, then natural regeneration | the player's motion only | identical, strict |
| dd_skeleton_walker | a skeleton 8 blocks away, the player walking back and forth across its line of fire (about 0.216 a tick, a dump per 23-tick leg) | identical (continuation) | identical, strict |
| dd_zombie_chase | a zombie chasing the same walking player | identical (continuation) | identical, strict |
| dd_witch_player | a witch 5 blocks from a still player: poison, then harming 10 ticks after a poison tick | the thrown potion missing from every dump; harming dealt 5 against 6, no HurtTime and no knockback | identical, strict |

The last three were added in the continuation (2026-12-09). In the two walking scenarios the client sends its positions without the
knockback, as in the still ones.

The whole catalogue on the final code is 370/372 identical (`STRICT=1`): the three new scenarios on both servers, the other 369 on the Rust
side against the real dumps of this unit's earlier full run (`REAL_DIR`, their files are unchanged). The two that differ are the
known `n3_dt13_mvs0` and `n3_dt13_swim` in `KNOWN_DIFF.txt`.

The two zombie scenarios end before the player dies. A dead player's own ticks are not modelled (pmove.rs): DeathTime, its travel, and its
removal after 20 ticks. They differ on the step after the death, and a bot respawns at once.

## Causes found and fixed (with evidence)

1. **The server player's `LivingEntity.pushEntities` was missing.**
   - Vanilla: `ServerPlayer.doTick` → `LivingEntity.aiStep` → `pushEntities`, after travel.
   - The sim only pushed when a mob's own aiStep met the player, so a zombie at a player's side was pushed back half as much. It stood
     closer and hit sooner.
   - Evidence: dd_zombie_player. The real player's first hit came at HurtTime 3 where Rust's came 7+ ticks earlier, and the real zombie
     had motion where Rust's had 0.
   - Fix: `Server::player_push_entities` (mob/mod.rs), called after `player_travel` (food.rs). A mob's push of a player now also moves the
     player's server motion.
   - Not modelled: vehicles (`Boat.push`) and cramming.
2. **Knockback on a player ignored and did not set the player's motion.**
   - `LivingEntity.knockback` keeps half of the current motion and sets the result.
   - With the motion set, the server's travel moves the player off the attacker before its pushEntities, as on the real server.
   - Evidence: dd_zombie_player step 9, and the skeleton's motion and OnGround.
   - Fix: `player_knockback` (mob/mod.rs) sets the server motion by vanilla's formula.
   - The velocity packet still carries the knock of a still player, as before this unit. Vanilla sends the motion from
     `ServerEntity.sendChanges` in the next tick, after the connection tick's travel; that event is shared with other units. Open.
3. **The player's eye for a mob's look was 1.62 and not 1.62F.**
   - `EntityDimensions.eyeHeight` is a float, so a zombie's pitch at a player differed in the last digit.
   - Fix: `player_liv` (mob/mod.rs).
4. **A skeleton's arrow started with `Fire` 0 and had no `weapon`.**
   - Vanilla: `Entity.remainingFireTicks = -getFireImmuneTicks()` = -1, and `AbstractArrow.firedFromWeapon` is saved as `weapon`.
   - Fix: mob/arrow.rs, plus `Keys.weapons` (save_keys.rs, save_more.rs).
   - Drowned tridents and pillager arrows still start at 0. No scenario covers them.
5. **A respawned player stayed the same entity to the mobs.**
   - `PlayerList.respawn` makes a new `ServerPlayer` (same id) and removes the dead one. A mob targeting the old object sees it dead, drops
     it (`TargetGoal.canContinueToUse` → `canAttack`), and must find the new player by its own targeting. A dead `lastHurtByMob` is dropped
     in `LivingEntity.baseTick`.
   - In the sim the killer kept its target across the respawn. Evidence: the before run's w3 S, with 4 zombie deaths at the spawn 170-215
     ticks apart.
   - Fix: `Server::mobs_forget_respawned` (mob/deaths.rs), one hook line in `respawn_player` (players.rs).
   - Respawn loops still happen after the fix, as they do on the real server (real w2 N).

What was checked and found identical: zombie melee damage, the attack cooldown and reach (once the pushes match), the 20-tick invulnerability
window, skeleton arrow damage, spread and rate on Normal, creeper swell and explosion damage to a player, natural regeneration from
saturation, and food exhaustion from hits.

### Found in the continuation (dd_witch_player)

6. **A player's `invulnerableTime` counted down after every entity, not at the player's place in the entity list.**
   - Vanilla: `ServerPlayer.tick` (the countdown of `invulnerableTime` and `spawnInvulnerableTime`) runs from `EntityTickList` in insertion
     order. A player who joined before a mob ticks before it. A respawned player is a new entry at the end of the list
     (`ServerLevel.addRespawnedPlayer`).
   - Evidence: poison hurt the player at t182 and the harming potion hit at t192. In the sim the timer was still 11 (> 10), so the hit
     dealt 6 - lastHurt 1 = 5 and set no HurtTime. On the real server it was 10, so it dealt 6 with HurtTime and knockback.
   - Fix: `Ent::Player` in the entity order (`Server::player_to_entity_list`, mob/deaths.rs), added at join and moved to the end at a
     respawn. `tick_mobs` counts the timers down there. The countdown in serve/mod.rs remains as the fallback for a tick in which the
     player had no place, for example in another dimension's list. A player changing dimension is not moved to the new list's end.
   - The same off-by-one applied to every mob hit 10 ticks after an earlier one.
7. **Splash knockback had no direction.**
   - `ThrownPotion.calculateHorizontalHurtKnockbackDirection` is the victim minus the potion. `DamageSource.getSourcePosition` falls
     back to the direct entity (a cloud).
   - The sim passed no position, so the knock took the random direction.
   - Fix: `thrown_pos` (mob/thrown.rs), used by `mob_hurt` and `player_hurt` when the source has no position. The damage event's
     position is unchanged: vanilla sends only an explicit one.
8. **Thrown potions were never saved.** `more_entity_tags` had no `minecraft:potion`.
   - Fix: `potion_tag` (mob/thrown.rs), modelled on the snowball's tag, with the `splash_potion` / `lingering_potion` item and its
     `potion_contents`.
   - A saved potion is not loaded back: a world reloaded with a potion in flight drops it. Area effect clouds are still not saved.
9. **Food exhaustion of a hit was 0.1 for magic.** `DamageType.exhaustion` is 0.0 for 18 types (DamageTypes.java), including `magic` and
   `indirect_magic`.
   - Fix: one table, `deaths::exhaustion`, used by `Src::exhaustion` and `Player::damage_exhaustion`.

## The death line (server log)

- `mob/deaths.rs` records every damage a player takes: type, attacker kind, amount after armour, health left, tick and day time.
- Each death prints `[sim] death t<tick> day <day time> <message> at x,y,z; hits since last death: <type/kind xN damage>, ...` to stderr,
  with the message worded as in the vanilla log ("was slain by Zombie", "was shot by Skeleton", "was blown up by Creeper", "drowned").
- `SIM_DMG_TRACE=1` also prints every damage as `[sim] hurt ...`.
- It writes nothing else. The `[det]` hash covers packets only and is unchanged by it.
- The killer's kind is taken from the entity table, or from the mob whose tick is running, since that mob is out of the table meanwhile.

## Tests

`deaths094` (tools/sim): `deaths094_messages`, `deaths094_player_pushes_a_zombie`, `deaths094_knockback_keeps_half_the_motion` and
`deaths094_death_names_the_attacker`. The last also covers the respawn's dropped targets and the float eye. The continuation added
`deaths094_player_timers_in_entity_order` (the join and respawn places and one countdown a tick, also without a place) and
`deaths094_potion_knockback_and_save` (the saved potion, its position, and the knock away from it). `deaths094_messages` now also checks the
exhaustion table. A check that the previous session added, "a NoAI zombie keeps no target over 5 ticks", was dropped: the sim does not
model `NoAI`. `scripts/pc/gate.sh deaths094 3`: ok, 6 tests. host_sim: 2 passed.

## What is left

- **Deaths per night are not decided.** Each side is one deterministic run per seed (the sim gives the same result for the same commit),
  and respawn loops make the count jumpy. Before the fixes the sim had 11 against 7, after them 9 against 7. The failing bots differ:
  real lost w2 N, w3 N and w3 W, and the sim lost w2 S and w3 N. Deciding it needs more seeds on both sides, i.e. the B4 per-test
  comparison over several worlds.
- Skeleton kills look more frequent in the sim (4 of 9 against 1 of 7). The scripted scenario is identical, so if this holds over more runs
  the cause is in how often a walking bot is in a skeleton's sight or in skeleton spawn density. Neither is examined here.
- The respawn position is unit spawn's (D8, `adjustSpawnLocation` scatter). A sim respawn lands on the exact world spawn, which may
  concentrate the respawn loops.
- The move_a numbers above were measured before the continuation's fixes (6-9) and were not run again.
- Not modelled: a dead player's ticks (DeathTime, the removal after 20 ticks); vehicles and cramming in the player's pushEntities; `Fire`
  -1 on drowned tridents and pillager arrows; loading a saved thrown potion; saving area effect clouds; a player's place in the entity
  list after a change of dimension (the fallback countdown runs after the entities).

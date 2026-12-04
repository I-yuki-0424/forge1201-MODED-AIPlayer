# Unit U5: the nether family (blazes, ghasts, piglins, piglin brutes, hoglins, zoglins, striders) (TASK-20261203-089)

Unit U5 of the Rust server (`tools/sim`) turns on the seven nether mob kinds and the two fireballs. The code is ported from vanilla 1.21.1.
`kinds_registry_covers_every_mob` now counts 41 implemented kinds (U5 alone adds seven; other units change the number too).

## Files

- `src/serve/mob/nether.rs`: the family state (`Neth`), goals `G::Neth` (BlazeAttackGoal, the ghast's RandomFloatAroundGoal, GhastLookGoal and
  GhastShootFireballGoal, StriderGoToLavaGoal, RandomStrollGoal), GhastMoveControl, the hooks of `mob/mod.rs`, entity data, saved data,
  spawn rules and placements, walk target values.
- `src/serve/mob/fireball.rs`: SmallFireball and LargeFireball (AbstractHurtingProjectile), their tracking, deflection by a player, and the
  blaze and ghast shooting ticks.
- `src/serve/mob/piglin.rs`: PiglinAi and PiglinBruteAi on the Brain framework, the two sensors, the gold logic, bartering.
- `src/serve/mob/hoglin.rs`: HoglinAi, the Zoglin brain, HoglinBase.
- `data/piglin_bartering-1.21.1.json`: `gameplay/piglin_bartering` from the 1.21.1 server jar, loaded by `serve/loot.rs`.
- Hook lines in `mob/mod.rs`, `goals.rs` (`G::Neth`, `Want::GhastPlayer`), `track.rs`, `spawn.rs`, `xp.rs`, `breed.rs`, `golem.rs`
  (interaction), `place.rs` / `dig.rs` (piglins guarding gold), `saved.rs`, `brain/behaviors.rs` (a piglin's crossbow counts as a ranged
  weapon in `isWithinAttackRange`), `loot.rs`.

## What now matches vanilla

- **Blaze**: the goals and target goals of `registerGoals`, the path maluses, `aiStep`'s slow fall (y x 0.6), `customServerAiStep`'s
  hover (`allowedHeightOffset = triangle(0.5, 6.891)` every 100 ticks), the charged flag (entity data 16), the volley (60 ticks charged,
  three small fireballs 6 ticks apart with `triangle(e, 2.297 h)` spread, 100 ticks of rest), melee under 2 blocks, water damage, xp 10,
  `checkAnyLightMonsterSpawnRules`.
- **Fireballs**: start at the shooter, direction x 0.1, the hit on the move vector (COLLIDER clip, entity boxes inflated by 0.3, the
  owner until it has left), inertia 0.95 / 0.8 in water plus the acceleration. Small: 5 damage, 5 s of fire (restored when the hit does
  not count), fire on the hit face's cell (mobGriefing for a mob's ball). Large: 6 damage, explosion of `explosionPower` (MOB interaction).
  A player's attack redirects a large fireball (AIM_DEFLECT: the look as the motion, the player its owner, acceleration 0.1).
- **Ghast**: FlyingMob travel, GhastMoveControl (`floatDuration` 2-6, `canReach` along the box), the three goals, the player target within
  4 in y, the charging flag (entity data 16), the fireball 4 blocks ahead, the reflected-fireball kill (1000), ExplosionPower, the 1 in 20
  spawn rule, cluster size 1.
- **Piglin**: the whole `PiglinAi.makeBrain` (CORE, IDLE, ADMIRE_ITEM, FIGHT, CELEBRATE, AVOID, RIDE with their behaviours),
  `updateActivity`, PiglinSpecificSensor, the item sensor with `wantsToPickup`, pickup (nuggets whole, loved items admired in the off hand
  for 119 ticks, food, equipping, the inventory of 8), bartering through `gameplay/piglin_bartering` on its random sequence (thrown to the
  nearest visible player or a LandRandomPos 4 / 2), `mobInteract` with a gold ingot, `wasHurtBy`, `maybeRetaliate`, the anger and retreat
  broadcasts, the hoglin hunt (HUNTED_RECENTLY 30-120 s), dancing (`RandomSource.create(gameTime)`), `angerNearbyPiglins` on opening a
  chest / barrel / shulker box and breaking GUARDED_BY_PIGLINS blocks. `finalizeSpawn` (baby 1 in 5, crossbow or golden sword, golden
  armour 1 in 10 each), the baby's speed and size, the crossbow states (charge 25 ticks, 20-39 ticks delay).
- **Piglin brute**: PiglinBruteAi (HOME, StrollToPoi, StrollAroundPoi, targets within 12), the golden axe, xp 20.
- **Zombification**: piglins, brutes and hoglins outside the nether (`fl.nether` false) convert after 300 ticks to a zombified piglin /
  zoglin with Nausea 10 s; IsImmuneToZombification and TimeInOverworld.
- **Hoglin / Zoglin**: HoglinAi (repellents, pacified, AnimalMakeLove 0.6 / 2, avoiding adult piglins, retreat when outnumbered, the
  attack broadcasts), HoglinSpecificSensor, `hurtAndThrowTarget`, the attack animation (entity event 4), babies (1 in 5, damage 0.5,
  xp 3), breeding with crimson fungus (persistent offspring), the zoglin's brain and retaliation, walk target values.
- **Strider**: the goals, the warm / suffocating state with its speed modifier, `floatStrider`, standing on lava sources (the stable half
  shape in the mob's collision), travel on lava as on ground, the saddle, riding steered with a warped fungus on a stick and its boost,
  the jockeys (zombified piglin 1 in 30, baby strider 1 in 10), IN_LAVA placement and `checkStriderSpawnRules`, breeding with warped fungus.

## Differences that remain

- ANGRY_AT stores the entity id (vanilla: a UUID). A crossbow shot is the skeleton's arrow at power 1.6 (CrossbowItem's projectile vector
  and arrow damage are not ported). `equipItemIfPossible` compares weapons by damage and armour by defense only.
- Hoglin `onHitTarget` runs right after the brain's tick, not before the hit (the brain is out of the mob while it ticks).
- A large fireball's explosion lights no fire (the server's explosion has no fire). `enchant_randomly` in the barter table is not ported
  (loot.rs). Strider: `checkFallDamage` in lava, the passenger attachment bobbing and the dismount search are not ported; the lava pathing
  uses the default node evaluator with the lava malus 0. PiglinBrute item pickup (golden axe) is not modelled. The blaze's
  MoveTowardsRestrictionGoal never runs (no restrictions exist).

## Tests (`src/serve/mob/nether_tests.rs`, 16 tests, all named `u5fam_*`)

Kinds and attributes, the blaze volley timing, small fireball hits / fire / fire immunity, ghast shoot / deflect / reflected kill, ghast
movement, piglin spawn equipment, bartering, `wantsToPickup`, zombification, hoglin attack and babies, hurt reactions of hoglin / piglin /
zoglin, strider on lava, spawn rules, entity and saved data, strider riding and boost, piglin pickup and guarded blocks.
`scripts/pc/gate.sh u5fam 12` passes.

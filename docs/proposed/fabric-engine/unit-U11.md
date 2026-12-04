# Unit U11: the wither, the breeze and wind charges, vibrations and the sculk sensor (TASK-20261203-089)

Unit U11 of the Rust server (`tools/sim`) turns on two mob kinds ported from vanilla 1.21.1, the wither and the breeze (Fam::End), with the wind
charges, a minimal GameEvent dispatch with the sculk sensor, and the warden's AngerManagement. `kinds_registry_covers_every_mob` counts 72
implemented kinds on this branch (other units change the number too). The warden and the ender dragon stay not implemented (see the end).

## Files

- `src/serve/mob/boss/mod.rs`: the family state (`Boss` on `Mob.boss`), the level store (`Store`: projectiles in flight, boss bars, the wind
  charge cooldowns, the vibration data), the goal dispatch (`G::Boss`), the hurting projectiles (WitherSkull, BreezeWindCharge, WindCharge as
  AbstractHurtingProjectile) and their tracking, and `Calc`, the ExplosionDamageCalculator used by `boom.rs explode_with`.
- `wither.rs`: WitherBoss, WitherSkull, WitherSkullBlock.checkSpawn. `breeze.rs`: Breeze and BreezeAi on the Brain framework. `wind.rs`: the wind
  charges, the burst, WindChargeItem, WindChargedMobEffect. `vibration.rs`: game events, VibrationSystem, the sculk sensor's listener. `anger.rs`:
  AngerManagement and AngerLevel. `tests.rs`: the u11fam tests.
- Hook lines in `mob/mod.rs` (ai step, custom step, travel's gravity and discarded friction, hurt, death loot, despawn, canAttackType, the breeze's
  fluid jump threshold, the step event, the vibration ticker), `goals.rs` (move control, navigation), `boom.rs` (`explode_with`, TRIGGER_BLOCK),
  `track.rs`, `xp.rs`, `saved.rs`, `effect.rs` (addEffect refused, the wind_charged burst), `place.rs` (wind charge item, BLOCK_PLACE), `dig.rs`
  (BLOCK_DESTROY), `arrow.rs` (PROJECTILE_LAND), `entities.rs` + `redstone.rs` / `components.rs` (Effect::Wither from setPlacedBy, `wind_hit`,
  `sculk_activate`, the sensor's signals, block ticks and comparator frequency), `sim.rs` (`Sim.sculk`: the cells set to sensors).

## What now matches vanilla

- **Wither summoning**: setPlacedBy of a wither skeleton (wall) skull runs checkSpawn: not on peaceful, the full pattern (soul sand / soul soil T,
  three skulls, air corners) through golem.rs's BlockPattern, the cells cleared (level event 2001), the wither at getBlock(1, 2, 0) +
  (0.5, 0.55, 0.5) facing 0 or 90 by the forwards axis, makeInvulnerable (220 ticks, a third of the health, the bar at 0).
- **Charge-up**: the countdown with the boss bar's 1 - i / 220, heal 10 every 10 ticks, at 0 the explosion of power 7 at the eyes (MOB interaction)
  and global level event 1023; WitherDoNothingGoal holds the goals meanwhile.
- **Heads**: the main head follows the goal target (DATA_TARGET_A); the two side heads pick a random non-undead living entity within the box
  inflated 20, 8, 20 (forCombat range 20), shoot it every 40 + nextInt(20) ticks within 30 and in sight, and on normal/hard shoot a dangerous skull at
  a random point after 15 idle updates; their rotlerp; the particle draws (head gaussians, the level's nextInt(4) when powered, the invulnerable
  ones). RangedAttackGoal(1, 40, 20), WaterAvoidingRandomFlyingGoal (HoverRandomPos, AirAndWaterRandomPos), FlyingMoveControl, the aiStep motion
  towards the main head's target.
- **Skulls**: acceleration 0.1, inertia 0.95 (dangerous 0.73, 0.8 in water), 8 wither_skull damage from the owner (a kill heals it 5) or 5 magic,
  Wither II for 10 s on normal and 40 s on hard, the explosion of power 1 (a dangerous skull: block resistance at most 0.8 unless WITHER_IMMUNE),
  the main head's 1 in 1000 dangerous skull.
- **Hurt**: drowning and wither damage refused, only BYPASSES_INVULNERABILITY while charging, arrows and the player's WindCharge bounce off when
  powered (health at most half), undead attackers refused, destroyBlocksTick 20 (then every block but air and WITHER_IMMUNE in x/z +-1, y 0..3 with
  drops when mobGriefing, level event 1022), idle heads + 3; addEffect refuses everything; never despawns; the nether star; xp 50; the boss bar
  to the players that track it; Invul saved; entity data 16-19.
- **Breeze**: the brain as BreezeAi builds it (sensors incl. BreezeAttackEntitySensor; CORE, IDLE, FIGHT with its conditions), Shoot (15 ticks
  charging, a charge every 4 ticks when facing, speed 0.7, inaccuracy 5 - 4 x difficulty), LongJump (the point behind the target, snapToSurface,
  danger and sight checks, inhaling 10, LongJumpUtil's vector over the shuffled angles, friction discarded, the cooldowns), ShootWhenStuck, Slide
  (getPosAway in the inner circle, else behind the target or the middle circle), SlideToTargetSink, the poses in entity data 6, canAttackType
  (players, iron golems), immune to breezes, the sound clock's draw, xp 10, maluses.
- **Wind charges**: straight flight (no acceleration, inertia 1), the box 0.15 below, 1 wind_charge damage on an entity hit, the burst a quarter
  block off the hit face or above the build height + 30; the burst: no entity damage, knockback x 1.22 (player's) or x 1 (breeze's), radius 1.2 /
  3, barrier and bedrock immune, TRIGGER_BLOCK: levers, buttons, doors (lower half), trapdoors and fence gates (not iron, not powered), lit candles
  and candle cakes, a breeze's burst only with mobGriefing. WindChargeItem.use (eye height, shootFromRotation 1.5 / 1.0, 10-tick cooldown, one
  used unless creative). The wind_charged effect bursts (3 + nextFloat x 2) when its mob is killed.
- **Vibrations**: BLOCK_PLACE / BLOCK_DESTROY of a player, a mob's STEP and an arrow's PROJECTILE_LAND are posted; every sculk sensor within 8
  handles them (isValidVibration: spectators, sneaking, dampening wool and carpets; canReceiveVibration; isOccluded by wool through
  traverseBlocks); VibrationSelector; the ticker's travel time floor(distance); activation with getRedstoneStrengthForDistance (ACTIVE 30 ticks,
  COOLDOWN 10, the neighbours and the block below updated), the signal (direct only upwards) and the comparator's frequency.
- **AngerManagement**: the 150 cap, the decay, the anger kept by UUID and converted back every second tick, the Sorter and highestAnger.

## Differences that remain

- FlyingPathNavigation is a straight line to the wanted node (done within a block or after 200 ticks). The nether star's extended item lifetime,
  a player's hit on a skull or wind charge (deflection), the projectile deflection off a breeze (DEFLECTS_PROJECTILES) are not modelled.
- The bell's ring under a wind burst (unit U9 has the bell), the dispenser's wind charge, the cooldown packet, a player's fall-damage exemption
  after a wind impulse, the breeze's head limits (30 / 25) are open.
- Vibrations: only the four events above are posted; calibrated sensors, shriekers, allays, amethyst resonance, the sensor's stepOn and the
  particles are open. The maps' iteration orders of AngerManagement are insertion order.
- **Open**: the warden (WardenAi's eight activities, Emerging / Digging / Sniffing / Roar / SonicBoom, the entity vibration listener, darkness
  pulses, WardenSpawnTracker and the shrieker) and the ender dragon (phases, crystals, the fight). Their kinds stay `implemented() == false`.

## Tests

`scripts/pc/gate.sh u11fam 12` (30 u11fam tests): wither attributes, summoning (both axes, the failures), hurt rules, effects refused, the
charge-up through the server's ticks, skull hit and motion, dangerous resistance, block breaking, side heads; the wind charge item, flight,
TRIGGER_BLOCK, knockback-only bursts, the wind_charged burst; the breeze's brain, immunity, jump vector, look, a scripted fight in which it
targets and shoots; the vibration frequencies and strengths, wool occlusion, a sensor hearing a placed block through ACTIVE and COOLDOWN, the
filters, the selector; AngerManagement's sort, cap and tick.

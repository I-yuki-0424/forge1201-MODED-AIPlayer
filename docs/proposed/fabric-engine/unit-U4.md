# Unit U4 of the Fabric engine: illagers, raids, patrols and the snow golem

Unit U4 of TASK-20261203-089 (docs/proposed/FABRIC-ENGINE-v1.md section 9) ports vanilla 1.21.1's illagers, raids and some village leftovers
to the Rust server (`tools/sim`), in `tools/sim/src/serve/mob/illager/` (`mod.rs`, `goals.rs`, `raid.rs`, `spell.rs`, `snow.rs`,
`patrol.rs`, `tests.rs`). Pillager, vindicator, evoker, illusioner, ravager, vex and snow golem are now `Kind::implemented` (33 kinds).
Outposts' spawn lists now make pillagers.

## What now matches vanilla

- **PatrollingMonster / Raider / AbstractIllager**: `Mob::ill` state (patrol target, leader, patrolling, raid, wave, canJoinRaid,
  ticksOutsideRaid, IS_CELEBRATING); `finalizeSpawn`'s order (the kind's equipment, `canJoinRaid` except a natural witch, the 0.06 leader roll
  on the level random with the ominous banner (drop chance 2), patrolling for PATROL); `registerGoals` order (LongDistancePatrolGoal, then
  ObtainRaidLeaderBannerGoal, PathfindToRaidGoal, RaiderMoveThroughVillageGoal, RaiderCelebration, then the kind's); `aiStep` joining the raid
  at the position every 20 game ticks; `updateNoActionTime` + 2 always; `die` (wave leader, player hero, out of the raid); `hurt` updating
  the boss bar; `removeWhenFarAway` / `requiresCustomPersistence`; `HurtByTargetGoal(Raider.class)`; `canAttack` (no baby villagers).
- **Pillager**: crossbow (+ the 0.25 and 1/300 enchant rolls), RangedCrossbowAttackGoal (states, seeTime, path delay 20..40, the 25-tick
  charge, IS_CHARGING_CROSSBOW, the attack delay, `releaseUsing`'s pitch draw), `performCrossbowAttack` at 1.6 with inaccuracy 14 - 4 x
  difficulty, the arrow from the eyes - 0.1 to a third of the target's height + 0.2 x distance, 1 durability; HoldGroundAttackGoal;
  `applyRaidBuffs`.
- **Vindicator**: iron axe outside raids, VindicatorBreakDoorGoal (raid only, 240 ticks, block destruction packets, level events 1019 /
  1021 / 2001), Johnny's target goal, `applyRaidBuffs`.
- **Evoker / Illusioner** (SpellcasterIllager): spellCastingTickCount, DATA_SPELL_CASTING_ID, the casting goal; summon vex (3 vexes, life
  20 x (30 + nextInt(90))), fangs (circles of 5 and 8 close up, a line of 16; EvokerFangs warmup, the bite at -8 for 6 (indirect) magic
  sparing allies, event 4, removed 22 ticks later; tracked as `evoker_fangs`), wololo (blue sheep turn red, mobGriefing), AvoidEntityGoal from
  players; the illusioner's bow, mirror (invisibility 1200) and blindness (400, local difficulty > 2, not the same target twice).
- **Vex**: iron sword (drop chance 0), VexMoveControl, noPhysics travel without gravity, charge / random-move / copy-owner-target goals,
  limited life (1 starve damage every 20 ticks), entity data 16.
- **Ravager**: attributes, leaves broken while blocked (mobGriefing) or a jump, the speed lerp, immobile while attacking / stunned / roaring,
  `doHurtTarget`'s attackTick and event 4, the stun ending in the 20-tick roar, `roar` (6 mob damage to non-illagers within 4, strong
  knockback, 40 x 3 gaussians), stunEffect's draws.
- **Raids** (`raid.rs`): Raids.tick (disableRaids, stopped raids leave), `createOrExtendRaid` (the occupied village POIs' average within 64,
  `getRaidAt` within 96, `absorbRaidOmen`), Raid.tick in vanilla's order (active by the loaded centre, Peaceful stops it, the move to a
  nearby village section, loss outside a village, 48000-tick timeout, the 300-tick countdown with `getValidSpawnPos` / `findRandomSpawnPos`,
  waves by difficulty from `RaiderType` + `getPotentialBonusSpawns` on the raid's random, the bonus wave of raid omen > 1, the captain,
  ravager riders (pillager at wave 5 / evoker then vindicators from wave 7), `updateRaiders`, victory after 40 ticks with
  HERO_OF_THE_VILLAGE (48000, omen - 1), loss, 600 celebration ticks), the boss bar (add / remove / progress / name packets, raiders
  remaining), the raid horn sound; BadOmenMobEffect -> RaidOmenMobEffect -> the raid at the omen position; the ominous bottle (32-tick
  use, bad omen 120000 at the bottle's amplifier); Raids saved data (`data/raids.dat`) and the raiders', vexes' and ravagers' saved fields.
- **Witch** as a raider: Raider goals first, NearestHealableRaiderTargetGoal (cooldown 200 reduced, raid only) and
  NearestAttackableWitchTargetGoal (canAttack from the cooldown), healing / regeneration potions thrown at raiders.
- **PatrolSpawner** (`patrol.rs`): every 12000 + nextInt(1200) ticks from day 5 in daylight, 1 in 5, a random player outside villages, a
  patrol of ceil(effective difficulty) + 1 pillagers 24..47 blocks away, the leader with banner and patrol target.
- **Hero of the village** trade discount in `Villager.updateSpecialPrices` (villager/trades.rs).
- **MoveThroughVillageGoal** for zombies, husks and zombie villagers (night only, LandRandomPos scored by the nearest unvisited occupied POI,
  doors on the path).
- **SnowGolem** (`snow.rs`): goals, the pumpkin pattern checked before the iron golem's, snow trail, water damage, snowballs (0 damage, 3 to
  blazes, tracked as `snowball`), shearing (carved pumpkin drop), entity data 16.

## Differences that remain

- Enchantment providers are not modelled: every enchant roll is drawn but the item stays plain (pillager crossbows, raid buffs, vex sword).
- Doors: illagers' RaiderOpenDoorGoal and the paths' door handling (`canDealWithDoors`) are not modelled; the vindicator breaks a door only
  when its path is blocked by one.
- PatrolSpawner runs at the entity phase (vanilla: right after the chunk loop) and checks the ON_GROUND placement (cell above empty too);
  BiomeTags.WITHOUT_PATROL_SPAWNS and the snow golem's melting biomes are not checked; no phantom/cat/siege spawners run before it.
- Raids: heroes are kept by entity id (saved heroes are not loaded), `isPositionEntityTicking` of the wave position is not checked, the raid
  random is a fresh sequence. Entity data packets of the family send all its own fields when one changes (vanilla sends only the changed
  one); the witch only sends IS_CELEBRATING while celebrating.
- Pillagers do not pick up items (their inventory and the banner pickup by `Mob.pickUpItem` outside ObtainRaidLeaderBannerGoal).
- Open (not ported): the wandering trader, WanderingTraderSpawner and its trader llamas; BellBlock ringing and glowing raiders; villagers'
  raid reactions (the raid activity, HEARD_BELL_TIME, GiveGiftToHero); the ravager's leaves / crops breaking only as listed above.

## Tests (`illager/tests.rs`, filter `u4fam`, 16 tests)

Raid tables and state, the ominous banner and captains, the summoned weapons and attributes, goal lists, xp and target rules, a pillager
charging and shooting, the ravager's stun and roar, evoker fangs, the vex's limited life, bad omen turning into raid omen in a village, a raid
starting from raid omen and spawning its first wave, a patrol spawning, a raider joining a raid and its killer becoming a hero, saved raids
and raiders, the ominous bottle, the snow golem (pattern, trail, shearing). `scripts/pc/gate.sh u4fam 12` passes.

# Unit U1: zombie and skeleton variants, witch, thrown potions, experience (TASK-20261203-089)

Unit U1 of the Rust server (`tools/sim`) turns on eight more mob kinds (husk, drowned, zombie villager, zombified piglin, stray, wither
skeleton, bogged, witch) and adds thrown potions, lingering clouds and experience, ported from vanilla 1.21.1.

## What now matches vanilla

- **Zombie family** (`src/serve/mob/undead.rs`):
  - `Zombie.finalizeSpawn` for every subclass. Doors are only rolled where `supportsBreakDoorGoal` is true. Each subclass has its own
    `populateDefaultEquipmentSlots`: the drowned rolls a trident or fishing rod and the nautilus shell (a guaranteed drop), the zombified
    piglin gets a golden sword, husks and zombie villagers use the zombie's. `randomizeReinforcementsChance` is 0 for zombified piglins, with no draw.
  - Babies get the zombie's dimensions and speed bonus. The zombified piglin's baby eye height is 0.97.
  - `Zombie.tick`'s conversion clock: a zombie turns into a drowned and a husk into a zombie. `Mob.convertTo` copies the equipment and drop
    chances, then runs `handleAttributes`, door breaking and level events 1040 / 1041.
  - Reinforcements and the bare-handed fire spread apply to every subclass. Husks give hunger (140 x the effective difficulty). Only
    drowned and zombified piglins skip sun burning.
  - `HurtByTargetGoal`'s alert takes subclasses (a zombie alerts husks, drowned and zombie villagers, but not zombified piglins). Each
    goal ignores damage from its own class list (drowned ignore drowned, the witch ignores raiders).
- **Drowned**:
  - Goals: go to water, the trident `RangedAttackGoal` 40/10 (a `ThrownTrident` with damage 8, the bounce and `dealtDamage`), the melee
    goal with `okTarget`, go to beach (`MoveToBlockGoal`'s search order), swim up, `RandomStrollGoal`.
  - The player target uses `okTarget`. Water malus is 0.
  - `DrownedMoveControl` and `travel`'s swimming are ported.
  - Spawning: `checkDrownedSpawnRules` (1 in 15 in rivers, 1 in 40 below sea level - 5), the IN_WATER placement and the liquid-tolerant
    obstruction check.
- **Zombie villager**:
  - The constructor draws a random profession.
  - `Zombie.killedEntity`: on normal (half the time) or hard, a killed villager becomes a zombie villager and keeps its villager data,
    gossips, offers and xp.
  - The golden apple under weakness starts the cure (strength, entity event 16). `getConversionProgress` counts iron bars and beds.
  - `finishConversion` gives a villager with the same data, then `finalizeSpawn(CONVERSION)`, `refreshBrain`, the cure reputation, nausea 200
    and level event 1027.
  - `removeWhenFarAway`: not while converting or once it has traded.
- **Zombified piglin**: lava malus 8. NeutralMob anger reuses the golem's `updatePersistentAnger`. While angry it gets the 0.05 attacking
  speed bonus and `lastHurtByPlayerTime` is set to `tickCount`. It alerts other zombified piglins every 80-120 ticks (`setTarget`'s draw is
  hooked where target goals set the target). `ResetUniversalAngerTargetGoal` alerts others of the same type. The spawn rule is ported.
- **Skeleton family**:
  - Stray arrows carry slowness 600, bogged arrows poison 100. Wither skeleton arrows burn (100 s), and a burning arrow sets its target
    on fire for 5 s.
  - Wither skeletons spawn with a stone sword, attack damage 4 and the melee goal. Their hit gives wither 200.
  - Bogged attack intervals are 50 / 70. Shears use the `shearing/bogged` table.
  - Stray spawning needs the sky above powder snow.
  - `Skeleton.tick`'s powder-snow conversion into a stray: 140 + 300 ticks, level event 1048.
- **Witch** (`witch.rs`):
  - Goals as `registerGoals`. `RangedAttackGoal` 60/10 throws its potion choice: harming, slowness from 8 blocks, poison against 8+
    health, weakness within 3 one time in four.
  - `aiStep` drinking: water breathing, fire resistance (on fire or fire damage within 40 ticks), healing, swiftness. It drinks for 32
    ticks with -0.25 speed, then the effects apply. Event 15 is rolled.
  - Magic damage: 0.15 for `WITCH_RESISTANT_TO`, 0 from itself.
- **Potions** (`potion.rs`, `thrown.rs`):
  - The 46 potions in registry order with their effects. `PotionContents` is read from a stack's `potion_contents`. `getColor` is ported.
  - `HealOrHarmMobEffect.applyInstantenousEffect` with the distance factor: undead invert, magic or indirect_magic damage.
  - `ThrownPotion`: the shoot spread, `ThrowableProjectile.tick` (clip, entity hit, drag 0.99 / 0.8, gravity 0.05), `dowseFire`,
    `applyWater`, `applySplash` (1 - d/4, durations scaled, under 20 ticks dropped).
  - `AreaEffectCloud`: radius 3, -0.5 per use, wait 10, shrinking over 600 ticks, quarter durations every 5 ticks, reapplication after 20.
  - The player can drink potions (32 ticks, a glass bottle back) and throw splash and lingering potions (`shootFromRotation` -20, 0.5, 1).
- **Experience** (`xp.rs`):
  - `ExperienceOrb`: spawn motion, water drift or gravity, the lava hop, `moveTowardsClosestSpace`, the 20-tick scan, merging into
    `count`, following the player within 8, friction and bounce, despawn at age 6000, health.
  - `award` splits the amount (`getExperienceValue`) and tries to merge with the level's `nextInt(40)` draw.
  - Pickup: `playerTouch` with the 2-tick `takeXpDelay`, the collect packet, and Mending (2 durability per point, the rest as points).
  - The player: `giveExperiencePoints`, levels, `getXpNeededForNextLevel`, and the `experience` packet when the total changes.
  - Sources:
    - Mob deaths: `dropExperience` / `getBaseExperienceReward` (5 for monsters, x 2.5 for baby zombies, +1-3 per droppable equipped item,
      1-3 for animals on the level random).
    - Mined ores: coal, diamond, emerald, lapis, quartz, redstone, nether gold and sculk; Silk Touch makes it 0.
    - Villager trades: `rewardTradeXp`'s orb, `3 + nextInt(4)` (+5 on a level-up).

## Differences that remain

- Drowned use the ground navigation in water (no `WaterBoundPathNavigation` / `SwimNodeEvaluator`). `isPushedByFluid` is not switched off while swimming.
- Chicken jockeys, axolotl and turtle targets, piglin targets of wither skeletons: the draws happen, nothing is found or mounted.
  Halloween pumpkins are not modelled.
- Raid-side behaviour of the witch (healing raiders, `NearestHealableRaiderTargetGoal`): `// UNIT illager`.
- The player's own random (orb choice, Mending's item choice) is a separate random of the store. Player motion is taken as still when
  throwing. Thrown potions send no item metadata. Orbs spawn through `spawn_entity_experience_orb`, a packet the sim front end does not forward.
- Trade orbs are added at the next tracking pass, not inside the merchant menu's call. Smelting and breeding experience are not modelled
  (no furnace taking or breeding path yet). Players drop no experience on death.
- The zombified piglin's `setTarget` hook covers the target goals only (other direct target assignments do not draw the alert interval).

## Tests

`cargo test u1fam` (18 tests in `src/serve/mob/u1_tests.rs`):
- the potion registry and colours;
- orb values and player levels; the award split; death experience; pickup with the delay; Mending;
- husk and skeleton conversions; zombie villager creation and cure; easy kills;
- skeleton variant arrows, swords and wither; drowned / zombified piglin spawn equipment;
- witch drinking and potion choice; splash harm and healing on the undead; the lingering cloud's timing and radius;
- the player drinking and throwing; ore experience; class rules and goals; zombified piglin anger and alerts.

`kinds_registry_covers_every_mob` now counts 18 implemented kinds.

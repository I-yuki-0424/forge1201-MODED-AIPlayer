# Unit DT8: differential-test catalogue 2, entities and player actions (TASK-20261203-089)

Unit DT8 added 93 differential-test scenarios (`n2_`) for mob behaviour, damage, projectiles, vehicles and player actions, fixed what
they found in tools/sim, and lists here every difference that remains with its cause. Table per scenario: dt.md, "Catalogue 2".

## Result

69 of 93 scenarios identical at every step (report-20261206-074107.json); the 62 scenarios of catalogue 1 stay identical; host_sim passes
unchanged. First run: 14 of 93.

## Harness

- New step kinds `interact` and `attack` (`{item, target, player, yaw, pitch}`): the real side calls `FakePlayer.interactOn` /
  `FakePlayer.attack` on the entity of type `target` nearest to the player (lowest id on a tie, tools/dt-mod DtMod.act); the Rust side
  sends the `interact` / `attack` ops to that entity's id (serve/dt.rs `nearest`: mobs, vehicles, end crystals).
- The Rust dump now holds end crystals (save.rs writes them apart from `more_entity_tags`).

## Fixed (vanilla source in brackets; tests `dte_*`, 11, in serve/dt8.rs)

- Summon positions: `WorldCoordinate.parseDouble(centerCorrect)` puts a whole-number x / z at the block centre (`summon cow 4 0 4` is at
  4.5, 4.5). This alone made 25 mob scenarios identical.
- Summon tag: `EntityType.loadEntityRecursive` runs `Entity.load` on the tag `{id}`, so each family's `readAdditionalSaveData` reads
  absent keys before `finalizeSpawn` (Bat BatFlags 0: flying, Allay CanDuplicate false, Dolphin Moistness 0, Slime Size 1 ...):
  `dt8::summon_load` calls the families' existing readers with an empty tag.
- Constructors' `setCanPickUpLoot(true)`: Fox, Dolphin, Pillager, Villager, piglins (`Mob::new`).
- `LivingEntity.tick`'s `refreshDirtyAttributes`: a health above a lowered max health is cut at the end of the tick, not in
  `finalizeSpawn` (a new horse or llama saves Health 53 before its first tick).
- `BaseFireBlock.entityInside`: fire ticks + 1, ignition only when that makes 0 (a summoned mob at 0 stays at 1).
- `LivingEntity.hurt` knockback strength `0.4F` (float), also for players.
- `checkFallDamage` does nothing for FlyingMob (ghast, phantom), Bat, Bee, Parrot, Allay: no fall distance, no water push there.
- `LivingEntity.travel`: FlyingAnimal (bee, parrot) damps the vertical motion by the friction, not 0.98.
- Zoglins do not burn in daylight; camels save `Tame` true (`Camel.isTamed`); dying mobs are saved (DeathTime counting) as vanilla's
  entity storage does.
- `AbstractMinecart.tick`'s `setRot`: yaw % 360.
- Shulker: its zero move still ends with Entity.move's fire check (fire ticks <= 0 become -1).
- Player actions: `AxeItem.useOn` (strip with the axis, `WeatheringCopper.getPrevious`, wax off), `HoneycombItem.useOn`,
  `ShovelItem.useOn` (paths, dousing campfires), `HoeItem` on rooted dirt (`popResourceFromFace` of hanging roots),
  `CauldronInteraction` (water / lava / powder snow buckets, bucket back, bottles lowering the level), `PumpkinBlock.useItemOn` with
  shears (seeds with the constructor's and the two motion draws), `FlowerPotBlock.useItemOn`, skull rotation
  (`RotationSegment.convertToSegment(yaw)`), the fire tick a portal-making flint and steel still schedules (`FireBlock.onPlace` after
  `BaseFireBlock.onPlace`), `Creeper.mobInteract` (flint and steel / fire charge ignite), `SnowballItem.use` (eye at 1.62F,
  `shootFromRotation` 1.5 / 1.0) and `Projectile.updateRotation` for snowballs.

## Remaining differences

| scenario | first step | cause |
|---|---|---|
| n2_end_crystal | 1 | the runner did not dump or target crystals; fixed after the last run (expected identical) |
| n2_fire_charge | 3 | a dispensed fire charge is no SmallFireball on the Rust side (missing dispense behaviour) |
| n2_firework | 3 | no FireworkRocketEntity (missing entity) |
| n2_throw_egg | 1 | no ThrownEgg (missing entity: chick chance 1/8, 1/32 four) |
| n2_throw_xp_bottle | 1 | no ThrownExperienceBottle (missing entity) |
| n2_place_hanging | 1 | item frames, paintings, armor stands are not modelled (missing subsystem) |
| n2_tnt_cart | 4 | MinecartTNT explosion: the real side destroys more blocks and merges the drops into one stack; not traced |
| n2_zombie_sword | 3 | harness: the FakePlayer never ticks, so its sword's attack-damage attribute and attack strength differ from the Rust player's |
| n2_wither_skeleton | 3 | isSunBurnTick's draw in a different order of the mob's random; not traced |
| n2_magma_cube, n2_slime | 2 | the slime MoveControl's jump direction; not traced |
| n2_rabbit | 2 | Rotation 90 vs 0 (RabbitMoveControl / jump control); not traced |
| n2_vex | 2 | vertical motion (NoGravity vex moving through blocks); not traced |
| n2_cod | 3 | fish swim motion (real 0.001, Rust none); not traced |
| n2_axolotl | 3 | swimming brain target; not traced |
| n2_fox | 4 | the Rust fox falls asleep (FoxSleepGoal / canSleep); not traced |
| n2_parrot | 4 | yaw differs by 1e-5 (rotation float precision); not traced |
| n2_armadillo, n2_camel, n2_goat, n2_bee_hive | 5 | brain / goal walk targets after 80+ ticks; not traced |
| n2_cow_attack, n2_cow_breed, n2_fire_block | 4-6 | panic and breed-goal paths (the hit, love mode and fire ticks themselves are identical); not traced |

The next step for the "not traced" rows is the method of units DT4/DT6: `DT_TRACE=<id>` on both sides and, for paths,
`DT_JAVA_OPTS=-Ddt.navtrace=true`, then the first differing draw. Not covered by the catalogue (no item components in the step format):
silk touch / fortune drops, name tags, potions with contents, bows and crossbows (the FakePlayer cannot hold use), tridents, fishing.

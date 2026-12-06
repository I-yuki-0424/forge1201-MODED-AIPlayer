# Unit DT10: entity and player-action differences of the differential test (TASK-20261203-089)

Unit DT10 took the 40 `n2_` scenarios of tools/sim/dt/KNOWN_DIFF.txt (strict mode), made 24 of them identical at every step on the real
Fabric 1.21.1 server and the Rust server, and leaves 16 with their causes (dt.md, "Catalogue 2"). Code: tools/sim/src/serve/dt10.rs
(new) and one-line hooks in the shared files.

## Result

- Strict mode: 233 of 233 scenarios outside KNOWN_DIFF.txt identical (report-20261206-114029.json); `n2_` ids in the list 40 -> 16.
- Now identical: n2_allay, n2_creeper_ignite, n2_dolphin, n2_end_crystal, n2_fire_charge, n2_firework, n2_hoglin, n2_llama, n2_parrot,
  n2_piglin, n2_pillager, n2_place_sign_banner_head, n2_shovel_path, n2_shulker, n2_skeleton_golem, n2_snow_golem, n2_throw_egg,
  n2_throw_snowball, n2_throw_xp_bottle, n2_vex, n2_vindicator, n2_wither_skeleton, n2_zoglin, n2_zombie_sword.
- Side effect for unit DT9 (blocks, ids left in the list for that unit): n1_comp_beehive, n1_disp_bottle_hive, n1_disp_fire_charge,
  n1_disp_flint_campfire, n1_disp_shears_hive, n1_pop_banner_sign, n1_pop_hanging_sign are identical in strict mode now too.
- Gate `scripts/pc/gate.sh dt10 8` ok (12 `dt10_` tests); rust/aipbot host_sim passes unchanged.

## What now matches vanilla

- Saved keys: Entity `NoGravity` (only when set; the flying pets', the bosses', the vex's), Allay `Inventory` and `listener`, Pillager
  `Inventory`, Skeleton `StrayConversionTime`, SnowGolem `Pumpkin`, NeutralMob `AngryAt`, Creeper `powered` / Hoglin `CannotBeHunted` /
  AbstractPiglin `IsImmuneToZombification` / Piglin and Zoglin `IsBaby` / Piglin `CannotHunt` only when true, the end crystal's Entity keys,
  CampfireBlockEntity, SignBlockEntity and BeehiveBlockEntity (occupants, flower_pos) defaults, experience orbs, fireballs, eggs,
  experience bottles and firework rockets as EntityStorage saves them.
- AttributeMap instances made only by getAttribute: randomizeAttributes per horse kind (camel none, chested horses max health, undead
  horses jump), Goat.ageBoundaryReached and Rabbit.setVariant in finalizeSpawn, LivingEntity.detectEquipmentUpdates (the held and worn
  items' modifiers, only attributes the type supports: no attack speed for mobs), decreaseAirSupply's oxygen_bonus (new `Attrs.oxygen`),
  removeModifier through getAttribute.
- Behaviour: Vex.tick sets NoGravity after its first tick (gravity acts once); LivingEntity.baseTick clears a fire-immune entity's fire;
  setLastHurtByMob(null) stamps the tick; MoveToBlockGoal draws its next start only when due (RaidGardenGoal); ThrownEgg (chick chances,
  `EntityType.create` without finalizeSpawn, age -24000), ThrownExperienceBottle (gravity 0.07, orbs from level.random), FireChargeItem's
  dispensed SmallFireball (three triangle draws, no shoot), FireworkRocketEntity dispensed (getEntityPokingOutOfBlockPos, lifetime,
  explosion at the end), ProjectileUtil.rotateTowardsMovement for fireballs; projectile rotations use the folded degree factor
  57.2957763671875 (crate::deg: `x * 180.0F / (float)Math.PI` is one multiplication in the class file).
- Players' UUIDs: a UUID outlives its player (LoveCause, Owner, AngryAt), the DT player has the FakePlayer's UUID.

## Harness (tools/dt-mod, additive; serve/dt.rs)

- A mob's UUID comes from the unseeded entity random before the EntitySeed reseed: the real side sets it to the Rust formula (dt.md
  seeding table).
- The FakePlayer never ticks: before an `attack` it gets its equipment update and full attack strength (mixin LivingAccess), the Rust
  player attack_ticker 100; after every action it is removed (a player who left; EntityAccess.unsetRemoved brings it back), as the Rust
  player leaves.
- `DT_TRACE=id DT_JAVA_OPTS=-Ddt.tracemob=true` (real) / `DT_TRACE=id DT_TRACE_MOB=1 forgeaip-sim dt` (Rust): the trace follows the first
  entity random of the mob counter instead of Level.random.

## Remaining differences (16, in KNOWN_DIFF.txt)

Not ported subsystems: the frog's and goat's LONG_JUMP activity (n2_frog, n2_goat), most Fox goals (n2_fox: DefendTrusted, SearchForItems,
PerchAndSearch ...), the rabbit's jump-along-path (n2_rabbit), fish pathing (n2_cod), item frames / paintings / armor stands
(n2_place_hanging). Not traced: brain walks after 80+ ticks (n2_armadillo, n2_camel, n2_bee_hive, n2_axolotl), panic and breed paths
(n2_cow_attack, n2_cow_breed, n2_fire_block), slime and magma cube hop displacement with identical draws (n2_slime, n2_magma_cube), the
TNT minecart explosion (n2_tnt_cart). Each row of dt.md names the first differing step.

## Tests (serve/dt10.rs, `dt10_*`)

FakePlayer UUID ints, flags only when true, family keys, lazy attributes, item modifiers by slot, vex first-tick gravity, oxygen_bonus
under water, block-entity defaults, fire-immune fire cleared, hurt-by forgotten with its stamp, thrown egg and bottle, rotateTowardsMovement.

# Unit DT12: the last differences of the differential test (TASK-20261203-089)

Unit DT12 took the 18 scenarios of tools/sim/dt/KNOWN_DIFF.txt left by units DT7-DT11 and made 17 of them identical to the real Fabric 1.21.1
server in strict mode; only n2_place_hanging is left. Every other scenario (324 of 325) is identical in strict mode (report-20261206-160359 for
the 322 outside the list after the boat fix, then the scenario runs of each later fix; final check below).

## What now matches vanilla

| scenario | cause found | fix (file) |
|---|---|---|
| n2_slime, n2_magma_cube | Slime / MagmaCube.jumpFromGround (no threshold; MagmaCube + size x 0.1) was never called; the slime's first hop direction is the constructor's random yaw (`LivingEntity.<init>`: `Math.random()`) | mob/mod.rs jump hook; tools/dt-mod LivingYaw fixes the constructor yaw to 0 on the real side (seeding table in dt.md) |
| n2_armadillo, n2_camel, n2_goat | CountDownCooldownTicks.timedOut is false: the memories counted down past the Behavior's 60 ticks | amphib/axolotl.rs, horse/camel.rs |
| n2_axolotl | RandomStroll.getTargetSwimPos (tiers 1/1 to 10/7 along one direction) | amphib/axolotl.rs |
| n2_bee_hive | Bee (and Tadpole) return no ambient sound: no pitch draw | mob/mod.rs `has_ambient_sound` |
| n2_cow_attack | LivingEntity.getLastDamageSource forgets the source after 40 ticks (PanicGoal.shouldPanic) | goals.rs `last_damage_source`, pet/mod.rs |
| n2_cow_breed | the breeding orb (Animal.finalizeSpawnChildFromBreeding: a new ExperienceOrb, no merge); the love heart's three getRandomX/Y/Z draws; the DT dump listed every orb twice since the DT10/DT11 merge | breed.rs, amphib, sniffer.rs, serve/dt.rs, dt10.rs (Fire 0 before the first tick) |
| n2_frog | the LONG_JUMP activity: LongJumpMidJump and LongJumpToPreferredBlock with FrogAi.isAcceptableLandingSpot, discardFriction, createPath(pos, 0, 8) | amphib/frog_jump.rs (new), amphib/mod.rs `amph_create_path_f`, pet/goat.rs `jump_vector_dims` |
| n2_rabbit | the constructor's setSpeedModifier(0) with the wanted position still (0, 0, 0); RabbitMoveControl.setWantedPosition also serves the navigation (the next jump's speed) | pet/rabbit.rs, goals.rs `set_wanted` |
| n2_cod | Mob.setSpeed sets zza: FishMoveControl and GuardianMoveControl only set the speed, so AbstractFish.travel never pushed | water/swim.rs |
| n2_fire_block | Animal's constructor (DANGER_FIRE 16, DAMAGE_FIRE -1) was applied to horses only | mob/mod.rs `new_mob` |
| n2_tnt_cart | a primed MinecartTNT's EntityBasedExplosionDamageCalculator: rails and blocks under rails resist 0 and do not explode | boom.rs, boss/mod.rs `Calc::primed_cart`, ride/cart.rs |
| n1_disp_boat | Entity.collide's Level.getEntityCollisions: a vehicle collides with boats, minecarts and pushable living entities (Boat.canVehicleCollide), not of its own root vehicle | ride/boat.rs `vehicle_entity_collisions` |
| n3_fall_powder_snow | PowderSnowBlock.entityInside for players: stuck (0.9, 1.5, 0.9) resets the fall distance, so the FALLING_COLLISION_SHAPE no longer makes isPlayerCollidingWithAnythingNew refuse the landing | pmove.rs (one match arm) |
| n2_fox | hasShelter asked the heightmap (glass counts) instead of LevelReader.canSeeSky (sky light 15); the missing goals' draws: SeekShelterGoal (FleeSunGoal.getHidePos), FoxSearchForItemsGoal, PerchAndSearchGoal, DefendTrustedTargetGoal's randomInterval | pet/fox.rs |

Tools added: the Rust side of the nav trace (`DT_NAVTRACE=1` on `forgeaip-sim dt`: createPath targets, paths, nodes, MoveControl yaw /
wanted position; serve/mob/navtrace.rs) in the real side's format, and the real side's createPath target line (tools/dt-mod NavTrace).

## What is left

| scenario | cause |
|---|---|
| n2_place_hanging | item frames, paintings and armor stands are not modelled entities: HangingEntityItem / ArmorStandItem placement (Painting.create's variant draw from the level's random), the hanging entities' survival checks, the armor stand as a LivingEntity (gravity, saved keys: Pose, ArmorItems, HandItems, DisabledSlots, Brain, attributes) and their tracking packets. A subsystem of its own, out of this unit's budget. |

Also not ported (no scenario reaches them; one `// UNIT fox` line each): the fox's ClimbOnTopOfPowderSnowGoal, FaceplantGoal, polar bear
avoid goal, StalkPreyGoal, FoxPounceGoal, FoxStrollThroughVillageGoal and DefendTrustedTargetGoal's defence of a trusted player;
ServerLevel.isVillage in SeekShelterGoal (no village sections); LongJumpToRandomPos's Collections.shuffle of the angles (an unseeded JDK
random on the real side: the frog keeps the order 65, 70, 75, 80; matters only for a chosen jump); a burning player melting powder snow.

## Tests

`cargo test dt12` in tools/sim (14): the magma cube and slime jump powers, the slime's first direction, the frog's long-jump search and
its half cooldown, one orb per orb in the dump, CountDownCooldownTicks, the silent ambient sounds, getLastDamageSource's 40 ticks, the
rabbit's wanted position and jump speed, the fish move control's zza, the animals' fire maluses, the primed TNT cart sparing rails, a boat
landing on a boat, the powder snow landing (the n3 scenario run by the Rust runner), the fox under glass. host_sim (rust/aipbot) passes
unchanged. Gate: `scripts/pc/gate.sh dt12 6`.

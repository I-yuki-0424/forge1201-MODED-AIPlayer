# Unit U10 of the Fabric engine: bees and hives, flying navigation, goats (armadillo, panda, sniffer, allay open)

Unit U10 of TASK-20261203-089 (docs/proposed/FABRIC-ENGINE-v1.md section 9) ports more of the pet family of vanilla 1.21.1 to the Rust
server (`tools/sim/src/serve/mob/pet/`): bees with their hives, the flying navigation that bees and parrots use, and goats. Two kinds are
now implemented (bee, goat): 73 implemented kinds in all (`mob/tests.rs kinds_registry_covers_every_mob`).

## What matches vanilla

- **Bee** (`pet/bee.rs`): registerGoals in order (BeeAttackGoal 1.4, BeeEnterHiveGoal, BreedGoal, TemptGoal with BEE_FOOD, BeePollinateGoal,
  FollowParentGoal, BeeLocateHiveGoal, BeeGoToHiveGoal, BeeGoToKnownFlowerGoal, BeeGrowCropGoal, BeeWanderGoal, FloatGoal; the target goals
  BeeHurtByOtherGoal with alertOthers from `AABB.unitCubeFromLowerCorner(position)`, BeeBecomeAngryTargetGoal, ResetUniversalAngerTargetGoal),
  the goals' constructor draws, BaseBeeGoal's order (canBeeUse with its draws and side effects first, then `!isAngry`), DATA_FLAGS_ID
  (rolling, stung, nectar), NeutralMob anger, the sting (poison 10 s normal / 18 s hard, hasStung, stopBeingAngry) and the death draw from
  1200 ticks, drowning, ticksWithoutNectarSinceExitingHive, wantsToEnterHive (night, rain from unit U9's weather, nectar, tired; no fire
  near the hive), pollination (findNearestBlock ring order, the hover offsets, 400 successful ticks), BeeGrowCropGoal (crops, stems, sweet
  berries, torchflower to the flower, cave vines' bonemeal), BeeLookControl, FlyingMoveControl(20, true), jumpInLiquid +0.01, the walk
  target value, breeding, the saved fields, the entity data.
- **BeehiveBlockEntity / BeehiveBlock** (`pet/bee.rs`, ticker in `craft.rs`): at most 3 occupants (Occupant.of; IGNORED_BEE_TAGS dropped,
  timeSinceSting not kept), addOccupant (the hive's flower 1 in 2), tickOccupants (2400 / 600 ticks, setChanged's fire check after a
  release), releaseOccupant (night or rain unless EMERGENCY, the blocked front, the flower 0.9, honey + 1 or 1 in 100 + 2, the position
  in front of the face, setBeeReleaseData), the work sound draw, emptyAllLivingFromHive (angry within 4, or 400 ticks out when sedated by
  CampfireBlock.isSmokeyPos), useItemOn at honey 5 (shears: 3 honeycomb; glass bottle; angerNearbyBees and the release, or just the reset
  over smoke), playerDestroy without Silk Touch.
- **Flying navigation** (`pet/fly.rs`): FlyNodeEvaluator (getStart with the box candidates from the mob's random, getNeighbors with its
  hasMalus conditions, findAcceptedNode, getPathType), FlyingPathNavigation (no ground snap, followThePath from the position,
  canMoveDirectly by a clip), Bee's navigation (no tick while pollinating, isStableDestination), HoverRandomPos, AirAndWaterRandomPos,
  AirRandomPos.getPosTowards, FlyingMoveControl. The parrot now flies on it, with ParrotWanderGoal's tree search.
- **Goat** (`pet/goat.rs`): finalizeSpawn (GoatAi.initMemories, screaming 2 %, ageBoundaryReached, one horn lost 1 in 10), the breed
  offspring (a parent's screaming or 2 %), milking, dropHorn (the motion draws), events 58 / 59 and lowerHeadTick, the LONG_JUMPING
  dimensions, getMaxHeadYRot 15 (LookControl and BodyRotationControl through `pet::max_head_y_rot`), calculateFallDamage - 10,
  discardFriction in `travel`, the saved fields and entity data, checkGoatSpawnRules (GOATS_SPAWNABLE_ON). GoatAi: CORE, IDLE, LONG_JUMP
  (LongJumpMidJump, LongJumpToRandomPos with WeightedRandom on the level's random, LongJumpUtil with the clear-transition check, the 8-block
  path test), RAM (RamTarget, PrepareRamNearestTarget), updateActivity. The shared brain behaviours (AnimalPanic, FollowTemptation,
  BabyFollowAdult, AnimalMakeLove, TemptingSensor, CountDownCooldownTicks) are unit U8's (`amphib/axolotl.rs`, now `pub(crate)`).

## Differences that remain

- Bees: the occupants of a world's bee nests are not in the tile format (a loaded nest starts empty); a creative player's hive item with
  its bees and explosions' release are not modelled; the target's stinger count is not kept.
- Flying navigation: isClearForMovementBetween clips blocks only (vanilla's Fluid.ANY would also stop at fluids).
- Goat: Collections.shuffle of the jump angles draws from the goat's random (vanilla: an unseeded shared Random); the horn item has no
  instrument component; a shield does not halve the ram's knockback; the createPath of PrepareRamNearestTarget does not return the
  navigation's current path for the same target.
- Open (not reached in this unit): Armadillo, Panda, Sniffer, Allay stay declared and not implemented.

## Tests

`cargo test u10fam` (tools/sim, `pet/u10_tests.rs` and `pet/goat_tests.rs`): bee goals and constants, the fly path through the air, the
flying move control, the flower search order, hive enter / release / release rules / smoke / harvest, anger of nearby bees, the sting and
death, crop growth, data and save, the parrot's tree position and flight, rain, BaseBeeGoal's order; goat spawn and brain, the long jump
vector, horns and milking, the ram start position and the ram hit, the goat's hooks and a free walk.

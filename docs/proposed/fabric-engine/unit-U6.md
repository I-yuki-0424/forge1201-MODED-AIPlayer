# Unit U6 of the Fabric engine: the water family (guardians, squids, fish, dolphins) and movement in water

Unit U6 of TASK-20261203-089 (docs/proposed/FABRIC-ENGINE-v1.md section 9) ports the water mobs of vanilla 1.21.1 to the Rust server
(`tools/sim/src/serve/mob/water/`). Nine kinds are now implemented: guardian, elder guardian, squid, glow squid, cod, salmon, pufferfish,
tropical fish and dolphin. That makes 43 implemented kinds in all.

## What matches vanilla

- **Movement in water** (`water/swim.rs`):
  - `SwimNodeEvaluator` under the same A* as the ground search: the start comes from the box, then the six sides, then the diagonals when both neighbours have a malus. It uses `getPathTypeOfMob` over the box, the WATER malus and the +8 for a cell with no fluid.
  - `WaterBoundPathNavigation`: canUpdatePath, the temp position at half the height, the node's own y, canMoveDirectly by a COLLIDER clip, isStableDestination, followThePath, stuck detection and recompute.
  - `DefaultRandomPos` getPos / getPosTowards / getPosAway with the water stable test and the mob's restriction, plus `BehaviorUtils.getRandomSwimmablePos`.
  - The controls: `FishMoveControl`, `GuardianMoveControl` (which sets the moving flag), `SmoothSwimmingMoveControl` and `SmoothSwimmingLookControl`.
  - The drowned now switches between its two navigations in `updateSwimming`. Each navigation keeps its own path.
- **WaterAnimal**:
  - The WATER malus 0, the air supply out of water (drowning at -20), not pushed by fluids, ambient interval 120 and xp of 1 + nextInt(3).
  - The surface spawn rule, IN_WATER placement and an obstruction check that allows liquid.
- **Fish**:
  - Goals: Panic 1.25, Avoid player 8 / 1.6 / 1.4 and FishSwimGoal.
  - The fish's travel and the flop on land.
  - Schooling: the leader and school size, FollowFlockLeaderGoal with vanilla's limit that counts the leader itself, the lonely recount and the SchoolSpawnGroupData through `spawn::Group::School`.
  - Cluster sizes 8 for fish and 5 for salmon.
  - Tropical fish: the packed variants (the 22 common ones 9 times in 10, else a random pattern and two colours), the group variant and `isMaxGroupSizeReached` for the lone ones.
  - Pufferfish: the puff state machine with its sounds' draws, the sizes, PufferfishPuffGoal, and poison on touching mobs and players (`Player.touch`).
  - Bucketing: a water bucket picks up a fish. The `bucket_entity_data` holds Health and BucketVariantTag, and the fish is removed. The mob bucket places water and a fish marked from-bucket that never despawns.
- **Squid / glow squid**:
  - The seed is reset to the entity id, and tentacleSpeed is drawn.
  - The tentacle-phase movement and falling out of water.
  - The random-movement and flee goals (with vanilla's dropped `normalize`), travel by velocity only, and the ink draws on hurt.
  - Glow squid: 100 dark ticks and its spawn rule.
- **Guardian / elder guardian**:
  - The attack goal: attackTime starts at -10, then come the laser target, entity event 21, indirect magic of 1 (+2 on hard, +2 for the elder) and the melee hit.
  - The thorns of 2 while the spikes are out, the stroll trigger, the target selector (player, squid, axolotl farther than 3), the flop on land, the walk target and `checkGuardianSpawnRules` with canSeeSkyFromBelowWater.
  - Elder guardian: persistent, stroll interval 400, an attack time of 60, Mining Fatigue III (6000 ticks) every 1200 ticks to survival players within 50, the 16-block restriction and MoveTowardsRestrictionGoal.
- **Dolphin**:
  - Air of 4800, moistness and drying out, and the flop on land.
  - Goals: BreathAir, TryFindWater, SwimWithPlayer (Dolphin's Grace), RandomSwimming, DolphinJump, Melee, Avoid guardians, and HurtBy that ignores guardians and alerts others.
  - Taking a fish sets GOT_FISH.
- **Entity data and saving**: the entity data (16 / 17 / 18) and the save data (FromBucket, PuffState, Variant, DarkTicksRemaining, the dolphin's treasure, fish and moistness).

## Differences that remain

- **Not ported** (left as `// UNIT`): axolotls, turtles, frogs and tadpoles, together with AmphibiousPathNavigation / AmphibiousNodeEvaluator.
  - The dolphin's treasure search needs structures, so it gives up at once and forgets the fish.
  - The dolphin's PlayWithItemsGoal (needs item entities) and FollowBoatGoal (needs boats) are missing.
- **Only partly modelled**:
  - `isPathfindable(WATER)` is approximated as water that is not a fence, wall, door or gate.
  - Guardians and dolphins use LookAtPlayer / RandomLookAround with the default x-limit of 40 instead of getMaxHeadXRot (180 / 1).
  - The game events GUARDIAN_ELDER_EFFECT and PUFFER_FISH_STING are not sent.
  - Rain does not wet dolphins.
  - The pufferfish's size change does not fudge the position.

## Tests

- `scripts/pc/gate.sh u6fam 12` runs 18 tests in `water/tests.rs`. They cover:
  - kinds and tags, tropical variants, the puff states, the pufferfish sting, swim paths and a cod swimming in a pool, air supply, bucketing both ways;
  - the squid's seed and fall, ink and dark ticks, the guardian laser and spikes, the elder curse;
  - spawn rules, the drowned's navigation switch, schooling, the dolphin and its fish, and the move controls.
- `mob/tests.rs kinds_registry_covers_every_mob` now counts 43 implemented kinds.

# Unit U7 of the Fabric engine: the pet family (wolves, cats, ocelots, parrots, rabbits, foxes, polar bears, mooshrooms)

Unit U7 of TASK-20261203-089 (docs/proposed/FABRIC-ENGINE-v1.md section 9) ports the pet family of vanilla 1.21.1 to the Rust server
(`tools/sim/src/serve/mob/pet/`). Eight kinds are now implemented: wolf, cat, ocelot, parrot, rabbit, fox, polar bear and mooshroom. That
makes 51 implemented kinds in all (43 before, `mob/tests.rs kinds_registry_covers_every_mob`).

## What matches vanilla

- **TamableAnimal** (`pet/mod.rs`): DATA_FLAGS_ID (bit 0 sitting pose, bit 2 tame) and the owner (the player's entity id stands for the
  UUID), orderedToSit, `tame` / `setTame` with Wolf's applyTamingSideEffects (40 health), entity events 7 / 6, `canAttack` (never the owner),
  `unableToMoveToOwner`, `shouldTryTeleportToOwner` (144) and `tryToTeleportToOwner` (10 tries, -3..3 / -1..1, WALKABLE, no leaves unless it
  flies, no collision), TamableAnimalPanicGoal (PANIC_ENVIRONMENTAL_CAUSES, the teleport first), SitWhenOrderedToGoal, FollowOwnerGoal
  (the water malus 0 while it runs, recalculation every 10 ticks, the teleport), OwnerHurtByTargetGoal and OwnerHurtTargetGoal (the
  owner's lastHurtByMob / lastHurtMob and their tick-count timestamps, kept per player in `pet::Store`), `wantsToAttack` (Wolf's rules).
- **Wolf** (`pet/wolf.rs`): registerGoals in order, the nine variants by biome (WolfVariants, tags for savanna / jungle / badlands) and
  the pack's WolfPackData, taming with bones (1 in 3, sitting), feeding (2 x nutrition), the collar dye, wolf armour (owner only, shears
  remove it, an armadillo scute repairs 1/8 while sitting, `actuallyHurt` puts ceil(damage) on the armour unless BYPASSES_WOLF_ARMOR,
  it drops on death), BegGoal (DATA_INTERESTED_ID), wetness and shaking (events 8 / 56, the splash particles' draws), NeutralMob anger
  (DATA_REMAINING_ANGER_TIME, ResetUniversalAngerTargetGoal with alertOthersOfSameType), WolfAvoidEntityGoal (llamas by strength), the
  prey (sheep, rabbits, foxes) and skeleton targets, canMate (both tame, the partner not sitting), the cub's variant / owner / collar.
- **Cat and ocelot** (`pet/cat.rs`): Cat.registerGoals, the variant after AgeableMob's finalizeSpawn (11 on a full moon, else 10, the
  level's random; all black and persistent in a swamp hut), taming with raw cod / salmon (1 in 3), the collar, feeding, CatTemptGoal
  (selectedPlayer draws), CatLieOnBedGoal and CatSitOnBlockGoal on a generic MoveToBlockGoal (findNearestBlock ring order, the stay time
  from two draws, a path every 40 tries), OcelotAttackGoal, removeWhenFarAway (wild after 2400 ticks). Ocelot: trust (1 in 3 within 3
  blocks, events 41 / 40 with the particles' gaussian draws), reassessTrustingGoals (the player avoid goal removed), the chicken target,
  checkSpawnObstruction, AgeableMobGroupData(1.0). Creepers now carry their AvoidEntityGoal for ocelots and cats (priority 3).
- **Parrot** (`pet/parrot.rs`): goals, the variant, taming with seeds (pitch draws, then 1 in 10), the cookie (Poison 900, a player
  attack of Float.MAX_VALUE), sitting, FlyingMoveControl(10, false) with noGravity (gravity 0 in `travel`), calculateFlapping (the fall
  x 0.6), imitateNearbyMobs (level random 1/400, 1/2, the sound map, the pitch), the jukebox expiry (3.46),
  LandOnOwnersShoulderGoal (rideCooldownCounter > 100, left then right shoulder, the parrot leaves the level) and
  removeEntitiesOnShoulder (hurt, falling, water: respawned 0.7 above after 20 ticks), FollowMobGoal(1, 3, 7).
- **Rabbit** (`pet/rabbit.rs`): goals (RabbitPanicGoal's speed, avoid players / wolves / monsters), getRandomRabbitVariant (biome tags),
  RabbitGroupData (cubs after the first), the killer bunny (armour 8, goals, targets, doHurtTarget 8), RabbitMoveControl,
  RabbitJumpControl, customServerAiStep (jump delay, landing, the evil jump), aiStep's jump clock, getJumpPower and jumpFromGround (event
  1), RaidGardenGoal (carrots lose an age or are eaten, moreCarrotTicks 40), the cub's variant (1 in 20 the biome's).
- **Fox** (`pet/fox.rs`): the type by biome and FoxGroupData (cubs from the third), populateDefaultEquipmentSlots (mouth item), the
  target goals by type, DATA_FLAGS_ID, trust from both love causes when bred, tick's wake-up, aiStep's eating of held food, SleepGoal
  (shelter, alertable entities, countdown), FoxEatBerriesGoal (berry counts, one into the mouth, glow berries), the avoid and wrapped
  goals' conditions, the held item dropped on death.
- **Polar bear and mooshroom** (`pet/bear.rs`): PolarBearMeleeAttackGoal's standing and warning, the cub / adult panic causes, the cub's
  alert of the adults, PolarBearAttackPlayersGoal, anger, water slow-down 0.98, the ice spawn rule; MushroomCow: bowl (mushroom or
  suspicious stew), shears (a cow with its health, five mushrooms), the brown one's small flower, milking, getOffspringType (1/1024
  mutation), the mycelium rule.
- **Spawning**: the spawn rules of wolf, fox, rabbit, parrot, ocelot, polar bear and mooshroom (the tags and isBrightEnoughToSpawn),
  ON_GROUND placement on leaves for ocelots / parrots and on ice for polar bears; the entity data at pairing and on change; the saved
  entities' fields (Owner, Sitting, CollarColor, variant / Variant / RabbitType / Type, Trusting, AngerTime, the fox's flags).

## Differences that remain

- The players carry no UUID here: a saved pet's owner is remembered as a UUID but maps to no player until tamed again.
- Parrots path with the ground navigation (no FlyingPathNavigation / FlyNodeEvaluator) and wander like WaterAvoidingRandomStrollGoal (no
  HoverRandomPos, no tree search); Parrot.getAmbientSound's level draws are not made; the shoulder data is not sent to clients.
- Players do not sleep: CatRelaxOnOwnerGoal and the morning gift never run (// UNIT sleeping). Rain does not make wolves wet.
- Cat / ocelot pose and sprint flags are not synched; wolf armour is not sent as body equipment and does not add armour points when it
  cannot absorb; Unbreaking is not drawn for it.
- Fox: StalkPreyGoal, FoxPounceGoal, SeekShelterGoal, FaceplantGoal, FoxSearchForItemsGoal, PerchAndSearchGoal, the village stroll,
  DefendTrustedTargetGoal and the polar bear avoid goal are open; eating does not apply the food's effects.
- The mustReach path checks of PolarBearAttackPlayersGoal and LlamaAttackWolfGoal (llamas now target wild wolves within 10; their
  canContinueToUse uses the full follow range).
- Mooshroom lightning conversion (// UNIT lightning) and the suspicious stew's effects component.
- Not implemented (declared only, `Kind::implemented` false): goat (brain: ramming, long jumps, screaming, horns, milking), bee (hives,
  pollination, flying, stinging), armadillo, panda, sniffer, allay. Snow golem and wandering trader belong to the illager unit.

## Tests

`cargo test u7fam` (19 tests in `pet/tests.rs`): kinds and tags; wolf variants by biome; taming with bones (the wolf's own nextInt(3) draw
checked per try), sitting, collar, feeding; wolf armour absorbing damage and shears; FollowOwnerGoal's teleport; OwnerHurtTargetGoal;
tame wolves breeding tame cubs; cat variants, taming and despawn rule; ocelot trust and its goal reassessment; parrot seeds (the draws
after the two pitch draws), the cookie, the shoulder and its return; rabbit variants, the killer bunny and hopping; fox types, target
goals, flags and trust; mooshroom bowl / bucket / shears / flower; the polar bear cub alert; creepers fleeing cats; llamas targeting wild wolves; the entity data.
`scripts/pc/gate.sh u7fam 12` passes (no warnings, all tools/sim tests, rust/aipbot builds).

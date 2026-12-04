# Unit U2 of the Fabric engine: breeding, farm animals and the horse family

Unit U2 of TASK-20261203-089 (docs/proposed/FABRIC-ENGINE-v1.md section 9) ports vanilla 1.21.1's animal breeding and the horse family
(horse, donkey, mule, skeleton and zombie horse, llama, trader llama, camel) to the Rust server (`tools/sim`), in
`tools/sim/src/serve/mob/breed.rs` and `tools/sim/src/serve/mob/horse/` (`mod.rs`, `llama.rs`, `camel.rs`). The eight horse kinds are now
`Kind::implemented` and spawn naturally (cluster size 6).

## What now matches vanilla

- **Animal / AgeableMob**: food tags per kind, `mobInteract` (in love at age 0 for 600 ticks with the love cause and event 18; a baby grows by
  `getSpeedUpSecondsWhenFeeding`), `setAge` (baby flag and the dimensions scaled by `getAgeScale`, 0.45 for camels), `ageUp` with `forcedAge`,
  `actuallyHurt`'s `resetLove`, `canMate`, `spawnChildFromBreeding` / `finalizeSpawnChildFromBreeding` (parents age 6000, love reset, the
  orb's `nextInt(7)` draw; the orb itself is `// UNIT U1: xp`).
- **BreedGoal** with the partner class (AbstractHorse for horses, Llama including trader llamas), `isPanicking`, `adjustedTickDelay(60)`.
- **Cow** milking (`ItemUtils.createFilledResult`), **MilkBucketItem** (32 ticks, `removeAllEffects`, bucket back).
- **Sheep**: shears (1 + nextInt(3) wool with the sheep's own motion draws, shears worn), `DyeItem` recolouring, the lamb's colour from the
  two-dye crafting recipes or a parent's colour by `Level.random.nextBoolean`; `ate()` now uses `ageUp(60)`.
- **Pig**: saddle (`SaddleItem.interactLivingEntity`), riding, `getControllingPassenger` with a carrot on a stick, `tickRidden`,
  `FoodOnAStickItem.use` boost (`140 + nextInt(841)`, 7 damage, fishing rod on break), dismount cells, saddle drop, entity data 17/18.
- **Living vehicles**: `travelRidden` on the server (rider's look, zero motion, inside-block checks) and `handleMoveVehicle` for a mob root
  (too-quickly / wrongly checks, `vehicle_move` correction); passengers of one vehicle no longer push each other; a ridden horse is not pushable.
- **AbstractHorse**: flags byte 17, temper and taming through `RunAroundLikeCrazyGoal`, `handleEating` table, `makeMad`, saddles, horse
  armour (armour attribute), chests (`AbstractChestedHorse`, inventory 1 + 3 x columns), `RandomStandGoal`, the tail / heal / grass draws of
  `aiStep`, `isImmobile`, the counters and animations of `tick`, hurt's 1-in-3 rearing, fall damage to all riders, the jump bar
  (`player_command` 5 -> `handleStartJump`), passenger points with the standing offset, dismount spots, `finalizeSpawn`'s
  `randomizeAttributes` and herd variants (`HorseGroupData`, `LlamaGroupData`), offspring (mule from horse x donkey, coat draws,
  `createOffspringAttribute` with Java's float extremes), saved fields (`read_horse`).
- **Llama / TraderLlama**: strength, variant, carpets as body item, `RangedAttackGoal` + `LlamaSpit` (server-side projectile, 1 spit damage),
  `LlamaHurtByTargetGoal`, the caravan goal's scan, the wolf goal's draw, `maybeDespawn` (47999).
- **Camel**: pose clock (sit / stand / instant stand, transitions 40/52, sitting box), dash with cooldown 55, two seats with
  `getBodyAnchorAnimationYOffset`, move / look / body controls, navigation floating and over fences, `mobInteract`, cactus eating, and the
  `CamelAi` brain (Swim, CamelPanic, LookAtTargetSink, MoveToTargetSink, cooldown counters, SetEntityLookTargetSometimes, AnimalMakeLove,
  FollowTemptation, BabyFollowAdult, RandomLookAround, RandomStroll, SetWalkTargetFromLookTarget, RandomSitting, DoNothing; sensors incl.
  the camel TemptingSensor).

## Differences that remain

- No `HorseInventoryMenu` (containers.rs cannot host an entity container): sneak-click / inventory key open nothing (`// UNIT containers`).
- Leads are not modelled: no caravans, no trader-llama leash, no `handleLeashAtDistance`.
- No lightning: skeleton trap (`SkeletonTrapGoal`) and pig -> zombified piglin are missing (the trap's 18000-tick timeout is kept).
- Wolves do not exist yet: `LlamaAttackWolfGoal` only draws; `TraderLlamaDefendWanderingTraderGoal` never starts.
- Llama spit has no client packets and ticks after the entity list rather than in spawn order.
- The body-armour equipment packet is not sent; the body item always drops on death (vanilla: with doMobLoot, chance 2).
- Experience orbs from breeding (`// UNIT U1: xp`); breeding stats and advancements.
- Eating sounds' pitch draws are assumed for horse, donkey, mule, llama and camel (none for skeleton / zombie horses).

## Tests

21 tests named `*_u2fam` (`mob/breed_tests.rs`, `mob/horse/tests.rs`): love and feeding, cow breeding end to end, calf growth and forced age,
milk, shearing and dyeing, dye recipes, pig saddle / stick / boost / ridden look, horse attribute ranges and herd variant, the offspring
formula for a fixed seed, taming by riding, horse feeding (temper, mouth, love, makeMad), saddle control and the jump bar with entity data,
donkey chests and mules, llama strength and spitting, camel pose / seats / dash, camel temptation by cactus, horse breeding end to end,
grazing immobility (cleared after 51 ticks), llama carpets and trader-llama despawn, fall damage to riders, passenger points.
Gate: `scripts/pc/gate.sh u2fam 12` passes (21 tests, no warnings).

# Unit U8: the amphibians (axolotl, turtle, frog, tadpole) and the shulker (TASK-20261203-089)

Unit U8 of the Rust server (`tools/sim`) turns on five mob kinds ported from vanilla 1.21.1: the four amphibians unit U6 left (Fam::Water) and the
shulker (Fam::End). `kinds_registry_covers_every_mob` counts 55 implemented kinds on this branch (other units change the number too).

## Files

- `src/serve/mob/amphib/mod.rs`: AmphibiousPathNavigation and the hooks for AmphibiousNodeEvaluator, the family state (`Amph`), the turtle (goals
  `G::Amph`, TurtleMoveControl, travel, eggs), the move and look controls of the family, bucket pickup and release, entity data, save data, spawn
  rules, walk target values, `BlockPos.withinManhattan` / `findClosestMatch`.
- `src/serve/mob/amphib/axolotl.rs`: AxolotlAi on the Brain framework and the behaviours the amphibians share (AnimalPanic, FollowTemptation,
  BabyFollowAdult, AnimalMakeLove, TemptingSensor, the attackables sensors, TryFindWater, RandomStroll.swim, CountDownCooldownTicks, EraseMemoryIf).
- `src/serve/mob/amphib/frog.rs`: FrogAi (with ShootTongue, Croak, TryFindLand, TryFindLandNearWater, TryLaySpawnOnWaterNearLand), TadpoleAi,
  the tadpole's growth.
- `src/serve/mob/shulker.rs`: Shulker and ShulkerBullet (goals `G::End`, the bullet store, tracking).
- Hook lines in `path.rs` (`Who.amph`: WATER_BORDER, the floor level in water, WATER accepted as is, the vertical water neighbours, the start in
  water), `mob/mod.rs`, `goals.rs` (`stable_for`: the navigation's isStableDestination for the random positions; the turtle's panic water),
  `golem.rs`, `brain/behaviors.rs`, `water/` (Tadpole is an AbstractFish there; `canMoveDirectly` only in a liquid and the frog's corner rule in
  the shared followThePath), `breed.rs` (foods, the axolotl's bucket-for-bucket, canFallInLove, the turtle's egg and the frog's pregnancy instead
  of a child, the axolotl offspring, ageBoundaryReached), `track.rs`, `saved.rs`, `place.rs`, `spawn.rs` (`Group::Axolotl`), `xp.rs`.

## What now matches vanilla

- **Amphibious navigation**: prepare's maluses (WATER 0 kept, WALKABLE 6 and WATER_BORDER 4 during the search), getPathType's WATER_BORDER, the
  half-block floor in water, water accepted without searching below it, the water cells above and below as neighbours (only WATER: the layer on
  the floor is reached sideways only, as in vanilla), the start node in water; canUpdatePath always, the temp position at half height, the node's
  own y, canMoveDirectly only in a liquid, isStableDestination (block below not air; a travelling turtle wants water). FrogNodeEvaluator:
  prefersShallowSwimming (+1 below sea level - 10), OPEN over lily pads and big dripleaf, its start at minY, no corner cutting at WATER_BORDER.
- **Turtle**: all nine goals (panic to water within 7, breeding into an egg with the orb, laying 1-4 eggs into `turtle_egg` on sand near home after
  200 ticks then 600 ticks of love, tempt with seagrass, going to water, going home (give up after 600 near home), travelling 512 around, the
  stroll), the synced home / travel / flags, TurtleMoveControl, travel in water with the sink, the laying level event 2001, the scute when grown,
  the baby scale 0.3, walk target values, checkTurtleSpawnRules, the save data.
- **Axolotl**: the full brain (CORE, IDLE, FIGHT, PLAY_DEAD; HAS_HUNTING_COOLDOWN 2400 after a fight), the sensors (hunt targets and always-hostiles
  in water within 8, tempting with a tropical fish bucket), hurt's play-dead roll on the level random, Regeneration to the player who killed its
  target within 20 (applySupportingEffects), variants (AxolotlGroupData: two common variants per group, babies from the third; the rare blue 1 in
  1200 when bred), the bucket (Variant, Age, HuntingCooldown, Health), the air supply of 6000 and drying out, SmoothSwimming controls (none while
  playing dead), travel in water, despawn and persistence from a bucket, checkAxolotlSpawnRules (clay).
- **Frog**: the brain's CORE, IDLE, SWIM, LAY_SPAWN and TONGUE activities (eating slimes and magma cubes of size 1; an eaten magma cube leaves the
  froglight of the frog's variant; the unreachable tongue targets), pregnancy and frogspawn laid on a water source by land, variants by biome,
  the long-jump cooldown memory, maluses, fall damage 5 less, checkFrogSpawnRules.
- **Tadpole**: the AbstractFish goals, air, travel and flop of unit U6 plus its brain, SmoothSwimming controls, feeding slime balls (10 % of the time
  left), the frog it becomes at 24000 ticks (CONVERSION, persistent), never despawning, no experience, the bucket with its Age.
- **Shulker**: the goals (peek, attack with bullets every 20 + nextInt(10) x 10 ticks within 20, the player target box 4 deep along the attach
  axis), the covered armour (+20 while closed), the attach face and new attachment / teleport (5 tries within 8), the peek amount, zero motion,
  arrows bouncing off a closed shell, the teleport under half health, the bullet duplication ((n - 1) / 5), colour, the box as a block for the
  other mobs. **ShulkerBullet**: selectNextMoveDirection, the steering and gravity, the hit (4 damage, Levitation 200), peaceful discard, packets.

## Differences that remain (open)

- Frog: LongJumpMidJump / LongJumpToPreferredBlock (the LONG_JUMP activity never becomes valid); FrogLookControl's pitch reset.
- Blocks: TurtleEggBlock hatching and trampling, FrogspawnBlock hatching into tadpoles; the game events (no vibration system).
- Shulker: the box does not grow with the peek (makeBoundingBox) and does not push entities (onPeekAmountChange); players do not collide with it;
  ShulkerLookControl's clamp, ShulkerDefenseAttackGoal (teams), a player's hit on a bullet; the closed-arrow test needs the arrow in the store.
- Not reached: Wither (summoning, skulls, heads), Breeze and WindCharge (the `wind_charged` hook in `effect.rs` stays marked `// UNIT`),
  Warden and the vibration system, EnderDragon and the dragon fight.

## Tests

`cargo test u8fam` (20): the kinds and tags, withinManhattan's order, the amphibious path types and maluses, a path down through water and out onto
the bank, the turtle's home, goals and scute, egg laying (201 ticks), turtle breeding, TurtleMoveControl, axolotl group variants, playing dead,
drying out, the supporting effects, the axolotl bucket, the tadpole growing into a frog, the frog's variant and food, and five shulker checks
(attach rules and data, peek and armour, teleport, a bullet's Levitation, duplication). `saved_world_files_loot9j` now keeps an ender dragon as
its unmodelled kind.

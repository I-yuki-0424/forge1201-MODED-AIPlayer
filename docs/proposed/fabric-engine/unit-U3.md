# Unit U3: the cave family (endermen, endermites, silverfish, cave spiders, slimes, magma cubes, phantoms, bats) (TASK-20261203-089)

Unit U3 of the Rust server (`tools/sim`) turns on the eight cave-family mob kinds and the infested, oozing and weaving effects' hooks. The code
is ported from vanilla 1.21.1. `kinds_registry_covers_every_mob` now counts 26 implemented kinds.

## What now matches vanilla

- **EnderMan** (`src/serve/mob/cave.rs`):
  - Goals as `registerGoals`: `FloatGoal`, `EndermanFreezeWhenLookedAt`, melee, `WaterAvoidingRandomStrollGoal` (probability 0), the
    look goals, `EndermanLeaveBlockGoal` and `EndermanTakeBlockGoal`.
  - The take goal uses `BlockTags.ENDERMAN_HOLDABLE`, the OUTLINE clip from the enderman's column and `mobGriefing`. The leave goal uses
    `updateFromNeighbourShapes`, a full block below that is not bedrock, `canSurvive` and no entity in the cell.
  - Target goals: `EndermanLookForPlayerGoal` (`isLookingAtMe` with the carved-pumpkin exception and the player's line of sight, the
    5-tick aggro delay, teleporting away within 4 blocks and towards beyond 16 after 30 ticks), `HurtByTargetGoal`, the endermite target,
    `ResetUniversalAngerTargetGoal`.
  - `setTarget`'s side effects: `targetChangeTime`, `DATA_CREEPY` / `DATA_STARED_AT` (entity data 17 and 18), the +0.15 attacking speed.
    NeutralMob anger (`updatePersistentAnger` in `aiStep`) and the water malus -1.
  - `customServerAiStep`'s daylight teleport. `teleport()`, `teleportTowards` and `teleport(x, y, z)` go through
    `LivingEntity.randomTeleport`, which sends entity event 46 and stops the navigation.
  - `hurt`: projectiles and thrown potions make it try 64 teleports, and only a water potion hurts it. Any other damage without a living
    attacker makes it teleport 9 times in 10. An arrow that made it teleport flies on, and burning arrows do not set it on fire.
  - `isSensitiveToWater`: drowning damage in water or a bubble column. `requiresCustomPersistence` while it carries a block, and the
    carried block's drops with a silk-touch diamond axe on death.
- **Endermite**:
  - Goals, `ClimbOnTopOfPowderSnowGoal` and the `POWDER_SNOW_WALKABLE_MOBS` collision.
  - It lives 2400 ticks unless persistent and gives 3 experience. `yBodyRot = yRot` and `MovementEmission.EVENTS` (no swim-sound draws).
  - `checkEndermiteSpawnRules`: no survival player within 5 blocks.
- **Silverfish**:
  - `SilverfishWakeUpFriendsGoal`: `hurt`'s `notifyHurt` (an attacker, or magic damage, which is in `ALWAYS_TRIGGERS_SILVERFISH`), the ring
    search order and the coin flip. With `mobGriefing` it breaks the block (level event 2001, a silverfish); without it the block turns back
    into its host.
  - `SilverfishMergeWithStoneGoal`: `Direction.getRandom`, then `infestedStateByHost` (properties are kept: deepslate's axis), entity event 20
    and the silverfish is discarded. Otherwise it runs `RandomStrollGoal` (interval 10).
  - Walk target 10 over a host block, and `checkSilverfishSpawnRules`.
  - `InfestedBlock.spawnAfterBreak` when mined (not with Silk Touch) or exploded. The infested effect's silverfish: look vector x 0.3,
    y x 1.5, turned by the drawn angle, and the level's yaw.
- **CaveSpider**: Spider's goals, climbing, `WallClimberNavigation`, the cobweb immunity and entity data 16. Its hit poisons for 7 s on normal
  and 15 s on hard. `finalizeSpawn` does not call `super`, so it makes no draws.
- **Slime / MagmaCube** (`slime.rs`):
  - `setSize`: dimensions x size, health size², speed 0.2 + 0.1 x size, damage = size, experience = size. The magma cube's armour is 3 x size.
  - `finalizeSpawn` rolls the size (1, 2 or 4, one step up with the special multiplier) before `Mob.finalizeSpawn`.
  - Goals: float, attack (`growTiredTimer` 300 -> 150), random direction, keep jumping. Target goals: players within 4 blocks up or down, and
    iron golems.
  - `SlimeMoveControl`: `rotlerp` 90, `jumpDelay` of nextInt(20) + 10 (x 4 for magma cubes, a third while attacking), the jump-sound pitch
    draws, and `Mob.setSpeed` setting `zza`.
  - `jumpFromGround` (the magma cube adds size x 0.1) and the magma cube's jump in lava (0.22 + 0.05 x size).
  - The landing: the particle loop's draws and the squish sound.
  - `dealDamage` when a player touches it and when an iron golem pushes it: melee range, line of sight, +2 for magma cubes, and tiny slimes
    deal nothing.
  - On death it splits into 2-4 halves.
  - `checkSlimeSpawnRules`: the swamp / mangrove-swamp rule (y 51-69, 1/2, the moon brightness, brightness <= nextInt(8)) and the slime chunk
    (`WorldgenRandom.seedSlimeChunk` with the world seed and 987234911, nextInt(10), y < 40). The magma cube's rule is peaceful only.
  - Not a Monster: no `Monster.aiStep`, no ambient sound, `Mob.checkSpawnRules` is true.
  - The loot tables' slime `type_specific` size predicate (slime balls from size 1 only, magma cream from size 2 up).
  - The oozing effect's slimes: 2 of size 2, capped by `maxEntityCramming` slimes already within 2 blocks.
- **Phantom** (`phantom.rs`):
  - Size: dimensions x (1 + 0.15 x size) and damage 6 + size. Vanilla changes these only through `onSyncedDataUpdated`, and a fresh size-0
    phantom's synched value never changes, so its attack damage stays the attribute default 2. That is ported as is.
  - `finalizeSpawn`: the anchor 5 blocks above and size 0.
  - `PhantomAttackStrategyGoal`: the CIRCLE and SWOOP phases, the anchor 20-39 blocks above the target (at least sea level + 1), and on stop
    10-29 above the MOTION_BLOCKING height.
  - `PhantomSweepAttackGoal`: the bite (level event 1039) and the cat check every 20 ticks. `PhantomCircleAroundAnchorGoal`.
  - The target goal scans every 60 ticks, takes the highest player first and checks `TargetingConditions.DEFAULT`.
  - `PhantomMoveControl` (speed 0.2-1.8, `approachDegrees` 4), the look control that does nothing, `PhantomBodyRotationControl`,
    `FlyingMob.travel`, and 8 s of fire in daylight.
- **PhantomSpawner**: a new custom-spawner step after the chunk loop (`level.rs` `Step::Custom`, under `doMobSpawning`). It runs every
  60-119 s with `doInsomnia`, at sky darken >= 5. For each player that is not a spectator, at or above sea level and under the open sky: the
  local difficulty roll, then `nextInt(TIME_SINCE_REST) >= 72000`, then 1 + nextInt(difficulty + 1) phantoms 20-34 blocks above (±10
  sideways) in a valid empty spawn cell. The players' `Stats.TIME_SINCE_REST` is counted per player and reset on death (`cave_player_tick`).
- **Bat**:
  - It rests under a redstone-conductor block (`DATA_ID_FLAGS` bit 0) and keeps its resting position in `tick`.
  - It wakes with level event 1025 when the block above goes, or when a player within 4 blocks is in sight. Being hurt also wakes it.
  - Flight: `targetPosition` (re-picked 1 in 30, when reached or when blocked), the signum steering, `zza` 0.5, and resting again 1 in 100
    under a solid block.
  - No pushing (in either direction). While resting, `getAmbientSound` draws nextInt(4).
  - `checkBatSpawnRules`: below sea level, and brightness against nextInt(4), or nextInt(7) at Halloween.
- **Weaving**: `WeavingMobEffect.onMobRemoved` places 2-3 cobwebs among 15 random cells of the cube around `getOnPos` (replaceable, sturdy
  below), with level event 3018, in `HashSet<BlockPos>` iteration order (bucket of the spread hash).
- **Saved entities** (`saved.rs`): `carriedBlockState`, `AngerTime`, `Lifetime`, `Size` (read before the health) and `wasOnGround`, the
  phantom's `AX`/`AY`/`AZ`/`Size`, and `BatFlags`.
- **Shared-file hooks**: one line each in mob/mod.rs, goals.rs, track.rs, spawn.rs, xp.rs, loot.rs, arrow.rs, boom.rs, effect.rs, dig.rs,
  serve/mod.rs, saved.rs, level.rs and redstone.rs. The cave spider is added to the spider checks.

## Differences that remain

- **Halloween**: vanilla reads the system date (`LocalDate.now()`). The server reads `SIM_DATE=MM-DD` instead, and without it there is never a
  Halloween.
- **EnderMan's `setTarget`**: its side effects are applied when the enderman next looks (at `aiStep`, at the goals' target changes and at
  `customServerAiStep`), not inside every assignment. A target set by another mob takes effect on the enderman's own next tick.
- **Not modelled**:
  - Passengers in `isAngerInducing`, game events, and sounds.
  - The cat's hiss (cats are another unit's).
  - Endermites from ender pearls (the server has no thrown pearls).
  - Spawners (cave spiders spawn only from them).
  - Weather: no rain for the enderman's water damage.
  - Weaving cobwebs from dying players.
  - Slime children's custom name, `noAi` and invulnerability.
  - `EnchantmentHelper.doPostAttackEffects`.
- **The enderman's leave check**: entities in the cell are the server's players and mobs only, not items or arrows.
- **Phantom spawning**: the local difficulty is the server's position-independent one.

## Tests

`cargo test u3fam` (23 tests in `src/serve/mob/cave_tests.rs`); gate `scripts/pc/gate.sh u3fam 12`:
- Kinds and tags, slime chunks against a `java.util.Random` reference for two seeds, slime sizes and attributes, the split on death, hopping,
  touch damage, and the loot size predicate.
- Enderman: staring (with the pumpkin), teleport and hurt reactions, water, carrying blocks, aggro on a stare and freezing.
- Endermite lifetime and xp. Silverfish merging and waking friends. Infested blocks and the infested effect.
- Cave-spider poison by difficulty and its draw-free `finalizeSpawn`.
- Bat resting and waking. Phantom size (the damage-2 quirk), the spawner, flight and the bite.
- Weaving and oozing, slime and silverfish spawn rules, and the saved entities.

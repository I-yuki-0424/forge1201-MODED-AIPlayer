# Unit DT5: degree and radian constants as the 1.21.1 class files have them

Every degree / radian conversion of tools/sim that ports vanilla was checked against `javap -c -constants` of the named jar (Loom cache,
volume `forgeaip-gradle`, `minecraft-merged-1.21.1-loom.mappings...v2.jar`) and now uses the arithmetic of the bytecode (TASK-20261203-089).

## Forms

| name | Java as decompiled | bytecode | Rust |
|---|---|---|---|
| folded (double x) | `x * 180.0F / (float)Math.PI` | `ldc2_w 57.2957763671875d; dmul` | `deg::to_deg` / `to_deg_d` |
| float (float x) | `(float)x * (180.0F / (float)Math.PI)` | `ldc 57.295776f; fmul` | `x * (180.0f32 / PI)` (`deg::RAD_TO_DEG`) |
| double | `x * 180.0 / Math.PI` | `ldc2_w 180.0d; dmul; ldc2_w 3.14159..d; ddiv` | `x * 180.0 / PI` (f64) |
| deg to rad | `x * (float)(Math.PI / 180.0)` | `ldc 0.017453292f; fmul` | `serve::mob::DEG`, `PI / 180.0` (f32) |
| two operations | `i * (float)Math.PI / 180.0F` | `ldc 3.1415927f; fmul; ldc 180.0f; fdiv` | the same two operations |

In the packages scanned (world, util, server, commands) only AbstractMinecart.tick uses the double form, only LongJumpUtil the two-operation
one, and nothing multiplies by the double constant PI / 180.

The shared forms are in `tools/sim/src/deg.rs` (also `wrap_degrees` = Mth.wrapDegrees(double), `view_vector` = Entity.calculateViewVector).

## Radians to degrees (paths under tools/sim/src)

| file:line | vanilla Class.method | bytecode | result |
|---|---|---|---|
| serve/mob/undead.rs:775 | Drowned$DrownedMoveControl.tick | folded | changed |
| serve/mob/cave.rs:135,136 | Mob.lookAt (second copy) | folded | changed |
| serve/mob/cave.rs:794 | Bat.customServerAiStep | folded | changed |
| serve/mob/arrow.rs:40 | AbstractArrow.tick, Projectile.updateRotation | folded | changed |
| serve/mob/amphib/mod.rs:389 | Turtle$TurtleMoveControl.tick | folded | changed |
| serve/mob/water/swim.rs:337 | AbstractFish$FishMoveControl, Guardian$GuardianMoveControl, SmoothSwimmingMoveControl yaw | folded | changed |
| serve/mob/water/swim.rs:388 | SmoothSwimmingMoveControl.tick pitch | folded | changed |
| serve/mob/water/swim.rs:410 | SmoothSwimmingLookControl (LookControl.getXRotD) | folded | changed |
| serve/mob/water/mod.rs:473 | DolphinJumpGoal.tick | folded, on **Math**.atan2 | changed (also the atan2) |
| serve/mob/boss/wither.rs:209,215 | FlyingMoveControl.tick | folded | changed |
| serve/mob/boss/wither.rs:288,289 | WitherBoss.aiStep side heads | folded | changed |
| serve/mob/boss/breeze.rs:100,101 | Entity.lookAt | folded | changed |
| serve/mob/boss/dragon.rs:603 | DragonStrafePlayerPhase.doServerTick | folded (on Math.acos) | changed |
| serve/mob/boss/dragon.rs:729,733 | DragonSittingScanningPhase.doServerTick | folded | changed |
| serve/mob/pet/rabbit.rs:187 | Rabbit.facePoint | folded | changed |
| serve/mob/pet/fly.rs:349,355 | FlyingMoveControl.tick | folded | changed |
| serve/mob/phantom.rs:60 | Phantom$PhantomMoveControl.tick pitch | folded | changed |
| serve/mob/villager/mod.rs:367 | LivingEntity.stopSleeping | folded, Mth.wrapDegrees in double, then (float) | changed (also the wrap order) |
| serve/players.rs:332 | ServerPlayer$RespawnPosAngle.calculateLookAtYaw | folded, Mth.atan2 of the normalised vector | changed (was libm atan2, double PI, f64 wrap) |
| serve/mob/goals.rs:845,846,863,868,903 | LookControl, Mob.lookAt, MoveControl (DT3) | folded | same value, now through deg.rs |
| serve/dispense.rs:41 | Projectile.shoot (DT3) | folded | same value, through deg.rs |
| serve/mob/thrown.rs:56,57,127,128 | Projectile.shoot / updateRotation | folded | same value, through deg.rs |
| serve/mob/nether.rs:209,212 | Ghast$GhastLookGoal.tick | float | kept |
| serve/mob/phantom.rs:54 | PhantomMoveControl.tick yaw | float | kept |
| serve/mob/boss/wither.rs:276 | WitherBoss.aiStep body | float | kept |
| serve/mob/boss/dragon.rs:404 | EnderDragon.aiStep | float | kept |
| serve/mob/water/mod.rs:688,691 | Squid.aiStep | float | kept |
| serve/mob/illager/spell.rs:116 | EvokerFangs.<init> | float | kept |
| serve/mob/illager/spell.rs:193,194 | Vex$VexMoveControl.tick | float | kept |
| serve/mob/ride/cart.rs:86 | AbstractMinecart.tick | double | kept |

## Degrees to radians

| file:line | vanilla Class.method | bytecode | result |
|---|---|---|---|
| fluid.rs `look` (bucket ray, boat item) | Entity.calculateViewVector | float constant, Mth.sin / cos, float products | changed (was f64 `to_radians`, libm) |
| fluid.rs `toss` (Q drop) | Player.drop | float constant, Mth.sin / cos, float products | changed (same) |
| serve/mob/boss/breeze.rs:131, serve/mob/pet/goat.rs:223 | LongJumpUtil.calculateJumpVectorForAngle | two operations | kept |
| serve/mob/pet/panda.rs:159,321 | Panda$PandaRollGoal.canUse, Panda.handleRoll | float constant | kept (equal) |
| serve/mob/pet/armadillo.rs:189 | Vec3.directionFromRotation | float constant | kept (equal) |
| serve/mob/pet/fly.rs:432 | Entity.calculateViewVector | float constant | kept (equal) |
| serve/mob/water/swim.rs:362,363 | Guardian$GuardianMoveControl.tick | float constant | kept (equal) |
| serve/players.rs:302, serve/mob/phantom.rs:30, `mob::DEG` users | various | float constant | kept |
| physics.rs:22 `deg()` | LivingEntity movement | float constant (same bits) | kept |

Not vanilla ports, left alone: physics.rs:542 (trace replay), moves.rs:130, sim.rs `look_at`, obs.rs, scenario.rs (bot / training side).

## Tests

`cargo test deg` (4 in deg.rs): the constants' bits, folded product against the double division (a yaw of 18.43496 against 18.434967;
atan2(1, 0) gives 89.99999, not 90), wrapDegrees, the view vector from the sine table. No existing expected value had to change.
Differential test: 59 of 62 as before (the three known non-deterministic ones differ); mob_iron_golem, mob_zombie, ds_dispense_arrow same.

## Left

- Math.atan2 sites (DolphinJumpGoal, LongJumpUtil) use Rust's libm atan2; the JVM's can differ in the last bit of the double.
- `fluid::toss` still draws from the Sim's own generator in f64, not the player's random as Player.drop does.
- Not ported yet, folded or float form when they are: FishingHook, Fox pounce, SignBlockEntity.isFacingFrontText, CommandSourceStack.facing,
  ServerPlayer.indicateDamage.

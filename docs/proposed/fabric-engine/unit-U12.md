# Unit U12: the warden, the allay, the sculk shrieker and the calibrated sculk sensor (TASK-20261203-089)

Unit U12 of the Rust server (`tools/sim`) completes the vibration system that unit U11 started and turns on the last two vibration listeners
among the mobs, the warden and the allay, ported from vanilla 1.21.1. `kinds_registry_covers_every_mob` counts 80 implemented kinds on this
branch (other units change the number too). The sculk catalyst and the ender dragon stay open (see the end).

## Files

- `src/serve/mob/boss/vibration.rs` (rewritten from U11's): the game events with their frequencies and notification radii, the five listener
  kinds (`Lk`: sculk sensor 8, calibrated sensor 16, shrieker 8, warden 16, allay 16) with their tags, the dispatch over block and entity
  listeners, isValidVibration, each user's canReceiveVibration, the selector and ticker (`Data`), the receive side of the block listeners
  (activation, tryResonateVibration on amethyst blocks, SCULK_SENSOR_TENDRILS_CLICKING), the entity ticker and SculkSensorBlock.stepOn.
- `shrieker.rs`: WardenSpawnTracker (on the players, by entity id) and SculkShriekerBlockEntity (tryShriek, tryWarn, shriek, canRespond,
  tryRespond with the warden summoning, applyDarknessAround = MobEffectUtil.addEffectToPlayersAround).
- `warden.rs`: Warden and WardenAi with all eight activities and the warden behaviours (Emerging, Digging, ForceUnmount, SetRoarTarget,
  TryToSniff, Sniffing, Roar, SonicBoom, SetWardenLookTarget, GoToTargetLocation, the dig cooldown setter) and WardenEntitySensor.
- `allay.rs`: Allay and AllayAi (an allay is a Fam::Pet kind riding on the boss family's hooks, the other vibration listener).
- `u12_tests.rs`: the u12fam tests.
- Hook lines: `redstone.rs` (`Effect::Shriek`, `Effect::Note`, `calibrated_back_signal`, `sculk_activate` for both sensors with 10 / 30 active
  ticks, the comparator reading the calibrated sensor), `components.rs` (the calibrated sensor's signal, direct signal and block tick, the
  shrieker's tick, the note block's event), `sim.rs` (`Sim.sculk` holds all three block listeners), `serve/entities.rs` (the two effects),
  `mob/mod.rs` (finalizeSpawn, the tick after Entity.tick, travel, stepOn, doPush, ENTITY_DAMAGE in actuallyHurt, ENTITY_DIE in die),
  `goals.rs` (the warden's doHurtTarget, the walk target value 0 of the warden and the allay), `golem.rs` (Allay.mobInteract), `food.rs`
  (the tracker tick, EAT), `boom.rs` (EXPLODE), `lightning.rs` (LIGHTNING_STRIKE).

## What now matches vanilla

- **Game events**: STEP, PROJECTILE_LAND, BLOCK_PLACE / DESTROY (U11) and now ENTITY_DAMAGE (LivingEntity.actuallyHurt of a mob), ENTITY_DIE
  (LivingEntity.die before the loot; a dead source cannot be targeted, so wardens do not hear it), EXPLODE (Explosion.explode with its source),
  EAT (a player's food), NOTE_BLOCK_PLAY (NoteBlock.playNote), LIGHTNING_STRIKE (LightningBolt.tick at life 2), SHRIEK, TENDRILS_CLICKING and
  RESONATE_n. The full VIBRATION_FREQUENCY_FOR_EVENT table, VIBRATIONS / WARDEN_CAN_LISTEN / SHRIEKER_CAN_LISTEN / ALLAY_CAN_LISTEN,
  IGNORE_VIBRATIONS_SNEAKING, the notification radii (SHRIEK 32, jukebox 10, else 16), the listener radii checked with BlockPos.distSqr from
  the listener's cell (an entity's eyes), dampensVibrations of the warden.
- **Calibrated sculk sensor**: radius 16, the frequency filter from the signal behind it (FACING's opposite: a non-zero signal lets only that
  frequency through), ACTIVE for 10 ticks, no signal out of its FACING side, the direct signal upwards, the comparator's frequency.
- **Sensors**: activation goes on to tryResonateVibration (amethyst blocks beside it post RESONATE_<frequency> with their state) and
  SCULK_SENSOR_TENDRILS_CLICKING from the sensor's centre with the vibration's source; stepOn by a mob that is not a warden forces a STEP
  vibration.
- **Shrieker**: listens to TENDRILS_CLICKING only, needs a player behind the event (the source or a projectile's owner), tryShriek resets the
  warning level, warns through WardenSpawnTracker.tryWarn (no warden in the 48 cube, the players within 16 plus the trigger, nobody on
  cooldown, the highest tracker raised and copied: cooldown 200, level + 1 up to 4) when it can respond (CAN_SUMMON, not peaceful,
  doWardenSpawning), shrieks (SHRIEKING flags 2, 90-tick tick, level event 3007, SHRIEK), and after the tick responds: at level 4
  SpawnUtil.trySpawnMob(WARDEN, TRIGGERED, 20, 5, 6, ON_TOP_OF_COLLIDER), else the reply sound's three draws; then darkness within 40.
  The trackers tick in ServerPlayer.tick (decay every 12000 ticks).
- **Warden**: attributes, maluses, xp 5, poses with the 1-high box while digging or emerging, entity data 6 and 16, invulnerable while
  digging or emerging, hurt (anger + 100, the attack target), doPush (touch cooldown 20, anger 35, disturbance), doHurtTarget (event 4,
  sonic boom cooldown 40), finalizeSpawn (DIG_COOLDOWN 1200; TRIGGERED emerges for 134 ticks), the vibration user (cooldown 40, event 61,
  the projectile owner's anger 10 / 35 with RECENT_PROJECTILE 100, the source's anger 35, the disturbance while not angry), darkness every
  120 ticks (tickCount + id) to survival / adventure players within 20, AngerManagement.tick every 20 ticks with the client anger. The brain
  as WardenAi builds it: CORE, EMERGE, DIG (gone after 100 ticks of DIGGING once 1200 ticks passed without disturbance), IDLE (sniffing with
  SNIFF_COOLDOWN 100..200), INVESTIGATE (GoToTargetLocation 2 / 0.7), SNIFF (84), ROAR (84, anger + 20, then the attack target), FIGHT
  (StopAttackingIfTargetInvalid without tiring, SetEntityLookTarget, the 1.2 walk, SonicBoom, MeleeAttack 18). SonicBoom: 60 ticks, at 34
  the boom from the chest attachment (1.6) to the target's eyes within 15 / 20, 10 sonic_boom damage (armour ignored), push 2.5 / 0.5 x
  (1 - knockback resistance), cooldown 40.
- **Allay**: FlyingMoveControl(20, true), Allay.travel, never despawned by distance, heal 1 every 10 ticks, no harm from the liked player,
  mobInteract (giving an item and LIKED_PLAYER, taking it back with the inventory thrown, duplication with an amethyst shard while dancing:
  event 18, both on 6000), wantsToPickUp / canPickUpLoot / the pickup reach (1, 1, 1) / InventoryCarrier.pickUpItem into the one-slot
  inventory, dropEquipment. AllayAi: CORE (Swim, AnimalPanic 2.5, the two countdowns), IDLE (GoToWantedItem 1.75 / 32 overriding the walk
  target, GoAndGiveItemsToTarget 2.25 / 20 throwing one item within 3 of the eyes with ITEM_PICKUP_COOLDOWN_TICKS 60, StayCloseToTarget
  4 / 16, SetEntityLookTargetSometimes, RunOne of the fly stroll, the walk to the look target and DoNothing), the deposit position (the
  liked note block's cell above for its 600-tick memory, else the liked player within 64), hearNoteblock through the vibration listener
  (only the liked note block once there is one), the JukeboxListener (dancing within 10, stopped every 20 ticks when the jukebox is gone).

## Differences that remain

- Listener iteration: block listeners in cell order (y, z, x), then the entity listeners in list order (vanilla: per section of the event's
  box, each section's listener list). A mob listener that is itself ticking is not in the list during its own tick.
- Not posted yet: container open / close (the openers counter lives in redstone.rs without the player), item drops and item entities as
  sources (their owner and dampensVibrations of wool items), equip / unequip, hit ground, splash, swim, flap, projectile shoot, block open /
  close / change and fluid events, teleport. A player's own steps (players move on the client). The shrieker's stepOn and onRemove.
- Warden: GroundPathNavigation with XZ distances and canFloat, nextStep, AddEntity data 1 while emerging, ignoreExplosion, isPushable, the
  sounds (only their pitch draws), the sonic boom particles; checkSpawnObstruction does not test block collisions; the saved anger and
  listener. Players' UUIDs stand in by their entity id in AngerManagement and LIKED_PLAYER.
- Allay: the jukebox does not post JUKEBOX_PLAY yet (`Server.allay_jukebox` takes it: `// UNIT jukebox`), spawning in pillager outposts and
  woodland mansion cages (`// UNIT structures`), the saved inventory and listener, NearestItemSensor's wanted check by item id (components
  of the item entity not compared), the throw sound's pitch list.
- **Open**: the sculk catalyst (SculkSpreader charge cursors, the bloom on a death with xp), the ender dragon.

## Tests

`scripts/pc/gate.sh u12fam 12` (17 u12fam tests): the frequency table, tags and radii; the calibrated sensor's back-signal filter, radius and
active time; WardenSpawnTracker; the shrieker warning and its darkness, the shrieker without CAN_SUMMON, a sensor's click setting off a
shrieker, the level-4 summoning of an emerging warden that is invulnerable; the warden's kind and brain, hearing a step (cooldown, anger),
hurt (anger, target, digging invulnerability), the sonic boom through armour with the push, digging down after the cooldown, the darkness
pulse's player filter, a scripted roar then fight; the allay taking an item and its liked player, the note block memory through the
listener, dancing and duplication.

# Unit DT11: the differential test of a moving player, and what it fixed in tools/sim

Unit DT11 extends the differential test (dt.md) from a FakePlayer that never moves to a real ServerPlayer driven by scripted move packets,
writes 51 scenarios `n3_*` and fixes what they found: 50 of 51 are identical in strict mode (report-20261206-123533, real-20261206-123229).

## How the real side drives a player

`tools/dt-mod/.../DtPlayer.java`: `{"join"}` deletes any saved data of the offline UUID of `dtp`, sets `spawnRadius 0` and the world spawn to
8 0 8 (the Rust runner's fixed spawn; ServerPlayer.adjustSpawnLocation draws from an unseeded RandomSource otherwise), constructs a
ServerPlayer (entity id 999, Entity.ENTITY_COUNTER restored; its random seeded with seed + 6000) and hands it to PlayerList.placeNewPlayer
with `DtPlayer.Conn`, a Connection whose channel is a netty EmbeddedChannel (mixin ConnectionAccess sets the channel and the packet listener
without a pipeline). The connection is added to ServerConnectionListener's list, so vanilla ticks it at its place in tickChildren
(ServerGamePacketListenerImpl.tick -> ServerPlayer.doTick). Every clientbound packet goes to `Conn.send`: teleports and kicks are recorded,
keep-alives answered. A `move` entry is handed to the listener at END_SERVER_TICK (where network packets run): accept the last teleport,
ServerboundPlayerCommandPacket(s), one ServerboundMovePlayerPacket.PosRot; then one tick runs. The scenario ends with onDisconnect.
Rust side: `serve/dt11.rs` (the same steps through the server's requests; `dt.rs` gains three step kinds and the player in the dump).

## What was wrong on the Rust server and is fixed (tests `dt11_*`, 7 tests)

- The server's own player physics were missing (pmove.rs): ServerPlayer.doTick runs LivingEntity.aiStep -> travel with no input (friction,
  gravity, water and lava drag, climbing), then the listener moves the player back to firstGood. The motion, the on-ground flag and what the
  move touched stay: Motion (0, -0.0784, 0) standing, the slime and bed bounces, the fall onto the ground in the air, the jump impulse
  (LivingEntity.jumpFromGround, sprinting 0.2 towards the look in doubles), ServerPlayer.travel's movement statistics (exhaustion from the
  server's own move).
- Entity.move for players is whole now (both MoverType.PLAYER and SELF): the stuck multiplier (cobweb, sweet berry bush: a client move
  through them is shortened and refused), horizontal collisions zeroing the motion, updateEntityAfterFallOn, stepOn (magma hot_floor damage,
  redstone ore lighting, turtle eggs, the shrieker), checkInsideBlocks (cactus and berry bush damage, big dripleaf tilt with its tick
  chain UNSTABLE -> PARTIAL -> FULL -> NONE in redstone.rs), the block speed factor (soul sand, honey).
- LivingEntity.baseTick: the air supply and drowning (Entity.updateFluidOnEyes: the fluid height as a float above the eye, no 0.111 offset),
  isInWall damage at the eye height of the pose Player.updatePlayerPose chose at the end of the last tick, the hurt time (10 after a full
  hit).
- Player.aiStep's playShoulderEntityAmbientSound draws `level.random.nextInt(200)` twice a tick for every living player (the shoulder tags
  are empty compounds, not null). Found with DT_TRACE on n3_fire: every Level.random user (fire, random ticks) drifted while a player was in.
- FoodData in floats (addExhaustion, the saturation, heal(f / 6)); checkMovementStatistics with Math.round of a float, the flags of the last
  base tick.
- The teleport command zeroes a player's motion's y and puts it on the ground (TeleportCommand.performTeleport).
- Saves: a player's Motion, Air and HurtTime; MobEffectInstance's codec leaves out defaults (amplifier 0, duration 0, ambient false,
  show_particles true; show_icon always); an idle campfire's block entity keys; summoned items keep PickupDelay; summoned experience orbs
  (ExperienceOrb(EntityType, Level): no draws, Health from the tag, 0) and orbs in the DT dump.
- Harness: allow-flight off in the DT world (the real server.properties), the join's spawn fixed on both sides.

Four existing tests were adjusted, each for a vanilla reason: exhaustion compares as floats (food, dig, mod), and a burnt-out player's fire
ticks end at -20, not 0 (Entity.move outside fire; the real server saves -20, n3_stand).

## What bots on CI worlds now experience differently (host_sim stays green)

Every player now has the server's own motion and on-ground flag between packets (a jump is recognised from the server's flag, as vanilla
does), small extra exhaustion from the server's own moves, in-wall damage, drowning, magma / cactus / berry bush damage, cobweb and berry bush
slowing (a client that ignores them is teleported back), and two more Level.random draws per player per tick (every random-tick and fire
outcome on a world with players shifts). All of these are what the real server does.

## What still differs

| scenario | cause |
|---|---|
| n3_fall_powder_snow | the Rust server refuses the landing inside powder snow with a teleport (to y 1.1555) while the real server accepts it; PowderSnowBlock.entityInside (stuck 0.9, 1.5, 0.9 and the fall reset) is not modelled and the collision context's fall distance at that move differs; not traced further |

Not modelled (no scenario needs it yet): the fluid current's push on players, bubble columns, honey sliding, powder snow freezing, the
elytra, creative flight (abilities.flying), respiration's draw, Player.updatePlayerPose's box (only its eye height), sculk vibrations of
steps, portal entry timers with a moving player.

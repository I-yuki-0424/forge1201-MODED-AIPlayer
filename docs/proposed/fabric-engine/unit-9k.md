# Unit 9k: vehicles and riding in the Rust server (tools/sim, vanilla 1.21.1)

Unit 9k of TASK-20261203-089 ports riding, boats and minecarts from vanilla 1.21.1 into `tools/sim/src/serve/mob/ride/`
(`mod.rs` passenger API, vehicles, packets; `boat.rs`; `cart.rs`; `tests.rs`, FILTER word `ride9k`).

## What now matches vanilla

- **Passengers for every entity kind** (a player, mob or vehicle is an entity id): `Entity.startRiding` (cycle check, `canRide` with
  the shift key and `boardingCooldown`, `canAddPassenger`, a player put first), `stopRiding` / `removeVehicle` (cooldown 60),
  `LivingEntity.dismountVehicle` (portal and removed-vehicle cases), `ejectPassengers` (last first), `positionRider` with the types'
  `EntityAttachments` (chicken `(0, 0.7, -0.1)`, spider 0.765, zombie 2.0125, minecarts 0.1875 with villagers lowered, boats `h / 3` and
  the two seats 0.2 / -0.6 (+0.2 for animals), bamboo rafts `h x 0.8889`; riders' `ridingOffset(-0.7)` and the player's 0.6), scaled for
  babies and turned by the vehicle's yaw (`Vec3.yRot`), Boat's `clampRotation` and Chicken's body rotation. `getControllingPassenger`
  (boats: the first living passenger; mobs: a mob; minecarts: none). Unit 9h can mount horses, pigs and striders through
  `start_riding`, `stop_riding`, `position_rider`, `controlling_passenger` and add its kinds' attachment points there.
- **Tick order**: `ServerLevel.tick`'s loop skips an entity whose vehicle carries it (after `checkDespawn`) or makes it stop riding;
  `tickNonPassenger` / `tickPassenger` run the passengers depth first inside the vehicle's tick; `rideTick` of players (shift dismounts),
  mobs (motion zero, the tick, positionRider, fall distance, body of a mob vehicle) and vehicles. `Entity.setRemoved` dismounts.
- **Packets**: `steer` (`ServerboundPlayerInputPacket`, `setPlayerInput`), `move_vehicle` (`handleMoveVehicle`: moved too quickly,
  moved wrongly, the collision checks, `ClientboundMoveVehiclePacket`; `lastVehicle` / first and last good positions from the connection
  tick), `paddle` (`ServerboundPaddleBoatPacket`); a passenger's move packet only turns it; `use_entity` interact and attack on vehicles;
  `set_passengers` on change and at pairing; vehicles' spawn, entity data (8-14, non-defaults at pairing) and `sendChanges` every 3
  ticks; a riding mob sends only its look and teleports when it gets off. `rust/aipbot` `sim_front.rs` maps `steer_vehicle`,
  `vehicle_move`, `steer_boat` and passes `set_passengers` / `vehicle_move` on.
- **Boats** (`Boat`, `ChestBoat`): `getStatus` (under water, under flowing water, in water, on land with `getGroundFriction`, in air),
  `floatBoat`, the move with speed factor, 60 ticks under water eject, hurt / damage counters, fluid pushing and the splash draws,
  bubble columns (above and inside), paddle positions and sound draws, boarding of living non-players narrower than the boat while no
  player steers, `Boat.push`, the >3 block fall onto land (3 planks, 2 sticks), `BoatItem.use`, `BoatDispenseItemBehavior`. A boat a
  player steers is moved by its client (`move_vehicle`); the server keeps its motion at zero, as vanilla's `isControlledByLocalInstance`.
- **Minecarts**: `moveAlongTrack` (EXITS, slopes, powered rail boost / brake / start from a conductor, the riding player's push, the
  snapping, `getPos` / height correction, `applyNaturalSlowdown`), `comeOffTrack`, the yaw with its flip, activator rails
  (`activateMinecart` of rideable, hopper and TNT carts), a moving rideable cart taking mobs on, `AbstractMinecart.push` (shared motion,
  furnace carts), `MinecartFurnace` (fuel, push, speed 4/20), `MinecartHopper` (`suckInItems` from the container above or items around,
  disabled by an activator rail), `MinecartTNT` (fuse, speed explosion, fall, collision, `destroy`), chest carts, `MinecartItem.useOn`
  (shrinks in creative too) and its dispenser behaviour; `VehicleEntity.hurt` / `destroy` (creative removal, drops, container spills).
- **Redstone and containers**: detector rails pressed by carts (`getSearchBB`, scheduled re-check after 20 ticks) and their comparator
  reading of a container cart; hoppers reach container vehicles (`getEntityContainer`, one picked with `Level.random`); chest and hopper
  menus of vehicles (`ContainerEntity`, valid within 8 blocks); explosions hurt and push vehicles.
- **Jockeys**: Zombie.finalizeSpawn's chicken jockey (an untaken chicken within 5, 3, 5 or a new `JOCKEY` chicken; despawns, lays no
  eggs), Spider.finalizeSpawn's skeleton (added after its spider, `addFreshEntityWithPassengers`).

## Differences that remain

- A mob riding a mob does not steer it (vanilla's `getMoveControl` / `getNavigation` return the vehicle's; the vehicle's MOVE / LOOK /
  JUMP goal flags are not turned off).
- The riding player's motion for the minecart push is `moveRelative` with the flying speed and air friction; vanilla runs the player's
  own collision move as well. A player is never pushed by the server.
- Vehicles are not in the entity sections: their place in `getEntities` lists (boarding, pushing, hopper picks) is after the players
  and mobs, in spawn order. `set_passengers` at pairing comes after the other pairing packets of the tick.
- Not ported: fire on vehicles, the TNT cart's rail explosion resistance, leashes on boats, command block and spawner carts, saving
  vehicles with a leaving player (they are removed), comparators beside a cart outside detector rails (no such vanilla case), the boat
  fluid clip uses the fluid's own height.

## Tests (19, `cargo test ride9k`)

Item names and `DismountHelper` offsets; EXITS and `getPos`; MinecartItem placement; a flat-track move with the 0.96 slowdown; powered
rail brake and boost; mount, ride position, look-only moves, shift dismount cell, cooldown; a boat floating on still water and ice
friction; vehicle hurt, creative removal and drops; chicken jockey position and tick order; detector rail press, reading and release;
hopper minecart suck and activator rail; `move_vehicle` limits and paddles; mobs boarding a boat; TNT cart primed by an activator rail;
furnace cart fuel and push; spider jockey order; dispenser minecart; a hopper emptying a chest cart; an explosion breaking a boat.

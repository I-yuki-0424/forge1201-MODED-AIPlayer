# Unit M: frost walker, soul speed, leashed boats, the remaining vibration game events and the saving gaps

Unit M of TASK-20261203-089 ports to tools/sim the vanilla 1.21.1 mechanics units U14 / U15 left open and closes the saving gaps unit SV
listed (FILTER `mfin`: 13 tests in `serve/mfin_tests.rs`; code in `serve/mob/mech.rs` and `serve/save_more.rs`, hook lines elsewhere).

## What now matches vanilla

- **Frosted ice** (FrostedIceBlock, via ticking.rs / redstone.rs hooks): onPlace's tick in 60..120 on the level's random; tick (1 in 3 or
  fewer than 4 frosted neighbours, and getMaxLocalRawBrightness above 11 - age - lightBlock: slightlyMelt (age + 1, flags 2; at 3
  IceBlock.melt) and a 20..40 tick for each frosted neighbour that did not melt, in Direction order; else a 20..40 tick); IceBlock's
  randomTick (block light); neighborChanged (a frosted neighbour changed and fewer than 2 frosted neighbours: melt); melt = water with
  flags 3 and its neighbourChanged, removed in an ultraWarm level.
- **Frost walker** (Enchantments' LOCATION_CHANGED ReplaceDisk): radius clamp(3 + (level - 1), 0, 16), BlockPos.betweenClosed order, a
  cell whose centre lies within the radius of the position, #air above, a water source, no entity that blocksBuilding in the cube (living
  entities, vehicles, primed TNT, crystals), setBlockAndUpdate and BLOCK_PLACE from the wearer; on the ground only.
- **Soul speed**: the speed modifier `enchantment.soul_speed/feet` (0.0405 + 0.0105 x (level - 1) in float, ADD_VALUE) with
  activeLocationDependentEnchantments' active check (on a soul block; kept while airborne; never in a vehicle), movement efficiency 1 on a
  soul block (getBlockSpeedFactor = 1), DamageItem 1 with randomChance 0.04 drawn from the level's random at every location change; the
  TICK effects (every 5th tick on the ground moving on a soul block: the particle's two doubles on the entity's random; the 0.35 chance on
  the level's random every tick, then the sound's pitch draw). LivingEntity.onChangedBlock from baseTick's lastPos and from
  checkFallDamage; tickEffects at the start of baseTick; mobs and players (the players' random: thrown.rs's stand-in).
- **Leashed boats** (Boat implements Leashable): LeashData on the vehicle, tickLeash at the end of the boat's Entity.baseTick
  (restoreLeashFromSave, a dead holder, past 10 the lead drops, past 6 Boat.elasticRangeLeashBehaviour: the direction x (distance - 6),
  0.15 of it along the motion else 0.2, checkSlowFallDistance), Entity.interact's lead part (ChestBoat not while sneaking), Boat.remove's
  dropLeash, the link packet; boats as holders (leash_holder_at, UUIDs of vehicles for saved leads).
- **Game events** (frequencies of VibrationSystem's table, test `event_frequencies_mfin`): FLAP (Entity.move's processFlappingMovement
  when the block under is air: parrot and chicken by flyDist / nextFlap / flapSpeed, bee every 2nd tick off the ground, allay off the
  ground, phantom (id x 3 + tickCount) % 25, bat awake every 10th; vex and dragon have noPhysics), EQUIP / UNEQUIP (Equipable or not;
  players: armour slots only), ENTITY_MOUNT / ENTITY_DISMOUNT (addPassenger / removePassenger, at the vehicle, the rider the source),
  TELEPORT (enderman from the old position, shulker from the old cell), DRINK (witch, a player's potion), ITEM_INTERACT_FINISH
  (stopUsingItem after eating, drinking, milk, the ominous bottle), BLOCK_OPEN / CLOSE (doors, trapdoors, gates used by a player),
  BLOCK_ACTIVATE / DEACTIVATE (lever, button press), BLOCK_CHANGE (daylight detector; flint and steel on a campfire or candle), BLOCK_PLACE
  (flint and steel's fire), FLUID_PICKUP / FLUID_PLACE (buckets), PRIME_FUSE (TNT lit by a signal, TntBlock.useItemOn with flint and steel
  or a fire charge, the creeper's first swell), SHEAR (sheep, snow golem, bogged), PROJECTILE_SHOOT of fireballs, wither skulls, wind
  charges, dragon fireballs, snowballs, llama spit and shulker bullets (once, Projectile.hasBeenShot). Lightning (LIGHTNING_STRIKE) was
  already posted. Item drop and item pickup post no game event in 1.21.1 (GameEvent has none), so none is posted.
- **Saving** (`serve/save_more.rs`): AttributeMap.save / load for every mob and the players (bases; permanent modifiers random_spawn_bonus,
  zombie_random_spawn_bonus, leader_zombie_bonus, the reinforcement charges, covered; transient ones are not saved, as vanilla), read
  before Health; arrows and tridents (AbstractArrow, Projectile's Owner / LeftOwner / HasBeenShot, DealtDamage), primed TNT (fuse,
  block_state), falling blocks, leash knots (TileX/Y/Z), boats (Type, leash), chest boats, minecarts (furnace PushX / PushZ / Fuel, TNT
  TNTFuse, hopper Enabled, Items); vehicle and riders nested as Entity.saveWithoutId's Passengers and loaded by loadEntityRecursive
  (startRiding forced); a vehicle with exactly one player passenger goes into the player's RootVehicle {Attach, Entity}; the player's XpP,
  XpLevel, XpTotal, XpSeed, Score and EnderItems (the ender chest block opens the 9 x 3 menu over them, stillValid by the active chest);
  POI free tickets read from poi/*.mca; the End reads raids_end.dat; a player saved in another level is moved there with its position
  after joining. The CI worlds have no entities/, poi/ or data/ folders, so none of the new reading changes them.

## Differences that remain (open)

- Equip events are found by comparing the equipment with the last tick's (at the start of the mob's tick, for players in their tick):
  the event comes up to a tick late, from where the entity then stands; a stack used up in a slot gives UNEQUIP where vanilla is silent.
- Not posted: the button's and pressure plates' release (BLOCK_DEACTIVATE from the scheduled tick, in redstone.rs without the server),
  doors moved by redstone, mob-bucket FLUID_PLACE / ENTITY_PLACE, dispensers' buckets, INSTRUMENT_PLAY (goat horns are not usable here),
  eggs, ender pearls and chorus fruit (players cannot throw or teleport with them here), mooshroom and pumpkin shearing (not modelled).
- Soul speed's particles and sound are drawn, not sent; the players' speed modifier is not sent as an attribute update; unbreaking is
  not applied to the boots' damage (as elsewhere in tools/sim).
- Attributes: vanilla saves every instance the entity created (lazily, by use); here max health and speed (a horse's jump) always and the
  rest when they differ from the type's defaults or carry a permanent modifier. Unknown modifier ids are skipped on reading.
- Arrows lose their potion effects (a tipped arrow item is written as a plain arrow); a projectile's owner is resolved when it loads
  (an owner loaded later is not found). Saved free tickets stay taken while the villagers' brains (memories) are not saved.
- A player saved in another level joins at the spawn of the first level and changes dimension right after (vanilla logs it into that level).

## Tests (`cargo test mfin`)

Event frequencies; the flapping kinds and equipable items; frost walker's disk on a pool; frosted ice ageing, melting and its
neighbour rule; soul speed's modifier, efficiency and level-random draw; its tick draws on the entity's and the level's random; a sensor
hearing a boat mount, a lever, a lit TNT and a new helmet; the parrot's flyDist flap; a leashed boat's pull and the lead dropping;
attributes, the other entities (with Passengers, a chest minecart's items, a leashed boat, a falling block) and the player's XP, ender
chest and attributes as round trips; POI free tickets.

# Unit DT3: dispenser projectiles and shulker boxes, lazy attributes, summoned vehicles, tripwire and scaffolding drops (differential test)

Unit DT3 made its six differential-test scenarios behave like the real Fabric 1.21.1 server at every step (ds_dispense_arrow,
ds_dispense_shulker_armor, rs_rails_powered, mob_iron_golem, pl_tripwire, pl_scaffolding).

## What now matches vanilla

- **ProjectileDispenseBehavior** (serve/dispense.rs) for the projectiles whose entity the server has: arrows and tipped arrows (Arrow,
  Pickup.ALLOWED, the tipped arrow's potion as its hit effects at max(duration / 8, 1)), snowballs, splash and lingering potions. The
  projectile is made at DispenserBlock.getDispensePosition(0.7, (0, 0.1, 0)) and shot with Projectile.shoot(facing, power, uncertainty) on
  its own Entity.random (Ents::rng, the runner's EntitySeed), ProjectileItem.DispenseConfig's constants (1.1 / 6; potions 1.375 / 3). The
  dispensed arrow saves `pickup` 1 and its `item`; snowballs are saved (they were not), so they show in dumps and chunks.
- **ShulkerBoxDispenseBehavior**: BlockItem.place through a DirectionalPlaceContext (clicked face = the facing when the cell below is
  empty, else UP; canBeReplaced; isUnobstructed), the item's contents into the block entity; a box that cannot be placed stays.
- **Lazy attribute instances** (mob/attr.rs `made`, save_more.rs): AttributeMap.save writes only the instances getInstance created.
  Marked: every modifier (Attr::set), loading from a tag, LivingEntity.aiStep's removeFrost (movement speed, every tick), Zombie /
  ZombifiedPiglin randomizeReinforcementsChance (spawn reinforcements, even at its default 0). A base that differs from the type's
  default also counts (setBaseValue goes through getInstance). A golem built from blocks saves `attributes: []`, a summoned one only
  follow range (Mob.finalizeSpawn's random_spawn_bonus) until its first tick.
- **Summoned vehicles' Fire**: SummonCommand loads the command's tag (Entity.load: no Fire key = 0); the vehicle keeps 0 until Entity.move
  sets -1 (no fire or lava in its box). Vehicles now have `fire`, read and saved.
- **Shears on a tripwire**: the hooks' calculateState writes the disarmed string back inside the string's onRemove, so
  LevelChunk.setBlockState returns null, Level.removeBlock is false and ServerPlayerGameMode.destroyBlock skips destroy and playerDestroy:
  no string drops (dig.rs: the removal counts only when the cell holds the new block afterwards).
- **TripWireHookBlock.emitState**: the detach sound's pitch draws Level.random (components.rs). Level.destroyBlock pops its drops before
  setBlock runs onRemove, but the simulator queues drops in `out`; a draw made while a drop waits is queued behind it (Effect::Draw).
- **Item entities and scaffolding**: ItemEntity's move and its noPhysics test use the item's EntityCollisionContext (fluid.rs
  `coll_ctx`), so an item below a scaffolding's top passes through it, as on the real server. No push (moveTowardsClosestSpace) was
  involved, so the item entities' own random was not needed.
- **Degrees from radians**: `(float)(Mth.atan2(..) * 180.0F / (float)Math.PI)` of the decompiled source is `atan2 * 57.2957763671875` in
  the bytecode (the folded float constant 180F / (float)PI); MoveControl's yaw was a float ulp off (the built golem's 18.434967 against
  18.43496). Changed in MoveControl, LookControl and Mob.lookAt (mob/goals.rs) and serve/dispense.rs; about 25 other places in serve/mob
  carry the same pattern (dt.md, "A decompiler trap").
- **The harness** (tools/dt-mod): a scenario starts only when chunks -2..2 tick blocks and entities (the first scenario after startup drew
  27 instead of 75 tickChunk draws per tick until forceload had finished, so it was not repeatable). `-Ddt.navtrace=true` (paths and MoveControl; the Level.random draw trace is unit DT4's `DT_TRACE`)
  (`DT_JAVA_OPTS` in scripts/dt/run.sh) logs every Level.random draw with its callers, the mobs' paths and MoveControl's inputs and
  yaw; it found the causes above.

## What remains

- Not ported (no entity in the server, so the dispenser still throws them as items): spectral arrows, eggs, experience bottles,
  firework rockets, fire charges, wind charges. The armour dispense behaviour (ArmorItem.dispenseArmor) is not ported: no scenario uses it.
- A dispensed arrow's pickup by a player (playerTouch with Pickup.ALLOWED) is not modelled; the attribute generic.oxygen_bonus that
  decreaseAirSupply creates under water is not modelled (not in ATTR_IDS), nor a horse's lazily created ones (written always, as before).
- Dig drops still pop after the support-loss drops of the same break (dig.rs pops at the end, `out` later); vanilla pops a support's
  drops first (inside removeBlock) and the broken block's own after.

## Tests (`cargo test dtd`, 7)

The six scenarios' fixes on the Rust server with the real server's values (attributes per step, the golem's yaw, the minecart's Fire, no string, the
item's positions through scaffolding, the dispensed arrow's position and motion one tick later, the placed shulker box) and the dispense
configs. scripts/dt/check.sh for the six: all the same; host_sim (rust/aipbot) passes with its hashes unchanged.

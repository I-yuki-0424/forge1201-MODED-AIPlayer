# Unit U14: the mob families' cross-cutting leftovers (leads, horse menu, burning players, UUIDs, enchantments, hatching, game events)

Unit U14 of TASK-20261203-089 ports to tools/sim the vanilla 1.21.1 pieces the earlier unit pages listed as open across families: leads,
the horse inventory menu, players on fire, player UUIDs, four enchantments, the hatching blocks and more vibration game events (FILTER
`u14fam`, 28 tests). The ender dragon (unit in `mob/boss/`) is not touched.

## What now matches vanilla

- **Leads** (`serve/mob/leash.rs`): `Leashable.LeashData` on every mob (`Mob.leash`), `tickLeash` at the end of `Entity.baseTick`
  (a dead holder or mob drops the lead with an item; past 10 blocks `leashTooFarBehaviour` with the MOVE flag off until
  `updateControlFlags` at tickCount % 5 (`Sel.off`, `GoalSelector.disabledFlags`); 6-10 the legacy elastic pull with
  `checkSlowFallDistance`; closer `PathfinderMob.closeRangeLeashBehaviour` to 2 short of the holder at `followLeashSpeed`, Llama 2, not
  the Allay, not while panicking), `handleLeashAtDistance` of TamableAnimal (sitting), AbstractHorse (stops eating), Camel (stands up),
  PathfinderMob (`restrictTo(holder, 5)`, read by the water family), `Mob.canBeLeashed` with the kinds' overrides, `Entity.interact`'s lead
  part (before mobInteract), `LeadItem.bindPlayerMobs` from `FenceBlock.useWithoutItem`, `LeashFenceKnotEntity` (getOrCreateKnot,
  interact, the survives check every 100 ticks), `Mob.startRiding` dropping the lead, `ClientboundSetEntityLinkPacket` (`attach_entity`),
  `readLeashData` / `writeLeashData` and `restoreLeashFromSave` (UUID or fence position, a lead dropped after 100 ticks unresolved).
  Users: `LlamaFollowCaravanGoal` (caravans form behind a leashed llama; not while tied to a knot), the wandering trader's two trader llamas
  spawn leashed to it, `TraderLlama.maybeDespawn` follows the trader's clock and drops the lead without an item,
  `TraderLlamaDefendWanderingTraderGoal`, `TraderLlama.doPlayerRide`, Armadillo.canStayRolledUp, Sniffer's canSniff, Camel's RandomSitting
  and CamelMoveControl, LandOnOwnersShoulderGoal, `TamableAnimal.unableToMoveToOwner` (mayBeLeashed, isPassenger).
- **HorseInventoryMenu** (`serve/mob/horse/menu.rs`, `containers::Kind::Horse`): opened by sneak-use and the riding inventory key
  (`openCustomInventoryScreen`: tame, not ridden by another), `open_horse_window` (columns, entity id), slots saddle / body / 3 x columns,
  mayPlace (saddle only when saddleable and empty; the kind's body armour), the ArmorSlot's stack size 1, `quickMoveStack` with its
  EMPTY-returning fallback between main and hotbar, `stillValid` (same container, alive, entity range + 4), the writes back (saddle flag,
  body armour attribute).
- **Players on fire** (`serve/burn.rs`): `remainingFireTicks` (-20 at join and respawn; creative and spectator keep at most 1),
  `igniteForTicks`, the burning tick (1 on_fire every 20 ticks outside lava; no exhaustion), lavaHurt (15 s, 4 damage, fall halved),
  water clearing, `BaseFireBlock.entityInside` and `CampfireBlock.entityInside` on the player's moves, the reset to -20 outside fire and the
  extinguishing in water, rain, bubbles and powder snow, the shared flag (`onFire` in `player_meta`), lightning (`thunderHit`), fire aspect
  and a burning zombie's bare hand, flame arrows and small fireballs (the old count restored when the hit is refused), fire resistance.
- **Player UUIDs**: `players::offline_uuid` (`UUID.nameUUIDFromBytes("OfflinePlayer:" + name)`), used by `villager::uuid_of` (gossips,
  trades, warden suspects), the warden's AngerManagement lookup, `Server.uuid_of` / `entity_by_uuid`, saved leashes and pet owners
  (`pet_owner` resolves the saved `Owner` UUID).
- **Enchantments** (`serve/mob/enchant_more.rs`): thorns (post_attack on the victim's armour in slot order, chance 0.15 x level on the
  level's random, 1-5 damage on the attacker's random, 2 durability; after mob melee hits and player attacks), respiration
  (`decreaseAirSupply` with the oxygen bonus), depth strider (`water_movement_efficiency` in the mobs' water travel), punch
  (`AbstractArrow.doKnockback` on mobs).
- **Hatching blocks** (`serve/mob/hatch.rs`, `Effect::Hatch`): turtle eggs (randomTick with the 0.65-0.69 time window or 1 in 500, on
  sand, the pitch draws, turtles with age -24000 and their home), frogspawn (onPlace's nextInt(3600, 12000), tadpoles at clamped offsets,
  persistent; destroyed without water), sniffer eggs (onPlace on every state change: 8000 or 4000 on moss + nextInt(300), cracking, a baby
  sniffer with a random yaw).
- **Vibration game events**: BLOCK_ATTACH / BLOCK_DETACH added (frequencies 10 / 9; leads post BLOCK_ATTACH and ENTITY_INTERACT), container
  open / close when a chest's or barrel's openers counter leaves or reaches 0, HIT_GROUND after fallOn, SPLASH, SWIM, the shrieker's stepOn
  by a player on the ground.

## Differences that remain

- Leads: the knot has no add-entity packet (server side only); boats on leads (Boat's own elastic pull) are not modelled; the reach check
  of a knot click is skipped; `Mob.restrictTo` is read only by the water family; the camel stand-up uses `can_change_pose`.
- Horse menu: the body armour's equipment packet; Llama carpets as decoration packets.
- Burning: the lava's fluid height (any lava cell in the box counts), the extinguish sound's player-random draws, a player attacker's
  random for thorns (the level's random stands in), punch on players (Entity.push of a player), punch reads the owner's current bow.
- UUIDs: the horse family's owner and the fox's trusted players still keep entity ids.
- Not reached: infinity and channeling (no player bows or player-thrown tridents), frost walker and soul speed (the players' movement is the
  client's), trampling turtle eggs (stepOn / fallOn's destroyEgg), the hatching blocks' own game events, the shulker box's opener events,
  item-drop / equip / flap / projectile vibrations, **the sculk catalyst** (SculkSpreader charge cursors and the bloom on a death with xp).

## Tests

`scripts/pc/gate.sh u14fam 12` (28 tests): leads (tie, untie, kinds, break past 10, elastic pull, close range, knots, knot survival,
saved data, caravans, trader llamas), offline UUIDs, block attach frequencies, the horse menu (open, shift-clicks, stillValid), burning
players (ticks, creative clamp, fire blocks, water, lava, lightning, fire resistance), thorns, respiration, depth strider, punch, turtle
eggs, frogspawn, sniffer eggs, container open / close and hit-ground vibrations.

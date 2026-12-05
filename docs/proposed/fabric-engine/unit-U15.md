# Unit U15: every serve packet through the simulator front, the sculk catalyst, and the families' last leftovers

Unit U15 of TASK-20261203-089 makes the bot host's simulator front (`rust/aipbot/src/host/sim_front.rs`) encode every packet tools/sim's
serve sends to players, ports the sculk catalyst with the sculk spreader, and closes a few leftovers of the mob units (FILTER `u15fam`:
18 tests in tools/sim, 4 unit tests in aipbot, 1 aipbot host_sim test).

## What now matches vanilla

- **Simulator front** (`sim_front.rs`): `SERVE_PACKETS` lists the 53 packet names serve sends (`Server.send`, `to_watchers`, `to_all`,
  the tracking lists); each maps to its minecraft-protocol 1.21.1 packet. New: `boss_bar` (the title, serve's chat-component JSON, as
  anonymous NBT: compounds, string lists, compound lists; ClientboundBossEventPacket of raids, withers and the dragon fight),
  `sound_effect` (the event as a named holder or a registry id, the position as `(int) (x * 8.0)`), `entity_effect`,
  `remove_entity_effect`, `spawn_entity_experience_orb`, `open_horse_window`, `attach_entity` (the lead link), `block_break_animation`;
  entity data values: `optional_unsigned_int` as id + 1 (0 empty), `wolf_variant` as a registry holder id, `optional_uuid` as the UUID
  string (a bare number is taken as an entity id). The translation is a `Shaper` (registry, captured login, entity type ids) so it is
  testable without a world. `aipbot sim run` takes `--cmd LINE` (console commands once the bots are in) and reports `sent` (packets per
  protocol name).
- **UUIDs in entity data**: the tamable pets' owner and the fox's two trusted players go out as the players' offline UUIDs
  (`Server.uuid_of`), the owner's saved UUID when the owner is not online.
- **Sculk catalyst** (`serve/mob/sculk.rs`): `SculkCatalystBlockEntity.CatalystListener` on ENTITY_DIE (radius 8, BY_DISTANCE: after the
  other listeners, nearest first; `getExperienceReward` with its draws, cursors at the death position + 0.5 up when
  `shouldDropExperience`, `skipDropExperience` so the death drops no orbs, bloom with the scheduled tick 8 later and the sound's pitch
  draw); `SculkCatalystBlockEntity.serverTick` from the level's block-entity list.
- **SculkSpreader**: the level spreader (#sculk_replaceable, 10 / 4 / 10 / 5) and the world-generation spreader
  (#sculk_replaceable_world_gen, 50 / 1 / 5 / 10, no merging, the 15-block cut); `addCursors` (1000 per cursor, 32 cursors),
  `updateCursors` (merging, levelEvent 3006 for spent cursors and per charged cell in Object2IntOpenHashMap's iteration order, with
  `log1p / 2.3 + 1 << 6 | packed faces`), `ChargeCursor.update` (update and decay delays, `getValidMovementPos` over the 18 non-corner
  neighbours shuffled on the level's random, `isMovementUnobstructed`, the facings).
- **SculkBlock** (`attemptUseCharge`, `canPlaceGrowth`, a shrieker 1 in 11 else a sensor, waterlogged in a fluid, `getDecayPenalty`),
  **SculkVeinBlock** (`attemptPlaceSculk` in `Direction.allShuffled` order, `attemptUseCharge`, `onDischarged`, `regrow`,
  `hasSubstrateAccess`), **MultifaceSpreader** with `SculkVeinSpreaderConfig` (SAME_POSITION / SAME_PLANE / WRAP_AROUND,
  `stateCanBeReplaced`, `getStateForPlacement`, `canAttachTo`), `SculkBehaviour.DEFAULT`. Sensors and shriekers it grows become vibration
  listeners through `Sim.sculk` (mob/boss/vibration.rs).
- **Leftovers** (`serve/mob/u15.rs`): trampling turtle eggs (`stepOn` 1 in 100 unless sneaking, `fallOn` 1 in 3 unless a Zombie,
  `canDestroyEgg`: not turtles or bats, mobs only with mobGriefing; `decreaseEggs` with the pitch draw, BLOCK_DESTROY and levelEvent
  2001; the player's fall used its own random before); shulker boxes' `openCount` with CONTAINER_OPEN / CONTAINER_CLOSE and their pitch
  draws; punch on players (`Entity.push` joins the hurt's velocity packet); PROJECTILE_SHOOT on an arrow's, trident's or thrown potion's
  first tick (`hasBeenShot`); the leash knot's add-entity packet (block position, data 0, 10-chunk range) and its removal.

## Differences that remain (open)

- Front: `sound_effect` sends a direct holder (vanilla sends the registry reference); no `block_action` (serve sends no block events).
- Sculk: `Block.pushEntitiesUp` when sculk replaces a block, the sounds and particles, the advancement, the cursors in the block entity's
  saved data, SculkPatchFeature (the world comes from region files), players' deaths as catalyst food (ServerPlayer's experience
  reward), the catalyst's stored state (the current one is used for the bloom), `canAttachTo` reads the support shape only.
- Frost walker and soul speed: ported by unit M (unit-M.md).
- The horse family's owner and the fox's trusted players are still stored as entity ids (only the entity data carries the UUIDs).
- The shulker box's block event (lid animation). Leashed boats, the equip / unequip events and PROJECTILE_SHOOT of fireballs, skulls,
  snowballs, spit, bullets and wind charges: unit M (unit-M.md; item drop has no game event in 1.21.1; eggs and pearls are not thrown here).

## Tests

- tools/sim (`cargo test --release u15fam`, 18): catalyst takes a death and blooms, no catalyst in range drops orbs, a baby feeds no
  cursor, the nearest catalyst wins, cursors split and cap, neighbours and tags, a cursor turns stone into sculk and runs out, a vein on
  sculk discharges, growth room and decay penalty, the hash map's order, veins spread on the same plane; eggs broken by a falling player
  (draws for a fixed seed), who tramples, the last egg destroyed, shulker box container events, punch on a player, knots reach the
  clients, a projectile is shot once.
- aipbot: `u15fam_every_serve_packet_encodes` (each name of `SERVE_PACKETS` through the codec and back), the boss bar title, sound
  positions, entity data values; `tests/host_sim.rs` `u15fam_wither_boss_bar_reaches_a_bot_without_bad_packets` (a summoned wither on the
  CI world: `bad` 0, at least one `boss_bar` sent).

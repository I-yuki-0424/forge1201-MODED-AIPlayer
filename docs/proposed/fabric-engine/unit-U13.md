# Unit U13: the ender dragon, end crystals and the dragon fight (TASK-20261203-089)

Unit U13 of the Rust server (`tools/sim`) turns on the ender dragon (Fam::End) ported from vanilla 1.21.1, with the end crystal, the dragon's
fireball and breath, and EndDragonFight with the respawn sequence. `kinds_registry_covers_every_mob` counts 79 implemented kinds on this branch
(other units change the number too). The tests that used `minecraft:ender_dragon` as their unimplemented kind now use `minecraft:warden`.

## Dimensions

The server runs one level and has no End dimension, no end spawn platform and no portal travel. The fight is ported so that it works in
that level: it keeps vanilla's coordinates (the podium column at the fight origin, the dragon at origin + (0, 128, 0), the spikes at radius 42,
the gateways at radius 96 and y 75, the nodes at radius 60 / 40 / 20) and uses the level's own heightmaps and sea level (63, where the End has
0). The fight exists only when level.dat holds `Data.DragonFight` (read by `open_saved`) or when `Server::start_dragon_fight(origin)` makes one;
without it a summoned dragon flies with `dragonFight == null` as vanilla's does in another dimension. The fight's state lives in the level
(`ents.boss.dragon`).

## Files

- `src/serve/mob/boss/dragon.rs`: EnderDragon and its phases (state `Drg` on `Boss.drg`), the path graph, the parts, hurt and death, the
  DragonFireball hit and the dragon's breath clouds.
- `crystal.rs`: EndCrystal (entity, hurt, tick, tracking, saved data) and EndCrystalItem. `fight.rs`: EndDragonFight, DragonRespawnAnimation,
  SpikeFeature, EndPodiumFeature, EndGatewayFeature, the fight's data. `dragon_tests.rs`: the u13fam tests.
- Hook lines: `mob/mod.rs` (implemented, the dragon's aiStep instead of LivingEntity's, tickDeath, no in_wall damage, no peaceful
  discard, the fight's tick before the entities, crystal ticks, a player's attack on a crystal or a part id), `boss/mod.rs` (state, store,
  `ShotKind::Dragon`, the family's dispatch, crystal tracking), `thrown.rs` (AreaEffectCloud custom effects `fx`), `boom.rs` (crystals in
  explosions), `arrow.rs` (arrows on crystals), `place.rs` (EndCrystalItem.useOn), `saved.rs` (DragonFight, end_crystal entities).

## What now matches vanilla

- **Dragon**: 200 health, 16 x 8, the constructor's HOVERING phase, the eight part ids after the dragon's, the whole aiStep (flapTime,
  checkCrystals with the 1 in 10 scan and the heal of 1 every 10 ticks, the 64 latency positions, the phase's doServerTick and the new phase's
  once, the steering with fly speed, turn speed, yRotA and moveRelative, the noPhysics move and x 0.8 in a wall, the drag, the parts'
  positions), knockBack under the wings (push and 5 mob_attack when not sitting and not hurt by a mob in the last 2 ticks), 10 mob_attack at
  the head and neck, checkWalls with DRAGON_IMMUNE / DRAGON_TRANSPARENT and level event 2008, DATA_PHASE (16), DragonPhase /
  DragonDeathTime read, addEffect refused, never despawning, no damage from walls.
- **Hurt**: nothing while DYING; the sitting phases take nothing from arrows (set on fire for a second) and a player's wind charges; any part but the head
  f / 4 + min(f, 1); only a player's or an explosion's damage counts; lethal when not sitting: health 1 and DYING; 25 % taken while sitting:
  TAKEOFF; a crystal destroyed: 10 (player_)explosion damage to the head when it was the nearest, the holding pattern turns to strafe.
- **Phases** (ids 0-10, one cached instance each, so flameCount and the clockwise flags persist): HoldingPattern (landing 1 in crystals + 3,
  strafe draws, the ring step with the 1 in 8 reversal), StrafePlayer (the target node, the fireball after 5 charged ticks within 10 degrees),
  LandingApproach, Landing (flame count reset), Takeoff (the head look vector), SittingFlaming (the breath cloud of radius 5 for 200 ticks at
  tick 10, removed at the end, TAKEOFF after the fourth), SittingScanning (turning to the player, 25 ticks, the 150-block charge after 100),
  SittingAttacking (41 ticks), ChargingPlayer (the 10-tick recovery), Dying (to the podium, health 0 there), Hover.
- **Path graph**: the 24 nodes (rings, heights, sea level + 10), nodeAdjacency, findClosestNode with the outer ring only while crystals live,
  findPath (A* on BinaryHeap with float costs, the closest node when unreachable, the extra final node).
- **Death**: tickDeath's xp (12000 on a fight's first kill, else 500; 8 % every 5 ticks after 150, 20 % at 200), level event 1028, the rise,
  the fight's setDragonKilled at 200.
- **DragonFireball**: 1 x 1, acceleration 0.1, inertia 0.95; the breath cloud (radius 3 + 4 / 600 a tick, 600 ticks, wait 20, HARM II) at the
  first living entity within 4, level event 2006; nothing on its owner.
- **End crystal**: placement on obsidian / bedrock with room and no entity above (the bottom hidden), the beam target (8) and show bottom (9),
  fire immune, refused from the dragon, the explosion of power 6 unless the damage was an explosion's, fire in its cell under a fight,
  saved `beam_target` / `ShowBottom`; hurt by players, arrows and explosions.
- **Fight**: the bar (pink, boss music, fog) for the players within 192 of (0, 128, 0), the state scan (exit portal found or built inactive,
  a dragon kept or discarded), a dragon made every 1200 ticks without one, the crystal count on the spikes every 100 ticks, setDragonKilled
  (the active portal, the next gateway from the seed-shuffled list with level event 3000, the dragon egg on the first kill), tryRespawn with
  the four crystals, the whole DragonRespawnAnimation (beams, level events 3001, the pillars cleared, exploded and rebuilt with invulnerable
  crystals and guarded cages, the dragon, the four crystals exploded), the abort when a respawn crystal goes, the saved Data codec.

## Differences that remain

- The parts are not level entities: a player's attack on a part id is mapped to the part; arrows, explosions and other projectiles hit the
  dragon's own box as the body (vanilla hits parts, an explosion each part). A player's lastHurtByMobTimestamp is not kept for the wing
  damage. The wing push of a player is sent as its velocity only with a counted hurt.
- Crystals tick after the entity list; their checkInsideBlocks, portals and blocksBuilding are not run; `/summon end_crystal` and `/kill` of
  the dragon or a crystal (their kill() overrides) are not modelled. getEntities orders within a box are spawn order.
- The fight's chunk tickets and the arena check are "chunks loaded"; the end portal block-entity scan reads blocks. The client-side growls,
  flaps (GameEvent.FLAP) and particles are not modelled; filling a bottle with dragon's breath is open.
- **Open (no other dimension)**: the End itself (spawn platform, terrain), end portal travel, the end gateway teleport and its block entity
  (exit search, cooldown, age), the exit portal's teleport home.

## Tests

`scripts/pc/gate.sh u13fam 12` (17 u13fam tests): the kind and constructor, the node graph and paths, hurt by part, dying and takeoff, the
phase instances and the flame cloud, checkWalls, the crystal item / attack / explosion chain, crystal healing and the crystal's head damage,
spikes and gateway positions, the fight and crystal saved data, a fresh fight's first dragon (bar, inactive portal, dragon in flight), the kill
(active portal, egg, gateway), the full respawn sequence and its abort, the dragon fireball's breath cloud, the strafe fireball, scanning /
attacking / charging.

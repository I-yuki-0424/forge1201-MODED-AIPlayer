# Unit U16: the Nether and the End as levels of their own, and travel between them

Unit U16 of TASK-20261203-089 gives tools/sim's server (`serve`) one level per dimension, as MinecraftServer.levels has them, and the
travel between them: `execute in`, `/tp` across dimensions, nether portals, end portals, end gateways and the End's credits (FILTER
`u16fam`: 13 tests in tools/sim, 1 unit test in rust/aipbot).

## What now matches vanilla

- **Levels** (`serve/dims.rs`): a level is the per-level part of `Server` (the Sim with blocks, scheduled ticks, light, POI and weather;
  block entities, item entities, falling blocks; mobs with their stores, the End's dragon fight among them; forced chunks; random
  sequences and structures; entity sections) and its players. The active level lives in the server's own fields as before; the others are
  parked (`Dims.parked`) and swapped in to run (`with_level`). DimensionType values: the nether without sky light (light reads 0), with a
  ceiling, ultraWarm (water evaporates, lava ticks 10 and flows 7: fluid.rs `nether`), scale 8, logical height 128, fixed time 18000; the
  End without sky light, fixed time 6000; neither has weather (weather.rs `no_sky`) nor the custom spawners (phantoms, patrols, traders).
- **When levels are made**: at start for every DIM-1 / DIM1 folder with region data next to the overworld's (its regions, entities,
  random sequences and raids within the window, centred on the overworld's centre times the coordinate scale; the End on its origin, at
  least 7 chunks around); otherwise only when something travels there (a portal, `execute in`, a respawn). A world with one level parks
  nothing and runs as before: the same packets and the same draws (host_sim's byte-identical runs pass unchanged).
- **MinecraftServer.tickChildren**: overworld, nether, end in turn, each with synchronizeTime every 20 ticks before its ServerLevel.tick;
  only the first level runs tickTime (game and day time); the others get its times (DerivedLevelData) and read their fixed day time for
  the sky. Then the connections: the active level's players, then each other level's (a player that moved during the tick has its
  connection tick once).
- **Players belong to one level**: a request naming a player runs in its level; `chunk` / `block` take an optional `dim`; a tick's
  answer carries each other level's block changes as `dims: [[dimension, changes]]`. Packets of a level go to its players only.
- **ServerPlayer.changeDimension**: respawn (dimension key, dimension type id, data kept 3, portal cooldown), difficulty, the player off
  its level (its viewers drop it), the teleport and resetPosition, abilities, PlayerList.sendLevelInfo (time, default spawn, weather,
  LEVEL_CHUNKS_LOAD_START), every slot and the selected slot, the active effects, level event 1032 for portals, health and food resent.
- **Commands**: `execute in <dimension>` (the level is made when missing), `execute at <player>` takes the player's level, `execute if
  dimension`, `/tp` of a player of another level (ServerPlayer.teleportTo -> changeDimension); during a command every level's players are
  visible to the selectors. The entity path `Dimension` names the player's level.
- **PlayerList.respawn**: a dead player respawns in the overworld (respawn dimension); after the End's credits (ServerPlayer.showEndCredits:
  WIN_GAME once, off the level until the client's respawn) the respawn keeps everything (data kept 1).
- **Nether portals** (`serve/portal.rs`): lighting stays place.rs's (BaseFireBlock.inPortalDimension: not in the End);
  NetherPortalBlock.updateShape with PortalShape.isComplete (the portal breaks with its frame); Entity.setAsInsidePortal / handlePortal
  with PortalProcessor (decay by 4 outside, cooldown 10 for players and 300 for mobs, playersNetherPortalDefaultDelay 80 /
  CreativeDelay 1); getPortalDestination with the 8x scale, PortalForcer.findClosestPortalPosition through the POI manager's
  nether_portal records (16 / 128), createPortal (spiralAround, canHostFrame, the platform fallback at 70 .. top - 9),
  BlockUtil.getLargestRectangleAround, PortalShape.getRelativePosition and createDimensionTransition (the turn by 90 and the motion).
- **The End**: eyes of ender in frames (EnderEyeItem.useOn, EndPortalFrameBlock's pattern, the 3 x 3 portal, events 1503 / 1038); the
  end portal to the End onto EndPlatformFeature's platform at (100, 48, 0) (the player at y 49 facing west, other entities at y 50), from
  the End the credits for a player and the respawn point / world spawn otherwise; end gateways: the block entity's tick and cooldowns,
  getPortalPosition with findOrCreateValidTeleportPos (the direction 1024 out, the empty-chunk walk, the end stone search, the END_ISLAND
  with RandomSource.create(pos.asLong())), the exit gateway leading back, findExitPosition / findTallestBlock; the dragon fight now lives
  in the End level (fight.rs unchanged; `start_dragon_fight` remains vanilla's test hook for any level).
- **Mobs** in nether and end portals: copied into the other level as a new entity (next id), the original removed.
- **Bot host** (`rust/aipbot/src/host/sim_front.rs`): the respawn packet carries the level's name, its dimension type id, the data kept
  and the portal cooldown; each client follows its player's level (a respawn naming one clears its chunks), columns come from that level,
  and block changes go to the clients of their level only.

## Differences that remain

- No world generation: a level made without saved regions is air (the portal forcer's platform and the End's platform stand in it); the
  outer End islands beyond the loaded window are not there (the gateway's island is written, the cells around read as unloaded, and the
  exit gateway itself is refused by Level.setBlock outside the window). The levels share the tile format (y -64..320).
- PortalShape.findCollisionFreePosition (the nearest free box) is not searched; the world border is never reached; portal tickets are not
  modelled; BaseFireBlock.isPortal's random axis for a vertical face is not drawn (the overworld would change); fire that spreads into a
  frame does not light it; NetherPortalBlock.randomTick (zombified piglins) is not ported (it would draw in overworld worlds).
- Mobs carry their whole state (goals, brain, path) instead of the saved data only; passengers and leashes do not travel; item entities,
  arrows and other projectiles do not travel; the copy arrives after the tick, not during the level left's entity phase.
- The tab list and `@a` see the players of other levels only inside a command; a player joining sees only its level's tab list.
- The derived levels' weather (their rain level follows the overworld's in vanilla) is not modelled; respawn anchors in the nether are not.
- Saving is unit SV's (with a save directory: each level into its DIM folder, unit-SV.md) and unit M's (unit-M.md: a player saved in
  another level goes back there, the End reads raids_end.dat); loading reads each DIM folder's regions, entities, random sequences and
  raids; the end gateways' saved block entities (exit_portal, ExactTeleport, Age) are written by unit SV but not read.
- The end gateway's block event (the beam) is not sent.

## Tests

tools/sim `serve::dims_tests` (`u16fam`): dimension types and scales; a one-level world unchanged (no `dims`, the respawn packet, `execute
in` the overworld); `execute in` making a level with its own blocks and changes; level rules and the shared clock; `/tp` across dimensions
with the packet order, routing and packets kept per level; respawn from the nether; rectangles and the spiral; createPortal on ground and
in the void; the nether portal round trip (80 ticks, the exit portal, back to the first portal); end portal frames, the platform and the
credits; the end gateway's exit; the portal breaking with its frame; a mob through a portal. rust/aipbot `sim_front`
(`u16fam_respawn_into_another_level_encodes`). `host_sim` (trials_pass_and_runs_are_byte_identical) passes unchanged.

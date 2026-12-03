# Audit 1: the tick pipeline and scheduling (tools/sim serve vs vanilla 1.21.1)

Read-only. Vanilla = `/mnt/data/forgeaip-play/vanilla/1.21.1/src/net/minecraft/...` (abbreviated `V/`). Rust = `tools/sim/src/...`.
Every claim below was checked against the code at the cited line.

## (a) One vanilla server tick, in order

Between ticks: `MinecraftServer.waitUntilNextTick -> runAllTasks` (V/server/MinecraftServer.java:818) runs the queued player packets
(place, dig, use, commands). Then `tickServer` (MinecraftServer.java:906):

1. `tickCount++`, `tickRateManager.tick()` (MinecraftServer.java:908-909).
2. `tickChildren` (MinecraftServer.java:998): suspend flushing; `getFunctions().tick()` (datapack functions).
3. Per level: if `tickCount % 20 == 0` `synchronizeTime` **before** the level ticks, so it sends the gameTime of the previous tick (MinecraftServer.java:1006-1008).
4. `ServerLevel.tick` (V/server/level/ServerLevel.java:328):
   1. `handlingTick = true` (:330). It stays true until after block events (:380).
   2. `getWorldBorder().tick()` (:335), `advanceWeatherCycle()` (:337).
   3. Sleep: if enough players sleep, the day skips to the next morning, players wake, weather resets (:340-351).
   4. `updateSkyBrightness()` (:353), `tickTime()` (:355 -> :434): gameTime + 1, scheduled events (`/schedule`), dayTime + 1 if doDaylightCycle.
   5. `blockTicks.tick(gameTime, 65536, tickBlock)` (:362), then `fluidTicks.tick(gameTime, 65536, tickFluid)` (:364). These are **two separate LevelTicks**. Their `subTickOrder` comes from one shared counter (`LevelAccessor.createTick`, V/world/level/LevelAccessor.java:41,45: `nextSubTickCount()`).
      - `LevelTicks.tick` (V/world/ticks/LevelTicks.java:86): **collect** every due tick (`triggerTick <= gameTime`, cap 65536) into `toRunThisTick`, **then run** them. Ticks scheduled during the run wait for the next tick, even if they are due now.
      - Order: per-chunk queues sort by `DRAIN_ORDER` (triggerTick, priority, subTickOrder). Chunks merge by `INTRA_TICK_DRAIN_ORDER` (priority, subTickOrder, with **no time**) (ScheduledTick.java; LevelTicks.java:131-183).
      - Dedup is per (pos, type) while the tick is pending (`LevelChunkTicks.schedule`, :60). It is released when the tick is polled into the run queue. `willTickThisTick` checks the run queue (:211).
      - `tickBlock`/`tickFluid` run only if the cell still holds that block or fluid (ServerLevel.java:739-751).
   6. `raids.tick()` (:370).
   7. `ServerChunkCache.tick` (:374 -> V/server/level/ServerChunkCache.java:302 -> `tickChunks` :321):
      - It lists the ticking chunks and `Util.shuffle`s them with `level.random` (:347).
      - Per chunk near a player (`anyPlayerCloseEnoughForSpawning`): natural spawning (`NaturalSpawner.spawnForChunk`, :357), then `ServerLevel.tickChunk` (:361 -> ServerLevel.java:467). `tickChunk` does:
        - thunder: lightning with chance 1/100000 per chunk.
        - ice and snow: `randomTickSpeed` tries at `random.nextInt(48)==0`.
        - random ticks: for every section with `isRandomlyTicking`, `randomTickSpeed` positions from `getBlockRandomPos` (the LCG `randValue = randValue*3 + 1013904223`, Level.java:975). The block's `randomTick` runs, then the fluid's `randomTick`.
      - After all chunks: `tickCustomSpawners` (phantoms, patrols, cats, wandering trader) (:368).
      - Then `ChunkHolder.broadcastChanges` for every chunk (:373).
   8. `runBlockEvents` (ServerLevel.java:377 -> :1122):
      - It runs an `ObjectLinkedOpenHashSet` with `removeFirst` until empty, so events added meanwhile run in the same tick.
      - Adding an equal (pos, block, a, b) is a no-op that keeps its old position.
      - `doBlockEvent` runs only if the block still matches.
      - There is no cap.
   9. `handlingTick = false` (:380).
   10. Entities (if players are present or emptyTime < 300): dragon fight, then `entityTickList.forEach` in insertion order (:395): checkDespawn, then `tickNonPassenger`. These are items, falling blocks, mobs, and `ServerPlayer.tick` (not `doTick`).
   11. `Level.tickBlockEntities` (:421 -> V/world/level/Level.java:438):
       - `pendingBlockEntityTickers` (tickers added during the previous BE phase) are appended first, then **one list** of every ticking BE (pistons, hoppers, furnaces, brewing stands, daylight detectors, campfires, sculk ...) is ticked in insertion order.
       - A ticker added during this phase waits for the next tick.
       - A BE replaced at the same position keeps the old list slot (`LevelChunk.updateBlockEntityTicker` rebind, V/world/level/chunk/LevelChunk.java:641-667).
   12. `entityManager.tick()`.
5. `getConnection().tick()`: per player, `ServerGamePacketListenerImpl.tick -> ServerPlayer.doTick` (ServerGamePacketListenerImpl.java:251/261), then `playerList.tick()`.
6. Send chunks, resume flushing (MinecraftServer.java:1040ff), then autosave and tallying.

The `Level.setBlock(pos, state, flags, recursionLeft)` chain (Level.java:213; LevelChunk.setBlockState :245):

1. LevelChunk writes the section.
   - It returns null (nothing happens) if the section is all air and the new state is air, or if the state is unchanged.
   - It updates heightmaps and light.
   - It calls `old.onRemove(level,pos,new,moved)`. **If the cell then no longer holds the new block it returns null** (no onPlace, no updates).
   - It calls `new.onPlace(level,pos,old,moved)`, then creates or rebinds the BE.
2. Level continues only **if `getBlockState(pos) == state`** after that (:226):
   - flag 2: sendBlockUpdated.
   - flag 1: `blockUpdated` = `updateNeighborsAt` (a MultiNeighborUpdate in UPDATE_ORDER W,E,D,U,N,S), and `updateNeighbourForOutputSignal` if the new state is analog.
   - if not flag 16 and rec > 0, with `k = flags & ~33`: `old.updateIndirectNeighbourShapes`, `new.updateNeighbourShapes` (UPDATE_SHAPE_ORDER W,E,N,S,D,U, each `neighborShapeChanged(dir.opposite, newState, pos+dir, pos)`), `new.updateIndirectNeighbourShapes`.
3. Neighbour and shape updates all go through `CollectingNeighborUpdater` (V/world/level/redstone/CollectingNeighborUpdater.java:48-90).
   - The outermost `addAndRun` runs the loop. Nested adds go to `addedThisLayer`, which is pushed onto the stack in reverse after each step, so the run is depth-first.
   - `count >= max` (1,000,000) drops the update.
   - `FullNeighborUpdate` (`Level.neighborChanged(state,...)`, used by `updateNeighbourForOutputSignal`) uses the state **captured at enqueue time**. Multi and Simple updates re-read the state.
4. `destroyBlock` and `removeBlock` set `fluidState.createLegacyBlock()`, not air (Level.java:263-265, 269ff).
5. Commands: `/setblock` = `BlockInput.place(flags 2)` (shapes, no neighbours, no getStateForPlacement, no setPlacedBy), then `blockUpdated` (SetBlockCommand.java:100-103). `/fill` places all cells with flag 2 in `BlockPos.betweenClosed` order (x fastest, then y, then z), then calls `blockUpdated` on each (FillCommand.java:146-165).

## (b) Vanilla step vs Rust

`serve/mod.rs:145 Server::tick` does the following:
1. `now += 1`
2. `Sim::advance(1)` (sim.rs:694), which runs:
   - `redstone::run` -> `step` (redstone.rs:863/879): block ticks, then block events, then pistons
   - gravity lists
   - `fluid::run` (fluid.rs:306): touch, fluid ticks, item entities
   - RL body clock (`self.tick += c`, sim.rs:719)
3. `day += 1`
4. `tick_furnaces`
5. `track_items`
6. `pick_up`
7. time sync
8. players

After the request (`handle`, serve/mod.rs:385-387): `effects()` (drops, **dispensers**), `refresh_signals()` (**comparator reads of containers**), `effects()`.

| Vanilla step | Rust location | Match / differs | Consequence for contraptions |
|---|---|---|---|
| Packets between ticks | `handle` ops; `redstone::on_set` sets `rs.time = max(rs.time, s.tick)` (redstone.rs:823) | Match: schedules from a player use the last tick's time, as vanilla's gameTime does | none |
| synchronizeTime before level tick | serve/mod.rs:158, after advance | Differs: sends `s.tick` after the increment (vanilla sends the pre-tick value); `day` increments after the world tick (vanilla in `tickTime`, before block ticks) | Off-by-one on time packets; daylight detectors would see the old dayTime |
| world border, weather, sleep skip, raids | MISSING (weather only answers text, serve/commands.rs:115) | missing | Rain-dependent blocks (cauldron fill, daylight detector in rain) and thunder never happen |
| tickTime (gameTime++) before block ticks | `rs.time = t` in `run` (redstone.rs:872); `s.tick` is incremented **after** the fluids (sim.rs:719) | Differs: two clocks; the fluids see the old one | see the fluid row |
| blockTicks: collect then run, cap 65536 | redstone.rs:883-893 (`pending` heap of (time, prio, seq), `now` queue) | Match: collect then run, dedup per (pos, type), `will_tick` = toRunThisTickSet, cap on collection. Differs (1): overdue ticks sort by **time first** across the whole world; vanilla merges chunks by (priority, subTick) only, so an overdue NORMAL tick runs after a due EXTREMELY_HIGH one in vanilla but before it in Rust. Differs (2): one global heap, no per-chunk container, no `tickCheck` | Only lagging builds (>65536 ticks) or delay-0 schedules; rare |
| fluidTicks right after blockTicks, same collect/run, shared subTickOrder | fluid.rs:306-326, called from sim.rs:709 **after** `redstone::run` has done block ticks, **block events and piston BEs** | **Differs (major).** (1) Fluid ticks run after block events and block entities (vanilla: before them, right after block ticks). (2) No collect-then-run: each tick is popped and run in turn, with no 65536 cap. (3) The fluid schedules come from a deferred `touched` batch (fluid.rs:288-297), not from `LiquidBlock.onPlace/neighborChanged/updateShape` inside the neighbour updater, so their subTickOrder interleaving with neighbours is lost. (4) Changes made by redstone during tick T+1 are touched with `now = s.tick = T` (fluid.rs:309-310), so the fluid tick is due **1 tick early** (vanilla: T+1+delay). (5) `touch` schedules for every written cell, including flag-16/18/20 writes that vanilla never shape-updates | Piston water/lava gates, flying-machine-in-water, cobble/obsidian generators, waterlogged pistons: wrong tick and wrong order against piston events |
| raids | MISSING | missing | none for redstone |
| chunkSource: spawning, tickChunk (lightning, ice/snow, random ticks), custom spawners, broadcast | MISSING in serve (`randomTickSpeed` is only a gamerule string, serve/mod.rs:109; only replay.rs models vines) | **missing** | No crop or sugar-cane growth, so observer-based farms, redstone ore, leaf decay, ice melt, fire spread, copper and amethyst all never tick. Every random-tick-driven contraption is dead |
| handlingTick true from :330 to :380 (block ticks, fluid ticks, raids, random ticks, **block events**) | `rs.handling` true only around block ticks (redstone.rs:882/894) | **Differs.** It is false during block events. `check_extend` (redstone.rs:574) uses it: vanilla `PistonBaseBlock.java:140` sends event 2 (abort-style retract) for any retract triggered while a piston event runs, Rust sends 1 | Piston chains where one piston's move unpowers another in the same event phase (0-tick pistons, block dropping, sticky-piston "spit" behaviour) differ |
| runBlockEvents (linked set, removeFirst, no cap) | redstone.rs:187 (dedup by `contains`), redstone.rs:896-902 | Match on order and dedup. Differs: cap MAX_EVENTS 65536 per tick (vanilla none); no broadcast of the block-event packet (client-side only) | Only infinite event loops |
| Entities (items, falling blocks, mobs) before BEs | item entities in `fluid::run` (fluid.rs:322), after pistons; falling blocks are precomputed timestamps (sim.rs:696-707, made only by player digs, sim.rs:603-621); players in serve/mod.rs:159-174 | **Differs.** Order is BEs then entities. Gravity blocks are not `FallingBlock.onPlace/updateShape -> scheduleTick(2)`, so sand or gravel moved by pistons, revealed by redstone or placed over air **never falls** | Sand/concrete-powder dupers, gravity-block generators and TNT-less quarries break; item timing in water streams vs pistons shifts |
| tickBlockEntities: one insertion-ordered list, pending tickers, rebind keeps the slot | redstone.rs:903-906 (`movers` only); furnaces in serve/craft.rs:70 **after** the whole tick; **hoppers have no ticker at all**; no daylight detector, brewing, campfire, sculk | Partly. Movers match "added during phase wait" (len snapshot) and insertion order. Differs: `add_mover` (redstone.rs:558) appends at the end even when it replaces a mover at the same cell (vanilla rebinds into the old slot); furnaces are not in the shared list; hoppers do not tick | Hopper clocks, item sorters, hopper-fed droppers and every hopper-based design do nothing. Piston-mover order differs in 0-tick re-extensions |
| Dispenser/dropper fire inside its block tick (`DispenserBlock.tick -> dispenseFrom`) | `tick_block` pushes `Effect::Fire` (redstone.rs:811); run in `Server::effects` after the **request** (serve/mod.rs:385), i.e. after all N ticks of a `tick n` | **Differs.** The fire is delayed to the end of the request, after players | Dispenser water/lava placement, dropper chains and item elevators run late. With `tick n>1` all fires collapse to the end |
| Container change -> `setChanged -> updateNeighbourForOutputSignal` at once (FullNeighborUpdate with captured state) | `refresh_signals` after the request, then `container_changed` -> `output_update` with `notify` (Simple, re-reads) (serve/entities.rs:143-157, redstone.rs:246-254, 860) | **Differs**: deferred to the end of the request; the captured-state semantics are lost | Comparator item clocks and "full/empty" detectors react late |
| Level.setBlock: LevelChunk aborts if onRemove replaced the cell; neighbour/shape updates only if the state still equals the one set | `set_block`/`after_set` (redstone.rs:258-274) always run onPlace and all updates | **Differs** | Wrong cascades when onRemove/onPlace rewrites the cell (piston head removal, observer onPlace at redstone.rs:763 writes itself and vanilla would skip the outer updates) |
| updateNeighborsAt / Multi / Simple / Shape on the collecting stack, 1,000,000 cap | redstone.rs:189-228 | **Match.** Stack, `added` reversed, depth-first, skip direction, count limit and shape order W,E,N,S,D,U all match. Differs: no source block or pos is passed to `neighbor_changed` (redstone.rs:703); no FullNeighborUpdate (captured state) | Rare: blocks whose neighborChanged reads fromPos (rails, doors, TNT) |
| flags/recursion: `k = flags & ~33`, rec-1; indirect(old), shapes(new), indirect(new) | redstone.rs:270-273 | Match | none |
| destroyBlock / removeBlock leave the fluid's legacy block | redstone.rs:281-287 set **air** | Differs | Waterlogged blocks broken by pistons or updates lose their water |
| `/setblock`, `/fill`, `/clone` (flag 2, no placement state, no setPlacedBy, blockUpdated afterwards; fill x-fastest) | serve/world.rs:34-77 -> `Sim::set` -> `on_set` (redstone.rs:821-840) treats each cell as a **player placement**: `placement_state` rewrites `lit/powered/locked/extended/triggered`, flag 3 neighbours **before** shapes, `setPlacedBy` (piston check, diode schedule); fill iterates x, y, z with **z fastest** | **Differs (major for testing).** A redstone build loaded by commands or litematic paste does not start in the state written, and updates fire per cell mid-fill in a different order | Test fixtures built with `/fill`/`/setblock` (e.g. a pre-lit torch, powered repeater, extended piston) are silently "repaired", so the simulator never shows what vanilla shows |
| Fluid/other module writes (`Sim::set` from fluid.rs:222-227, furnaces serve/craft.rs) | all routed into `on_set` as placements with flag 3 | Mostly match for FlowingFluid.spreadTo (flag 3). The placement-state rewrite is irrelevant for liquids | none major |
| `run` skipping idle stretches (redstone.rs:868-870) | it skips only when nothing is pending | Match today (it would break once random ticks or hoppers exist) | none |
| Frozen tick (`/tick freeze`) | serve/mod.rs:147 skips `advance` | Roughly match (vanilla still ticks players and runs the chunk source without spawning) | none |
| RNG: `level.random` (LegacyRandomSource, unseeded) and the `randValue` LCG for positions | Rust uses `s.rng` (xorshift) for lava (fluid.rs:258) and dispensers; no randValue | Distribution only; vanilla is not seed-reproducible either | Acceptable if the same draws are made in the same places |

## (c) Fixes, by priority

1. **Restructure one tick as one function in vanilla order** (~200 lines; sim.rs:694-709, redstone.rs:863-907, fluid.rs:306-326, serve/mod.rs:145-176). The order:
   1. gameTime++ and dayTime++
   2. block ticks
   3. **fluid ticks** (collect-then-run, cap 65536)
   4. random ticks
   5. block events
   6. entities (items, falling blocks)
   7. one BE list (pistons, hoppers, furnaces)
   8. players

   Use one shared subTickOrder counter for both LevelTicks (LevelAccessor.createTick). Drop the `s.tick`/`rs.time` split, which removes the 1-tick-early fluid schedule (fluid.rs:309-310). Follow ServerLevel.java:328-432.
2. **Schedule fluid ticks from the neighbour updater**, not from `touched` (~80 lines): `LiquidBlock.onPlace` / `neighborChanged` / `updateShape` (and the waterlogged blocks' `updateShape`) call the fluid schedule (`scheduleTick(pos, fluid, delay)`) inside `neighbor_changed` / `update_shape` / `on_place`. Remove `touch` and `Fluids.touched`.
3. **`handlingTick` over block ticks, fluid ticks, random ticks and block events** (~3 lines, redstone.rs:882-902): move `s.rs.handling = false` after the event loop (ServerLevel.java:330/380; PistonBaseBlock.java:140).
4. **Level.setBlock guards** (~12 lines, redstone.rs:258-274):
   - In `after_set`, skip `on_place` and return false if `get(p)` is no longer the new block after `on_remove` (LevelChunk.java:285-287).
   - Skip the neighbour and shape updates unless `get(p) == new` (Level.java:226).
   - `destroy_block`/`remove_block` write the fluid's legacy block (Level.java:263-265).
5. **Commands write raw** (~60 lines, serve/world.rs:34-77, sim.rs:162):
   - Add a `Sim::set_flags(p, state, flags)` that bypasses `placement_state`/`setPlacedBy`.
   - `/setblock`: flag 2, then `update_neighbors_at` (SetBlockCommand.java:100-103).
   - `/fill`: all cells with flag 2 in x-fastest, then y, then z order, then `blockUpdated` for each in the same order (FillCommand.java:146-165).
   - `/clone` per CloneCommand.
6. **Dispense and comparator output inside the tick** (~80 lines): give `Rs` a dispense callback like `container_signal` and call it from `tick_block` (DispenserBlock.tick/dispenseFrom). Any container write calls `output_update` at once with a FullNeighborUpdate variant carrying the captured comparator state (Level.java:898-914). Remove the post-request `effects`/`refresh_signals` ordering for these.
7. **Random ticks** (~150 lines plus each block's `randomTick`): per tick, shuffle the ticking chunks near players with the level RNG. Per chunk, run thunder, then `randomTickSpeed` precipitation tries, then per non-empty randomly-ticking section `randomTickSpeed` positions from `randValue = randValue*3+1013904223; m = randValue>>2; (m&15, m>>16&15, m>>8&15)`. Call block `randomTick`, then fluid `randomTick` (ServerChunkCache.java:321-375, ServerLevel.java:467-530, Level.java:975-979).
8. **Gravity blocks through the scheduler** (~100 lines): FallingBlock `onPlace`/`updateShape` schedule delay 2; `tick` spawns an entity ticked in the entity phase. This replaces `lifting`/`falling` (sim.rs:603-621, 696-707) for serve.
9. **Single block-entity ticker list with rebind** (~60 lines for the framework; the hopper logic itself is a separate subsystem): one Vec of (pos, kind) in insertion order, with pending tickers added during the phase. `add_mover` over an existing mover at the same pos reuses that slot (LevelChunk.java:641-667, Level.java:434-461). Move furnaces into it and add HopperBlockEntity.pushItemsTick.
10. Low priority:
    - LevelTicks overdue merge by (priority, subTick) across chunk containers (LevelTicks.java:105-183, ~80 lines).
    - Drop MAX_EVENTS (1 line).
    - Send time sync before the level tick with the pre-tick gameTime (2 lines).
    - Pass the source block and pos to `neighbor_changed` (~20 lines).
    - Weather cycle, sleep skip and world border (~80 lines).

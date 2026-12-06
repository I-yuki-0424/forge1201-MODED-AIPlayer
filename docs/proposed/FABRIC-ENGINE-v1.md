# FABRIC-ENGINE-v1: the Rust server as a Fabric 1.21.1 server (owner 2026-12-03)

The owner (2026-12-03): make the Rust server literally compatible with a Fabric server. It must accept Fabric clients, run Fabric mods, wrap a jar,
run as fast as possible in full test mode, and run at 20 ticks/s or a faster rate (vanilla `/tick` or Carpet) for people. Every element, bugs and
processing order included, must match, because the owner's test contraptions depend on them. Restriction from the same day: mods are needed only in
normal mode (20 ticks/s or more). Full test mode is the Rust engine alone, plus original mods small enough to port to Rust.

## 1. Two modes, two engines

| Mode | Engine | Mods | Clock | Who |
| :-- | :-- | :-- | :-- | :-- |
| normal | the wrapped jar (Fabric 1.21.1 + the profile's mods), started by `aipserver run` | every Fabric mod of the profile, and any jar the owner adds | 20 ticks/s; `--tps N` (N >= 20) at start, `/tick rate` or Carpet afterwards | people, Fabric clients, the owner's contraptions |
| test | `forgeaip-sim serve` (tools/sim, Rust), driven in lockstep by `aipbot sim serve` | none (ported originals only: simple-autopickup, Syncmatica's server side) | as fast as the CPU allows (`--speed max`) or k x wall | the bots' CI |

There is no single engine for both modes. A Rust reimplementation cannot load Java mods, which are bytecode patched in by Mixin. The JVM, in turn, is
the speed limit that test mode removes. So in normal mode the game is Mojang's own code, unmodified apart from the start-up tick rate. In test mode the
Rust engine carries the parity burden, and the parity audit (section 4) measures it against the decompiled 1.21.1 server, function by function.

## 2. Normal mode: `aipserver run` (rust/aipserver)

```bash
tools/aipserver-mod/build.sh                                   # the start-up tick rate mod (JDK 21 container), prints its jar
RCON_PASSWORD=... aipserver run --jar fabric-server-mc.1.21.1-loader.0.20.1-launcher.1.1.2.jar --dir /mnt/data/.../srv \
    --mods /mnt/data/forgeaip-play/tw/w121/mods [--mod extra.jar]... [--tps 40 --control-mod build/libs/aipserver-1.0.0.jar] \
    [--world-from /mnt/data/forgeaip-play/sim/worlds/<seed>] [--prop key=value]... [--heap 3G] [--java /path/to/java] [--dry-run]
```

- It wraps any server jar: the Fabric launcher (which fetches its libraries on the first start), a vanilla jar, or another loader's.
- It writes `eula.txt` and `server.properties`: the test worlds' settings (docker/tw/compose.yaml) as defaults for missing keys, `--prop` over everything,
  and every other key kept. It binds 127.0.0.1 by default and refuses RCON without a password. The password comes from `RCON_PASSWORD` in the
  environment, never from argv.
- It links the mods into `mods/` as symlinks and replaces only its own links. A regular file there belongs to the owner and stays.
- It copies a pristine world in when the directory has none.
- It then `exec`s java, so SIGTERM reaches the JVM, whose shutdown hook saves the world.
- `--tps N` refuses N < 20, following the owner's restriction. The aipserver mod (tools/aipserver-mod, 40 lines, Fabric API lifecycle event) runs
  vanilla's `tickRateManager().setTickRate(N)` once the server has started, and changes nothing else.

### Bot debugging on the wrapped server (2026-12-03)

`scripts/fabric/up.sh N [--new] [--flat] [--seed S] [--tps T] [--mod JAR]...` puts the wrapped Fabric 1.21.1 server (the profile's mods) into test-world slot N. It takes the
slot's container name, network alias `mc`, RCON and tailnet port, so `scripts/t26/run.sh N <test>.js` (Rust or JS bots), `scripts/t26/rcon.sh N` and the owner's Fabric client
(100.77.246.23:portBase+N) work as on a test world. The container is the profile's itzg image for its Java 21, rcon-cli and mc-health, with the launcher as entrypoint.
`scripts/fabric/down.sh N [--purge]` stops it, and the JVM saves the world. `scripts/fabric/build.sh` builds the launcher. Checked 2026-12-03 on slot 7 (flat, 20 ticks/s): a Rust bot's
login_probe PASSED (protocol 767). The ServerReplay recording and the scarpet `/dev` command of scripts/t26/up.sh are not set up here.

## 3. Test mode: the Rust engine against vanilla 1.21.1 (static audit 2026-12-03)

The reference is the decompiled 1.21.1 server. Loom built it with Mojang names (`tools/aipserver-mod`, `genSourcesWithVineflower`) into
`/mnt/data/forgeaip-play/vanilla/1.21.1/src`, which is kept out of git. Five audits compare tools/sim with it function by function, citing file:line on
both sides: [tick pipeline](fabric-engine/audit-1-tick.md), [redstone and pistons](fabric-engine/audit-2-redstone.md),
[fluids, items, hoppers](fabric-engine/audit-3-fluids-items.md), [player logic](fabric-engine/audit-4-player.md),
[inventory of missing mechanics](fabric-engine/audit-5-missing.md). The line numbers are those of 2026-12-03 (main a9ef670f).

Block-state facts the data files lack are read from the running game, not guessed from names. `-Daipserver.dump=FILE` on a wrapped server (Fabric API
and aipserver only) writes `tools/sim/data/blockfacts-1.21.1.json`: conductor, push reaction, sturdy faces (full, centre, rigid), signal source,
analog output, random ticking, replaceable, burn and ignite odds, lava ignition, light, skylight, motion blocking and block entity, and (unit 7a)
useShapeForLightOcclusion, canOcclude and the six face occlusion shapes as 16 x 16 coverage masks, for all 26,684 states.

Size of the gap (audit 5): 125 mechanics, of which 8 exact, 28 approximate and 89 missing. Porting them is about 57,000 Rust lines, about 27,000 of
which matter heavily to contraptions. Mobs alone are about 29,000 lines.

## 4. Parity: tick pipeline (unit 1)

The first unit (2026-12-03) is the foundation the later ones build on: the order of one tick and the update machinery. Code: `tools/sim/src/level.rs`
(one tick, LevelTicks), `redstone.rs` (Level.setBlock, the neighbour updater, block events, the block-entity ticker list), `fluid.rs`, `serve/mod.rs`
(`Server::tick`), `serve/world.rs` (the commands). Each function names the vanilla class:method it follows; the unit tests check the behaviours below.

Now as vanilla:

- **One tick in ServerLevel.tick's order**: handlingTick on; tickTime (game time and day time + 1); block ticks, then fluid ticks, as two LevelTicks,
  each collected first and run after, at most 65,536 per tick, sharing one subTickOrder counter. Collection merges the per-chunk queues by the
  (priority, subTickOrder) of their heads, as drainContainers does, so an overdue tick of one chunk waits behind an EXTREMELY_HIGH tick of another.
  Next come the random-tick slot (empty), then the block events (a linked set drained until empty). handlingTick stays true through the block events,
  so a piston retract decided there sends event 2. Then entities: falling blocks and item entities. Then one block-entity ticker list: pending
  tickers first, insertion order, a ticker added during the phase waits a tick, and a ticker rebound at the same cell keeps its place
  (RebindableTickingBlockEntityWrapper). Players come last. The time packet goes out before the level ticks, carrying the previous tick's times.
- **Level.setBlock**: LevelChunk.setBlockState aborts when onRemove replaced the block (no onPlace, no updates, false). The neighbour, output-signal
  and shape updates run only if the cell still holds exactly the new state. A block entity is removed when its block changes, and its ticker is
  bound or rebound after onPlace. destroyBlock and removeBlock leave the cell's fluid (a waterlogged block leaves water). The comparators beside a
  container get FullNeighborUpdates carrying the state captured when they were queued.
- **Fluids**: the fluid ticks are scheduled from inside the neighbour updater: LiquidBlock.onPlace, neighborChanged and updateShape (the last only
  with a source on either side), and the waterlogged blocks' updateShape. They use the level's game time, so a change made during tick T is due at
  T + delay, not one tick early. Every fluid write is a Level.setBlock with vanilla's flags (tick: 2 plus updateNeighborsAt; spread: 3; buckets: 11).
- **Facts from the game**: redstone conductors, push reactions, support faces (FULL, CENTER, RIGID: wire, torches and diodes on soul sand, mud and
  hoppers; nothing on leaves), signal sources, analog outputs, block entities, blocksMotion and replaceability come from
  `data/blockfacts-1.21.1.json`. isPushable keeps its own exceptions in code. Item stack sizes come from the item tables.
- **Pistons**: the head passes its neighbour updates on to the base. A mover's block loses `waterlogged` when it lands. LOCKED is recomputed for
  every direction off the facing's axis.
- **Dispensers and droppers** fire inside their block tick. The item they throw is ticked in the same tick's entity phase. A failed bucket is
  thrown like any other item. A container tells its comparators at once (setChanged), the target before the dropper. Furnaces tick at their place
  in the block-entity list.
- **Commands**: /setblock, /fill and /clone write the state given. There is no getStateForPlacement and no setPlacedBy. The state goes through
  updateFromNeighbourShapes (setblock and fill only) and is set with flags 2. blockUpdated follows after all cells. Fill runs x fastest, then y,
  then z. Clone keeps CloneCommands' three lists, barrier passes and reverse orders; it supports `masked`, `filtered`, `move` and `force`, and copies
  the waiting block ticks (copyAreaFrom). setblock and fill support `destroy`.

Still open after this unit (each a later unit or a known approximation):

- Random ticks (the slot is empty; unit 3, section 6), hoppers (their tickers hold a place in the list but do nothing), fire (unit 3), mobs, weather, sleep, raids, the world
  border, spawning and ticket-based chunk ticking: every loaded cell ticks.
- Falling blocks are still the simulator's dug-column timestamps, ticked in the entity phase, not FallingBlock's scheduled tick plus an entity
  (unit 3, section 6, replaces them in the test server).
- The block entities of a loaded world join the ticker list when the server first touches them, not at chunk load in the chunk's order.
- A neighbour update carries no source block or position (no modelled block reads them yet).
- LevelChunk's early return for an air variant set into an all-air section is not modelled.
- The waterlogged blocks, kelp, seagrass and bubble columns schedule water on every shape update. A few vanilla blocks do that only while
  they survive.
- Clone sorts a cell into the "full" list by a full collision cube or a full outline that blocks all light; the tables carry no occlusion shapes.
- Analog outputs other than containers (composter, cauldron, cake, frames ...) read 0.
- A dropper still inserts by the old rule (audit 3 C8). Vanilla takes the first slot that is empty or mergeable, treats a double chest as one,
  and respects worldly faces. This comes with the hopper port.
- Item merging ignores components (audit 3 B2).

## 5. Parity: hoppers and item flow (unit 2)

The second unit (2026-12-03) moves items the way vanilla does: hoppers, droppers into containers, spilled containers, and items carried by
water and lava. Code: `tools/sim/src/serve/hopper.rs` (new), `fluid.rs` (item entities, fluid push), `level.rs` (the entity phase item by
item), `serve/entities.rs`, `redstone.rs` (blocked chests). The two "still open" lines above about droppers and item components are done.

Now as vanilla:

- **HopperBlockEntity**: state cooldownTime (a new hopper starts at -1) and tickedGameTime; pushItemsTick at the hopper's place in the
  ticker list; tryMoveItems ejects first, then sucks (`|=`, both run), only off cooldown and while `enabled`; a move sets cooldown 8 and
  calls setChanged. ejectItems: isFullContainer through the opposite face, then one item of the first slot that goes, put back when it does
  not. suckInItems: the container above through its DOWN face slots, else the item entities in SUCK_AABB (0, 11/16, 0 to 1, 2, 1) unless the
  block above is a full collision cube (beehives and bee nests excepted). addItem(entity) takes the whole stack and discards the entity, or
  leaves the rest without counting as a move. tryMoveInItem: an empty slot takes the stack, a matching one (item and components) what fits;
  an empty hopper target not on a custom cooldown gets 8, or 7 when the source is a hopper that ticked no later in the same game tick.
  A chain moves one item per 8 game ticks.
- **Containers as getContainerAt finds them**: a double chest is one CompoundContainer, right half first, never blocked for hoppers;
  furnaces, blast furnaces and smokers are WorldlyContainers (up: input; sides: fuel or a bucket; down: result, then fuel; only buckets come
  out of the fuel slot); shulker boxes take no shulker boxes. A furnace's new input resets its cooking.
- **HopperBlock.entityInside**: the entity phase ticks items one at a time. When an item's move (Entity.move, before checkInsideBlocks
  returns) ends in hopper cells, the server runs entityInside for each while the item lives, then the item's tick goes on (merging,
  age, the second push). The enabled state comes from HopperBlock.checkPoweredState (unit 1).
- **ItemEntity.tick**: Entity.baseTick first (water push 0.014, then lava push 0.0023333, or 0.007 ultraWarm; water puts a fire out; fire
  hurts 1 every 20 ticks outside lava; lava sets 15 s of fire and hurts 4, not on the first tick; health is an int; the void discards),
  then the pickup delay, the motion (water above 0.1F: x 0.99F and +5e-4F up; lava 0.95F; else gravity 0.04), noPhysics with
  moveTowardsClosestSpace, the move (skipped on the ground while still, but every 4th tick; position only when the move is over 1e-7;
  Mth.equal for sideways collisions), friction at getOnPos(0.999999F) times 0.98F, the bounce, the merge (before age + 1), the second fluid
  push, the despawn.
- **FlowingFluid.getFlow** and **Entity.updateFluidHeightAndDoFluidPushing**: float heights, the neighbour-below rule, falling water beside
  a solid face (isSolidFace asks the far face, as vanilla does; ice never), the running-maximum scale under 0.4, the mean, normalised, the
  0.0045 kick for a still item.
- **Merging** compares components as well as the item (a key of the stack's components), up to min(max, 64).
- **Containers.dropContents** (a container broken by redstone, a piston or `setblock destroy`): after the block's own drop, each stack at
  one random point of the cell in pieces of nextInt(21) + 10 with triangle motions and no pickup delay.
- **Droppers** insert by HopperBlockEntity.addItem (the lowest slot that is empty or takes the item, the double chest as one, face slots
  and rules, the hopper cooldown of the target).
- **Comparators**: a double chest is read right half first. A chest with a redstone conductor above either half reads 0
  (ChestBlock.getContainer(..., false)). The maximum counted per stack is min(99, its own).

Still open after this unit:

- Container entities (hopper and chest minecarts, chest boats), composters (WorldlyContainerHolder), brewing stands and crafters (no Items
  yet), cats on chests.
- getItemsAtAndAbove and the merge take items in spawn order, not entity-section order. The client id phase of the 4-tick resting move
  comes from the simulator's ids.
- Items: the supporting block's x / z for friction, block speed factors (soul sand, honey), stuck multipliers (cobweb, berries, powder
  snow), slime and bed bounces, cactus and fire blocks, bubble columns, pistons pushing items, per-tick tracking packets for items in fluid
  (hasImpulse).
- A comparator re-reads only when something tells it (as in vanilla), but `item replace` and clicks notify only when the reading changes.
- Block entities of a loaded world: Items and loot tables are not read from region files (audit 3 C2).

## 6. Parity: random ticks, fire, falling blocks (unit 3)

The third unit (2026-12-03) adds the level's randomness and the blocks that live on it. Code: `tools/sim/src/jrand.rs` (Java's random),
`ticking.rs` (the random-tick phase, Level.random, light, the hooks), `fire.rs`, `gravity.rs`, `plants.rs`, `serve/falling.rs` (the level's inputs and
the falling blocks' packets). It runs in the test server (`Rt.on`; `SIM_BLOCKS=0` turns it off); the RL `run` mode keeps its own rules. Every
function names the vanilla class:method it follows.

Now as vanilla:

- **Random numbers**: LegacyRandomSource and its BitRandomSource defaults (the 48-bit LCG, nextInt(bound) with its rejection loop and the
  power-of-two shortcut, nextLong, nextBoolean, nextFloat, nextDouble with the float multiplier, which is 2^-53), MarsagliaPolarGaussian,
  nextInt(origin, bound), nextIntBetweenInclusive, triangle, Mth.nextInt, Mth's sine table, Util.shuffle. One Level.random serves the chunk
  shuffle, random ticks, fire, scheduled-tick delays, grown states, item motions of broken falling blocks and lava's spread wait, each draw in
  vanilla's place and order. A real server's stream cannot be matched (its seed comes from the clock); distributions and correlations can.
- **ServerChunkCache.tickChunks / ServerLevel.tickChunk**: the loaded chunks shuffled with Level.random; for each chunk a player is close to
  (chunk distance <= 8 and under 128 blocks from the chunk centre, non-spectators): no thunder draw without rain, randomTickSpeed
  precipitation tries (nextInt(48), a getBlockRandomPos), then per randomly ticking section randomTickSpeed positions from Level.randValue
  (`randValue * 3 + 1013904223`), the block's randomTick, then the fluid's (lava ticks twice, as in vanilla: LiquidBlock.randomTick and the
  fluid's own). A section ticks when its count of randomly ticking states (the game's table) or lava is not zero; the counts are indexed from
  the tile's palettes and kept by every write. The game rules randomTickSpeed, doFireTick and doEntityDrops, the difficulty and the day time
  come from the server each tick.
- **Fire**: FireBlock.tick (reschedule 30-39 first, removal when it cannot survive with the tick going on, ageing, infiniburn netherrack and
  magma, burn-out, checkBurnOut on six sides with 300 / 250, the spread box with the odds formula and the difficulty), getStateForPlacement
  with its faces, BaseFireBlock.getState (soul fire on soul sand and soul soil) and onPlace, SoulFireBlock, LavaFluid.randomTick (lighting
  air next to lava-ignitable blocks). Flint and steel uses getState and canBePlacedAt. Odds come from the game's table.
- **Falling blocks**: FallingBlock.onPlace and updateShape schedule the tick (2; dragon egg 5), so sand moved by a piston, revealed or placed
  over air falls; the tick spawns a FallingBlockEntity, ticked in the entity phase (gravity 0.04, the move with collision, drag 0.98, landing
  with the replaceable and free-below checks, waterlogging, breaking into its item with Level.random's motion, the 100 / 600 tick limits),
  concrete powder hardening (touchesLiquid with its own-cell quirk, onLand, water met on the way), suspicious blocks without drops, the
  anvil's damage chance, farmland trampled by a landing block. The clients get spawn_entity with the falling_block type and the state
  (ServerEntity, interval 20), and entity_destroy when it lands. The dug-column timestamps stay only for the RL rules.
- **Growth**: CropBlock (getGrowthSpeed, light 9 to grow, light 8 to survive), beetroots and torchflower crops, StemBlock and AttachedStemBlock,
  nether wart, sweet berries, cocoa, sugar cane, cactus (the solid-or-lava neighbour break through a 1-tick scheduled destroy with drops),
  bamboo and bamboo saplings, kelp, twisting, weeping and cave vines (head and body conversion, random head ages, berries), sapling stages,
  leaves (distance through the scheduled tick, decay with drops), ice melting by block light, farmland moisture and drying, grass and mycelium
  dying and spreading, the snowy flag, the corals' death check without water (blocks, plants, fans, wall fans).

Still open after this unit:

- Tree growth (TreeGrower.growTree places features: a sapling stops at stage 1), mangrove propagules, azaleas, pitcher crops, chorus, vine and
  lichen spread, mushrooms, nylium, amethyst, copper, dripstone, sculk, bone meal.
- (Done in unit 7a, section 8: the light engine.)
- No weather or biomes: no rain draws, no freezing or snow, no lightning, no INCREASED_FIRE_BURNOUT. Natural spawning's draws between chunks are
  missing (no spawning). The chunk list before the shuffle is the tile's order, not ChunkMap's hash order.
- TNT caught by fire is only removed (no primed TNT, no explosions: `fire::tnt_caught_fire` is the hook). Done in unit 7b (section 9);
  natural spawning's draws between the chunks too.
- Falling anvils and dripstone hurt nobody; scaffolding and pointed dripstone keep their old rules; cobwebs do not slow a falling block;
  falling blocks tick before item entities (vanilla: one list in spawn order).
- Leaf, crop and other drops are the table's first drop (no loot tables); fire's flag-4 age changes reach the clients.
- The JS front end (frozen) shows a falling block as an item entity; the Rust front end sends the falling_block type.

## 7. Parity: redstone components (unit 6)

The sixth unit (2026-12-03) adds the redstone components redstone.rs lacked (audit 2, section B and fixes 8-11). Code:
`tools/sim/src/components.rs` (new, a child module of `redstone.rs`), `redstone.rs` (the hooks, the source block of a neighbour update),
`serve/` (players on plates and string, chest openers, clicks, the day time), `fluid.rs` (items on plates and string),
`data/instruments-1.21.1.txt` (NoteBlockInstrument per block, made by `tools/sim/gen_instruments.py` from the decompiled Blocks.java). Each
function names the vanilla class:method it follows; ten unit tests and one server test check timings, priorities and signal strengths.

Now as vanilla:

- **Neighbour updates name their source block** (Level.updateNeighborsAt(pos, block), neighborChanged(pos, block, fromPos)): blockUpdated after
  a setBlock names the old block, every other caller its own block, a piston's moved and destroyed blocks their own, the piston head its base.
- **DoorBlock**: either half's cell powered opens and powers the half (flags 2), the other half follows by its shape update; an update named
  with the door's own type is ignored; a click (not iron) cycles OPEN with flags 10; placement reads the signal at both cells, the upper half
  is setPlacedBy's copy of the lower; the lower half drops without a sturdy top below and takes the upper with it.
- **TrapDoorBlock, FenceGateBlock**: OPEN follows POWERED on each change (flags 2), a click toggles OPEN (trapdoor flags 2, gate flags 10, the
  gate turning to the player's facing), waterlogged trapdoors schedule water, gates recompute in_wall.
- **Rails**: RailState (placement, slopes, corners for plain rails, removeSoftConnections, connectTo), BaseRailBlock survival (rigid floor, a
  slope's rigid block) and onRemove updates, RailBlock's re-shape on an update from a signal source with three possible links,
  PoweredRailBlock's propagation (8 rails beyond the powered one, slopes, powered and activator rails each their own line).
- **Pressure plates** (BasePressurePlateBlock, PressurePlateBlock EVERYTHING / MOBS, WeightedPressurePlateBlock 15 / 150): pressed from
  entityInside, TOUCH_AABB, flags 2, re-checked 20 (weighted 10) ticks later; getSignal and direct signal UP.
- **Tripwire and hooks** (TripWireBlock.checkPressed / updateSource, TripWireHookBlock.calculateState): attach across up to 41 strings, fire
  for any entity in the string's shape, re-check 10 ticks later; a string broken without shears fires the hooks, which detach on their tick.
- **Entities**: the players (alive, not spectators, boxes by pose) and the item entities. A player's move packet runs checkInsideBlocks on
  the moved box (Entity.move); an item's move puts plate and string cells into the same ordered list as hoppers.
- **Target** (power, its tick, flags 18 on place), **lightning rod** (power for 8 ticks), **lectern** (2-tick pulse), **copper bulbs**
  (LIT toggles on each rising edge, no tick in 1.21.1; analog 15 while lit), **bells** (POWERED, the ring's block event), **crafters**
  (TRIGGERED / CRAFTING, the tick 4 hands the server `Effect::Craft`), **note blocks** (instrument from the head above or the block below,
  playNote's block event only with air or a head above, a click cycles the note), **daylight detectors** (the ticker every 20 game ticks,
  skyDarken from updateSkyBrightness before tickTime, the sun angle with Mth's sine table, a click inverts at once).
- **Trapped chests and ContainerOpenersCounter**: chests, trapped chests and barrels count their openers (the first open schedules the
  recheck in 5, signalOpenCount sends block event 1; a barrel's OPEN follows with flags 3); a trapped chest's signal is its count, with
  updates at itself and below.
- **Comparator readings of state-based blocks**: composter, water / powder snow / lava cauldrons, cake and candle cakes, end portal frame,
  respawn anchor, beehive and bee nest, copper bulbs. Wire connects to every signal source of the facts table (shouldConnectTo, verified
  for the target block).
- **Clicks** on doors, trapdoors, gates, note blocks and daylight detectors go through redstone.rs with vanilla's flags (before: a plain
  flags 3 setBlock).

Approximated:

- The daylight detector's sky light is the straight column above it (15, minus max(1, lightBlock) per block that stops the sky); the light
  engine's sideways spread is not modelled. Weather is not modelled, so skyDarken is clear weather's.
- recheckOpeners counts every player with the menu open; vanilla counts those within reach + 4 of the block (the menu closes beyond reach +
  4, so the two differ only in that margin).

Still open (hooks are marked in components.rs):

- Entities serve does not have: detector rails (no minecarts, so never pressed; analog 0), target hits and bell rings by projectiles
  (`target_hit` exists for the projectile unit), lightning (`lightning_strike`), lectern books and pages (`lectern_page`), jukebox records
  (signal and analog 0), chiseled bookshelf slots, item frames under comparators, arrows holding wooden buttons and plates.
- Crafting by crafters (no crafter Items or menu in serve yet: `Effect::Craft` does nothing, which is exact for an empty crafter).
- Sculk sensors and calibrated sculk sensors: the vibration system (game event dispatch, listeners, frequencies) is not modelled.
- TNT priming and explosions (done in unit 7b, section 9), shears disarming string (playerWillDestroy), bell attachment updates, the wire's
  dot / cross toggle by click (audit 2 D13), daylight detectors of a loaded world join the ticker list only when placed.

## 8. Parity: light (unit 7a)

The light unit (2026-12-03) replaces the on-demand light search of unit 3 with vanilla's light engine. Code: `tools/sim/src/light.rs` (new),
`ticking.rs` (`sky_light`, `block_light`, `raw_brightness`, `local_brightness` keep their signatures and read the engine), `level.rs` (the run
between ticks), `serve/mod.rs` (`load_regions_lit`: the region files' light), `data.rs` and the aipserver mod's `Dump.java` (occlusion shapes).
It runs with `Rt.on` (the test server); the RL `run` mode never reads light.

Now as vanilla:

- **LightEngine**: the two FIFO queues of (position, QueueEntry) with vanilla's bit layout (level, six direction bits, from-empty-shape,
  increase-from-emission), checkNode, propagateDecreases before propagateIncreases, opacity max(1, getLightBlock), and shapeOccludes through
  Shapes.faceShapeOccludes of the two face occlusion shapes. The shapes come from the game (getFaceOcclusionShape of every state with
  canOcclude and useShapeForLightOcclusion: slabs, stairs, snow layers, farmland, dirt paths, daylight detectors, lecterns, pistons ...), as
  16 x 16 masks per face; all of them lie on the 1/16 grid (the dump fails otherwise).
- **BlockLightEngine** (getEmission with lightOnInSection, propagateLightSources over findBlockLightSources) and **SkyLightEngine** (sources
  from ChunkSkyLightSources, updateSourcesInColumn with removeSourcesBelow and addSourcesAbove, countEmptySectionsBelowIfAtBorder and
  propagateFromEmptySections, setLightEnabled filling empty layers above the highest source, propagateLightSources per chunk with the four
  neighbour chunks' sources).
- **Storage**: LayerLightSectionStorage's section states (has-data bit, 26-neighbour count), layers created with initializeSection and
  dropped in markNewInconsistencies, queued section data and retained columns; SkyLightSectionStorage's topSections and currentLowestY,
  createDataLayer repeating the bottom row of the layer above, and getLightValue reading through sections without a layer (15 above the
  top). DataLayer is the nibble array with its default value.
- **ChunkSkyLightSources**: fillFrom, update on every set (updateEdge, findLowestSourceBelow) and isEdgeOccluded (light block or closed faces).
- **LevelChunk.setBlockState**: the section's emptiness (nonEmptyBlockCount) flips updateSectionStatus; hasDifferentLightProperties
  updates the sky sources at once and queues checkBlock. The queue runs as ThreadedLevelLightEngine.runUpdate does (tasks in order, then
  block then sky runLightUpdates) between ticks, at the start of the next level tick: reads during a tick see the last run's light, as the
  server's visible section map does.
- **Initial light**: chunks saved with isLightOn take their SkyLight / BlockLight arrays (queueSectionData, initializeLight, setLightEnabled);
  the rest are lit as ChunkStatus LIGHT does (propagateLightSources). Region files written by a ScalableLux / Starlight server (the test
  worlds) save isLightOn false, so vanilla, and the Rust server, relight them. Cells edited before the first read are checked against the
  file's light.
- **getLightBlockInto** (grass, mycelium) uses the same face shapes; the daylight detector (unit 6) reads the engine's sky light.
- Measured: a fresh relight of 7 x 7 chunks of the CI world 1082013240725284109 equals ScalableLux's saved light in every one of the 884,736
  cells of the middle 3 x 3 chunks (`light::tests::region_light_equals_a_recompute`, SIM_LIGHT_WORLD); it takes 24 ms (release), so a
  33 x 33 chunk test world lights in about 0.5 s. A busy build (400 block changes a tick: walls, glass, slabs, torches over 3 x 3 chunks)
  costs 3.8 ms of light work per tick (release), about 9 us per change.

Still open after this unit:

- blockNodesToCheck runs in insertion order (vanilla: LongOpenHashSet order); results do not depend on it.
- No client light packets (the front ends send empty light masks, as before); no sectionsAffectedByLightUpdates.
- Chunks are never unloaded; light at the tile's edge treats the chunks beyond as missing (bedrock to the engine, no sky sources), as a
  server does for chunks not loaded.
- The chunks of a loaded world are lit together in one batch, not in ChunkMap's generation order.

## 9. Parity: entities, spawning, mobs (unit 7b)

The unit (2026-12-03) adds the mob foundation and the first families to the test server. Code: `tools/sim/src/serve/mob/` (mod.rs: Entity,
LivingEntity, Mob, damage and the player's attack; path.rs: the pathfinder; goals.rs: GoalSelector, the goals, the controls, the navigation;
spawn.rs: NaturalSpawner; boom.rs: Explosion and PrimedTnt; arrow.rs; loot.rs; track.rs: the client packets; blocks.rs: the per-state
facts), `anvil.rs` (biomes from the region files), `level.rs` (steps `SpawnState`, `Spawn(cx, cz)`, `Mobs`), `ticking.rs` (the chunk loop
as a queue so spawning runs per chunk before its random ticks), and the Rust front end (`mob_spawn`, `mob_meta`, `damage_event`,
`animation`, `explosion`; `use_entity` attacks). The game's own tables come from the server jar and minecraft-data
(`tools/sim/gen_mobs.py` -> `data/mobs-1.21.1.json`: every overworld biome's spawners and spawn costs, the entity loot tables of the
modelled mobs verbatim, the blocks' explosion resistance). `SIM_MOBS=0` turns the mob world off. Every function names the vanilla
class:method it follows.

Now as vanilla:

- **Entity**: move with the block collision shapes and step-up (collectCandidateStepUpHeights, collideWithShapes, the axis order, Mth.equal
  for sideways collisions), the supporting block (findSupportingBlock with its tie rule), getOnPos, fall distance, fallOn (hay, beds, slime,
  farmland trampling), updateEntityAfterFallOn (slime and bed bounces), stepOn (magma, slime), checkInsideBlocks (cobweb, berry bush, powder
  snow, cactus, fire), the speed factor, the fire clock, lava, the void, the water and lava push (`fluid::entity_push`, the same getFlow as the
  items), the eyes in water, the splash's random draws, push(Entity).
- **LivingEntity**: baseTick (in wall, air and drowning, hurtTime, invulnerableTime, tickDeath with status 60 after 20 ticks, the
  hurt-by memory of 100 ticks), tick's body rotation (BodyRotationControl), aiStep (the 0.003 cut, jumping with noJumpDelay 10, the fluid
  jump threshold, travel in water, lava and on the ground with friction x 0.91 and 0.21600002 / f^3, climbing, pushEntities with cramming),
  hurt (the 10-tick cooldown with the difference rule, armour by CombatRules.getDamageAfterAbsorb, knockback 0.4 from the source position or
  the projectile's motion, the hurt and death sounds' random draws, lastHurtByPlayer for 100 ticks), die (the loot table, the equipment drops
  with their chances and wear roll), causeFallDamage. Every entity has its own LegacyRandomSource; the level's draws use Level.random.
- **Mob**: serverAiStep (sensing cleared, the target then goal selector, full selection when (tickCount + id) is even or tickCount <= 1,
  else only the every-tick goals), GoalSelector (insertion order, the four flags, canBeReplacedBy by priority, canUse evaluated only when the
  goal could take its flags), LookControl, MoveControl (MOVE_TO with the jump decision, STRAFE with the walkable check, JUMPING), JumpControl,
  Sensing's per-tick line-of-sight cache (eye to eye, COLLIDER clip, 128 blocks), checkDespawn (128 at once, 1 / 800 beyond 32 after 600 idle
  ticks, Animal never), finalizeSpawn (the follow-range triangle, left-handedness, Zombie's baby, break-door, equipment and attribute rolls,
  AbstractSkeleton's bow, Sheep's colour, AgeableMob's pack babies, Spider's jockey roll), the local difficulty (day time and moon phase),
  populateDefaultEquipmentSlots, isSunBurnTick, doHurtTarget with the attack knockback.
- **Pathfinding**: PathFinder (BinaryHeap, the 1.5 heuristic fudge, maxVisitedNodes = FOLLOW_RANGE x 16 fixed at creation, the best node per
  target), WalkNodeEvaluator (getStart, the four sides then the diagonals, findAcceptedNode with tryJumpOn, water and ground search,
  getPathTypeOfMob over the mob's box, getPathTypeStatic with checkNeighbourBlocks, isPathfindable per block class), Path, PathNavigation +
  GroundPathNavigation (the ground snap of the target, moveTo, followThePath, shouldTargetNextNodeInDirection, stuck detection every 100 ticks,
  the node timeout, trimPath for cauldrons and avoidSun, recomputePath), WallClimberNavigation for spiders.
- **Goals**: FloatGoal, MeleeAttackGoal (the 20-tick canUse cooldown, path recalculation 4..10 ticks with the distance additions, the 20-tick
  attack cooldown), ZombieAttackGoal (raised arms), Spider's attack and target goals (light), NearestAttackableTargetGoal with TargetGoal and
  TargetingConditions (the range fixed at registration, invisibility by crouching, line of sight), HurtByTargetGoal (with Zombie's alertOthers),
  LookAtPlayerGoal, RandomLookAroundGoal, WaterAvoidingRandomStrollGoal with DefaultRandomPos / LandRandomPos / RandomPos and the walk target
  values, PanicGoal (the panic_causes damage types, water search), TemptGoal, FollowParentGoal, EatBlockGoal, LeapAtTargetGoal, SwellGoal,
  RangedBowAttackGoal (seeTime, strafing, the 20-tick draw, BowItem.getPowerForTime), AbstractSkeleton.reassessWeaponGoal, RestrictSunGoal,
  FleeSunGoal, Zombie's turtle-egg goal (its retry draws).
- **Families**: Zombie (attributes, baby speed, sun burning, drowned conversion clock, reinforcements on hard, fire spreading by hits), Skeleton
  (bow, arrows: setBaseDamageFromMob, shoot's triangles and inaccuracy 14 - 4 x difficulty, AbstractArrow's flight, entity and block hits,
  stuck arrows, despawn after 1200), Creeper (swell 30, fall damage swell, Explosion radius 3 / 6 powered, DESTROY_WITH_DECAY under
  mobGriefing), Spider (wall climbing flag, cobweb immunity, leap), Cow, Pig, Sheep (wool colour, grass eating), Chicken (eggs every
  6000..12000 ticks, slow fall, no fall damage).
- **NaturalSpawner**: createState and LocalMobCapCalculator (the mobs that may despawn, per-player counts, 17 x 17 spawnable chunks per player),
  spawnForChunk per ticking chunk before its random ticks in the shuffled order, the categories (CREATURE only every 400 ticks), the caps,
  getRandomPosWithin (WORLD_SURFACE + 1), the three packs of up to four tries walking +-5, the 24-block distance to the player and the world
  spawn, the weighted pick from the biome's list (biomes read from the region files), the pack size, ON_GROUND placement (isValidSpawn, empty
  cells), Monster.isDarkEnoughToSpawn (sky light against nextInt(32), block light 0, the local brightness against UniformInt(0, 7)),
  Animal.checkAnimalSpawnRules (grass, raw brightness over 8), the spawn box, the walk target value and the spawn obstruction, the cluster size.
- **Explosion** (1.21.1's Explosion): the 1,352 rays with Level.random's strength, resistance (+0.3) x 0.3 and 0.22500001 per step, the
  HashSet iteration order of the cells (Vec3i.hashCode buckets), the shuffle, air for every cell with its drops (survives_explosion under
  decay), TNT in the blast primed with fuse 10..29, the entities within 2r hurt by getEntityDamageAmount with getSeenPercent and pushed, the
  explode packet with each player's knockback. **PrimedTnt** (fuse 80, gravity 0.04, drag 0.98, the ground bounce, the blast at 1/16 of its
  height) lit by TntBlock.onPlace / neighborChanged with a signal and by fire (`fire::tnt_caught_fire`).
- **Players**: targets through ServerPlayer.hurt -> Player.hurt (difficulty scaling for mob attacks and explosions) -> the existing
  `take_damage` cooldown, armour with wear, the knockback sent as the player's own entity_velocity, damage_event. Player.attack on mobs
  (attack strength by the held item's speed, crits, sprint knockback, sword sweep, the weapon's wear, exhaustion 0.1).
- **Clients** (ServerEntity): pairing within min(tracking range, view distance) and the chunk view (spawn_entity with the type, the entity
  data that is not at its default, attributes, equipment, head rotation), sendChanges every 3 ticks (velocity first, then the move, look,
  teleport on overflow / 400 ticks / ground change, dirty data, head), hurtMarked velocity, swing animation, damage_event, entity_status 3 and
  60, entity_destroy. Arrows (interval 20) and primed TNT (10) get teleports and velocities.

Approximations (each a later step or a known gap):

- Loot tables draw from Level.random; vanilla's LootContext takes the table's RandomSequence (Xoroshiro, seeded from the world seed and the
  table's name): the same calls, another stream. Block drops in explosions are still the table's first drop.
- The biome of a spawn position is the stored 4 x 4 x 4 cell (BiomeManager's seed-based zoom is not applied); structure spawn lists
  (fortresses, monuments, swamp huts, outposts) and the spawn potential of the soul sand valley-type biomes are missing; the chunks'
  inhabited time is 0. Types the server does not model (bats, slimes, endermen, witches, zombie villagers, squids, fish, axolotls, horses,
  rabbits, wolves ...) are picked as vanilla picks them and then refused, so their own spawn rules' draws are missing.
- Spawning and sun burning read light through `ticking::sky_light` / `block_light` / `raw_brightness`, which since the merge of unit 7a
  are the light engine of section 8.
- Mob equipment enchanting (EnchantmentHelper.enchantItemFromProvider) only rolls; the Halloween pumpkins, chicken jockeys and spider jockeys
  roll but nobody rides; BreakDoorGoal, item pickup by mobs, breeding (BreedGoal never starts: feeding is not modelled), the effects of
  spider jockey effects, experience orbs and riding are missing.
- Entity sections hold mobs and players (players are filed when first seen in a section); vanilla's single entity list in spawn order is
  three lists here: mobs, arrows and TNT in spawn order first, then falling blocks, then item entities. Items and falling blocks do not take
  part in pushing or entity hit tests.
- Knockback's degenerate-direction Math.random uses a private stream; sound random draws are made where vanilla makes them, but sounds are
  not sent. The pathfinder keys nodes by position (vanilla's Node hash collides only 128+ blocks apart).
- isSolidRender is a full collision cube that blocks all light; isSuffocating excludes glass and leaves by name.

Status of the families and systems (2026-12-05; all 81 kinds implemented). Each unit has its own page in `docs/proposed/fabric-engine/unit-<id>.md`
with what matches vanilla, the differences and the tests; "open" there lists what each unit left.

| family / system | unit (page) | state |
|---|---|---|
| Iron golem + villagers | 8a-8f (subsections below) | done; leftovers moved to U4/U9 |
| All 81 kinds registered, `Kind::implemented()` / `Kind::family()`; MobEffect instances, `/effect` | P0 | done |
| Loot exactness (RandomSequences, tables, conditions), BiomeManager zoom, structure spawn lists, entities from region files | 9j | done |
| Riding: passengers, boats, minecarts, jockeys | 9k | done |
| Zombie and skeleton variants, witch, thrown potions, experience orbs | U1 | done |
| Breeding and feeding, horses, donkeys, mules, llamas, camel | U2 | done (horse menu and leads: unit U14) |
| Endermen, endermites, silverfish, cave spiders, slimes, magma cubes, phantoms, bats | U3 | done |
| Illagers, ravager, vex, raids, patrols, ominous bottle, snow golem, MoveThroughVillageGoal | U4 | done (bell from players, villager raid activity open) |
| Blaze, ghast, piglins, hoglin, zoglin, strider | U5 | done |
| Swim navigation, guardians, squids, fish, dolphins | U6 | done |
| Taming, wolf, cat, ocelot, parrot, rabbit, fox, polar bear, mooshroom | U7 | done |
| Amphibious navigation, axolotl, turtle, frog, tadpole, shulker | U8 | done |
| Weather, lightning, enchantments, wandering trader, bells | U9 | done |
| Bees and hives, flying navigation, goat, armadillo, panda, sniffer | U10 | done (allay: U12; hatching: U14) |
| Wither, breeze and wind charges, sculk sensors and vibrations | U11 | done |
| Vibration events, calibrated sensor, sculk shrieker, warden, allay | U12 | done (sculk catalyst: U15) |
| Ender dragon, end crystals, the dragon fight (the End level itself: unit U16) | U13 | done |
| Leads, horse menu, burning players, player UUIDs, thorns / respiration / depth strider / punch, egg hatching, vibration events | U14 | done |
| Sim front encodes every serve packet (boss_bar ...), sculk catalyst, smaller leftovers | U15 | done |
| The Nether and the End as levels, nether / end portals, gateways, dimension change | U16 | done (no world generation: a level without saved regions is air) |

World generation, saving, mechanics, differential test (2026-12-05, owner's instruction; schedule sch_SM7uKiOgRVsZ9VyA):

| part | units (pages in docs/proposed/fabric-engine/) | state |
|---|---|---|
| World generation: noise, biomes, surface, carvers, features, trees, structures, generation in the server | wg-oracle, W1-W7 | exact against the real server: 58 294 272 / 58 294 272 cells, 614 / 614 oracle chunks; W6 server-side gaps open |
| Saving (regions, entities, POI, level.dat, playerdata, data, DIM folders) | SV, M | done, opt-in (SIM_SAVE); villager memories, arrow potions open |
| Frost walker, soul speed, leashed boats, game events | M | done |
| Differential behaviour test against the real server | DT1-DT14, SV2 (dt.md) | 361 scenarios (blocks, entities, player movement with a real ServerPlayer, hanging entities), 359 identical in strict mode (every saved NBT key counted); the 2 others in tools/sim/dt/KNOWN_DIFF.txt |
| The server generates as the library (served chunks exact in three dimensions, chest loot 83/83, structure mobs 102/102, flat worlds with villages) | W8, W9 | done |
| The level follows its players beyond the initial window (load, generate, unload; entities with their chunk; light across borders) | W10, W11 | done (one load radius, no ticket levels) |
| Server-side player physics (drowning, contact damage, exhaustion, the parrot draws) | DT11, DT13 | done |
| Item frames, paintings, armor stands | DT14 | done |

Open across units (2026-12-06): every unit page lists its own leftovers; the ordered list of all remaining work with scope, priority and dependencies is `docs/proposed/REMAINING-WORK-20261206.md`. Frost walker, soul speed, leashed boats, the game events and saving are done (units M, SV, SV2); world generation for levels without saved regions is done (W6-W11).

Tests (`cargo test serve::mob`, 11): a path around a wall, path types and jumps, a zombie reaching and hitting a player (3 per hit, the
20-tick cooldown, the goal restarting after its path ends, the player's 10-tick hurt cooldown), despawn distances, natural spawning at night on
a 9 x 9 chunk stone world (monsters only, only at the surface, under the cap; 289 spawnable chunks), the explosion's crater against a direct
transcription of the ray loop with the same seed, a creeper swelling and exploding at the player, TNT's fuse of 80 and chain priming, the
zombie's packets and death, a skeleton's arrows hitting, animals wandering and laying eggs, the tick cost with 50 zombies: 0.37 ms a tick
in a release build (5 ms in a debug build), pathfinding included.

### 8a. POI manager

The points of interest (2026-12-04) the villager and golem work builds on: `tools/sim/src/poi.rs`, owned by the level as `s.rt.poi`
(ServerLevel.getPoiManager). No game behaviour uses it yet.

As vanilla:

- All 20 PoiTypes with their states (beds: head halves only), ticket counts, valid ranges and the three tags; PoiRecord, PoiSection (with
  its "mismatch" ghost record) and PoiManager: add, remove, the getIn* / find* / take / getRandom (same draws) / release queries, lazy
  where the Java stream is, in the Java's iteration order (including the HashSet bucket order inside a section).
- The village DistanceTracker (SectionTracker, LeveledPriorityQueue) and ServerLevel.isVillage / isCloseToVillage / sectionsToVillage. A
  section is a village centre only while a village POI in it has a ticket taken; a section a village has left reads 6, not 7.
- onBlockStateChange at the end of Level.setBlock, deferred while a task (a packet, a command) runs and immediate during the tick;
  PoiManager.tick after the chunk loop, before the block events.

Differences:

- The sections are built from the blocks when the server opens the level; `poi/*.mca` is neither read nor written, so a loaded world starts
  with every ticket free.
- Deferred changes run right after their own request, not after the tasks vanilla had already queued.
- The order of types within a section is first-seen (vanilla: identity hashes, different each run); HashSet tree bins, chunk unloading and
  ensureLoadedAndValid (the portal forcer) are not modelled.
- release() returns `None` where the Java throws (a position never registered).

Tests (`cargo test poi::`, 8): the types of states, the range filters with take / release, ties in findClosest, the HashSet order, getRandom's
draws for seed 42, sectionsToVillage around bells, records following block changes (queued and immediate), the scan at opening.


### 8b. Brain framework (unit 8b, 2026-12-04)

The framework the brain mobs (villagers first, then piglins, hoglins, axolotls, frogs, goats, allays, wardens, sniffers, camels,
armadillos, breezes) build on. Code: `tools/sim/src/serve/mob/brain/` (mod.rs: Brain; behavior.rs: BehaviorControl, Behavior, OneShot,
GateBehavior, ShufflingList, RunOne, DoNothing; behaviors.rs: the shared behaviours; sensor.rs: Sensor and the generic sensors;
schedule.rs: Activity, Schedule; tests.rs). Hooks in mob/mod.rs: `Mob::brain` (None for the goal mobs, which are unchanged),
`Mob::last_damage_by`, `Ents::sensor_rng`, and the call of `brain::custom_server_ai_step` in Mob.serverAiStep after the navigation and
before the move, look and jump controls (where Villager / Goat ... call getBrain().tick in customServerAiStep).

Now as vanilla:

- **Brain**: memories registered from the type's list and the sensors' `requires`, Optional values with ExpirableValue (Long.MAX_VALUE =
  never), setMemory / setMemoryWithExpiry / eraseMemory / getMemory / checkMemory (VALUE_PRESENT, VALUE_ABSENT, REGISTERED), an empty
  collection erasing the memory, unregistered memories ignored; forgetOutdatedMemories (hasExpired asked before tick, so a ttl of n lives n
  passes); tick = forget, sensors in registration order, startEachNonRunningBehavior (priorities ascending, inside a priority the activities
  in java.util.HashMap order of Activity.hashCode = String.hashCode, only the active ones, each activity's behaviours in insertion order),
  tickEachRunningBehavior over the list taken first; stopAll; core activities, the default activity, setActiveActivityIfPossible (an
  activity never added is never possible), setActiveActivityToFirstValid, the requirements, the memories erased when an activity stops,
  updateActivityFromSchedule (day time mod 24000, at most once in 21 game ticks); addActivity with consecutive priorities and its variants.
- **Behaviours**: Behavior (entry conditions, checkExtraStartConditions, the duration min + Level.random.nextInt(max + 1 - min), timedOut,
  canStillUse); OneShot; DoNothing; GateBehavior (running even when no member started, stopping when none runs, exit-erased memories) with
  ORDERED / SHUFFLED and RUN_ONE / TRY_ALL; ShufflingList.shuffle (-nextFloat^(1/weight), the exponent a float, stable ascending sort);
  RunOne; LookAtTargetSink, MoveToTargetSink (reachedTarget, tryComputePath with CANT_REACH_WALK_TARGET_SINCE and DefaultRandomPos.getPosTowards,
  the 0..39 cooldown after getting stuck, re-pathing when the target moved over 2 blocks), Swim, SetWalkTargetFromLookTarget,
  SetEntityLookTarget, SetEntityLookTargetSometimes (its Ticker), RandomStroll (land), StayCloseToTarget, SetWalkTargetAwayFrom (10 tries of
  LandRandomPos.getPosAway), CopyMemoryWithExpiry, StopAttackingIfTargetInvalid, SetWalkTargetFromAttackTargetIfTargetOutOfReach,
  MeleeAttack, BackUpIfTooClose, StartAttacking, UpdateActivityFromSchedule, InteractWithDoor; the BehaviorBuilder groups as memory
  conditions checked in the group's order before the lambda.
- **Sensors**: the initial offset nextInt(scanRate) from one shared random, doTick when --timeToTick <= 0; NearestLivingEntitySensor (the
  box inflated 16, section order, stable sort by distance), NearestVisibleLivingEntities with the lazily cached Sensor.isEntityTargetable,
  the six target conditions of Sensor, PlayerSensor, HurtBySensor (the 40-tick last damage source), NearestItemSensor (32 x 16 x 32, line of
  sight to the item's eyes), DummySensor, AdultSensor, IsInWaterSensor.
- **Schedules**: Timeline, Keyframe, ScheduleBuilder's keyframes (1 for the activity, 0 for the others), getActivityAt (the last keyframe
  before the first one wraps around), EMPTY, SIMPLE, VILLAGER_BABY, VILLAGER_DEFAULT.

Approximations:

- The randoms vanilla seeds from the clock: Sensor.RANDOM is one level-wide JRandom (`Ents::sensor_rng`, fixed seed), each ShufflingList's
  own random is seeded from the entity seed sequence when its gate is made.
- MemoryModuleType has the identity hash in vanilla (no defined order); memories are walked in registry order, which no outcome depends on.
- Memories hold entities by id: an entity that has left the world is treated as dead (vanilla keeps the object with its last position), so
  an EntityTracker to it has no position and a walk target to it counts as reached.
- PATH holds a copy of the navigation's path; vanilla shares the object. MoveToTargetSink keeps the copy's progress in step and
  InteractWithDoor reads the navigation's own path while it is the same.
- InteractWithDoor: the doors to close in insertion order (vanilla's HashSet<GlobalPos> order follows the dimension key's identity hash);
  a door is opened and closed by its use (redstone::use_block), without the sound and game event; mob_interactable_doors is "a door that is
  not iron or copper".
- NearestBedSensor draws its offset but finds no bed until the POI manager exists; NearestItemSensor's items are not in entity sections
  (the item list's order before the sort); Mob.canFireProjectileWeapon is false for every brain mob so far (no ranged brain family yet).
- No home restriction (GoalUtils.mobRestricted false, no draws); LivingEntity.remove's clearMemories is not called (a removed mob is gone).
- GoToTargetLocation, GoToWantedItem and the family behaviours (VillagerGoalPackages ...) are for the units that need them.

How a later unit adds to it: a behaviour is a struct implementing `behavior::Task` (a Behavior subclass: `extra`, `start`, `tick`, `stop`,
`still`, optionally `timed_out`) wrapped by `Ctl::beh(entry conditions, min, max, task)`, or `behavior::Trigger` (a BehaviorBuilder
OneShot: check `br.cond(&[...])` in the group's order, then the lambda) wrapped by `Ctl::shot`; gates with `Ctl::gate` / `Ctl::run_one`. A
sensor implements `sensor::SensorImpl` (`name`, `requires`, `do_tick`, `scan_rate`). The family's file builds the brain as its Java
makeBrain does (`Brain::new(srv, MEMORY_TYPES, SENSOR_TYPES)`, `set_schedule`, `set_core_activities`, `add_activity*`,
`use_default_activity`), sets `after_tick` (what customServerAiStep does after the tick, e.g. the activity update) and `wants_item`, and
stores it in `Mob::brain`. `Mem` (all 106 MemoryModuleTypes) and `Act` (all 26 activities) are complete; a new value shape goes into `MemVal`.
Tests: `cargo test --release brain` in tools/sim (11 tests: memory expiry and forgetting, the duration draw, RUN_ONE / TRY_ALL, the
ShufflingList order against a hand computation, schedules and activity switching, the tick order, sensor scan rate and offset, the nearest
living entities, HurtBySensor, a brain pig walking to its walk target through MoveToTargetSink).

### 8c. Iron golem (unit 8c, 2026-12-04)

The iron golem (its village goals: unit 8e, below): `Kind::IronGolem` (MISC, `minecraft:iron_golem`) through the mob module, the golem's own code in
`tools/sim/src/serve/mob/golem.rs`, its goals in `goals.rs`, its entity data in `track.rs`. Every function names the vanilla method.

Now as vanilla:

- **IronGolem**: createAttributes (100 health, 0.25 speed, knockback resistance 1, 15 damage, step height 1, follow 16), 1.4 x 2.7 with the
  default eye 2.295, FALL_DAMAGE_IMMUNE, decreaseAirSupply keeps the air, no ambient sound (the nextInt(1000) clock still runs, the
  interval is 120), never despawns (AbstractGolem.removeWhenFarAway; the 1 / 800 idle draw is still made), not counted by the spawner.
  canSpawnSprintParticle's nextInt(5) and spawnSprintParticle's two doubles; aiStep (attackAnimationTick, offerFlowerTick,
  updatePersistentAnger); doHurtTarget (entity event 4, attackAnimationTick 10, 15 / 2 + nextInt(15) as mob_attack, the 0.4 launch scaled by
  the target's knockback resistance, no attack knockback, no setLastHurtMob); getCrackiness (Crackiness.GOLEM 0.75 / 0.5 / 0.25);
  mobInteract (an iron ingot heals 25, the repair pitch's two floats, the ingot used unless creative; PASS at full health); doPush (an Enemy
  that is not a creeper becomes the target 1 in 20); canAttackType (a player-made golem never targets players; no golem targets creepers);
  checkSpawnObstruction; DATA_FLAGS_ID bit 0 (isPlayerCreated) as entity data index 16.
- **NeutralMob**: the persistent anger (UniformInt(400, 780) from the golem's random), updatePersistentAnger with `bl` true, isAngryAt and
  universalAnger, stopBeingAngry, forgetCurrentTargetAndRefreshUniversalAnger, forgiveDeadPlayers (ServerPlayer.tellNeutralMobsThatIDied
  over the player's cell inflated by 32, 10, 32). New game rules: `universalAnger` false, `forgiveDeadPlayers` true.
- **Goals in registerGoals' order**: MeleeAttackGoal(1.0, true), MoveTowardsTargetGoal(0.9, 32) with DefaultRandomPos.getPosTowards and
  RandomPos.generateRandomDirectionWithinRadians (the float, the double, the int only inside the radius), LookAtPlayerGoal(6),
  RandomLookAroundGoal; targets HurtByTargetGoal, NearestAttackableTargetGoal<Player>(10, must see, isAngryAt),
  NearestAttackableTargetGoal<Mob>(5, enemy and not a creeper: getEntitiesOfClass then getNearestEntity),
  ResetUniversalAngerTargetGoal(false). Zombies, skeletons and spiders now target iron golems (their NearestAttackableTargetGoal<IronGolem>).
- **Summoning**: CarvedPumpkinBlock.onPlace (carved pumpkins and jack o'lanterns, a new block only) -> BlockPattern.find with
  BlockPatternBuilder's iron golem pattern (`~^~`, `###`, `~#~`), every cell of betweenClosed in its order and every forwards / up pair
  of Direction.values(), translateAndRotate, the states cached as read; clearPatternBlocks (air with flags 2, level event 2001 with the
  old state, column by column), the golem at getBlock(1, 2, 0) + (0.5, 0.05, 0.5) with yaw 0, no finalizeSpawn, player-made, then
  updatePatternBlocks. The level event reaches the clients as `world_event` within 64 blocks.
- **SpawnUtil.trySpawnMob** (`Server::try_spawn_mob`, public for the villagers): the offsets from Level.random, moveToPossibleSpawnPosition,
  LEGACY_IRON_GOLEM and ON_TOP_OF_COLLIDER, EntityType.create (the yaw draw, finalizeSpawn with the reason, playAmbientSound), checkSpawnRules
  (walk target value >= 0) and checkSpawnObstruction.
- **Players**: ServerboundInteractPacket INTERACT reaches the server as `{"op":"interact","target","hand"}` (rust/aipbot's sim front maps
  `use_entity` mouse 0; mouse 2, INTERACT_AT, stays a PASS), with the entity interaction range 3 (creative 5) + 1.
- Found on the way: Creeper has no ambient sound either; its ambient clock no longer draws the pitch.

Approximated or missing:

- The snow golem's pattern (checked first by trySpawnGolem) is not modelled; the golem joins the level after the pumpkin's block step, so
  updatePatternBlocks' neighbour updates run before addFreshEntity rather than after it; the advancement trigger is left out.
- Leads, name tags and spawn eggs in Mob.interact, the player's swing after a consumed interaction, and the iron ingot's own
  interactLivingEntity are not modelled.
- RenderShape.INVISIBLE for the sprint particle is a name list (air, fluids, barrier, light, structure void, moving piston, end portal and
  gateway); Block.isFaceFull(UP) is one box covering the top face; isAngryAt's UUIDs are entity ids.
- The launch of a player target is added to the hurt's velocity packet (the server does not hold the player's motion).

Tests (`cargo test golem`, 10): attributes and dimensions with the goal lists, the doHurtTarget roll and launch with a seeded random,
crackiness thresholds, iron-ingot repair (survival, full health, creative, out of reach), the BlockPattern in five orientations and the
broken ones, summoning by placing the pumpkin last (and a jack o'lantern), targeting a zombie but not a creeper (and a zombie targeting the
golem), the anger timer range and forgiveness, SpawnUtil LEGACY_IRON_GOLEM and ON_TOP_OF_COLLIDER over a flat floor, and
generateRandomDirectionWithinRadians' draws.

**Village goals (unit 8e)**, in the places registerGoals gives them (villagers summon golems through `try_spawn_mob`, 8d):
MoveBackToVillageGoal(0.6) at 2 (outside a village, nextInt(5), DefaultRandomPos.getPosTowards the centre of the section within 2 that
sectionsToVillage puts nearest); GolemRandomStrollInVillageGoal(0.6) at 4 (nextInt(120); Level.random's two floats choose anywhere, a
villager that wants a golem or an occupied POI of a village section, with LandRandomPos.getPos / getPosTowards); OfferFlowerGoal at 5 (day,
1 in 8000, the nearest villager within 6; offerFlowerTick 400, events 11 and 34, 400 game ticks); DefendVillageTargetGoal at target 1
(players that a villager within 10 / 8 / 10 holds at -100 or less). As in vanilla, DefendVillageTargetGoal never clears potentialTarget: the
golem takes that player again at any distance, and the goal keeps the lower target goals out. Approximated: the remembered player is an
entity id marked `gone` once the goal sees it dead or absent (a death and respawn between two selections goes unseen), and the dead
object is then no target at all (vanilla's golem still holds it for the tick, so MoveTowardsTargetGoal could walk to the corpse).
Tests: moving back, the three stroll branches and their fallbacks, the flower offer and its event packet, defending at -100 but not -99.

### 8d. Villager (unit 8d, 2026-12-04)

`Kind::Villager` (`minecraft:villager`, CREATURE; no overworld biome lists it, so the natural spawner never picks it) as a brain mob: the
villager's own code in `tools/sim/src/serve/mob/villager/` (mod.rs: Villager, AbstractVillager, AgeableMob's age; behaviors.rs:
VillagerGoalPackages and its behaviours; sensors.rs; gossip.rs; tests.rs), hooks in mob/mod.rs, goals.rs, golem.rs (the interaction) and
track.rs (entity data). The region reader does not load entities, so villagers enter a world through `summon minecraft:villager` (and
`spawn::summon`, `Server::villager_offspring`); finalizeSpawn's STRUCTURE case (assignProfessionWhenSpawned) is ported for a later loader.

Now as vanilla:

- **Villager**: createAttributes (speed 0.5, follow range 48), 0.6 x 1.95 with eye 1.62 (a baby x 0.5), never despawns (removeWhenFarAway
  false; the idle draw is still made), canPickUpLoot, canOpenDoors / canFloat for the path, the DANGER_FIRE 16 / DAMAGE_FIRE -1 malus,
  getWalkTargetValue 0; VillagerData (type by biome with BY_BIOME, profession, level 1); finalizeSpawn (type by biome for commands, spawn
  eggs, spawners and dispensers, NONE for breeding, AbstractVillager's AgeableMobGroupData(false): no baby roll); customServerAiStep (Brain.tick
  every tick, assignProfessionWhenSpawned cleared, the raid particle roll `random.nextInt(100)`); tick (the unhappy counter,
  maybeDecayGossip every 24000 ticks); the food inventory (SimpleContainer(8): addItem, canAddItem, countItem, removeItemType backwards),
  wantsToPickUp (WANTED_ITEMS and the profession's requested items, if it fits), Mob.aiStep's pickup within (1, 0, 1)
  (InventoryCarrier.pickUpItem), eatUntilFull / eatAndDigestFood, canBreed, hasExcessFood (24), wantsMoreFood (12), hasFarmSeeds
  (VILLAGER_PLANTABLE_SEEDS); mobInteract without offers (a baby or a main-hand click: setUnhappy, 40 ticks, the VILLAGER_NO pitch draws;
  asleep / trading / dead: PASS); setLastHurtByMob (VILLAGER_HURT gossip, entity event 13 for players); die (tellWitnessesThatIWasMurdered
  to the visible villagers, releaseAllPois, trading stopped); onReputationEventFrom (cured 20 + 25, trade 2, hurt 25, killed 25);
  gossip (both off their 1200-tick cooldown, transferFrom with the villager's random, then spawnGolemIfNeeded(.., 5));
  spawnGolemIfNeeded / wantsToSpawnGolem / golemSpawnConditionsMet (the villagers of the box inflated 10 in section order, the first five
  wanting one, `try_spawn_mob(IRON_GOLEM, MOB_SUMMONED, cell, 10, 8, 6, LEGACY_IRON_GOLEM)`, GOLEM_DETECTED_RECENTLY 599 on all of the box);
  startSleeping / stopSleeping (OCCUPIED on the bed, the SLEEPING pose 0.2 x 0.2 at the bed + 0.6875, LAST_SLEPT / LAST_WOKEN, WALK_TARGET
  and CANT_REACH_WALK_TARGET_SINCE erased, BedBlock.findStandUpPosition with Direction.isFacingAngle and the 12 offsets, a hurt sleeper
  wakes, a sleeper whose bed is gone wakes); getBreedOffspring (the type 0.5 biome / 0.25 each parent); AgeableMob.setAge with
  ageBoundaryReached -> refreshBrain (stopAll, copyWithoutBehaviors: new sensors, the memories kept, registerBrainGoals).
- **Brain**: MEMORY_TYPES and SENSOR_TYPES in order, registerBrainGoals (baby: VILLAGER_BABY and PLAY; adult: VILLAGER_DEFAULT and WORK
  with JOB_SITE; CORE, MEET with MEETING_POINT, REST, IDLE, PANIC, PRE_RAID, RAID, HIDE; IDLE default; the schedule's activity at once).
  Every package of VillagerGoalPackages with its priorities, weights and RunOne / GateBehavior / TriggerGate shapes: core (Swim, InteractWithDoor,
  LookAtTargetSink, VillagerPanicTrigger, WakeUp, ReactToBell, SetRaidStatus, two ValidateNearbyPoi, MoveToTargetSink, PoiCompetitorScan,
  LookAndFollowTradingPlayerSink, GoToWantedItem, AcquirePoi x 3 with JitteredLinearRetry, GoToPotentialJobSite, YieldJobSite,
  AssignProfessionFromJobSite, ResetProfession), work (WorkAtPoi / WorkAtComposter with makeBread and compostItems, StrollAroundPoi,
  StrollToPoi, StrollToPoiList, HarvestFarmland, UseBonemeal, ShowTradesToPlayer, SetLookAndInteract, SetWalkTargetFromBlockMemory,
  GiveGiftToHero), play (PlayTagWithOtherKids, InteractWith, VillageBoundRandomStroll, JumpOnBed), rest (SleepInBed,
  SetClosestHomeAsWalkTarget, InsideBrownianWalk, GoToClosestVillage), meet (SocializeAtBell, TradeWithVillager), idle (VillagerMakeLove with
  the bed claim, the child and its HOME), panic (VillagerCalmDown, SetWalkTargetAwayFrom from NEAREST_HOSTILE and HURT_BY_ENTITY at 0.75,
  VillageBoundRandomStroll(2, 2)), the full and minimal look RunOnes. Level.random draws where the Java draws them.
- **Sensors**: VillagerHostilesSensor (ACCEPTABLE_DISTANCE_FROM_HOSTILES, squared), SecondaryPoiSensor (40, the farmer's farmland within
  4 / 2 / 4), GolemSensor (200), VillagerBabiesSensor, NearestBedSensor now with the POI query (batch cache of 5, findPathToPois);
  NearestItemSensor with the villager's wantsToPickUp.
- **Gossip**: GossipType (weight, max, decay per day, decay per transfer), GossipContainer (add with mergeValuesForAddition and the clamp,
  remove under 2, decay, getReputation, selectGossipsForTransfer's running sums and binary search, transferFrom by max), the targets in
  HashMap order of UUID.hashCode.
- **Pathfinding**: PathFinder.findPath over a set of targets (each Target's best node, the reached path with the fewest nodes, else the
  smallest distance then the fewest nodes; the targets in the HashMap order of Node.createHash) and PathNavigation.createPath(Set, reach).
- **Clients**: spawn_entity `villager`, entity data 16 (baby), 17 (unhappy counter), 18 (`villager_data`: type, profession, level
  registry ids), 6 (pose, sleeping 2) and 14 (sleeping position); entity events 12, 13, 14, 18 through `entity_status`.
- Zombies now target villagers (their NearestAttackableTargetGoal<AbstractVillager>).

Approximated or missing:

- Trading is the next unit: the offers are always empty, the villager's xp and level never change, restocking (WorkAtPoi's shouldRestock)
  and updateSpecialPrices are not run; ShowTradesToPlayer only runs its 40-tick look; LookAndFollowTradingPlayerSink never starts.
- Raids are not modelled: SetRaidStatus / ResetRaidStatus / RingBell make their draws, but PRE_RAID and RAID never become active, the
  raid package's triggerIf sequences and CelebrateVillagersSurvivedRaid never start (`Inert`), entity event 42 is never sent; HIDE needs
  HEARD_BELL_TIME, which nothing sets (bells ringing is not modelled), and LocateHidingPlace is inert.
- The hero of the village effect is not modelled: GiveGiftToHero never starts. Lightning (witch) and the zombie conversion (zombie
  villager) are out of scope; cats are not modelled (their look and interaction entries never match).
- refreshBrain asked from inside the brain's tick (AssignProfessionFromJobSite, ResetProfession) stops the old behaviours and copies the
  memories at once, but the new brain replaces the old one after the tick; the old brain's later writes in that tick are lost in both,
  except vanilla's behaviours that call `villager.getBrain()` write into the new brain.
- Orders vanilla leaves to identity hashes: a gossip target's types are walked in the enum's order, new targets of a transfer are added in
  pick order, AcquirePoi's candidate set is walked closest first, PlayTagWithOtherKids' chaser counts in first-seen order;
  InsideBrownianWalk's Collections.shuffle uses its own random (vanilla: a static clock-seeded one).
- The bed's foot gets OCCUPIED by its own setBlock (vanilla: BedBlock.updateShape from the head's update); a sleeper still travels (it settles
  on the bed) and is still pushed (LivingEntity.push skips sleepers); the composter's 7 -> 8 scheduled tick is not run, extractProduce drops a
  bone meal without the sound; block drops of harvested crops are the server's first drop (as elsewhere).
- Stats.TALKED_TO_VILLAGER, sounds, particles and DebugPackets are not sent.

API for the follow-up units: `Server::villagers_in(box)` (Level.getEntitiesOfClass(Villager.class, box), section order) and
`villagers_in_with(me, box)` (the mob being ticked included), `Server::villager_reputation(villager, player)` (getPlayerReputation),
`Server::villager_profession(villager) -> (Prof, level)`, `Server::villager_wants_golem(villager)` (wantsToSpawnGolem),
`Server::reputation_event(Rep, from, &mut Mob)`, `Mob::vil` (`villager::Vil`: `prof`, `level`, `xp`, `trading`, `gossips`, the
inventory), `villager::request_refresh` (a profession or level change inside the brain's tick), and `Prof::poi / held / acquirable`.

Tests (`cargo test --release villager`, 13): attributes, dimensions and the brain's sensors and memories; a fletching table making a fletcher
and its loss resetting the profession; the schedule through a day (and a baby's); sleeping in a claimed bed at night (OCCUPIED on both
halves) and waking at day; panic near a zombie with the hostile distances; golem summoning by three villagers that slept recently (two
are not enough, 24000 ticks ago does not count, GOLEM_DETECTED_RECENTLY 599 afterwards); no summoning with a golem detected; gossip
add / decay / transfer with a seeded random; bread pickup and a farmer's half stack thrown to a neighbour; breeding a baby into a free
bed (and none without one); a farmer harvesting and replanting wheat; the client view, unhappiness and reputation from a hit; a death
telling the witnesses and releasing the POIs.

### 8f. Trading (unit 8f, 2026-12-04)

Villager trading on top of 8d: `tools/sim/src/serve/mob/villager/trades.rs` (the offers, the listings, enchanting, the villager's side),
the merchant menu in `serve/containers.rs` (`Kind::Merchant`, `Menu::update_sell` ...), the packets in `rust/aipbot/src/host/sim_front.rs`.
It replaces the first bullet of 8d's approximations (offers always empty, no xp, no restock, ShowTradesToPlayer's look only,
LookAndFollowTradingPlayerSink never starting).

Now as vanilla:

- **VillagerTrades.TRADES**: every profession's level 1-5 listings of 1.21.1 (the default trades; TRADE_REBALANCE is off), generated from
  the Java tables in their order, with the ItemListing kinds EmeraldForItems, ItemsForEmeralds, SuspiciousStewForEmerald,
  ItemsAndEmeraldsToItems, EnchantedItemForEmeralds, EmeraldsForVillagerTypeItem, TippedArrowForItemsAndEmeralds (Util.getRandom over the
  41 brewable potions with effects in registry order), EnchantBookForEmeralds (getRandomElementOf #tradeable in tag order, Mth.nextInt
  for the level, 2 + nextInt(5 + 10 k) + 3 k, doubled for #treasure, at most 64), DyedArmorForEmeralds (nextInt(16) dyes with the 0.7 /
  0.8 floats, DyedItemColor.applyDyes), TreasureMapForEmeralds and TypeSpecificTrade; their random draws on the villager's random.
- **Enchanting** for EnchantedItemForEmeralds: EnchantmentHelper.enchantItem / selectEnchantment / getAvailableEnchantmentResults with the
  42 Enchantments.bootstrap definitions (supported and primary item tags, weight, max level, min / max cost, exclusive sets) over
  #on_traded_equipment (= #non_treasure in tag order), Item.getEnchantmentValue of the tool tiers and armour materials, WeightedRandom.
- **MerchantOffer(s)**: uses, maxUses, rewardExp, xp, priceMultiplier, demand, specialPriceDiff, getCostA (count + max(0,
  floor(count x demand x multiplier)) + special, clamped 1 .. max stack), getCostB, updateDemand, resetUses, isOutOfStock, needsRestock,
  satisfiedBy / take (ItemCost.test with an empty component predicate: any components pay), getRecipeFor with the selection hint.
- **Villager**: getOffers made lazily with updateTrades (addOffersFromItemListings: two listings removed at nextInt(size), a null offer
  draws again; updateTrades on a villager without offers fills them twice, as the Java's re-entrant getOffers does); a new profession drops
  the offers (setVillagerData); mobInteract (spawn egg, dead, trading, asleep: PASS; a baby is unhappy; no offers: unhappy on the main hand,
  consumed; else startTrading: updateSpecialPrices from getPlayerReputation x priceMultiplier, setTradingPlayer, openTradingScreen);
  setTradingPlayer(null) / stopTrading / resetSpecialPrices (on closing, death, and losing the profession); notifyTrade (uses, the
  ambient clock -80, rewardTradeXp: the orb's 3 + nextInt(4), the xp, lastTradedPlayer, the 40-tick updateMerchantTimer at
  VillagerData.NEXT_LEVEL_XP_THRESHOLDS 10 / 70 / 150 / 250); customServerAiStep's timer while not trading (increaseMerchantCareer: level + 1
  and two offers of the new level) and the TRADE reputation event (TRADING gossip 2) with entity event 14; notifyTradeUpdated's
  VILLAGER_YES / NO pitch draws when the ambient clock allows; WorkAtPoi.start's shouldRestock (12000-tick or new-day window,
  resetNumberOfRestocks with catchUpDemand, allowedToRestock: 0 today or < 2 and 2400 ticks after, needsToRestock) and restock
  (updateDemand, uses reset, the offers resent to the trading player); ShowTradesToPlayer in full (the offers whose costs match the
  player's main hand shown in the villager's hand, cycling every 40 ticks, the 900-tick look).
- **The menu**: MerchantMenu (3 slots + the player's 36: payment 0, 1, result 2), open_window `merchant` titled
  `entity.minecraft.villager.<profession>`, then merchant_offers (window, offers, level, xp, showProgress, canRestock) when there are offers;
  MerchantContainer.updateSellItem after every change of a payment slot (the swapped lookup, the out-of-stock active offer);
  MerchantResultSlot (no placing; PICKUP either button and THROW take the whole result, SWAP into an empty hotbar slot / offhand, QUICK_MOVE
  repeats while the result stays the same item; each take empties the slot, recomputes the result, then onTake pays with take(a, b) or
  take(b, a) and notifies the trade); quickMoveStack of the other slots; canTakeItemForPickAll false; stillValid = the trader's trading
  player; removed: the carried stack back, setTradingPlayer(null), the payments back (dropped for a dead player); handleSelectTrade
  (setSelectionHint, tryMoveItems: the payments out into the player's slots from the end, then moveFromInventoryToPaymentSlot for costA and
  costB), its slots sent with the tick's broadcastChanges. The front end sends `trade_list` (costs as ItemCost with no predicate) and
  turns `select_trade` into `{"op":"select_trade","slot"}`; enchanted books carry `stored_enchantments` both ways.

Approximated or missing:

- TreasureMapForEmeralds returns null (ServerLevel.findNearestMapStructure finds nothing: the server generates no structures), so a
  cartographer never offers explorer maps and its level 2 has no offer; the map item (MapItem.create, the decoration) is not modelled.
- Enchanted items: the enchanting algorithm and its draws are exact for the definitions copied in; enchantments are not otherwise a system
  of the server (no effects). Item components beyond the server's (potion_contents, dyed_color, suspicious_stew_effects) are kept as SNBT
  strings (`Comps::extra`) and compared as written; the front end does not put them on the wire (the client sees a plain tipped arrow,
  leather armour, stew).
- Experience orbs are not modelled: rewardTradeXp's orb value is drawn and discarded. The hero of the village effect (updateSpecialPrices'
  second part) and the regeneration effect after a level-up are not modelled (no mob or player effects). Sounds, particles (the happy
  villager particles of entity event 14 are the client's), stats and advancement triggers are not sent; ItemStack.onCraftedBy is not called.
- A player leaving with the menu open gets the payments back into the inventory that leaves with it (vanilla drops them for a
  disconnected player). The offers are not saved (the region reader does not load entities).

Tests (`cargo test --release trad` in tools/sim, 10): the tables (sizes, every item real), a farmer's and a librarian's level-1 offers
against the Java draws written out with a seeded JRandom, the enchanted fishing rod's draws and applyDyes, getCostA with demand and special
price, a full trade through the menu (select_trade, a click and a shift click on the result, closing, the TRADE gossip and entity event 14),
maxUses locking an offer, xp and the level-up after the 40-tick timer with two new offers, restocking at the job site through WorkAtPoi
(the 2400-tick gap, two a window, a new window after 12000 ticks), a major positive gossip lowering prices (and their reset), and the
head shake without offers (unemployed, nitwit, baby).

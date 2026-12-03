# Audit 3: fluids, item entities, containers-as-blocks (tools/sim serve vs vanilla 1.21.1)

Static, read-only. Rust paths are relative to `tools/sim/src/`. Vanilla paths are relative to
`/mnt/data/forgeaip-play/vanilla/1.21.1/src/net/minecraft/` (HBE = `world/level/block/entity/HopperBlockEntity.java`,
IE = `world/entity/item/ItemEntity.java`, FF = `world/level/material/FlowingFluid.java`, E = `world/entity/Entity.java`).
Nothing was run. "match" means the logic was compared line by line; "differs" says how.

Premise flag (one): the brief says hopper minecarts are excluded from the hopper's container search. They are not:
`EntitySelector.CONTAINER_ENTITY_SELECTOR` (`world/entity/EntitySelector.java:15`) is `entity instanceof Container && isAlive()`,
which includes chest minecarts, hopper minecarts and chest boats (HBE:404-408, picks one at random with `level.random.nextInt`). The sim has
no vehicles, so this only matters once they exist.

---------------------------------------------------------------------------------------------------------------------------------

## A. Fluids (FlowingFluid / WaterFluid / LavaFluid / LiquidBlock / BucketItem)

| # | behaviour | vanilla class:method | Rust | match / differs | consequence |
|---|---|---|---|---|---|
| A1 | tick delays 5 / 30 / 10 (ultraWarm lava), drop-off 1 / 2 / 1, slope find distance 4 / 2 / 4 | WaterFluid/LavaFluid.getTickDelay, getDropOff, getSlopeFindDistance | fluid.rs:66-70 | match | none |
| A2 | LevelTicks dedup (one pending per cell and fluid type), order by (time, insertion) | LevelTicks.schedule/tick | fluid.rs:60,75-77,316-321 | match (4 types: water, flowing water, lava, flowing lava, as `ty()` fluid.rs:29) | none |
| A3 | getNewLiquid: strongest same-fluid side minus drop-off, 2 side sources over solid/source => source (water only), same fluid above => falling 8 | FF.getNewLiquid:157-193 | fluid.rs:161-174 | match. Gamerules `waterSourceConversion`/`lavaSourceConversion` are hard-coded (water on, lava off) | `/gamerule waterSourceConversion false` is ignored (low) |
| A4 | canPassThroughWall = !Shapes.mergedFaceOccludes of the two collision shapes | FF.canPassThroughWall:195-228 | fluid.rs:146-156 (8x8 face sampling) | match for shapes on 1/16 grid lines; approximation otherwise | none seen |
| A5 | canHoldFluid: LiquidBlockContainer / doors / signs / ladder / sugar cane / bubble column / portals / structure void never; else `!blocksMotion` | FF.canHoldFluid:395-413 | fluid.rs:88-119 (`hold`), 158 | match | none |
| A6 | getSpread: iterate N,E,S,W, drop search by getSlopeDistance, map is an EnumMap so sides are applied in enum order N,S,W,E | FF.getSpread:352-393 | fluid.rs:206-216 (iterates faces 2..5 = N,S,W,E) | match (order of application equals EnumMap order) | none |
| A7 | getSpread passes `getNewLiquid(neighbour).getType()` into canPassThrough, so a waterloggable block (slab) beside the cell can take a SOURCE when the new liquid there is a source | FF.getSpread:367-368, canPassThrough:317-330 | fluid.rs:183-186, 210 (`passes` always tests a flowing fluid) | differs: with 2 sources adjacent to a waterloggable block the vanilla branch lets water through, Rust never does | rare mis-spread around slabs/stairs/trapdoors; low |
| A8 | spread down first, sideways too when 3 side sources; else sideways unless over a water hole | FF.spread:119-134 | fluid.rs:235-246 | match | none |
| A9 | spreadTo: LiquidBlockContainer.placeLiquid (waterlog + schedule); else beforeDestroyingBlock (water: dropResources, lava: fizz only) then setBlock flag 3 | FF.spreadTo:244-254, WaterFluid.beforeDestroyingBlock, LavaFluid.spreadTo:195-207 | fluid.rs:219-228, drop_block 299-302 | differs in the drop only: `drops.first()` of the table, one item, no loot-table chances/fortune/BE contents (e.g. wheat seeds, leaves, banner/sign with data); `doTileDrops` gamerule not consulted (the rule lives in `Server.rules`, fluid.rs cannot see it) | drops from water-broken blocks are wrong in count/kind; `doTileDrops=false` still drops |
| A10 | FlowingFluid.tick: new liquid empty => air (flag 3); changed => setBlock flag 2, scheduleTick(getSpreadDelay), updateNeighborsAt; then spread | FF.tick:436-454 | fluid.rs:248-269 | match, including the lava x4 delay quirk (onPlace schedules first so the later schedule is dropped, `lava_wait` documented fluid.rs:256-263). Neighbour updates are batched per `run` step (`touch` fluid.rs:288-297) instead of synchronously inside each setBlock | when one tick sets several cells the vanilla neighbour updates of cell 1 see cell 2 unset, Rust sees both set. Only matters for lava+water touching in one tick; low |
| A11 | LavaFluid.getSpreadDelay: x4 when heights rise, non-falling, 3/4 chance | LavaFluid:84-98 | fluid.rs:258 | match (uses amount, vanilla uses getHeight; equal unless a same-fluid cell sits above) | none |
| A12 | LiquidBlock.shouldSpreadLiquid: lava next to water (above/sides, check order UP,N,S,W,E) => obsidian (source) / cobblestone; basalt on soul soil beside blue ice | LiquidBlock:94-118 | fluid.rs:272-285 | match including order | none |
| A13 | lava + water: lava flowing DOWN into water => stone (LiquidBlock only) | LavaFluid.spreadTo:195-207 | fluid.rs:221-224 | match | none |
| A14 | LiquidBlock.updateShape / SimpleWaterloggedBlock.updateShape schedule a fluid tick only on a shape update (not for flag-2 sets) | LiquidBlock:~117-125 | fluid.rs:283-284 schedules on every neighbour touch of any fluid cell, waterlogged included | differs (superset) | extra no-op ticks for waterlogged cells; same end state. Low |
| A15 | lava randomTick: fire spread, ignites flammable neighbours | LavaFluid.randomTick:57-90 | MISSING (documented, fluid.rs:11-13) | missing | lava beside wood/leaves never ignites; hazard model for bots differs. Medium-low |
| A16 | bubble columns (soul sand / magma under water), `BubbleColumnBlock`, entity lift/drag | BubbleColumnBlock, Entity.onInsideBubbleColumn | MISSING (`bubble_column` is only a "never holds fluid" name, fluid.rs:114) | missing | no item/bot elevators; medium |
| A17 | water/lava push on entities: `FlowingFluid.getFlow` + `Entity.updateFluidHeightAndDoFluidPushing` (0.014 water, 0.0023333 lava, 0.007 nether), called twice per ItemEntity tick | FF.getFlow:56-101, E:3100-3149, E:1243-1250, IE:120-188 | MISSING (documented fluid.rs:10) | missing | flowing water carries nothing: no item streams, no iron-farm/mob-farm collection channels, no water-sorter feeds. HIGHEST fluid gap |
| A18 | BucketItem.use / emptyContents / pickup (ray with SOURCE_ONLY for the empty bucket, waterlog, powder snow, evaporate in ultraWarm, destroyBlock with drops) | BucketItem.use, emptyContents | fluid.rs:384-430 | match for the paths listed; reach is a flat 4.5 (creative players get 5.0 in 1.21.1); drops again `drops.first()` | creative reach off by 0.5 (low) |
| A19 | dispenser buckets: empty bucket picks up via BucketPickup, shrinks the stack and inserts the filled bucket elsewhere/throws; water/lava bucket uses `emptyContents` (waterlogging, nether evaporation, replace liquids/non-solid) | DispenseItemBehavior (BUCKET, WATER_BUCKET, LAVA_BUCKET) | serve/entities.rs:197-211 | differs: a stack of buckets is replaced by one (`v[k] = Some(..)`, entities.rs:209) i.e. the rest of the stack is deleted; target test is the `replaceable` name list (misses flowing liquid cells, waterloggables, carpets); no ultraWarm evaporation; every other dispenser item (armour, shulker boxes, tnt, boats, fire charge, flint, bone meal, shears, eggs ...) is just thrown | dispenser-based builds lose items / do nothing. Medium |

## B. Item entities (ItemEntity, Entity.move)

| # | behaviour | vanilla class:method | Rust | match / differs | consequence |
|---|---|---|---|---|---|
| B1 | max stack size used for merging | IE.merge:240-250 (`ItemStack.getMaxStackSize`, components) | fluid.rs:534 uses `sim.rs:92-96 stack_max` (a name heuristic) | **differs, wrong**: `bucket` -> 1 (vanilla 16); `water_bucket`, `lava_bucket`, potions, boats, minecarts, shears, fishing rod, music discs, totem, elytra... -> 64 (vanilla 1); honey_bottle, banners, written_book -> 64 where vanilla is 16 | two dropped water buckets / potions / boats merge into one entity of 2+; 16-stack items merge up to 64; empty buckets never merge. The accurate `Item::max(&Data)` (serve/items.rs:19) exists but fluid.rs cannot reach it |
| B2 | merge predicate also requires same components | IE.areMergable:236-238 | fluid.rs:549 compares `item` id only; components live in `Server.ent_items` | differs | tipped arrows/fireworks/banners/named stacks with different components merge; the absorbed entity's components are lost |
| B3 | merge cadence: every 2 ticks if the entity changed cell this tick, else every 40; `tickCount % i == 0`; mergeable = alive, delay != 32767, age < 6000, count < max | IE.tick:166-170, isMergable:219-222 | fluid.rs:533-535, 504 | match (evaluated before `age++` as vanilla) | none |
| B4 | merge candidates: `getEntitiesOfClass(bb.inflate(0.5,0,0.5))`, iteration order = entity-section storage order | IE.mergeWithNeighbours:205-217 | fluid.rs:545-560 iterates Vec order (= id order) | differs only with 3+ candidates (vanilla order is by section, then insertion into the section; an entity that changed section goes last) | which of three stacks absorbs which; low |
| B5 | merge result: smaller into larger, `min(max-count, other)`, delay = max, age = min, discard when empty | IE.tryToMerge:224-234, merge:240-259 | fluid.rs:550-558 | match | none |
| B6 | gravity 0.04; underwater `x*0.99F, y + (y<0.06F ? 5e-4F : 0), z*0.99F` when `isInWater && fluidHeight > 0.1F`; lava `0.95F` same rule | IE.tick:132-139, setUnderwaterMovement:195-203 | fluid.rs:519-521 | match in structure; constants are f64 (0.99, 5e-4, 0.06) where vanilla uses f32 literals (0.99F = 0.9900000095..., 5.0E-4F = 0.00050000002...) | ~1e-8 per tick drift; only visible at cell-boundary coin flips. Low |
| B7 | water/lava height: box deflated 0.001, cells floor(min)..ceil(max), `top >= minY` | E.updateFluidHeightAndDoFluidPushing:3100-3149 | fluid.rs:469-478 | match (height value offset by 0.001 vs vanilla's `e`, irrelevant at the 0.1 threshold except exactly 0.101) | none |
| B8 | fluid push (see A17), applied in baseTick (before the velocity logic) AND after the move (`hasImpulse |= updateInWaterStateAndDoFluidPushing()`) | IE.tick:176, E.baseTick:442 | MISSING | missing | see A17 |
| B9 | lava damage: `lavaHurt` each tick unless fireImmune: ignite 15 s + hurt 4 (health 5); `isInLava` is false on the first tick (`!firstTick`); burning continues (1 dmg / 20 ticks) after leaving lava | E.baseTick:447-470, lavaHurt:517-524, IE.hurt:266-287 | fluid.rs:516-517 (hp -4 per tick in lava, netherite*/ancient_debris immune) | differs: damage on the very first tick (vanilla none); no afterburn, so an item touching lava for one tick survives with hp 1 forever (vanilla dies within 20 ticks); immunity list is a prefix test (matches vanilla fire-resistant set: netherite items, ancient debris) | edge cases only. Low |
| B10 | fire block / cactus kill items (`BaseFireBlock.entityInside` hurt 1-2 per tick, `CactusBlock.entityInside:108` hurt 1) | block.entityInside via Entity.checkInsideBlocks | MISSING | missing | cactus/fire item disposal, incinerators do not work. Medium |
| B11 | ItemEntity `moveTowardsClosestSpace` when inside a block (noPhysics); noPhysics move = plain setPos | IE.tick:141-148, E.moveTowardsClosestSpace:2399-2428, E.move:601-603 | MISSING (documented fluid.rs:10-11); `collide` fluid.rs:481-499 lets an overlapping box fall through | missing | an item with a block placed on it / piston pushed into a block is not ejected (direction chosen N,S,W,E,UP by nearest face, speed 0.1-0.3, random), it sinks under gravity instead |
| B12 | `Entity.move`: stuck multiplier (cobweb 0.25/0.05/0.25, sweet berries, powder snow), `getBlockSpeedFactor` (soul sand and honey block 0.4 horizontal, checked at the feet cell then the cell below), `updateEntityAfterFallOn` (slime x -0.8 vy, beds -0.66, default vy = 0), position update only when |move|^2 > 1e-7, `Mth.equal` (1e-5) for the horizontal collision test | E.move:601-729, Block/SlimeBlock/BedBlock.updateEntityAfterFallOn | fluid.rs:522-532 handles vy=0 only; the rest MISSING; exact `!=` for collisions | missing | items on soul sand/honey move at full speed; slime/bed never bounce items; cobweb filters do not hold items. Medium-low |
| B13 | ground friction uses `getBlockPosBelowThatAffectsMyMovement` = `getOnPos(0.999999F)` (ItemEntity override, IE:190-193), which takes x/z from `mainSupportingBlockPos` | IE:190-193, E.getOnPos:805-814 | fluid.rs:501-503 uses `y - 0.500001` and the item's centre x/z | differs: wrong block for an item that rests on an edge (overhangs ice/slime by its 0.25 box) and for tops above y+0.5 (chest) | ice-lane sliding at lane edges; low |
| B14 | block collision of the move: axis order Y then larger of X/Z, onGround = verticalCollision && dy<0, ground bounce `vy *= -0.5` | E.move/collide, IE.tick:150-164 | fluid.rs:481-499, 522-532 | match | none |
| B15 | the "skip the move while resting" rule `!onGround || h^2 > 1e-5 || (tickCount + id) % 4 == 0` | IE.tick:150 | fluid.rs:522 (`id` = Sim id, not the client id) | differs only in which ids hit the 4-tick phase: Rust ids come from `Sim::next_id` (shared with mobs, `fluid.rs:439`), vanilla ids are the entity counter | phase of the 4-tick resting move differs per item; affects when a resting item re-checks hoppers/blocks. Low |
| B16 | pickup delay: block drop 10, Q-throw 40, death drop 40, dropper/dispenser 0, merge keeps max | Block.popResource:325-331, Player.drop, DefaultDispenseItemBehavior.spawnItem | fluid.rs:438-467, entities.rs:214-221 | match | none |
| B17 | despawn at age >= 6000, void removal at y < minY - 64 | IE.tick:184, E.checkBelowWorld:489-493 | fluid.rs:537 (age); void: MISSING | partial | items falling out of the tile/world fall forever (stand on the `unknown` wall) until age 6000 |
| B18 | player pickup box `bb.inflate(1, 0.5, 1)` of 0.6 x 1.8 (1.5 sneaking), delay 0, `Inventory.add` partial ok | Player.aiStep touch, IE.playerTouch:336-353 | fluid.rs:564-580, entities.rs:111-124 | match (order of players vs items vs the tick phase differs, see D1) | none |
| B19 | tracking: `hasImpulse` is set for any item in water/lava (`updateInWaterStateAndDoFluidPushing` returns true) or when |dv|^2 > 0.01, and `ServerEntity.sendChanges` then sends position/velocity EVERY tick, not only every 20 | IE.tick:176-182, ServerEntity.sendChanges:117,168 | entities.rs:95-108 (every 20 ticks only) | differs | clients (the bot's view of items in water, bouncing items) see 20-tick-old positions. Medium (packet-level) |
| B20 | pop from a broken container: `Containers.dropItemStack`: random point in the cell (0.25..0.75 margins), the stack split into chunks of `nextInt(21)+10`, motion `triangle(0, 0.11485)` / `triangle(0.2, 0.11485)`, pickup delay 0 | Containers.dropContents/dropItemStack:36-52 | entities.rs:164 (redstone destroy) and dig.rs:110-111 use `Server::pop` = `Block.popResource` (one entity per stack, delay 10, +-0.1 motion) | **differs** | a broken chest spills 1 entity per stack instead of 10-30 sized chunks, wrong delay and velocity: all chest-break loot piles differ in number of entities and merge behaviour |
| B21 | items moved by pistons (`PistonMovingBlockEntity.moveCollidedEntities`) | PistonMovingBlockEntity | MISSING | missing | piston item elevators / sorters |

## C. Containers as blocks, comparator, dropper/dispenser

| # | behaviour | vanilla class:method | Rust | match / differs | consequence |
|---|---|---|---|---|---|
| C1 | per-block container slot counts (chest/barrel/shulker 27, hopper 5, dispenser/dropper 9, furnaces 3) | block entities | serve/containers.rs:28-37 | match. MISSING: brewing stand (5), crafter (9), chiseled bookshelf (6), jukebox, lectern, decorated pot, composter (WorldlyContainerHolder), ender chest (per-player) | brewing stands/crafters hold nothing, `analog()` (redstone.rs:146-148) lists `brewing_stand` but no Items exist |
| C2 | Items of block entities already in the world (region NBT `block_entities[].Items`, loot tables `LootTable`/`LootTableSeed`) | RandomizableContainerBlockEntity.unpackLootTable on getItem/removeItem | MISSING: `Server.bes` (serve/mod.rs:76) starts empty; anvil.rs reads only sections | missing | chests of a loaded world are empty; hoppers/comparators read nothing from them; loot chests never generate loot |
| C3 | comparator reading: sum of `count / min(containerMax(99), item max)` over slots, `/ size`, `lerpDiscrete(f,0,15) = floor(f*14) + (f>0)`, float arithmetic | AbstractContainerMenu.getRedstoneSignalFromContainer:700-716, Mth.lerpDiscrete:502-505 | serve/entities.rs:129-141 | match for the formula and f32 order of slots within one chest. Uses `.min(64)` (identical unless a stack has a 65..99 max-stack component) | none |
| C4 | double chest = `CompoundContainer(first = RIGHT half, second = LEFT half)`; slot order right then left | ChestBlock.CHEST_COMBINER:67-78, DoubleBlockCombiner.combineWithNeigbour:~37-44, CompoundContainer | entities.rs:130-131 builds `[c, partner]` from whichever half is asked; the menu does it right (place.rs:111) | differs for the comparator: f32 sum order is `[this, other]`, vanilla is always `[right, left]`; rounding can flip a signal level on a boundary | rare off-by-one signal when read from the left half. Low |
| C5 | a chest with a redstone conductor above either half (or a cat sitting on it) reads as NO container for the comparator (`getContainer(..., false)` -> `isChestBlockedAt` -> empty) | ChestBlock.getAnalogOutputSignal:350-358, isChestBlockedAt:318-336, DoubleBlockCombiner:35-37 | MISSING in `signal_of` (entities.rs:129); the click path does it (place.rs:105-111) | **differs** | comparator on a chest under a solid block reads 0 in vanilla, reads the fill level in Rust. Hoppers are NOT affected (they call `getContainer(..., true)`, HBE:394-396). Small fix |
| C6 | readings are recomputed after the whole request (`refresh_signals`, entities.rs:144-157, O(all containers) per request; the `tick` op loops `n` ticks and refreshes once at the end, mod.rs:352,385-388) | BlockEntity.setChanged -> Level.updateNeighbourForOutputSignal, immediately in the BE tick | entities.rs:144-157, mod.rs:385-388 | differs in timing: vanilla notifies the comparator at the moment the container changes (inside the BE phase); Rust once per request. Fine for `tick n=1`; wrong for `n>1`; and the full scan will be hot once hoppers change containers every 8 ticks | use a dirty-cell set, notify inside `set_changed` |
| C7 | other analog blocks a comparator reads: composter level, cauldron level, jukebox, lectern, chiseled bookshelf, crafter, cake, command block, item frame rotation (`ComparatorBlock.getInputSignal` also reads an item frame), respawn anchor, target, sculk | each block's getAnalogOutputSignal | redstone.rs:146-148 lists containers only | missing | comparators on composters/cauldrons/item frames read 0 (outside the strict scope, listed because the callback sits here) |
| C8 | Dropper into a container: `HopperBlockEntity.getContainerAt(front)` (chest incl. double, barrel, shulker, furnace, brewing stand, hopper, dispenser, composter, minecart), `addItem(dropper, container, stack.copyWithCount(1), facing.opposite)`: **first slot (in face order) that is empty or mergeable**, WorldlyContainer face slots + `canPlaceItemThroughFace`, hopper target gets cooldown 8 / 7 | DropperBlock.dispenseFrom:~40-80, HBE.addItem:278-296, tryMoveInItem:322-354 | serve/entities.rs:186-196 | **differs**: merges into the first same-item stack ANYWHERE, only then the first empty slot (vanilla: lowest slot index that is empty OR mergeable); double chest: only the half in front (vanilla: the compound, right half first); furnace: ignores face slots (can insert into the result slot 2, ignores fuel/`canPlaceItem`); shulker rule ignored; no hopper cooldown; full container => nothing happens (this one matches) | sorter/filter chains made of droppers put items in different slots; furnace feeding is wrong |
| C9 | DispenserBlockEntity.getRandomSlot: reservoir sampling over non-empty slots | DispenserBlockEntity:30-42 | entities.rs:180-182 (uniform among filled) | match in distribution; RNG stream differs (unreproducible in vanilla anyway: `level.random` is unseeded) | none |
| C10 | dropper/dispenser throw: pos = centre + 0.7*facing, y -0.125 (vertical) / -0.15625, speed `nextDouble()*0.1+0.2`, triangle spread 0.0172275*6 | DefaultDispenseItemBehavior.spawnItem:33-50 | entities.rs:213-221 | match | none |
| C11 | BE phase effects (dispense, redstone drops) are applied after the whole request, i.e. after item entities already ticked (D1) | ServerLevel.tick order | mod.rs:385-388 | differs by one tick for the spawned entity | a thrown item moves 1 tick late relative to vanilla |
| C12 | furnace BE ticking order | Level.tickBlockEntities (registration order) | serve/craft.rs:70-71 iterates a `HashMap` (random order) | differs | non-deterministic order once furnaces and hoppers interact |
| C13 | container Items must also reach `Server.bes` removal when the block is replaced by anything (Containers.dropContentsOnDestroy in `onRemove` when the new block differs) | Containers.dropContentsOnDestroy:75-80 | handled per caller (dig.rs:93,110; entities.rs:164); `Sim::set` has no hook | partial | `setblock`/fluid/piston replacing a container leaves stale `bes` (and stale `signals`) |

## D. Tick order (needed by hoppers)

| # | behaviour | vanilla | Rust | match / differs | consequence |
|---|---|---|---|---|---|
| D1 | ServerLevel.tick: block ticks, fluid ticks, (raids), random ticks, block events, ENTITIES (items, players), block entities (hoppers, furnaces, moving pistons, in registration order) | ServerLevel.tick:328-426 | `Sim::advance` (sim.rs:694-709): redstone::run (block ticks + events + piston movers, redstone.rs:879-907) FIRST for all ticks, then fluid::run (fluid ticks + item entities); then Server::tick: tick_furnaces, track_items, pick_up (mod.rs:145-157); effects after the request (mod.rs:385-388) | differs: pistons' BE phase runs before fluid ticks and items; dropper/dispenser/redstone-drop effects run after items instead of before; `advance(ticks>1)` (RL path) runs all redstone ticks before any fluid tick | order-dependent interactions (water vs piston, dropper item first tick, hopper vs item) shift by a tick |
| D2 | an entity added during block ticks is ticked in the same tick's entity phase; one added during the entity phase starts next tick; a BE ticker added during the BE phase starts next tick | EntityTickList.add, Level.addBlockEntityTicker:434-436 | n/a | n/a | needed by the hopper port |

---------------------------------------------------------------------------------------------------------------------------------

## E. Hopper port specification (faithful to HopperBlockEntity 1.21.1)

### E1. Data and state to add

Hoppers have a block entity (`bes` already has 5 slots for `hopper`, containers.rs:32) but no state or ticker.

```
struct Hop { cooldown: i32 /* TransferCooldown, starts -1 */, ticked: i64 /* tickedGameTime, starts 0 */ }
Server.hop:     HashMap<[i32;3], Hop>             // removed together with the BE (drop_be, mod.rs:141)
Server.tick_seq: u64 ; Server.tickers: BTreeMap<u64, [i32;3]> + HashMap<[i32;3], u64>   // Level.blockEntityTickers order
Server.tick_pending: Vec<[i32;3]>                 // tickers created during the BE phase start next tick (Level.addBlockEntityTicker:434)
```
- A BE (and its ticker) is created when a block that has one is placed over a DIFFERENT block (`LevelChunk.setBlockState`: same block with a new state keeps the BE and its
  position in the list: the ticker is a RebindableTickingBlockEntityWrapper, LevelChunk.updateBlockEntityTicker:641-667). Today `Server::be()` creates `bes` lazily on first access
  (mod.rs:133-139), which would order tickers by first access. Add a `Sim.be_events: Vec<([i32;3], old, new)>` pushed by `Sim::set` (like `fl.touched`, sim.rs:166) and drained by the
  server before each phase; on `old.block != new.block`: remove BE (drop contents via the Containers.dropContents path of B20, remove `hop`, `signals`, ticker); if the new block has a BE: create it
  (items empty, `cooldown = -1`, `ticked = 0`) and append a ticker (`tick_seq += 1`).
- Chunk-load order for pre-existing hoppers cannot be known without the real server; sort by (chunk x, chunk z, index in the chunk's `block_entities` list) and document it.
- `Item` (serve/items.rs:12) already has `same`, `max(&Data)`, `split`, `with`; use it for every count rule below (never `fluid::stack_max`).
- Needs from fluid.rs: `coll()` (fluid.rs:83) made `pub(crate)` for `isCollisionShapeFullBlock`; item entities by id (`Sim.fl.items`, `Server.ent_items`); a way to set an item entity's count / discard it at once
  (`e.n = n`, `ItemEv::Count/Gone`, immediate `retain` like `kill_items` entities.rs:51-59).

### E2. Where it hooks into the tick

1. Replace `tick_furnaces()` (mod.rs:153) by `tick_block_entities()`: iterate `tickers` in `seq` order; for each cell whose block still has that BE type: furnace -> existing furnace body; hopper -> `hopper_tick`.
   Entries created while iterating are queued in `tick_pending` and appended after the pass. Skip the whole phase when `frozen` (already inside `if !self.frozen`, mod.rs:146).
2. Order inside `Server::tick`: `advance(1)` (block ticks, fluid ticks, block events, item entities) -> `pick_up()` (players, entity phase) -> `tick_block_entities()` (hoppers, furnaces) -> redstone piston movers
   ideally last (see D1; until redstone::step is split, movers run earlier: document as a known deviation).
3. `entityInside` (item falling into / resting in the hopper cell): in `fluid::tick_items`, right after the executed `collide` move (fluid.rs:523-531) and before the merge check, push `(item id, cell)` to
   `s.fl.inside` for every hopper cell the box touches (cells from `floor(min + 1e-7)` to `floor(max - 1e-7)`, E.checkInsideBlocks:1003-1014 which has NO shape test in 1.21.1). `Server` resolves the list in order right after `advance`
   and before `tick_block_entities` (exact would be a callback during the item's own tick; the deferred form differs only if two items interact in the same tick).
4. Redstone: `enabled` is already maintained (redstone.rs:714, 764, 797). Read it from the block state at ticker time (BoundTickingBlockEntity.tick passes the current state, LevelChunk:683-700).
5. `setChanged()` everywhere below: mark the cell dirty for comparators (C6) and `be_dirty`.

### E3. Step by step (HBE line numbers)

`hopper_tick(c, now)` = `pushItemsTick` (HBE:95-102)
1. `cooldown -= 1; ticked = now` (`now` = `s.tick` after the level's own increment; vanilla `level.getGameTime()` is already incremented when BEs tick).
2. `if !(cooldown > 0) { cooldown = 0; try_move_items(c, Suck) }`.

`try_move_items(c, src)` (HBE:104-129) -> bool
1. `if !(cooldown > 0) && enabled(block state)`:
   1. `moved = false`.
   2. `if !hopper_is_empty(c) { moved = eject(c) }`.
   3. `if !inventory_full(c) { moved |= src() }` (the supplier runs even if eject succeeded; `|=` is not short-circuit).
   4. `if moved { cooldown = 8; set_changed(c); return true }`.
2. return false.
`inventory_full` (HBE:131-139): every one of the 5 slots is non-empty AND `count == item.max`.

`eject(c)` (HBE:141-170)
1. `cont = container_at(c + facing)`; none -> false. (`getAttachedContainer`: block container first, then entity containers; there are no vehicles yet, so block only.)
2. `dir = opposite(facing)`. `if is_full_container(cont, dir) return false` (HBE:203-214): over `slots_for_face(cont, dir)`, any slot with `count < stack.max` (an empty slot counts as not full).
3. for `i in 0..5`: if slot `i` non-empty: try to insert ONE item (`removeItem(i,1)` then `addItem(hopper, cont, one, dir)`). If fully inserted: `set_changed(cont)`, return true. Otherwise restore the slot and continue with `i+1`.
   (Non-destructive form: test the insert for 1 item, decrement the source only on success; exact because a 1-item insert is all-or-nothing and its only side effect, the target hopper cooldown, happens only on success.)
4. return false.

`add_item(src_cont: Option<cell>, dst: Cont, stack, dir: Option<Dir>)` (HBE:278-296)
- if `dst` is a WorldlyContainer and `dir.is_some()`: slots = `slots_for_face(dst, dir)` in that order; else slots = `0..size`.
- for each slot while the stack is non-empty: `stack = try_move_in(src_cont, dst, stack, slot, dir)`. Return the rest.

`try_move_in` (HBE:322-354)
1. `cur = dst.get(i)`. If `can_place_in(dst, stack, i, dir)` (HBE:298-308: `canPlaceItem(i, stack)` and, for worldly, `canPlaceItemThroughFace(i, stack, dir)`):
   1. `dst_was_empty = dst.is_empty()` (whole compound container).
   2. if `cur` empty: `dst.set(i, stack)` (limited to the container max), stack = empty, `bl = true`.
      elif `cur.n <= cur.max && cur.same(stack)`: `k = min(stack.n, stack.max - cur.n)`; move `k`; `bl = k > 0`.
   3. if `bl`: if `dst_was_empty` and `dst` is a hopper BE (the single container, not a compound) and `!(dst.cooldown > 8)`: `k = 1 if (src_cont is a hopper BE and dst.ticked >= src.ticked) else 0`; `dst.cooldown = 8 - k`.
      Then `set_changed(dst)`.
2. return the stack. (This is the whole hopper-chain timing quirk: a target that already ticked this game tick gets 7, one that has not gets 8.)

Per-container rules (the `Cont` abstraction; slot index space for a double chest = right half 0..26 then left half 27..53):

| container | size | slots_for_face(dir) | can_place(i, stack) | can_take(i, stack, dir) |
|---|---|---|---|---|
| chest / trapped chest (single or double compound, `getContainer(..., true)` so never "blocked") | 27 / 54 | all (not worldly: `addItem` ignores `dir`) | true | true |
| barrel, hopper, dropper, dispenser | 27 / 5 / 9 / 9 | all | true | true |
| shulker box | 27 | all (worldly) | `!is_shulker_item(stack)` (ShulkerBoxBlockEntity:231) | true |
| furnace / blast furnace / smoker | 3 | DOWN `[2,1]`, UP `[0]`, sides `[1]` (AbstractFurnaceBlockEntity:381-387) | slot 2 false; slot 1: `fuel(stack) || (stack is bucket && cur is not bucket)`; slot 0 true (:428-437) | `dir == DOWN && i == 1` only water bucket / bucket (:395-397) |
| brewing stand (needs a BE) | 5 | UP `[3]`, DOWN `[0,1,2,3]`, sides `[0,1,2,4]` | per slot rules (BrewingStandBlockEntity) | per rules |
| composter | WorldlyContainerHolder (no BE) | out of scope | | |

`suck_in(c)` = `suckInItems` (HBE:216-242)
1. `above = c + UP`; `st = block(above)`.
2. `cont = container_at(above)` with the SAME rules as `getContainerAt` (block container incl. chest with `bl=true`, else entity container in the box of the above cell).
3. If `cont` exists: for `i in slots_for_face(cont, DOWN)`: `try_take(c, cont, i)`; first success returns true; end of loop returns false (HBE:223-229).
   `try_take` (HBE:244-261): slot non-empty and `can_take(cont, i, stack, DOWN)`: insert ONE via `add_item(Some(cont), hopper, one, None)` (`cont` only matters for the hopper-to-hopper cooldown rule when it is a hopper BE) (direction null: all 5 slots in order, no face rules); fully inserted -> remove 1 from the source slot, `set_changed(cont)`, true; else restore and go on.
4. Else (no container): `blocked = hopper_grid_aligned && is_full_cube_collision(st) && !st.is(does_not_block_hoppers)` (the tag holds `beehive`, `bee_nest`); if not blocked: for each item entity in `getItemsAtAndAbove` order: `if add_item_entity(c, e) return true`; return false.
   `getItemsAtAndAbove` (HBE:366-369): items alive whose box intersects `[X, Y + 0.6875, Z, X+1, Y+2, Z+1]` (SUCK_AABB `Block.box(0,11,0,16,32,16)` moved to the hopper, `Hopper.java`); strict AABB.intersects; order = entity-section storage order (ascending Sim id within a section is the practical approximation).
5. `add_item_entity(c, e)` (HBE:263-276): `rest = add_item(None, hopper, e.stack.copy(), None)`. If empty: discard the entity at once (`n = 0`, `ItemEv::Gone`, drop from `ent_items`) and return true. Else set the entity's stack to `rest` (`ItemEv::Count`) and return false: the partial absorb still happened, still goes on to the next entity, and does not set cooldown 8 (the only cooldown set is the `empty hopper` rule in `try_move_in`). This is a vanilla quirk to keep.

`entity_inside(c, e)` (HBE:456-464): item entity stack non-empty AND its box in hopper-local coordinates (box minus the hopper pos) intersects `[0, 0.6875, 0, 1, 2, 1]` -> `try_move_items(c, || add_item_entity(c, e))` (so an item falling into the hopper also triggers the hopper's own eject and obeys cooldown/enabled).

`container_at(cell)` (HBE:372-408): block container if the block has one (the hopper table above; double chest via `chest_partner` with the RIGHT half first), else entity container (none). For an unloaded cell: none.

### E4. Things the port must also touch

- `Menu`/`Kind::Hopper` already exist (containers.rs:13,32,133); `sync` re-reads `bes` every tick (containers.rs:362-370, 390-401), so an open hopper window updates for free.
- `dispense` (entities.rs:186-196) must call `add_item(Some(dropper), cont, one, Some(facing.opposite))` (fixes C8, hopper cooldown from droppers).
- `signal_of` (entities.rs:129): right-half-first order, blocked-chest rule (C5), take `max` from `Item::max`.
- `drop_be` (mod.rs:141) must also remove `hop`, ticker and signal entry; `Effect::Drop` and every block replace go through one `Sim.be_events` consumer (C13).
- The `hopper` block's `can_survive_on` quirk (redstone.rs:346) is unrelated.
- Tests to write first: (1) hopper chain A->B->C with the two tick orders (cooldown 8 vs 7 pattern), (2) hopper under a chest pulls slot order 0..26 and a double chest right-then-left, (3) item entity above is absorbed through `getItemsAtAndAbove`, an item resting in the bowl through `entityInside`, partial absorb leaves the remainder, (4) hopper facing a furnace: DOWN->slot 0, sideways->fuel only, (5) locked hopper (`enabled=false`) does nothing, (6) comparator on a hopper tracks the reading.

---------------------------------------------------------------------------------------------------------------------------------

## F. Fluid push specification (A17/B8), the biggest fluid gap

Add to fluid.rs (all f64 except where vanilla uses float constants):

1. `get_flow(p, fs) -> [f64;3]` (FF.getFlow:56-101): for each of N,E,S,W (iteration order of `Direction.Plane.HORIZONTAL`): neighbour fluid `nfs` must be empty or the same fluid type (`affectsFlow`); `f = ownHeight(nfs)` (amount/9, float); if `f == 0` and the neighbour block does not block motion and the cell below it is the same fluid with `f2 > 0`: `g = ownHeight(fs) - (f2 - 0.8888889F)`; else if `f > 0`: `g = ownHeight(fs) - f`; accumulate `dx += stepX * g`, `dz += stepZ * g`. If `fs.falling`: for each horizontal dir, if `isSolidFace(neighbour, dir) || isSolidFace(neighbour.above, dir)` -> `vec = normalize(vec) + (0,-6,0)`, stop. Return `normalize(vec)` (zero vector stays zero).
   `isSolidFace`: same fluid -> false; `dir == UP` -> true; `IceBlock` (ice, frosted_ice) -> false; else `isFaceSturdy(FULL)` (reuse `sturdy` of redstone.rs:~340).
2. `push(entity box, kind: Water|Lava, strength: f64) -> (touched, height)` (E.updateFluidHeightAndDoFluidPushing:3100-3149): box deflated 0.001; cells `floor(min)..ceil(max)`; for each cell with the fluid: `top = y + height`; if `top >= minY`: `touched = true`, `e = max(e, top - minY)`; `flow = get_flow`; `if e < 0.4 { flow *= e }`; `sum += flow`; `n += 1`. After the loop: if `|sum| > 0`: `sum /= n`; non-players: `sum = normalize(sum)`; `sum *= strength`; if `|vx| < 0.003 && |vz| < 0.003 && |sum| < 0.0045`: `sum = normalize(sum) * 0.0045`; `vel += sum`. Strengths: water 0.014; lava 0.0023333333333333335 (0.007 when ultraWarm). Store `fluid_height[Water|Lava] = e`.
3. In `tick_items`: call `push(Water)` then `push(Lava)` (E.updateInWaterStateAndDoFluidPushing:1243-1250) at the start (replacing the plain `in_fluid` reads at fluid.rs:516-520, using the stored heights and `touched`), and once more after the move (before the merge/age code, IE:176) with `hasImpulse |= isInWater() || touchedLava`.
4. Use f32 literals where vanilla does (`0.99F`, `0.95F`, `5.0E-4F`, `0.06F`, `0.98F`, `0.6F` friction): compute in f32 and widen, or the positions drift (B6).
5. Tests: a source with a 1-wide trough carries a dropped item 1 block per ~N ticks toward the lower side; item at rest in a level-7 corner gets the 0.0045 kick; item in a waterfall (falling) is pushed down and sideways away from solid faces; lava carries items 0.0023 per tick.

---------------------------------------------------------------------------------------------------------------------------------

## G. Prioritised fix list

| pri | fix | refs | size |
|---|---|---|---|
| P0 | use the real stack size in fluid.rs: pass `Data` (or a `&dyn Fn(&str)->u32`) into `tick_items`/`merge_near`, delete the `stack_max` use at fluid.rs:534; also compare components in `merge_near` (B2) via a callback that reaches `ent_items` | B1, B2, sim.rs:92-96 | S (1-2 h) |
| P0 | `Containers.dropItemStack` semantics for every container spill (random point, 10..30 chunks, triangle motion, delay 0), replacing `Server::pop` for contents in entities.rs:164 and dig.rs:110-111 | B20 | S (2 h) |
| P0 | dropper insertion = `add_item` rules (first empty-or-mergeable slot, double chest compound right-first, worldly faces); interim even before hoppers | C8 | S-M (3 h, shared with hopper port) |
| P0 | comparator: blocked chest reads 0, right-first order, dirty-set notification | C4-C6 | S (2 h) |
| P1 | HOPPER PORT (E1-E4) with ticker order, cooldown quirks, entityInside, double chests, furnace/shulker worldly faces | E | L (2-3 days incl. tests) |
| P1 | fluid push on items: getFlow + push twice per tick + f32 constants | F, A17, B6, B8 | M (1 day) |
| P1 | tick phase order: split `Sim::advance` into block ticks / fluid ticks / events / entities / BE phase; apply `effects()` between block ticks and item ticks; fix `tick n>1` loops to refresh per tick | D1, C6, C11 | M (1 day) |
| P1 | load block-entity Items (and `LootTable`) from region NBT; unpack loot on first access | C2 | M (1 day, loot tables are the long part) |
| P2 | `moveTowardsClosestSpace` + noPhysics move | B11 | S (3 h) |
| P2 | block speed factor (soul sand, honey), stuck multiplier (cobweb, sweet berry, powder snow), slime/bed bounce, `Mth.equal`, 1e-7 move threshold, ItemEntity `getOnPos(0.999999F)` with supporting block | B12, B13 | S-M (4-6 h; needs a small speed/friction table since data-1.21.1.json has none) |
| P2 | cactus / fire entityInside damage, afterburn after lava, no lava damage on the first tick, void removal | B9, B10, B17 | S (3 h) |
| P2 | dispenser behaviours: bucket stack handling and `emptyContents` rules, then the common items (armour, shulker box, fire charge, boats, tnt, bone meal) | A19 | M (1 day for the common set) |
| P2 | bubble columns + entity drag/lift | A16 | M (1 day) |
| P2 | per-tick `hasImpulse` tracking packets for items in fluid / bouncing | B19 | S (2 h) |
| P3 | lava random-tick fire; gamerules `waterSourceConversion`, `lavaSourceConversion`, `doTileDrops` into fluid.rs; waterlogged pass-through when new liquid is a source (A7); piston pushing items; brewing stand/crafter/composter BEs; other analog blocks (C7); chest cat rule | A3, A7, A9, A15, B21, C1, C7 | S-M each |

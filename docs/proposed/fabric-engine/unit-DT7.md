# Unit DT7: catalogue 2 of the differential test, block behaviour (the n1_ scenarios)

Unit DT7 added 117 block-behaviour scenarios to the differential test (scripts/dt/catalogue_n1.py, ids `n1_*`), ran them on the real
Fabric 1.21.1 server and on the Rust server (tools/sim), fixed the cheapest and most widely used causes, and lists every remaining
difference with its cause here.

## The scenarios

One behaviour each, a box of a few blocks, 4-13 steps, each with dumps that change between steps on the real server (checked on
real-20261206-064015 and -072346): redstone components (note blocks, daylight detectors, lamps, copper bulbs, observers in every direction,
comparators reading barrels, furnaces, shulker boxes, dispensers, brewing stands, cakes, composters, cauldrons, end portal frames,
jukeboxes, respawn anchors, beehives, lecterns and through a block, repeaters with short pulses, dust over glowstone, slabs, stairs and
hoppers, pressure plates and tripwire with items, powered rails on slopes, doors, trapdoors, gates, bells), droppers into furnaces,
brewing stands, composters, shulker boxes, jukeboxes and hoppers, dispenser behaviours (powder snow, bone meal on crops, berries and
stems, flint and steel on campfires and candles, glass bottles on water and beehives, shears on beehives, boats, minecarts, honeycomb,
fire charges, a golem, arrows into a target), pistons (block entities, glazed terracotta, water, destroyed blocks, slime and honey, a
broken head), sculk sensors, fluids (basalt, water breaking redstone and plants, sponges with kelp, source formation, lava fire,
waterlogged stairs), supports (scaffolding, stalactites, torches, rails, carpets, plates, doors, beds, banners, signs, hanging signs,
ladders, vines, cane, chorus, bamboo, snow, leaf decay) and random ticks (every crop, stems with fruit, cocoa, wart, berries,
torchflower, pitcher, bamboo, kelp, vines, cave vines, weeping and twisting vines, chorus flowers, mushrooms, mycelium, grass, farmland,
copper, amethyst, dripstone, turtle eggs) and the cooking blocks (composter with hoppers, campfires, furnaces with three fuels, smoker,
blast furnace, brewing stand).

## Fixed (tools/sim)

- Commands: a block argument's tag (`name[props]{nbt}`) no longer breaks the state (dispensers lost their facing, furnaces and barrels
  were not placed at all); BlockInput.place loads the container's Items and, for furnaces, BurnTime / CookTime / CookTimeTotal (a total
  of 0 never smelts, as in vanilla); `data merge block` calls setChanged (comparators); `summon minecraft:item ... {Item:{...}}`
  (ItemEntity(EntityType, Level) and Entity.load: Motion, Rotation, Health, Fire all 0). serve/dt7.rs.
- Block.dropResources through the loot tables (empty tool) instead of the first table drop: a door drops one item, leaves their saplings
  and sticks on their random sequences (serve/entities.rs Effect::Drop).
- Supports and shapes (support.rs, a child of redstone.rs): TorchBlock, WallTorchBlock, LadderBlock, CarpetBlock, SnowLayerBlock,
  BannerBlock / WallBannerBlock, StandingSignBlock / WallSignBlock (BlockState.isSolid from the collision bounds),
  CeilingHangingSignBlock, BedBlock, VineBlock.updateShape; FenceBlock.connectsTo (gates across), StairBlock.getStairsShape;
  ChorusPlantBlock / ChorusFlowerBlock canSurvive with their 1-tick destroy; SpongeBlock.tryAbsorbWater (breadthFirstTraversal depth 6,
  65 cells, kelp and seagrass dropped); ComposterBlock onPlace / tick (level 7 -> 8 after 20 ticks).
- Dispensers: flint and steel lights campfires, candles and candle cakes; shears and glass bottles on a full beehive (honeycomb x3 /
  honey bottle, level reset); glass bottles on water (water potion); honeycomb waxing (thrown when nothing to wax); powder snow buckets;
  a carved pumpkin completing a golem (CarvedPumpkinBlock.canSpawnGolem, setBlock 3). DefaultDispenseItemBehavior.consumeWithRemainder.
- Arrows call TargetBlock.onProjectileHit (the face from the hit point).
- Random ticks (plants.rs): PitcherCropBlock.randomTick / grow, BuddingAmethystBlock.randomTick, WeatheringCopper (ChangeOverTimeBlock:
  the Manhattan-4 neighbour ages), MushroomBlock.randomTick (spreading walk), ChorusFlowerBlock.randomTick (grow up, branch, die),
  VineBlock.randomTick (sideways, around corners, up and down).
- PistonBaseBlock.triggerEvent's two sound pitches draw from Level.random (found by the draw trace of n1_piston_destroy: the real
  server's drops came before one extra draw the Rust side never made).

## Remaining differences and their causes

100 of the 117 scenarios behave the same at every step (report-20261206-074203; first run 54). The 17 that differ, with the first
differing step:

| scenario | cause |
|---|---|
| n1_brewing | step 1: not implemented: BrewingStandBlockEntity (serverTick, brewing, has_bottle_* from Items); the stand is no container on the Rust server |
| n1_campfire_cook | step 1: not implemented: CampfireBlockEntity.cookTick (Items, CookingTimes, the result popped out) |
| n1_comp_brewing | step 2: not implemented: the brewing stand as a container (its Items tag and comparator reading) |
| n1_comp_jukebox | step 2: not implemented: JukeboxBlockEntity (RecordItem tag, JukeboxSongPlayer, the comparator output) |
| n1_comp_lectern | step 2: not implemented: LecternBlockEntity's tag (Book, Page) and data merge on it; the comparator reads no page |
| n1_composter_hopper | step 1: not implemented: ComposterBlock.getContainer (WorldlyContainerHolder: InputContainer / OutputContainer) for hoppers (hopper.rs) |
| n1_disp_boat | step 8: entities (unit DT8): the dispensed boat's floating on water (Boat.floatBoat / getWaterLevelAbove) moves it differently |
| n1_disp_fire_charge | step 3: entities (unit DT8): the dispenser's SmallFireball (the fire charge behaviour) is not modelled; the item is thrown |
| n1_dripstone_fall | step 2: not implemented: PointedDripstoneBlock.updateShape's 2-tick tick and spawnFallingStalactite (falling stalactites, onBrokenAfterFall) |
| n1_dropper_brewing | step 2: not implemented: the brewing stand as a container (the dropper throws the blaze powder) |
| n1_dropper_composter | step 2: not implemented: ComposterBlock.InputContainer for droppers (the dropper throws the seeds) |
| n1_dropper_jukebox | step 2: not implemented: JukeboxBlockEntity as a ContainerSingleItem (the dropper throws the disc) |
| n1_dropper_shulker | step 10: cause not found: the real server removes the refused shulker box item from the dropper (count 2 -> 1, no entity, the shulker box unchanged) while DropperBlock.dispenseFrom and ShulkerBoxBlockEntity.canPlaceItemThroughFace keep it; suspect Fabric API's transfer mixins on the dropper |
| n1_piston_destroy | step 2: not implemented: PistonMovingBlockEntity.moveCollidedEntities (moving blocks push entities: the torch's item is pushed to x = 3.635); the draws are identical (DT_TRACE) |
| n1_rt_dripstone | step 3: not implemented: PointedDripstoneBlock.randomTick growth (growStalactiteOrStalagmiteIfPossible, maybeTransferFluid; 2 nextFloat + nextBoolean a tick) |
| n1_rt_kelp | step 2: a fluid tick at the grown kelp head the real server does not have at that step (GrowingPlantHeadBlock growth into water with KelpBlock's scheduled water tick); not traced |
| n1_water_breaks_plants | step 4: the fluid's WaterFluid.beforeDestroyingBlock pops the block's first table drop (fluid.rs drop_block), not its loot table: ripe wheat drops seeds only; the loot table needs the server (Effect::Drop would pop after the random ticks) |

Order of work for the next unit, by reach: the containers the Rust server lacks (brewing stand, campfire, jukebox, lectern, composter
as a WorldlyContainerHolder: 8 scenarios), pistons pushing entities, fluid drops through the loot tables (needs the drop popped inside the
fluid phase), falling and growing dripstone.

host_sim (rust/aipbot): see the finish check of the report; block drops now come from the loot tables (Block.dropResources), and pistons
draw their two sound pitches from Level.random, both vanilla behaviour the bot worlds may reach.

## Tests

`cargo test dtb` in tools/sim (serve/dtb_tests.rs): block entity tags and data merge reaching a comparator, state properties before a tag,
fence-to-gate and stairs shapes, popped supports (torches, ladders, vines, snow, banners, signs), bed halves and door loot, chorus
breaking bottom up, the sponge, the composter's ready tick, a summoned item, an arrow powering a target, pitcher and amethyst growth, copper and mushrooms, chorus
flowers, vines;
the values are the real server's dumps.

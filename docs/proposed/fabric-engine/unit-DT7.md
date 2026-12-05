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
- Random ticks: PitcherCropBlock.randomTick / grow, BuddingAmethystBlock.randomTick.
- PistonBaseBlock.triggerEvent's two sound pitches draw from Level.random (found by the draw trace of n1_piston_destroy: the real
  server's drops came before one extra draw the Rust side never made).

## Remaining differences and their causes

RESULTS_PLACEHOLDER

## Tests

`cargo test dtb` in tools/sim (serve/dtb_tests.rs): block entity tags and data merge reaching a comparator, state properties before a tag,
fence-to-gate and stairs shapes, popped supports (torches, ladders, vines, snow, banners, signs), bed halves and door loot, chorus
breaking bottom up, the sponge, the composter's ready tick, a summoned item, an arrow powering a target, pitcher and amethyst growth;
the values are the real server's dumps.

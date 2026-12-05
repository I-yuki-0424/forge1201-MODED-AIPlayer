# Unit DT2: crafter, bone meal and tree growth on the Rust server (differential-test scenarios cr_crafter, ds_dispense_bonemeal, pl_item_use, rt_sapling)

Unit DT2 of TASK-20261203-089 made the four differential-test scenarios it owns behave like the real Fabric 1.21.1 server at every step
(`scripts/dt/check.sh cr_crafter ds_dispense_bonemeal pl_item_use rt_sapling`); this page says what now matches vanilla, what does not, and
the tests.

## What matches vanilla now

- **Crafter** (`tools/sim/src/serve/crafter.rs`): CrafterBlock.dispenseFrom on the scheduled tick (components.rs keeps TRIGGERED /
  CRAFTING and the 4-tick schedule): the 3x3 grid's recipe through craft.rs, CRAFTING on with craftingTicksRemaining 6, the result and each
  remainder through dispenseItem (HopperBlockEntity.addItem into the container in front, one at a time into a crafter or when the stack
  exceeds the container's limit; the rest by DefaultDispenseItemBehavior.spawnItem with Level.random), one item of every filled slot used,
  setChanged. CrafterBlockEntity.serverTick counts down and turns CRAFTING off with flags 3; getRedstoneSignal for comparators; the saved
  keys crafting_ticks_remaining, disabled_slots, triggered. The crafter keeps Items like any container (`container_of`).
- **Features on the live level** (`tools/sim/src/grow.rs`): the world generation's feature code (wg/feature: tree.rs, features.rs) runs
  on a World window copied from the live cells around the origin; Level.random is handed to it as the LegacyRandomSource it is (the LCG
  state) and taken back; the feature's writes are replayed in order with vanilla's flags (19 for TreeFeature, 2 for SimpleBlockFeature
  and DoublePlantBlock.placeAt); StructureTemplate.updateShapeAtEdge's faces are replayed against the live blocks, so the leaves at the
  tree's edge schedule their distance tick as on a ServerLevel (TreeFeature.updateLeaves leaves some distances one too high; the ticks
  correct them, which is what the real server showed).
- **TreeGrower.growTree** with every 1.21.1 grower (oak, spruce, birch, jungle, acacia, cherry, dark oak, mangrove, azalea): the mega
  2x2 search, getConfiguredFeature's float (also drawn when secondaryChance is 0), hasFlowers -> the bee trees, the cell's fluid block
  before the feature and the sapling back on failure; SaplingBlock.advanceTree from the random tick and from bone meal.
- **Bone meal** (`tools/sim/src/bonemeal.rs`, `serve/item_use.rs`): BoneMealItem.useOn and the dispenser's OptionalDispenseItemBehavior
  (growCrop, else growWaterPlant); GrassBlock.performBonemeal (128 walks, short grass grown on, the biome's first flower feature one time
  in 8, else grass_bonemeal), TallGrassBlock, SaplingBlock (nextFloat < 0.45), CropBlock (BeetrootBlock / 3, TorchflowerCropBlock 1),
  StemBlock (the random tick at age 7), SweetBerryBushBlock, CocoaBlock, growWaterPlant's seagrass; DoublePlantBlock.updateShape for the
  tall plants on soil.
- **HoeItem.useOn**: grass, dirt path and dirt to farmland, coarse dirt to dirt (air above, not from below; flags 11; one damage).
- **FlintAndSteelItem.useOn** draws the sound's pitch from Level.random (the fire's tick delay in pl_item_use came one draw early);
  **PrimedTnt** keeps Entity.fallDistance (checkFallDamage, reset on the ground and in water) and saves it.
- **The runner** (tools/dt-mod): a scenario starts only when chunks -2..2 all tick. At tick rate 200 the first scenarios of a run ticked
  13 of 25 chunks (4n - 1 = 51 Level.random draws a tick instead of 99), found by inverting the LCG from the crafted ingot's motion:
  the real stream was 144 = 3 x 48 draws behind at the craft.

## Differences that remain (not in these scenarios)

- The crafter's menu (CrafterMenu, toggling slots: a player gets the 3x3 dispenser menu), a hopper's CrafterBlockEntity.canPlaceItem rule
  (smallerStackExist), the recipe cache.
- Bone meal on mushrooms, fungi, nylium, moss, azalea, big dripleaf, glow berries, vines, mangrove propagules, pitcher crops, pink petals,
  sea pickles, kelp, bamboo and tall flowers; growWaterPlant's corals in warm oceans.
- The beehive decorator's bees (the hive is placed empty); rooted dirt tilling (the hanging roots drop).
- Blocks destroyed by a shape update (e.g. the lower half of tall grass) drop the server's table drop, not their loot table (pre-existing).

## Tests

`cargo test dtg` in tools/sim (8): Level.random through a feature and back, TreeGrower's choice, a birch grown on the live level (the
leaves' ticks bring every leaf beside the trunk to 1; a sapling under a ceiling stays), plains' flower feature, the crafter crafting on a
pulse and into a chest, hoe tilling, bone meal's sapling draw. u10fam_find_flower_order places its sunflower as DoublePlantBlock.placeAt
does. host_sim (rust/aipbot) passes unchanged.

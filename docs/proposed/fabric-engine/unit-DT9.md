# Unit DT9: the block scenarios of the differential test made identical in strict mode (the n1_ ids of KNOWN_DIFF.txt)

Unit DT9 took the 25 block scenarios (`n1_*`) that unit DT7 left in tools/sim/dt/KNOWN_DIFF.txt and made 23 of them behave like the real
Fabric 1.21.1 server at every step in strict mode (`STRICT=1`: NBT keys only one side writes count). Real run: real-20261206-094301; the
228 scenarios outside KNOWN_DIFF.txt were all identical afterwards (report-20261206-103214 and -103621, fresh real runs).

## What now matches vanilla (tools/sim)

- Block entities (serve/dt9.rs, hooks in containers.rs, hopper.rs, save.rs, save_keys.rs, dt7.rs, craft.rs, commands.rs, entities.rs,
  components.rs):
  - BrewingStandBlockEntity: serverTick (blaze powder fuel 20, brewTime 400 with the ingredient kept, doBrew through PotionBrewing's
    vanilla potion and container mixes with the ingredient's remainder, has_bottle_0..2 with flags 2 on the first tick and on change),
    the stand as a 5-slot container (menu kind Brewing; comparators), the hopper rules per slot and face (up: ingredient, sides: bottles
    and fuel, down: bottles and a glass bottle from the ingredient slot), BrewTime and Fuel loaded and saved.
  - CampfireBlockEntity: cookTick (a tag without CookingTotalTimes cooks at the first tick, as on the real server), cooldownTick, the
    result through Containers.dropItemStack, BLOCK_CHANGE, setChanged's comparator update; Items, CookingTimes, CookingTotalTimes.
  - JukeboxBlockEntity + JukeboxSongPlayer: setTheItem (has_record with flags 2, BLOCK_CHANGE, play / stop, updateNeighborsAt and
    setChanged), the song length + 20 ticks, every 20 ticks JUKEBOX_PLAY and the particles' Level.random.nextInt(4), signal 15 while
    playing (Rs.playing), the comparator output of the song, a ContainerSingleItem for droppers and hoppers; RecordItem and
    ticks_since_song_started. Clearable.tryClear by setblock does not tell the comparator (it keeps its reading, as on the real server).
  - LecternBlockEntity: Book (writable_book_content kept as WritableBookContent's {raw: ...} pages) and Page, getRedstoneSignal, data
    merge (no page-turn pulse), clearContent's resetBookState.
  - ComposterBlock.getContainer: InputContainer (up, compostables, the chance from Level.random), OutputContainer (down, bone meal,
    empty), EmptyContainer at level 7; a dropper beside it neither inserts nor throws.
  - Saved keys: beehives (bees with the occupants' entity_data minus IGNORED_BEE_TAGS, flower_pos), signs and hanging signs (front_text,
    back_text, is_waxed), sculk and calibrated sculk sensors (last_vibration_frequency, listener: the selector's candidate and tick, the
    vibration in travel, event_delay); HopperBlockEntity.loadAdditional sets TransferCooldown from a tag (0 when absent).
- PistonMovingBlockEntity.moveCollidedEntities for item entities (push.rs): getMovementArea, getMovement, min(step) + 0.01,
  Entity.move(PISTON) with limitPistonMovement and NOCLIP; MovingPistonBlock.getCollisionShape in the item collisions (fluid.rs).
- PointedDripstoneBlock (dripstone.rs): updateShape schedules the tick (stalactite 2, stalagmite 1; a waiting stalactite keeps its state),
  tick (spawnFallingStalactite with the tip's setHurtsEntities(max(1 + dy, 6), 40), a stalagmite destroyed), randomTick
  (maybeTransferFluid: cauldron tick, mud to clay; growStalactiteOrStalagmiteIfPossible with nextFloat / nextBoolean, merged tips);
  a falling dripstone that cannot survive where it lands breaks into its item (gravity.rs).
- WaterFluid.beforeDestroyingBlock drops through the block's loot table (Effect::Drop right after the fluid tick; nothing between draws
  from Level.random).
- GrowingPlantHeadBlock / BodyBlock.updateShape: kelp schedules no water tick when it converts (the extra fluid tick of n1_rt_kelp).
- n1_dropper_shulker: the real server's lost shulker box is vanilla, not Fabric API: the dropper's setItem (RandomizableContainerBlockEntity)
  calls limitSize(getMaxStackSize(stack)), so the refused overstacked stack of 2 goes back as 1. Fabric API 0.116.18's DropperBlockMixin
  (read with javap) injects before DISPENSE_BEHAVIOUR.dispense, i.e. only where HopperBlockEntity.getContainerAt found no container.

## What remains (KNOWN_DIFF.txt)

- n1_disp_boat (step 8): Boat.floatBoat / getWaterLevelAbove, entity physics (unit DT8's area); not attempted.
- n1_disp_fire_charge (step 3): the dispenser's SmallFireball entity is not modelled; not attempted.

Not modelled (documented in the files): block entities of a loaded world keep their saved tags and do not tick; players' use of these
blocks (placing food, inserting a disc by hand, turning pages); a jukebox's canTakeItem (the hopper needs an empty slot); a vibration's
source UUID; BrewingStandMenu.quickMoveStack (the generic container rule is used); pushed mobs and players, slime launching,
moveStuckEntities, fixEntityWithinPistonBase; other dispense paths' setItem limit; state left at a cell whose block was removed by
other means than tryClear.

host_sim (rust/aipbot): unchanged, passes.

## Tests

`cargo test dt9` in tools/sim (serve/dt9_tests.rs, 16 tests, values from the real server's dumps): potion mixes and songs, brewing,
the brewing stand's comparator, campfire cooking, jukebox comparator and dropper, lectern pages, composter containers, saved keys,
the hopper tag's cooldown, water drops, kelp's water ticks, pistons pushing items, falling and growing dripstone, the dropper's stack
limit. fluid.rs's torch test now asks for the Effect::Drop.

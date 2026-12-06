"""Catalogue 2: block behaviour (unit DT7, docs/proposed/fabric-engine/dt.md). Called by catalogue.py; every id starts with n1_."""
M = "minecraft:"
def add(sc, T, R):
    B = [0, -1, 0, 7, 4, 7]
    def it(slot, iid, n=1, extra=""):
        return '{Slot:%db,id:"minecraft:%s",count:%d%s}' % (slot, iid, n, extra)
    def items(*xs): return "{Items:[" + ",".join(xs) + "]}"
    ON, OFF = R("setblock 0 0 3 minecraft:redstone_block"), R("setblock 0 0 3 minecraft:air")
    pulse2 = [ON, T(5), OFF, T(2), ON, T(5), OFF, T(20)]
    # ---------------- redstone components ----------------
    sc("n1_noteblock_instrument", "A note block on stone: its instrument follows the block placed below it (NoteBlock.updateShape on the Y axis).", B,
       ["setblock 2 0 2 minecraft:note_block"],
       [R("setblock 2 -1 2 minecraft:oak_planks"), T(1), R("setblock 2 -1 2 minecraft:sand"), T(1), R("setblock 2 -1 2 minecraft:gold_block"), T(1), R("setblock 2 1 2 minecraft:zombie_head"), T(1)])
    sc("n1_noteblock_power", "A note block powered and unpowered by a redstone block (powered property, the note played).", B,
       ["setblock 1 0 3 minecraft:note_block[note=5]"], pulse2)
    sc("n1_daylight", "A daylight detector at several times of day (DaylightDetectorBlock.updateSignalStrength every 20 game ticks).", B,
       ["setblock 2 0 2 minecraft:daylight_detector"],
       [T(20), R("time set 11500"), T(20), R("time set 12800"), T(20), R("time set 18000"), T(20), R("time set 23500"), T(20)])
    sc("n1_daylight_inverted", "An inverted daylight detector at several times of day.", B,
       ["setblock 2 0 2 minecraft:daylight_detector[inverted=true]"],
       [T(20), R("time set 12500"), T(20), R("time set 14000"), T(20), R("time set 18000"), T(20)])
    sc("n1_lamp_off_delay", "A redstone lamp turns on at once and off 4 ticks after its power goes (RedstoneLampBlock.tick).", B,
       ["setblock 1 0 3 minecraft:redstone_lamp"], [ON, T(1), OFF, T(1), T(1), T(1), T(1), T(2)])
    sc("n1_copper_bulb", "A copper bulb toggling on each rising edge of its power (CopperBulbBlock.checkAndFlip), a comparator reading it.", B,
       ["setblock 1 0 3 minecraft:copper_bulb", "setblock 2 0 3 minecraft:comparator[facing=west]", "setblock 3 0 3 minecraft:redstone_wire"],
       [ON, T(2), OFF, T(2), ON, T(2), OFF, T(2)])
    sc("n1_observer_up", "An observer facing up into a block changed by commands, a lamp below it.", B,
       ["setblock 3 1 3 minecraft:observer[facing=up]", "setblock 3 0 3 minecraft:redstone_lamp"],
       [R("setblock 3 2 3 minecraft:oak_planks"), T(1), T(1), T(1), T(4), R("setblock 3 2 3 minecraft:air"), T(1), T(4)])
    sc("n1_observer_down", "An observer facing down, a lamp above it.", B,
       ["setblock 3 2 3 minecraft:observer[facing=down]", "setblock 3 3 3 minecraft:redstone_lamp"],
       [R("setblock 3 1 3 minecraft:oak_planks"), T(1), T(1), T(1), T(4), R("setblock 3 1 3 minecraft:air"), T(1), T(4)])
    sc("n1_observer_chain_x", "Four observers in a line facing west, each watching the next: the pulse runs east 2 ticks per observer.", B,
       ["fill 2 0 3 5 0 3 minecraft:observer[facing=west]", "setblock 6 0 3 minecraft:redstone_lamp"],
       [R("setblock 1 0 3 minecraft:oak_planks"), T(1), T(1), T(1), T(1), T(1), T(1), T(1), T(1), T(6)])
    sc("n1_observer_chain_z", "Four observers in a line facing south, the pulse running north.", B,
       ["fill 3 0 2 3 0 5 minecraft:observer[facing=south]", "setblock 3 0 1 minecraft:redstone_lamp"],
       [R("setblock 3 0 6 minecraft:oak_planks"), T(1), T(1), T(1), T(1), T(1), T(1), T(1), T(1), T(6)])
    def comp(id, doc, place, changes):
        sc(id, doc, B, ["setblock 2 0 3 minecraft:comparator[facing=north]", "fill 2 0 4 2 0 6 minecraft:redstone_wire"],
           [T(2), R(*place), T(2), T(2)] + [s for c in changes for s in (R(c), T(3))])
    comp("n1_comp_barrel", "A comparator reading a barrel set with items, then changed by data merge (setChanged).",
         ["setblock 2 0 2 minecraft:barrel" + items(it(0, "stone", 64))], ['data merge block 2 0 2 ' + items(it(0, "stone", 64), it(1, "stone", 64), it(2, "dirt", 64), it(3, "dirt", 64))])
    comp("n1_comp_furnace", "A comparator reading a furnace's three slots.",
         ["setblock 2 0 2 minecraft:furnace" + items(it(0, "cobblestone", 32))], ['data merge block 2 0 2 ' + items(it(0, "cobblestone", 64), it(2, "stone", 64))])
    comp("n1_comp_shulker", "A comparator reading a shulker box (27 slots).",
         ["setblock 2 0 2 minecraft:shulker_box" + items(it(0, "stone", 64), it(1, "stone", 64))], ['data merge block 2 0 2 ' + items(*[it(i, "stone", 64) for i in range(14)])])
    comp("n1_comp_dispenser", "A comparator reading a dispenser (9 slots) and a single unstackable item.",
         ["setblock 2 0 2 minecraft:dispenser[facing=up]" + items(it(0, "iron_sword", 1))], ['data merge block 2 0 2 ' + items(*[it(i, "stone", 64) for i in range(5)])])
    comp("n1_comp_brewing", "A comparator reading a brewing stand (5 slots).",
         ["setblock 2 0 2 minecraft:brewing_stand" + items(it(3, "nether_wart", 64))], ['data merge block 2 0 2 ' + items(it(3, "nether_wart", 64), it(4, "blaze_powder", 64))])
    comp("n1_comp_cake", "A comparator reading a cake's bites.", ["setblock 2 0 2 minecraft:cake"],
         ["setblock 2 0 2 minecraft:cake[bites=3]", "setblock 2 0 2 minecraft:cake[bites=6]"])
    comp("n1_comp_composter", "A comparator reading a composter's level.", ["setblock 2 0 2 minecraft:composter[level=3]"],
         ["setblock 2 0 2 minecraft:composter[level=7]", "setblock 2 0 2 minecraft:composter[level=8]"])
    comp("n1_comp_cauldron", "A comparator reading water, lava and powder snow cauldrons.", ["setblock 2 0 2 minecraft:water_cauldron[level=1]"],
         ["setblock 2 0 2 minecraft:water_cauldron[level=3]", "setblock 2 0 2 minecraft:lava_cauldron", "setblock 2 0 2 minecraft:powder_snow_cauldron[level=2]", "setblock 2 0 2 minecraft:cauldron"])
    comp("n1_comp_end_frame", "A comparator reading an end portal frame with and without an eye.", ["setblock 2 0 2 minecraft:end_portal_frame"],
         ["setblock 2 0 2 minecraft:end_portal_frame[eye=true]"])
    comp("n1_comp_jukebox", "A comparator reading a jukebox given a disc in its NBT.",
         ['setblock 2 0 2 minecraft:jukebox[has_record=true]{RecordItem:{id:"minecraft:music_disc_cat",count:1}}'], ["setblock 2 0 2 minecraft:jukebox"])
    comp("n1_comp_anchor", "A comparator reading a respawn anchor's charges.", ["setblock 2 0 2 minecraft:respawn_anchor[charges=1]"],
         ["setblock 2 0 2 minecraft:respawn_anchor[charges=3]", "setblock 2 0 2 minecraft:respawn_anchor[charges=4]"])
    comp("n1_comp_beehive", "A comparator reading a beehive's honey level.", ["setblock 2 0 2 minecraft:beehive[honey_level=2]"],
         ["setblock 2 0 2 minecraft:beehive[honey_level=5]"])
    comp("n1_comp_lectern", "A comparator reading a lectern's page, the page changed by data merge.",
         ['setblock 2 0 2 minecraft:lectern[has_book=true]{Book:{id:"minecraft:writable_book",count:1,components:{"minecraft:writable_book_content":{pages:["a","b","c","d","e"]}}},Page:1}'],
         ["data merge block 2 0 2 {Page:4}"])
    sc("n1_comp_through_block", "A comparator reading a chest through a solid block, the block then replaced by glass.", B,
       ["setblock 2 0 2 minecraft:stone", "setblock 2 0 3 minecraft:comparator[facing=north]", "fill 2 0 4 2 0 6 minecraft:redstone_wire"],
       [R("setblock 2 0 1 minecraft:chest" + items(*[it(i, "stone", 64) for i in range(9)])), T(3), R("setblock 2 0 2 minecraft:glass"), T(3), R("setblock 2 0 2 minecraft:stone"), T(3)])
    sc("n1_repeater_pulse", "Two-tick observer pulses into repeaters of delay 2, 3 and 4 (pulses shorter than the delay are lengthened).", B,
       ["setblock 1 0 1 minecraft:observer[facing=north]", "setblock 3 0 1 minecraft:observer[facing=north]", "setblock 5 0 1 minecraft:observer[facing=north]",
        "setblock 1 0 2 minecraft:repeater[facing=north,delay=2]", "setblock 3 0 2 minecraft:repeater[facing=north,delay=3]", "setblock 5 0 2 minecraft:repeater[facing=north,delay=4]",
        "setblock 1 0 3 minecraft:redstone_lamp", "setblock 3 0 3 minecraft:redstone_lamp", "setblock 5 0 3 minecraft:redstone_lamp"],
       [R("fill 1 0 0 5 0 0 minecraft:oak_planks"), T(1), T(1), T(1), T(1), T(1), T(1), T(1), T(1), T(1), T(6)])
    sc("n1_repeater_chain_pulse", "A two-tick pulse through a chain of repeaters of delay 3, 1, 4.", B,
       ["setblock 1 0 3 minecraft:observer[facing=west]", "setblock 2 0 3 minecraft:repeater[facing=west,delay=3]", "setblock 3 0 3 minecraft:repeater[facing=west,delay=1]",
        "setblock 4 0 3 minecraft:repeater[facing=west,delay=4]", "setblock 5 0 3 minecraft:redstone_lamp"],
       [R("setblock 0 0 3 minecraft:oak_planks"), T(2), T(2), T(2), T(2), T(2), T(2), T(2), T(8)])
    sc("n1_dust_glowstone", "Dust climbing a glowstone block and coming down its far side, into a lamp.", B,
       ["setblock 1 0 3 minecraft:redstone_wire", "setblock 2 0 3 minecraft:glowstone", "setblock 2 1 3 minecraft:redstone_wire", "setblock 3 0 3 minecraft:redstone_wire", "setblock 4 0 3 minecraft:redstone_lamp"],
       [ON, T(1), T(2), OFF, T(1), T(5)])
    sc("n1_dust_slab_stairs", "Dust on a top slab and upside-down stairs stepping up, into a lamp.", B,
       ["setblock 1 0 3 minecraft:redstone_wire", "setblock 2 0 3 minecraft:smooth_stone_slab[type=top]", "setblock 2 1 3 minecraft:redstone_wire",
        "setblock 3 1 3 minecraft:oak_stairs[half=top,facing=east]", "setblock 3 2 3 minecraft:redstone_wire", "setblock 4 2 3 minecraft:redstone_lamp"],
       [ON, T(1), T(2), OFF, T(1), T(5)])
    sc("n1_dust_hopper", "Dust over a hopper (transparent to dust going down), into a lamp.", B,
       ["setblock 1 0 3 minecraft:redstone_wire", "setblock 2 0 3 minecraft:hopper", "setblock 2 1 3 minecraft:redstone_wire", "setblock 3 0 3 minecraft:redstone_wire", "setblock 4 0 3 minecraft:redstone_lamp"],
       [ON, T(1), T(2), OFF, T(1), T(5)])
    sc("n1_plate_wood_item", "A wooden pressure plate pressed by a dropped item and released 20 ticks after it is gone.", B,
       ["setblock 2 0 2 minecraft:oak_pressure_plate", "setblock 2 0 3 minecraft:redstone_lamp"],
       [R('summon minecraft:item 2.5 0.3 2.5 {Item:{id:"minecraft:stone",count:1}}'), T(1), T(5), T(10), R("kill @e[type=minecraft:item]"), T(10), T(15), T(10)])
    sc("n1_plate_weighted", "Light and heavy weighted plates counting item entities (getEntityCount, not stack sizes).", B,
       ["setblock 2 0 2 minecraft:light_weighted_pressure_plate", "setblock 5 0 2 minecraft:heavy_weighted_pressure_plate"],
       [R('summon minecraft:item 2.5 0.3 2.5 {Item:{id:"minecraft:stone",count:5}}', 'summon minecraft:item 2.3 0.3 2.6 {Item:{id:"minecraft:dirt",count:1}}',
          'summon minecraft:item 2.6 0.3 2.3 {Item:{id:"minecraft:sand",count:1}}', 'summon minecraft:item 5.5 0.3 2.5 {Item:{id:"minecraft:stone",count:64}}'),
        T(1), T(10), T(10), R("kill @e[type=minecraft:item]"), T(10), T(10), T(10)])
    sc("n1_tripwire_item", "A tripwire between two hooks set by commands, an item dropped on the string and removed.", B,
       ["setblock 0 0 1 minecraft:stone", "setblock 6 0 1 minecraft:stone", "fill 2 0 1 4 0 1 minecraft:tripwire[east=true,west=true]",
        "setblock 1 0 1 minecraft:tripwire_hook[facing=east]", "setblock 5 0 1 minecraft:tripwire_hook[facing=west]"],
       [T(2), R('summon minecraft:item 3.5 0.3 1.5 {Item:{id:"minecraft:stone",count:1}}'), T(1), T(5), R("kill @e[type=minecraft:item]"), T(5), T(10)])
    sc("n1_rail_slope_powered", "Powered rails up a slope lit by a redstone block (PoweredRailBlock.findPoweredRailSignal on ascending rails).", B,
       ["fill 1 0 3 2 0 3 minecraft:powered_rail[shape=east_west]", "setblock 3 0 3 minecraft:powered_rail[shape=ascending_east]", "fill 4 0 3 6 0 3 minecraft:stone",
        "fill 4 1 3 6 1 3 minecraft:powered_rail[shape=east_west]"], [ON, T(2), OFF, T(2), ON, T(2)])
    sc("n1_door_signal", "An oak door and an iron door opened and closed by a redstone block.", B,
       ["setblock 1 0 2 minecraft:oak_door[half=lower,facing=north]", "setblock 1 1 2 minecraft:oak_door[half=upper,facing=north]",
        "setblock 1 0 4 minecraft:iron_door[half=lower,facing=south]", "setblock 1 1 4 minecraft:iron_door[half=upper,facing=south]"], pulse2)
    sc("n1_trapdoor_signal", "Oak and iron trapdoors opened by a redstone block.", B,
       ["setblock 1 0 2 minecraft:oak_trapdoor[facing=north]", "setblock 1 0 4 minecraft:iron_trapdoor[facing=south,half=top]"], pulse2)
    sc("n1_gate_signal", "A fence gate opened by a redstone block, a fence beside it.", B,
       ["setblock 1 0 2 minecraft:oak_fence_gate[facing=north]", "setblock 1 0 4 minecraft:spruce_fence_gate[facing=east]", "setblock 2 0 2 minecraft:oak_fence"], pulse2)
    sc("n1_bell_signal", "A floor bell and a wall bell rung by a redstone block (BellBlock.neighborChanged, powered).", B,
       ["setblock 1 0 2 minecraft:bell[attachment=floor,facing=north]", "setblock 1 0 4 minecraft:bell[attachment=single_wall,facing=east]"], pulse2)
    # ---------------- droppers ----------------
    def drop(id, doc, setup, contents, extra=()):
        sc(id, doc, B, ["setblock 1 0 3 minecraft:dropper[facing=east]" + items(*contents)] + list(setup), [ON, T(5), OFF, T(2), ON, T(5), OFF, T(2), ON, T(5), OFF, T(20)] + list(extra))
    drop("n1_dropper_furnace", "Droppers feeding a furnace from the side (fuel slot) and from above (input slot): it starts smelting.",
         ["setblock 2 0 3 minecraft:furnace", "setblock 2 1 3 minecraft:dropper[facing=down]" + items(it(0, "raw_iron", 4)), "setblock 1 1 3 minecraft:redstone_lamp"], [it(0, "coal", 4)])
    drop("n1_dropper_brewing", "A dropper feeding blaze powder into a brewing stand's side (fuel slot).", ["setblock 2 0 3 minecraft:brewing_stand"], [it(0, "blaze_powder", 4)])
    drop("n1_dropper_composter", "A dropper feeding seeds into a composter (ComposterBlock.InputContainer, chance from Level.random).", ["setblock 2 0 3 minecraft:composter"], [it(0, "wheat_seeds", 16), it(1, "melon_slice", 16)])
    drop("n1_dropper_shulker", "A dropper feeding a shulker box: stone goes in, a shulker box item is refused.", ["setblock 2 0 3 minecraft:shulker_box"], [it(0, "stone", 8), it(1, "shulker_box", 2)])
    drop("n1_dropper_jukebox", "A dropper feeding a music disc into a jukebox (a container in 1.21).", ["setblock 2 0 3 minecraft:jukebox"], [it(0, "music_disc_cat", 1), it(1, "music_disc_13", 1)])
    drop("n1_dropper_hopper", "A dropper feeding a hopper from its side, the hopper passing on into a chest.", ["setblock 2 0 3 minecraft:hopper[facing=down]", "setblock 2 -1 3 minecraft:chest"], [it(0, "stone", 8)])
    # ---------------- dispensers ----------------
    def disp(id, doc, setup, contents, steps=None, face="east"):
        sc(id, doc, B, ["setblock 1 0 3 minecraft:dispenser[facing=%s]" % face + items(*contents)] + list(setup), steps or pulse2 + [ON, T(5), OFF, T(20)])
    disp("n1_disp_powder_snow", "A dispenser placing powder snow from a bucket and taking it back.", [], [it(0, "powder_snow_bucket", 1)])
    disp("n1_disp_bm_carrot", "A dispenser using bone meal on carrots (CropBlock.performBonemeal with Level.random).",
         ["setblock 2 -1 3 minecraft:farmland[moisture=7]", "setblock 2 0 3 minecraft:carrots"], [it(0, "bone_meal", 8)])
    disp("n1_disp_bm_berry", "A dispenser using bone meal on a sweet berry bush.", ["setblock 2 -1 3 minecraft:grass_block", "setblock 2 0 3 minecraft:sweet_berry_bush"], [it(0, "bone_meal", 8)])
    disp("n1_disp_bm_stem", "A dispenser using bone meal on a melon stem.", ["setblock 2 -1 3 minecraft:farmland[moisture=7]", "setblock 2 0 3 minecraft:melon_stem", "fill 3 -1 2 3 -1 4 minecraft:dirt"], [it(0, "bone_meal", 8)])
    disp("n1_disp_flint_campfire", "A dispenser lighting an unlit campfire with flint and steel.", ["setblock 2 0 3 minecraft:campfire[lit=false]"], [it(0, "flint_and_steel", 1)])
    disp("n1_disp_flint_candle", "A dispenser lighting candles with flint and steel.", ["setblock 2 0 3 minecraft:candle[candles=3]"], [it(0, "flint_and_steel", 1)])
    sc("n1_disp_bottle_water", "A dispenser facing down filling glass bottles from a water source.", B,
       ["setblock 2 -1 3 minecraft:water", "setblock 2 0 3 minecraft:dispenser[facing=down]" + items(it(0, "glass_bottle", 3))],
       [R("setblock 1 0 3 minecraft:redstone_block"), T(5), R("setblock 1 0 3 minecraft:air"), T(2), R("setblock 1 0 3 minecraft:redstone_block"), T(5)])
    disp("n1_disp_bottle_hive", "A dispenser filling a glass bottle from a full beehive.", ["setblock 2 0 3 minecraft:beehive[honey_level=5,facing=east]"], [it(0, "glass_bottle", 2)])
    disp("n1_disp_shears_hive", "A dispenser shearing a full beehive (honeycomb drops).", ["setblock 2 0 3 minecraft:beehive[honey_level=5,facing=east]"], [it(0, "shears", 1)])
    disp("n1_disp_boat", "A dispenser placing a boat on water.", ["fill 2 -1 2 4 -1 4 minecraft:water"], [it(0, "oak_boat", 2)])
    disp("n1_disp_minecart", "A dispenser placing a minecart on a rail.", ["fill 2 0 3 5 0 3 minecraft:rail[shape=east_west]"], [it(0, "minecart", 1)])
    disp("n1_disp_honeycomb", "A dispenser waxing copper blocks with honeycomb.", ["setblock 2 0 3 minecraft:exposed_copper"], [it(0, "honeycomb", 2)])
    disp("n1_disp_fire_charge", "A dispenser shooting a fire charge at netherrack.", ["setblock 6 0 3 minecraft:netherrack"], [it(0, "fire_charge", 1)], [ON, T(1), T(4), T(5), T(10), OFF, T(20)])
    sc("n1_disp_golem", "A dispenser placing a carved pumpkin onto iron blocks: an iron golem is built.", B,
       ["fill 2 0 3 2 1 3 minecraft:iron_block", "setblock 2 1 2 minecraft:iron_block", "setblock 2 1 4 minecraft:iron_block", "setblock 1 2 3 minecraft:dispenser[facing=east]" + items(it(0, "carved_pumpkin", 1))],
       [R("setblock 0 2 3 minecraft:redstone_block"), T(4), T(1), T(5), T(20)])
    disp("n1_target_arrow", "A dispenser shooting arrows into a target block (TargetBlock power by accuracy, 20 ticks).", ["setblock 5 0 3 minecraft:target"], [it(0, "arrow", 4)],
         [ON, T(4), T(1), T(2), T(5), OFF, T(10), T(20)])
    # ---------------- pistons ----------------
    P0 = "setblock 1 0 3 minecraft:piston[facing=east]"
    sc("n1_piston_chest", "A piston facing a chest (block entity: it refuses to move) and a lamp beside the power.", B,
       [P0, "setblock 2 0 3 minecraft:chest", "setblock 0 0 2 minecraft:redstone_lamp"], [ON, T(1), T(2), OFF, T(5)])
    sc("n1_piston_glazed", "A sticky piston pushing glazed terracotta (PUSH_ONLY): it is not pulled back.", B,
       ["setblock 1 0 3 minecraft:sticky_piston[facing=east]", "setblock 2 0 3 minecraft:white_glazed_terracotta"], [ON, T(1), T(2), OFF, T(1), T(2)])
    sc("n1_piston_into_water", "A piston pushing stone into a water source walled in glass.", B,
       [P0, "setblock 2 0 3 minecraft:stone", "setblock 3 0 2 minecraft:glass", "setblock 3 0 4 minecraft:glass", "setblock 4 0 3 minecraft:glass", "setblock 3 0 3 minecraft:water"],
       [ON, T(1), T(2), OFF, T(2), T(10)])
    sc("n1_piston_destroy", "A piston pushing planks into a torch and a flower (PushReaction DESTROY: dropped as items).", B,
       [P0, "setblock 2 0 3 minecraft:oak_planks", "setblock 3 0 3 minecraft:torch", "setblock 3 -1 3 minecraft:dirt", "setblock 4 0 3 minecraft:air"],
       [ON, T(1), T(2), OFF, T(2), R("setblock 3 0 3 minecraft:poppy"), ON, T(3), T(10)])
    sc("n1_piston_slime_honey", "A sticky piston moving a slime block with honey and planks beside it: slime and honey do not stick together.", B,
       ["setblock 1 1 3 minecraft:sticky_piston[facing=east]", "setblock 2 1 3 minecraft:slime_block", "setblock 2 1 2 minecraft:honey_block", "setblock 2 1 4 minecraft:oak_planks"],
       [R("setblock 0 1 3 minecraft:redstone_block"), T(1), T(2), R("setblock 0 1 3 minecraft:air"), T(1), T(2)])
    sc("n1_piston_head_break", "An extended piston whose head is removed: the base breaks and drops (PistonHeadBlock.onRemove).", B,
       [P0], [ON, T(3), R("setblock 2 0 3 minecraft:air"), T(1), T(10)])
    sc("n1_sculk_noteblock", "A sculk sensor hearing a note block played by a redstone block, a comparator reading the sensor.", B,
       ["setblock 1 0 3 minecraft:note_block", "setblock 5 0 3 minecraft:sculk_sensor", "setblock 6 0 3 minecraft:comparator[facing=west]", "setblock 7 0 3 minecraft:redstone_wire"],
       [ON, T(1), T(1), T(1), T(1), T(2), T(10), T(30), T(20)])
    sc("n1_sculk_calibrated", "Calibrated sculk sensors with no input (hears all) and with input 15 (hears only frequency 15) near a note block.", B,
       ["setblock 1 0 3 minecraft:note_block", "setblock 4 0 3 minecraft:calibrated_sculk_sensor[facing=north]", "setblock 4 0 5 minecraft:calibrated_sculk_sensor[facing=north]",
        "setblock 4 0 6 minecraft:redstone_block"],
       [ON, T(1), T(1), T(2), T(4), T(10), T(30), T(20)])
    # ---------------- fluids ----------------
    F = [0, -1, 0, 7, 2, 7]
    sc("n1_basalt", "Lava flowing over soul soil next to blue ice turns into basalt (LiquidBlock.shouldSpreadLiquid).", F,
       ["setblock 3 -1 2 minecraft:soul_soil", "setblock 3 0 1 minecraft:blue_ice"], [R("setblock 2 0 2 minecraft:lava"), T(30), T(30), T(60)])
    sc("n1_water_breaks_redstone", "Water flowing over dust, a torch, a rail and a lever: each breaks into an item.", F,
       ["setblock 2 0 3 minecraft:redstone_wire", "setblock 3 0 3 minecraft:torch", "setblock 2 0 4 minecraft:rail", "setblock 2 0 2 minecraft:lever[face=floor]", "setblock 3 0 4 minecraft:repeater"],
       [R("setblock 1 0 3 minecraft:water"), T(5), T(5), T(10), T(20)])
    sc("n1_water_breaks_plants", "Water flowing over a flower, a sapling, short grass and wheat: each breaks into items.", F,
       ["fill 1 -1 1 6 -1 6 minecraft:dirt", "setblock 2 0 3 minecraft:poppy", "setblock 3 0 3 minecraft:oak_sapling", "setblock 2 0 4 minecraft:short_grass", "setblock 3 -1 4 minecraft:farmland",
        "setblock 3 0 4 minecraft:wheat[age=7]"], [R("setblock 1 0 3 minecraft:water"), T(5), T(5), T(10), T(20)])
    sc("n1_sponge", "A sponge set into a walled pool of water sources: it soaks up the water and turns wet.", F,
       ["fill 0 0 0 6 0 6 minecraft:glass", "fill 1 0 1 5 0 5 minecraft:water"], [T(1), R("setblock 3 0 3 minecraft:sponge"), T(1), T(5)])
    sc("n1_sponge_kelp", "A sponge removing water with kelp and seagrass in it (they drop as items).", [0, -1, 0, 6, 3, 6],
       ["fill 0 0 0 6 2 6 minecraft:glass", "fill 1 0 1 5 2 5 minecraft:water", "setblock 2 0 2 minecraft:kelp", "setblock 4 0 4 minecraft:seagrass", "setblock 2 0 4 minecraft:tall_seagrass[half=lower]",
        "setblock 2 1 4 minecraft:tall_seagrass[half=upper]"], [T(1), R("setblock 3 1 3 minecraft:sponge"), T(1), T(5), T(20)])
    sc("n1_source_edge", "Water source formation: between two sources over stone (a new source), and over a hole (no source, it falls).", F,
       ["fill 0 0 2 7 0 2 minecraft:glass", "fill 0 0 4 7 0 4 minecraft:glass", "setblock 0 0 3 minecraft:glass", "setblock 7 0 3 minecraft:glass", "setblock 4 0 3 minecraft:glass", "setblock 6 -1 3 minecraft:air"],
       [R("setblock 1 0 3 minecraft:water", "setblock 3 0 3 minecraft:water", "setblock 5 0 3 minecraft:water"), T(5), T(5), T(10), R("setblock 5 0 3 minecraft:air"), T(10), T(10)])
    sc("n1_lava_fire", "A lava pool setting fire to planks around it (LavaFluid.randomTick), randomTickSpeed 100.", [0, -1, 0, 7, 4, 7],
       ["setblock 3 -1 3 minecraft:lava", "fill 1 0 1 5 0 1 minecraft:oak_planks", "fill 1 0 5 5 0 5 minecraft:oak_planks", "setblock 1 1 3 minecraft:oak_planks"],
       [T(10), T(20), T(40), T(80)], rules={"randomTickSpeed": 100})
    sc("n1_waterlog_stairs", "Waterlogged stairs changing shape when stairs are set beside them, the water leaking out.", F,
       ["setblock 2 0 2 minecraft:oak_stairs[facing=north,waterlogged=true]", "fill 0 0 0 4 0 0 minecraft:glass"],
       [R("setblock 3 0 2 minecraft:oak_stairs[facing=west]"), T(1), T(5), R("setblock 2 0 3 minecraft:oak_stairs[facing=east,waterlogged=true]"), T(5), T(20)])
    # ---------------- gravity and support ----------------
    sc("n1_scaffold_distance", "Scaffolding set by commands: a pillar and an arm of eight; the scaffolding past distance 7 falls.", [0, -1, 0, 11, 4, 2],
       [], [R("fill 1 0 1 1 2 1 minecraft:scaffolding"), T(2), R("fill 2 2 1 10 2 1 minecraft:scaffolding"), T(1), T(2), T(10), T(20)])
    sc("n1_dripstone_fall", "A stalactite whose ceiling is removed falls (PointedDripstoneBlock.tick, a falling block).", [0, -1, 0, 6, 5, 6],
       ["setblock 3 4 3 minecraft:stone", "setblock 3 3 3 minecraft:pointed_dripstone[vertical_direction=down,thickness=frustum]",
        "setblock 3 2 3 minecraft:pointed_dripstone[vertical_direction=down,thickness=tip]"], [T(2), R("setblock 3 4 3 minecraft:air"), T(1), T(2), T(4), T(10), T(20)])
    sc("n1_pop_torch_rail", "A torch, a wall torch and a rail popping off when their block is removed.", B,
       ["setblock 2 0 3 minecraft:stone", "setblock 2 1 3 minecraft:torch", "setblock 3 0 3 minecraft:wall_torch[facing=east]", "setblock 5 0 3 minecraft:stone", "setblock 5 1 3 minecraft:rail"],
       [R("setblock 2 0 3 minecraft:air", "setblock 5 0 3 minecraft:air"), T(1), T(10), T(20)])
    sc("n1_pop_carpet_plate", "A carpet, a pressure plate, dust and a repeater popping off when their blocks are removed.", B,
       ["fill 1 0 3 4 0 3 minecraft:stone", "setblock 1 1 3 minecraft:white_carpet", "setblock 2 1 3 minecraft:stone_pressure_plate", "setblock 3 1 3 minecraft:redstone_wire",
        "setblock 4 1 3 minecraft:repeater"], [R("fill 1 0 3 4 0 3 minecraft:air"), T(1), T(10), T(20)])
    sc("n1_pop_door", "A door whose floor block is removed: both halves break, one item.", B,
       ["setblock 2 0 3 minecraft:stone", "setblock 2 1 3 minecraft:oak_door[half=lower]", "setblock 2 2 3 minecraft:oak_door[half=upper]"], [R("setblock 2 0 3 minecraft:air"), T(1), T(10), T(20)])
    sc("n1_pop_bed", "A bed whose foot is removed: the head goes too (BedBlock.updateShape).", B,
       ["setblock 2 0 3 minecraft:red_bed[part=foot,facing=east]", "setblock 3 0 3 minecraft:red_bed[part=head,facing=east]"], [T(1), R("setblock 2 0 3 minecraft:air"), T(1), T(10)])
    sc("n1_pop_banner_sign", "A banner, a sign and a wall sign popping off when their block is removed.", B,
       ["setblock 2 0 3 minecraft:stone", "setblock 2 1 3 minecraft:white_banner", "setblock 2 0 4 minecraft:oak_wall_sign[facing=south]", "setblock 4 0 3 minecraft:stone", "setblock 4 1 3 minecraft:oak_sign"],
       [R("setblock 2 0 3 minecraft:air", "setblock 4 0 3 minecraft:air"), T(1), T(10), T(20)])
    sc("n1_pop_hanging_sign", "A hanging sign under a block and a wall hanging sign: the ceiling removed.", B,
       ["setblock 2 3 3 minecraft:stone", "setblock 2 2 3 minecraft:oak_hanging_sign", "setblock 4 2 3 minecraft:oak_wall_hanging_sign[facing=north]", "setblock 4 2 2 minecraft:stone"],
       [R("setblock 2 3 3 minecraft:air"), T(1), R("setblock 4 2 2 minecraft:air"), T(1), T(20)])
    sc("n1_pop_ladder_vine", "A ladder and a vine on a wall that is removed.", B,
       ["fill 2 0 3 2 1 3 minecraft:stone", "setblock 3 0 3 minecraft:ladder[facing=east]", "setblock 3 1 3 minecraft:vine[west=true]"], [R("fill 2 0 3 2 1 3 minecraft:air"), T(1), T(10), T(20)])
    sc("n1_pop_cane", "Sugar cane whose water is replaced by stone breaks on its scheduled tick, the top falling after.", B,
       ["setblock 2 -1 3 minecraft:sand", "setblock 3 -1 3 minecraft:water", "fill 2 0 3 2 2 3 minecraft:sugar_cane"], [T(1), R("setblock 3 -1 3 minecraft:stone"), T(1), T(1), T(1), T(5), T(20)])
    sc("n1_pop_chorus", "A chorus plant whose end stone is replaced breaks from the bottom up.", B,
       ["setblock 2 -1 3 minecraft:end_stone", "setblock 2 0 3 minecraft:chorus_plant[up=true,down=true]", "setblock 2 1 3 minecraft:chorus_plant[up=true,down=true]", "setblock 2 2 3 minecraft:chorus_flower[age=5]"],
       [T(1), R("setblock 2 -1 3 minecraft:stone"), T(1), T(1), T(1), T(5), T(20)])
    sc("n1_pop_bamboo", "Bamboo whose dirt is replaced by glass breaks.", B,
       ["setblock 2 -1 3 minecraft:dirt", "fill 2 0 3 2 3 3 minecraft:bamboo"], [T(1), R("setblock 2 -1 3 minecraft:glass"), T(1), T(1), T(1), T(5), T(20)])
    sc("n1_pop_snow", "Snow layers popping off when their block is removed.", B,
       ["setblock 2 0 3 minecraft:stone", "setblock 2 1 3 minecraft:snow[layers=3]", "setblock 4 0 3 minecraft:snow[layers=8]", "setblock 4 1 3 minecraft:snow[layers=2]"],
       [R("setblock 2 0 3 minecraft:air", "setblock 4 0 3 minecraft:air"), T(1), T(10)])
    sc("n1_leaves_decay", "Leaves around a log: the log removed, distance rising to 7 and the leaves decaying (randomTickSpeed 200).", [0, -1, 0, 7, 5, 7],
       ["fill 2 1 2 4 3 4 minecraft:oak_leaves", "fill 3 0 3 3 2 3 minecraft:oak_log", "setblock 3 1 2 minecraft:oak_leaves[distance=1]"],
       [T(5), R("fill 3 0 3 3 2 3 minecraft:air"), T(1), T(2), T(5), T(40), T(100)], rules={"randomTickSpeed": 200})
    # ---------------- random ticks ----------------
    def rt(id, doc, setup, speed=200, steps=(40, 80, 160), box=None):
        sc(id, doc, box or B, setup, [T(n) for n in steps], rules={"randomTickSpeed": speed})
    farm = ["fill 1 -1 1 5 -1 5 minecraft:farmland[moisture=7]", "setblock 3 -1 3 minecraft:water"]
    rt("n1_rt_carrot_potato", "Carrots and potatoes growing on wet farmland.", farm + ["fill 1 0 1 5 0 2 minecraft:carrots", "fill 1 0 4 5 0 5 minecraft:potatoes"])
    rt("n1_rt_beetroot", "Beetroots growing (BeetrootBlock: a third of the ticks are skipped).", farm + ["fill 1 0 1 5 0 2 minecraft:beetroots", "fill 1 0 4 5 0 5 minecraft:beetroots"])
    rt("n1_rt_melon_stem", "A melon stem growing and placing a melon on the dirt beside it (StemBlock.randomTick).",
       ["setblock 3 -1 3 minecraft:farmland[moisture=7]", "setblock 3 -1 4 minecraft:water", "fill 2 -1 2 2 -1 3 minecraft:dirt", "setblock 4 -1 3 minecraft:dirt", "setblock 3 -1 2 minecraft:dirt",
        "setblock 3 0 3 minecraft:melon_stem"], speed=300, steps=(40, 80, 160, 320))
    rt("n1_rt_pumpkin_stem", "A pumpkin stem growing and placing a pumpkin.",
       ["setblock 3 -1 3 minecraft:farmland[moisture=7]", "setblock 3 -1 4 minecraft:water", "fill 2 -1 2 2 -1 3 minecraft:dirt", "setblock 4 -1 3 minecraft:dirt", "setblock 3 -1 2 minecraft:dirt",
        "setblock 3 0 3 minecraft:pumpkin_stem[age=5]"], speed=300, steps=(40, 80, 160, 320))
    rt("n1_rt_cocoa", "Cocoa pods on a jungle log growing.", ["fill 3 0 3 3 1 3 minecraft:jungle_log", "setblock 3 0 4 minecraft:cocoa[facing=north]", "setblock 2 1 3 minecraft:cocoa[facing=east]"])
    rt("n1_rt_nether_wart", "Nether wart on soul sand growing.", ["fill 1 -1 1 5 -1 2 minecraft:soul_sand", "fill 1 0 1 5 0 2 minecraft:nether_wart"])
    rt("n1_rt_berry", "Sweet berry bushes growing.", ["fill 1 -1 1 5 -1 2 minecraft:grass_block", "fill 1 0 1 5 0 2 minecraft:sweet_berry_bush"])
    rt("n1_rt_torchflower", "Torchflower crops growing into torchflowers.", farm + ["fill 1 0 1 5 0 2 minecraft:torchflower_crop"])
    rt("n1_rt_pitcher", "Pitcher crops growing into two-block plants.", farm + ["fill 1 0 1 5 0 1 minecraft:pitcher_crop", "fill 1 0 5 5 0 5 minecraft:pitcher_crop"])
    rt("n1_rt_bamboo", "Bamboo shoots and bamboo growing.", ["fill 1 -1 1 5 -1 2 minecraft:dirt", "fill 1 0 1 5 0 1 minecraft:bamboo_sapling", "fill 1 0 2 5 0 2 minecraft:bamboo"],
       box=[0, -1, 0, 7, 12, 7], steps=(40, 80, 160, 320))
    rt("n1_rt_kelp", "Kelp growing up a glass tank of water.", ["fill 1 0 1 5 5 5 minecraft:glass", "fill 2 0 2 4 5 4 minecraft:water", "setblock 3 0 3 minecraft:kelp", "setblock 2 0 2 minecraft:kelp"],
       box=[0, -1, 0, 6, 6, 6], steps=(40, 80, 160, 320))
    rt("n1_rt_vines", "Vines on a wall spreading.", ["fill 3 0 2 3 4 2 minecraft:stone", "setblock 3 3 3 minecraft:vine[north=true]"], speed=300, box=[0, -1, 0, 7, 6, 7])
    rt("n1_rt_cave_vines", "Cave vines under a ceiling growing down and bearing berries.", ["fill 1 4 1 5 4 5 minecraft:stone", "setblock 3 3 3 minecraft:cave_vines", "setblock 2 3 2 minecraft:cave_vines"])
    rt("n1_rt_weeping_twisting", "Weeping vines growing down from a ceiling, twisting vines up from the floor.",
       ["fill 1 4 1 5 4 5 minecraft:netherrack", "setblock 2 3 2 minecraft:weeping_vines", "setblock 4 0 4 minecraft:twisting_vines"], speed=300)
    rt("n1_rt_chorus_flower", "A chorus flower on end stone growing.", ["setblock 4 -1 4 minecraft:end_stone", "setblock 4 0 4 minecraft:chorus_flower"], speed=300, box=[0, -1, 0, 8, 10, 8],
       steps=(20, 40, 80, 160))
    rt("n1_rt_mushroom", "Red and brown mushrooms on mycelium spreading.", ["fill 0 -1 0 7 -1 7 minecraft:mycelium", "setblock 2 0 2 minecraft:red_mushroom", "setblock 5 0 5 minecraft:brown_mushroom"],
       speed=1000, steps=(100, 200, 400))
    rt("n1_rt_mycelium", "Mycelium spreading onto dirt.", ["fill 0 -1 0 7 -1 7 minecraft:dirt", "setblock 3 -1 3 minecraft:mycelium"])
    rt("n1_rt_grass_death", "Grass blocks under stone and under a slab turning into dirt, the rest spreading.",
       ["fill 0 -1 0 7 -1 7 minecraft:dirt", "fill 1 -1 1 3 -1 3 minecraft:grass_block", "setblock 2 0 2 minecraft:stone", "setblock 1 0 1 minecraft:stone_slab"])
    rt("n1_rt_farmland_dry", "Farmland with no water drying out and turning to dirt, the one under a crop staying.",
       ["fill 1 -1 1 5 -1 2 minecraft:farmland[moisture=7]", "setblock 3 0 2 minecraft:wheat"], speed=100, steps=(20, 40, 80, 160))
    rt("n1_rt_copper", "Lone copper blocks oxidising (ChangeOverTimeBlock: no neighbours within 4, chance 0.75 per try), and a pair.",
       ["setblock 0 0 0 minecraft:copper_block", "setblock 6 0 0 minecraft:cut_copper", "setblock 0 0 6 minecraft:exposed_copper", "setblock 6 0 6 minecraft:copper_block",
        "fill 3 3 3 4 3 3 minecraft:copper_block"], speed=1000, steps=(100, 200, 400))
    rt("n1_rt_amethyst", "Budding amethyst growing buds on its faces.", ["setblock 3 1 3 minecraft:budding_amethyst", "setblock 3 0 3 minecraft:stone"], speed=300, steps=(20, 40, 80, 160))
    rt("n1_rt_dripstone", "A stalactite under a dripstone block with water above growing (randomTickSpeed 1000).",
       ["fill 2 5 2 4 5 4 minecraft:glass", "setblock 3 4 3 minecraft:dripstone_block", "setblock 3 5 3 minecraft:water", "setblock 3 3 3 minecraft:pointed_dripstone[vertical_direction=down,thickness=tip]",
        "setblock 3 0 3 minecraft:pointed_dripstone[vertical_direction=up,thickness=tip]"], speed=1000, box=[0, -1, 0, 6, 6, 6], steps=(50, 100, 200, 400))
    sc("n1_rt_turtle_egg", "Turtle eggs on sand at night cracking and hatching.", B,
       ["fill 1 -1 1 5 -1 5 minecraft:sand", "setblock 3 0 3 minecraft:turtle_egg[eggs=2]", "time set 18000"], [T(40), T(80), T(160), T(320)], rules={"randomTickSpeed": 300})
    # ---------------- containers that tick ----------------
    sc("n1_composter_hopper", "A hopper filling a composter with seeds (Level.random chance), the composter ready after 20 ticks and emptied by a hopper below.", B,
       ["setblock 3 -1 3 minecraft:hopper[facing=down]", "setblock 3 0 3 minecraft:composter", "setblock 3 1 3 minecraft:hopper[facing=down]" + items(it(0, "wheat_seeds", 64), it(1, "melon_slice", 64))],
       [T(8), T(40), T(80), T(160), T(160)])
    sc("n1_campfire_cook", "A campfire cooking beef and a soul campfire cooking a potato (600 ticks), the result popped out.", B,
       ["setblock 2 0 3 minecraft:campfire" + items(it(0, "beef", 1), it(2, "porkchop", 1)), "setblock 4 0 3 minecraft:soul_campfire" + items(it(1, "potato", 1))],
       [T(1), T(200), T(300), T(98), T(1), T(1), T(20)])
    sc("n1_furnace_smelt", "Furnaces smelting raw iron with coal, planks and a lava bucket (burn times, cook times, RecipesUsed).", B,
       ["setblock 1 0 3 minecraft:furnace" + items(it(0, "raw_iron", 3), it(1, "coal", 1)), "setblock 3 0 3 minecraft:furnace" + items(it(0, "raw_iron", 3), it(1, "oak_planks", 1)),
        "setblock 5 0 3 minecraft:furnace" + items(it(0, "raw_iron", 3), it(1, "lava_bucket", 1))], [T(1), T(100), T(100), T(200), T(300)])
    sc("n1_smoker", "A smoker cooking beef (100 ticks).", B, ["setblock 2 0 3 minecraft:smoker" + items(it(0, "beef", 3), it(1, "coal", 1))], [T(1), T(50), T(50), T(100), T(200)])
    sc("n1_blast_furnace", "A blast furnace smelting raw gold (100 ticks).", B, ["setblock 2 0 3 minecraft:blast_furnace" + items(it(0, "raw_gold", 3), it(1, "charcoal", 1))], [T(1), T(50), T(50), T(100), T(200)])
    pot = ',components:{"minecraft:potion_contents":{potion:"minecraft:water"}}'
    sc("n1_brewing", "A brewing stand brewing awkward potions with blaze powder (400 ticks, fuel 20).", B,
       ["setblock 2 0 3 minecraft:brewing_stand" + items(it(0, "potion", 1, pot), it(1, "potion", 1, pot), it(3, "nether_wart", 2), it(4, "blaze_powder", 1))],
       [T(1), T(200), T(199), T(1), T(5), T(400)])

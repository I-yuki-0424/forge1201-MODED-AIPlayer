#!/usr/bin/env python3
"""The differential test catalogue (docs/proposed/fabric-engine/dt.md): writes tools/sim/dt/<id>.json for every scenario below.
  scripts/dt/catalogue.py tools/sim/dt
"""
import json, os, sys
OUT = sys.argv[1]
S = []
def sc(id, doc, box, setup, steps, **kw):
    d = {"id": id, "doc": doc, "box": box, "setup": setup, "steps": steps}; d.update(kw); S.append(d)
T = lambda n: {"ticks": n}
R = lambda *c: {"run": list(c)}
B = [0, -1, 0, 7, 4, 7]
# ---------------- redstone ----------------
sc("rs_dust_branch", "A T of dust with two lamps, lit and unlit by a redstone block.", B,
   ["fill 1 0 3 6 0 3 minecraft:redstone_wire", "fill 3 0 4 3 0 6 minecraft:redstone_wire", "setblock 7 0 3 minecraft:redstone_lamp", "setblock 3 0 7 minecraft:redstone_lamp"],
   [R("setblock 0 0 3 minecraft:redstone_block"), T(1), T(3), R("setblock 0 0 3 minecraft:air"), T(1), T(5)])
sc("rs_torch_invert", "A wall torch on a stone block turned off by a redstone block, a lamp behind it.", B,
   ["setblock 2 0 2 minecraft:stone", "setblock 2 0 3 minecraft:redstone_wall_torch[facing=south]", "setblock 2 0 4 minecraft:redstone_wire", "setblock 2 0 5 minecraft:redstone_lamp"],
   [T(2), R("setblock 2 0 1 minecraft:redstone_block"), T(1), T(1), T(3), R("setblock 2 0 1 minecraft:air"), T(1), T(1), T(6)])
sc("rs_torch_burnout", "A torch whose block is fed back by a repeater: a clock until the torch burns out (RedstoneTorchBlock.RECENT_TOGGLES).", B,
   ["setblock 2 0 2 minecraft:stone", "setblock 3 0 2 minecraft:repeater[facing=east,delay=1]", "setblock 4 0 2 minecraft:redstone_wire", "setblock 4 0 3 minecraft:redstone_wire",
    "setblock 3 0 3 minecraft:redstone_wire", "setblock 2 0 3 minecraft:redstone_wall_torch[facing=south,lit=false]"],
   [R("setblock 2 1 3 minecraft:stone"), T(2), T(2), T(4), T(8), T(16), T(60), T(160)])
sc("rs_repeater_delay", "Repeaters of delay 1..4 in a line into a lamp.", [0, -1, 0, 7, 1, 2],
   ["setblock 1 0 1 minecraft:repeater[facing=west,delay=1]", "setblock 2 0 1 minecraft:repeater[facing=west,delay=2]", "setblock 3 0 1 minecraft:repeater[facing=west,delay=3]",
    "setblock 4 0 1 minecraft:repeater[facing=west,delay=4]", "setblock 5 0 1 minecraft:redstone_lamp"],
   [R("setblock 0 0 1 minecraft:redstone_block"), T(1), T(2), T(3), T(4), T(4), T(4), R("setblock 0 0 1 minecraft:air"), T(5), T(10), T(10)])
sc("rs_repeater_lock", "A repeater locked by a powered repeater at its side, its input toggled while locked, then unlocked.", B,
   ["setblock 3 0 3 minecraft:repeater[facing=west]", "setblock 4 0 3 minecraft:redstone_lamp", "setblock 3 0 4 minecraft:repeater[facing=south]", "setblock 3 0 6 minecraft:air"],
   [R("setblock 2 0 3 minecraft:redstone_block"), T(4), R("setblock 3 0 5 minecraft:redstone_block"), T(4), R("setblock 2 0 3 minecraft:air"), T(4), R("setblock 3 0 5 minecraft:air"), T(2), T(4)])
sc("rs_comparator_container", "A comparator reading a hopper's fill level into dust; the hopper filled step by step.", B,
   ["setblock 1 0 1 minecraft:hopper[facing=down,enabled=false]", "setblock 1 0 2 minecraft:comparator[facing=north]", "fill 1 0 3 1 0 7 minecraft:redstone_wire", "setblock 1 -1 1 minecraft:redstone_block"],
   [R("item replace block 1 0 1 container.0 with minecraft:cobblestone 1"), T(3), R("item replace block 1 0 1 container.0 with minecraft:cobblestone 64"), T(3),
    R("item replace block 1 0 1 container.1 with minecraft:cobblestone 64", "item replace block 1 0 1 container.2 with minecraft:cobblestone 64"), T(3), R("item replace block 1 0 1 container.0 with minecraft:air"), T(3)])
sc("rs_comparator_subtract", "A comparator in subtract mode: rear from a chest, side from dust of falling strength.", B,
   ["setblock 2 0 2 minecraft:chest", "setblock 2 0 3 minecraft:comparator[facing=north,mode=subtract]", "fill 2 0 4 2 0 7 minecraft:redstone_wire", "fill 3 0 3 6 0 3 minecraft:redstone_wire",
    "item replace block 2 0 2 container.0 with minecraft:stone 64", "item replace block 2 0 2 container.1 with minecraft:stone 64", "item replace block 2 0 2 container.2 with minecraft:stone 64",
    "item replace block 2 0 2 container.3 with minecraft:stone 64", "item replace block 2 0 2 container.4 with minecraft:stone 64"],
   [T(3), R("setblock 7 0 3 minecraft:redstone_block"), T(3), R("setblock 7 0 3 minecraft:air", "setblock 5 0 3 minecraft:redstone_block"), T(3), R("setblock 5 0 3 minecraft:redstone_wire"), T(3)])
sc("rs_comparator_clock", "A subtraction clock: a comparator feeding back into its own side through dust.", B,
   ["setblock 3 0 3 minecraft:comparator[facing=west,mode=subtract]", "setblock 4 0 3 minecraft:redstone_wire", "setblock 4 0 4 minecraft:redstone_wire", "setblock 3 0 4 minecraft:redstone_wire",
    "setblock 2 0 3 minecraft:redstone_wire", "setblock 2 0 4 minecraft:redstone_wire"],
   [R("setblock 2 0 2 minecraft:redstone_block"), T(1), T(1), T(1), T(1), T(4), T(20)])
sc("rs_observer_detect", "An observer watching a block changed by commands, a lamp behind it.", B,
   ["setblock 3 0 3 minecraft:observer[facing=north]", "setblock 3 0 4 minecraft:redstone_lamp"],
   [R("setblock 3 0 2 minecraft:oak_planks"), T(1), T(1), T(1), T(4), R("setblock 3 0 2 minecraft:air"), T(1), T(2), T(4)])
sc("rs_observer_clock", "Two observers facing each other: a 2-tick clock, a lamp at one end.", B,
   ["setblock 3 0 3 minecraft:observer[facing=east]", "setblock 4 0 3 minecraft:observer[facing=west]", "setblock 2 0 3 minecraft:redstone_lamp", "setblock 5 0 3 minecraft:redstone_lamp"],
   [R("setblock 4 0 3 minecraft:observer[facing=west,powered=true]"), T(1), T(1), T(1), T(1), T(5), T(20)])
sc("rs_piston_push", "A piston pushing a line of blocks, then retracting.", [0, -1, 0, 15, 2, 2],
   ["setblock 1 0 1 minecraft:piston[facing=east]", "fill 2 0 1 6 0 1 minecraft:oak_planks", "setblock 7 0 1 minecraft:gold_block"],
   [R("setblock 0 0 1 minecraft:redstone_block"), T(1), T(1), T(2), R("setblock 0 0 1 minecraft:air"), T(1), T(1), T(2)])
sc("rs_piston_limit", "A piston facing 12 then 13 blocks (PistonStructureResolver's limit).", [0, -1, 0, 17, 2, 4],
   ["setblock 1 0 1 minecraft:piston[facing=east]", "fill 2 0 1 13 0 1 minecraft:stone", "setblock 1 0 3 minecraft:piston[facing=east]", "fill 2 0 3 14 0 3 minecraft:stone"],
   [R("setblock 0 0 1 minecraft:redstone_block", "setblock 0 0 3 minecraft:redstone_block"), T(1), T(2), T(3)])
sc("rs_sticky_pull", "A sticky piston pushing and pulling a block back.", [0, -1, 0, 6, 2, 2],
   ["setblock 1 0 1 minecraft:sticky_piston[facing=east]", "setblock 2 0 1 minecraft:oak_planks"],
   [R("setblock 0 0 1 minecraft:redstone_block"), T(1), T(2), R("setblock 0 0 1 minecraft:air"), T(1), T(2)])
sc("rs_sticky_drop", "A sticky piston fed a 1-tick pulse by an observer drops its block (the extension aborted before the pull).", [0, -1, 0, 7, 3, 3],
   ["setblock 1 0 1 minecraft:sticky_piston[facing=east]", "setblock 0 0 1 minecraft:observer[facing=up]", "setblock 0 1 1 minecraft:air"],
   [R("setblock 0 1 1 minecraft:oak_planks"), T(1), T(1), T(1), T(2), T(3), R("setblock 0 1 1 minecraft:air"), T(1), T(1), T(2), T(3)])
sc("rs_piston_zero_tick", "Two pistons: a block pushed by a 0-tick (piston pushed out and back in one tick) at the end of a line.", [0, -1, 0, 8, 3, 4],
   ["setblock 2 0 2 minecraft:sticky_piston[facing=east]", "setblock 3 0 2 minecraft:slime_block", "setblock 4 0 2 minecraft:oak_planks", "setblock 1 0 2 minecraft:observer[facing=west]"],
   [R("setblock 0 0 2 minecraft:stone"), T(1), T(1), T(1), T(4)])
sc("rs_piston_qc", "Quasi-connectivity: a piston powered by a redstone block diagonally above, which only moves on a block update.", [0, -1, 0, 6, 3, 4],
   ["setblock 2 0 2 minecraft:piston[facing=east]", "setblock 3 0 2 minecraft:oak_planks"],
   [R("setblock 1 1 2 minecraft:redstone_block"), T(3), R("setblock 2 0 1 minecraft:stone"), T(1), T(3), R("setblock 1 1 2 minecraft:air"), T(3), R("setblock 2 0 1 minecraft:air"), T(3)])
sc("rs_piston_slime", "A piston pushing a slime block that drags its neighbours, and a honey block next to it.", [0, -1, 0, 8, 4, 5],
   ["setblock 1 0 2 minecraft:sticky_piston[facing=east]", "setblock 2 0 2 minecraft:slime_block", "setblock 2 1 2 minecraft:oak_planks", "setblock 2 0 3 minecraft:honey_block",
    "setblock 2 0 1 minecraft:slime_block", "setblock 2 0 0 minecraft:cobblestone"],
   [R("setblock 0 0 2 minecraft:redstone_block"), T(1), T(2), R("setblock 0 0 2 minecraft:air"), T(1), T(2)])
sc("rs_rails_powered", "Powered rails and an activator rail lit by a redstone block (the 8-rail limit), then a detector rail under a minecart.", [0, -1, 0, 15, 2, 3],
   ["fill 1 0 1 11 0 1 minecraft:powered_rail[shape=east_west]", "setblock 1 0 2 minecraft:detector_rail[shape=east_west]", "fill 2 0 2 5 0 2 minecraft:activator_rail[shape=east_west]"],
   [R("setblock 0 0 1 minecraft:redstone_block"), T(2), R("setblock 0 0 1 minecraft:air"), T(2), R("summon minecraft:minecart 1.5 0 2.5"), T(2), T(20), T(20)])
sc("rs_button_lever", "A stone button pressed by state (20 ticks), a wooden one (30 ticks), a lever, each into a lamp.", B,
   ["setblock 1 0 1 minecraft:stone", "setblock 1 0 2 minecraft:redstone_lamp", "setblock 3 0 1 minecraft:stone", "setblock 3 0 2 minecraft:redstone_lamp", "setblock 5 0 1 minecraft:stone", "setblock 5 0 2 minecraft:redstone_lamp"],
   [{"use_on": {"item": "minecraft:stone_button", "pos": [1, 0, 1], "face": "north", "player": [1.5, 0, -1.5], "yaw": 0}},
    {"use_on": {"item": "minecraft:oak_button", "pos": [3, 0, 1], "face": "north", "player": [3.5, 0, -1.5], "yaw": 0}},
    {"use_on": {"item": "minecraft:lever", "pos": [5, 0, 1], "face": "north", "player": [5.5, 0, -1.5], "yaw": 0}},
    {"use_on": {"pos": [1, 0, 0], "face": "north", "player": [1.5, 0, -1.5], "yaw": 0}}, {"use_on": {"pos": [3, 0, 0], "face": "north", "player": [3.5, 0, -1.5], "yaw": 0}},
    {"use_on": {"pos": [5, 0, 0], "face": "north", "player": [5.5, 0, -1.5], "yaw": 0}}, T(5), T(16), T(10), T(10)])
# ---------------- containers ----------------
sc("hp_hopper_chain", "A chest emptied by two hoppers in a row into a second chest (8-tick cooldowns).", B,
   ["setblock 1 1 1 minecraft:chest", "setblock 1 0 1 minecraft:hopper[facing=east]", "setblock 2 0 1 minecraft:hopper[facing=east]", "setblock 3 0 1 minecraft:chest",
    "item replace block 1 1 1 container.0 with minecraft:cobblestone 5", "item replace block 1 1 1 container.3 with minecraft:oak_log 2"],
   [T(1), T(1), T(8), T(8), T(8), T(40), T(40)])
sc("hp_hopper_locked", "A hopper locked by a redstone block, then unlocked.", B,
   ["setblock 1 1 1 minecraft:chest", "setblock 1 0 1 minecraft:hopper[facing=down]", "setblock 1 -1 1 minecraft:chest", "setblock 2 0 1 minecraft:redstone_block",
    "item replace block 1 1 1 container.0 with minecraft:iron_ingot 3"],
   [T(20), R("setblock 2 0 1 minecraft:air"), T(1), T(8), T(8), T(8), T(8)])
sc("hp_hopper_furnace", "Hoppers feeding a furnace ore from the top and coal from the side; one below takes the output.", B,
   ["setblock 2 2 2 minecraft:hopper[facing=down]", "setblock 2 1 2 minecraft:furnace[facing=north]", "setblock 3 1 2 minecraft:hopper[facing=west]", "setblock 2 0 2 minecraft:hopper[facing=down]",
    "setblock 2 -1 2 minecraft:chest", "item replace block 2 2 2 container.0 with minecraft:raw_iron 3", "item replace block 3 1 2 container.0 with minecraft:coal 1"],
   [T(10), T(100), T(200), T(300)])
sc("hp_hopper_minecart_item", "Item entities dropped onto a hopper (pickup from above) and into a hopper minecart beside.", B,
   ["setblock 2 0 2 minecraft:hopper[facing=down]", "setblock 2 -1 2 minecraft:chest", "setblock 2 3 2 minecraft:oak_log"],
   [R("setblock 2 3 2 minecraft:air destroy"), T(5), T(10), T(20), T(40)])
sc("dr_dropper_chain", "A dropper pushing into a second dropper, which drops into the world when powered.", B,
   ["setblock 1 0 1 minecraft:dropper[facing=east]", "setblock 2 0 1 minecraft:dropper[facing=east]", "item replace block 1 0 1 container.0 with minecraft:cobblestone 3"],
   [R("setblock 1 1 1 minecraft:redstone_block"), T(4), R("setblock 1 1 1 minecraft:air"), T(2), R("setblock 2 1 1 minecraft:redstone_block"), T(4), T(10), T(30)])
sc("ds_dispense_item", "A dispenser shooting plain items (DefaultDispenseItemBehavior: Level.random spread).", [0, -1, 0, 15, 4, 4],
   ["setblock 1 0 2 minecraft:dispenser[facing=east]", "item replace block 1 0 2 container.0 with minecraft:cobblestone 3", "item replace block 1 0 2 container.4 with minecraft:oak_planks 2"],
   [R("setblock 0 0 2 minecraft:redstone_block"), T(4), R("setblock 0 0 2 minecraft:air"), T(2), R("setblock 0 0 2 minecraft:redstone_block"), T(4), T(10), T(30)])
sc("ds_dispense_buckets", "A dispenser placing water from a bucket, then taking it back, then lava.", [0, -1, 0, 10, 2, 6],
   ["setblock 1 0 2 minecraft:dispenser[facing=east]", "item replace block 1 0 2 container.0 with minecraft:water_bucket 1", "item replace block 1 0 2 container.1 with minecraft:lava_bucket 1"],
   [R("setblock 0 0 2 minecraft:redstone_block"), T(4), T(10), R("setblock 0 0 2 minecraft:air"), T(2), R("setblock 0 0 2 minecraft:redstone_block"), T(4), R("setblock 0 0 2 minecraft:air"), T(2),
    R("setblock 0 0 2 minecraft:redstone_block"), T(4), R("setblock 0 0 2 minecraft:air"), T(2), R("setblock 0 0 2 minecraft:redstone_block"), T(4), T(30)])
sc("ds_dispense_bonemeal", "A dispenser using bone meal on a sapling and on grass (seeded growth).", [0, -1, 0, 8, 10, 6],
   ["setblock 1 0 2 minecraft:dispenser[facing=east]", "setblock 2 -1 2 minecraft:dirt", "setblock 2 0 2 minecraft:oak_sapling", "item replace block 1 0 2 container.0 with minecraft:bone_meal 8"],
   [R("setblock 0 0 2 minecraft:redstone_block"), T(3), R("setblock 0 0 2 minecraft:air"), T(2), R("setblock 0 0 2 minecraft:redstone_block"), T(3), R("setblock 0 0 2 minecraft:air"), T(2),
    R("setblock 0 0 2 minecraft:redstone_block"), T(3), R("setblock 0 0 2 minecraft:air"), T(2), R("setblock 0 0 2 minecraft:redstone_block"), T(3)])
sc("ds_dispense_tnt_fire", "A dispenser priming TNT, another lighting netherrack with flint and steel.", [0, -1, 0, 12, 4, 6],
   ["setblock 1 0 1 minecraft:dispenser[facing=east]", "item replace block 1 0 1 container.0 with minecraft:tnt 1", "setblock 1 0 4 minecraft:dispenser[facing=east]",
    "setblock 2 -1 4 minecraft:netherrack", "item replace block 1 0 4 container.0 with minecraft:flint_and_steel 1"],
   [R("setblock 0 0 1 minecraft:redstone_block", "setblock 0 0 4 minecraft:redstone_block"), T(4), T(20), T(40), T(30)])
sc("ds_dispense_arrow", "A dispenser shooting arrows and a snowball (projectiles with Level.random inaccuracy).", [0, -1, 0, 31, 6, 4],
   ["setblock 1 1 2 minecraft:dispenser[facing=east]", "item replace block 1 1 2 container.0 with minecraft:arrow 2", "item replace block 1 1 2 container.1 with minecraft:snowball 1"],
   [R("setblock 0 1 2 minecraft:redstone_block"), T(4), T(1), T(5), T(20), R("setblock 0 1 2 minecraft:air"), T(2), R("setblock 0 1 2 minecraft:redstone_block"), T(4), T(30)])
sc("ds_dispense_shulker_armor", "A dispenser placing a shulker box and a carved pumpkin (golem-less), shearing nothing.", [0, -1, 0, 8, 3, 6],
   ["setblock 1 0 2 minecraft:dispenser[facing=east]", "item replace block 1 0 2 container.0 with minecraft:white_shulker_box 1", "item replace block 1 0 2 container.1 with minecraft:shears 1"],
   [R("setblock 0 0 2 minecraft:redstone_block"), T(4), R("setblock 0 0 2 minecraft:air"), T(2), R("setblock 0 0 2 minecraft:redstone_block"), T(4)])
sc("cr_crafter", "A crafter with nine iron nuggets crafting an ingot on a pulse; a second with a disabled slot.", [0, -1, 0, 8, 3, 6],
   ["setblock 1 0 2 minecraft:crafter[orientation=east_up]"] + [f"item replace block 1 0 2 container.{i} with minecraft:iron_nugget 2" for i in range(9)],
   [R("setblock 0 0 2 minecraft:redstone_block"), T(1), T(6), T(10), R("setblock 0 0 2 minecraft:air"), T(2), R("setblock 0 0 2 minecraft:redstone_block"), T(6), T(10), T(20)])
# ---------------- fluids ----------------
sc("fl_water_spread", "A water source on flat stone spreading (WaterFluid: 5-tick delay, slope distance 4).", [-8, -1, -8, 8, 1, 8],
   ["setblock 0 0 0 minecraft:water"], [T(5), T(5), T(10), T(20), T(20)])
sc("fl_lava_spread", "A lava source spreading (30-tick delay, 3 levels in the overworld).", [-5, -1, -5, 5, 1, 5],
   ["setblock 0 0 0 minecraft:lava"], [T(30), T(30), T(60), T(60)])
sc("fl_cobble_obsidian", "Water flowing into lava: cobblestone from flowing lava, obsidian on the source, stone from lava falling onto water.", [0, -1, 0, 10, 4, 6],
   ["setblock 1 0 2 minecraft:water", "setblock 6 0 2 minecraft:lava", "setblock 1 0 5 minecraft:lava", "fill 3 0 4 3 0 6 minecraft:stone", "setblock 4 0 5 minecraft:water",
    "setblock 8 3 2 minecraft:lava", "setblock 8 0 2 minecraft:water"],
   [T(10), T(20), T(30), T(60), T(60)])
sc("fl_infinite", "Two water sources making a third (canConvertToSource), a source removed and the flow dying.", [0, -1, 0, 6, 1, 4],
   ["setblock 1 0 2 minecraft:water", "setblock 3 0 2 minecraft:water"], [T(5), T(10), R("setblock 1 0 2 minecraft:air", "setblock 3 0 2 minecraft:air"), T(5), T(10), T(20)])
sc("fl_waterlog", "Waterlogged slab and stairs leaking water, a fence waterlogged by a source next to it (no), a waterlogged chest.", [0, -1, 0, 8, 2, 6],
   ["setblock 2 0 2 minecraft:oak_slab[type=bottom,waterlogged=true]", "setblock 5 0 2 minecraft:oak_stairs[waterlogged=true]", "setblock 2 0 5 minecraft:chest[waterlogged=true]",
    "setblock 6 0 5 minecraft:oak_fence"],
   [T(5), T(10), T(20), R("setblock 2 0 2 minecraft:oak_slab[type=bottom,waterlogged=false]"), T(5), T(20)])
sc("fl_bubble_column", "Soul sand and magma under water columns: bubble columns forming, an item carried up, the soul sand replaced.", [0, -1, 0, 6, 6, 6],
   ["fill 1 0 1 1 4 1 minecraft:water", "fill 4 0 1 4 4 1 minecraft:water", "setblock 1 -1 1 minecraft:soul_sand", "setblock 4 -1 1 minecraft:magma_block", "fill 0 0 0 5 4 0 minecraft:glass",
    "fill 0 0 2 5 4 2 minecraft:glass", "fill 0 0 1 0 4 1 minecraft:glass", "fill 2 0 1 3 4 1 minecraft:glass", "fill 5 0 1 5 4 1 minecraft:glass"],
   [T(1), T(5), T(20), R("setblock 1 -1 1 minecraft:stone"), T(1), T(5), T(20)])
# ---------------- gravity ----------------
sc("gr_sand_fall", "Floating sand and red sand falling, landing on a torch (dropped as an item) and on slabs.", [0, -1, 0, 6, 8, 4],
   ["setblock 1 6 1 minecraft:sand", "setblock 3 7 1 minecraft:red_sand", "setblock 3 0 1 minecraft:torch", "setblock 5 6 1 minecraft:gravel", "setblock 5 0 1 minecraft:oak_slab"],
   [R("setblock 1 7 1 minecraft:stone"), T(1), T(2), T(5), T(10), T(20)])
sc("gr_gravel_column", "A column of gravel with its bottom removed (each falls when its neighbour changes, 2-tick delay).", [0, -1, 0, 3, 10, 3],
   ["fill 1 3 1 1 8 1 minecraft:gravel", "setblock 1 2 1 minecraft:stone"], [T(2), R("setblock 1 2 1 minecraft:air"), T(1), T(2), T(3), T(5), T(10), T(20)])
sc("gr_concrete", "Concrete powder falling into water (turns while falling), placed next to water, and on dry ground.", [0, -1, 0, 8, 8, 4],
   ["fill 1 0 1 1 1 1 minecraft:water", "fill 0 0 0 2 1 0 minecraft:glass", "fill 0 0 2 2 1 2 minecraft:glass", "setblock 0 0 1 minecraft:glass", "setblock 0 1 1 minecraft:glass", "setblock 2 0 1 minecraft:glass", "setblock 2 1 1 minecraft:glass",
    "setblock 5 0 1 minecraft:water"],
   [R("setblock 1 6 1 minecraft:white_concrete_powder", "setblock 6 0 1 minecraft:red_concrete_powder", "setblock 7 4 1 minecraft:blue_concrete_powder"), T(2), T(5), T(10), T(20)])
sc("gr_anvil_dragon_egg", "An anvil falling 6 blocks (damaged with a seeded chance) and a dragon egg.", [0, -1, 0, 4, 10, 4],
   ["setblock 1 8 1 minecraft:anvil", "setblock 3 6 1 minecraft:dragon_egg"], [R("setblock 1 9 1 minecraft:air"), T(2), T(10), T(20)])
# ---------------- random ticks ----------------
sc("rt_wheat", "Wheat on wet farmland at randomTickSpeed 100 (CropBlock.randomTick with Level.random).", [0, -1, 0, 6, 1, 6],
   ["fill 1 -1 1 5 -1 5 minecraft:farmland[moisture=7]", "setblock 3 -1 3 minecraft:water", "fill 1 0 1 5 0 5 minecraft:wheat", "setblock 3 0 3 minecraft:air"],
   [T(20), T(40), T(80), T(160)], rules={"randomTickSpeed": 100})
sc("rt_sapling", "Oak and birch saplings at randomTickSpeed 200 growing into trees.", [0, -1, 0, 12, 12, 12],
   ["setblock 3 -1 3 minecraft:dirt", "setblock 3 0 3 minecraft:oak_sapling", "setblock 9 -1 9 minecraft:dirt", "setblock 9 0 9 minecraft:birch_sapling"],
   [T(20), T(60), T(120)], rules={"randomTickSpeed": 200})
sc("rt_ice_snow", "Ice and snow layers next to a glowstone melting (light > 11), at randomTickSpeed 200.", [0, -1, 0, 8, 2, 8],
   ["setblock 4 0 4 minecraft:glowstone", "setblock 5 0 4 minecraft:ice", "setblock 3 0 4 minecraft:snow[layers=3]", "setblock 4 0 5 minecraft:ice", "setblock 1 0 1 minecraft:ice", "setblock 7 0 7 minecraft:snow"],
   [T(20), T(60), T(120)], rules={"randomTickSpeed": 200})
sc("rt_fire", "Fire on netherrack next to planks and wool, spreading and burning out (FireBlock with Level.random).", [0, -1, 0, 8, 4, 8],
   ["fill 3 -1 3 5 -1 5 minecraft:netherrack", "setblock 4 0 4 minecraft:fire", "fill 2 0 2 2 2 6 minecraft:oak_planks", "fill 6 0 2 6 1 6 minecraft:white_wool"],
   [T(10), T(30), T(60), T(120), T(240)])
sc("rt_cane_cactus", "Sugar cane next to water and a cactus on sand growing at randomTickSpeed 200; a block beside the cactus breaks it.", [0, -1, 0, 8, 4, 8],
   ["setblock 2 -1 2 minecraft:sand", "setblock 3 -1 2 minecraft:water", "setblock 2 0 2 minecraft:sugar_cane", "setblock 6 -1 6 minecraft:sand", "setblock 6 0 6 minecraft:cactus"],
   [T(40), T(80), R("setblock 7 1 6 minecraft:stone"), T(1), T(80)], rules={"randomTickSpeed": 200})
sc("rt_grass_spread", "Grass spreading onto dirt and dirt under a slab staying dirt, randomTickSpeed 200.", [0, -1, 0, 6, 1, 6],
   ["fill 0 -1 0 6 -1 6 minecraft:dirt", "setblock 3 -1 3 minecraft:grass_block", "setblock 5 0 5 minecraft:stone"], [T(20), T(60), T(120)], rules={"randomTickSpeed": 200})
# ---------------- TNT ----------------
sc("tnt_redstone", "TNT primed by a redstone block (random push from Level.random), exploding in stone after 80 ticks.", [-4, -6, -4, 8, 6, 8],
   ["setblock 2 0 2 minecraft:tnt", "setblock 2 0 4 minecraft:oak_log"], [R("setblock 1 0 2 minecraft:redstone_block"), T(1), T(10), T(68), T(1), T(2), T(20)])
sc("tnt_chain", "Three TNT in a row: one primed by a redstone block, the others by its blast (random fuses 10..29).", [-4, -6, -4, 10, 6, 8],
   ["setblock 2 0 2 minecraft:tnt", "setblock 4 0 2 minecraft:tnt", "setblock 6 0 2 minecraft:tnt"], [R("setblock 1 0 2 minecraft:redstone_block"), T(80), T(1), T(10), T(20), T(30)])
# ---------------- item entities ----------------
sc("it_drop_merge", "Blocks destroyed by setblock destroy: their items falling, merging and settling.", [0, -1, 0, 6, 6, 6],
   ["setblock 2 3 2 minecraft:cobblestone", "setblock 3 3 2 minecraft:cobblestone", "setblock 2 0 4 minecraft:oak_log"],
   [R("setblock 2 3 2 minecraft:air destroy", "setblock 3 3 2 minecraft:air destroy", "setblock 2 0 4 minecraft:air destroy"), T(1), T(5), T(20), T(40), T(60)])
sc("it_item_water", "An item dropped into flowing water drifting down the flow.", [0, -1, 0, 10, 3, 4],
   ["setblock 1 0 2 minecraft:water", "setblock 1 1 2 minecraft:oak_planks"], [T(30), R("setblock 1 1 2 minecraft:air destroy"), T(5), T(20), T(40)])
# ---------------- mobs ----------------
sc("mob_zombie", "A zombie summoned on flat stone: idle wandering with seeded randoms.", [-12, -1, -12, 20, 6, 20],
   [], [R("summon minecraft:zombie 4.5 0 4.5"), T(1), T(20), T(40), T(100)])
sc("mob_villager", "A villager summoned (wandering, no job site).", [-12, -1, -12, 20, 6, 20],
   [], [R("summon minecraft:villager 4.5 0 4.5"), T(1), T(20), T(40), T(100)])
sc("mob_iron_golem", "An iron golem summoned (random strolls) and one built from blocks with a pumpkin.", [-12, -1, -12, 20, 6, 20],
   ["fill 8 0 8 8 1 8 minecraft:iron_block", "setblock 7 1 8 minecraft:iron_block", "setblock 9 1 8 minecraft:iron_block"],
   [R("summon minecraft:iron_golem 1.5 0 1.5", "setblock 8 2 8 minecraft:carved_pumpkin"), T(1), T(20), T(40), T(100)])
sc("mob_zombie_villager", "A zombie and a villager near each other: chase and attack.", [-12, -1, -12, 20, 6, 20],
   [], [R("summon minecraft:villager 4.5 0 4.5", "summon minecraft:zombie 9.5 0 4.5"), T(1), T(20), T(40), T(100)])
# ---------------- player actions ----------------
P = lambda kind, **a: {kind: a}
sc("pl_place_states", "Stairs, a log, a repeater, a torch and a hopper placed by a player looking at faces (getStateForPlacement).", B,
   ["setblock 1 0 1 minecraft:stone", "setblock 3 0 3 minecraft:stone"],
   [P("use_on", item="minecraft:oak_stairs", pos=[2, -1, 4], face="up", player=[2.5, 0, 6.5], yaw=180),
    P("use_on", item="minecraft:oak_stairs", pos=[1, 0, 1], face="east", hit=[1, 0.8, 0.5], player=[4.5, 0, 1.5], yaw=90),
    P("use_on", item="minecraft:oak_log", pos=[3, 0, 3], face="west", player=[0.5, 0, 3.5], yaw=-90),
    P("use_on", item="minecraft:repeater", pos=[5, -1, 1], face="up", player=[5.5, 0, 4.5], yaw=180),
    P("use_on", item="minecraft:torch", pos=[3, 0, 3], face="north", player=[3.5, 0, 0.5], yaw=0),
    P("use_on", item="minecraft:hopper", pos=[3, 0, 3], face="up", player=[3.5, 0, 6.5], yaw=180),
    P("use_on", item="minecraft:oak_slab", pos=[1, 0, 1], face="north", hit=[0.5, 0.7, 0], player=[1.5, 0, -1.5], yaw=0), T(2)])
sc("pl_break_drops", "A player breaking blocks by hand (drops) and a log with an axe.", B,
   ["setblock 1 0 1 minecraft:oak_log", "setblock 3 0 1 minecraft:dirt", "setblock 5 0 1 minecraft:glass"],
   [P("break", item="minecraft:iron_axe", pos=[1, 0, 1], player=[1.5, 0, 3.5]), P("break", pos=[3, 0, 1], player=[3.5, 0, 3.5]), P("break", pos=[5, 0, 1], player=[5.5, 0, 3.5]), T(1), T(10), T(30)])
sc("pl_buckets", "A player emptying a water bucket, scooping it up, and pouring lava.", [0, -1, 0, 8, 2, 8],
   [], [P("use_on", item="minecraft:water_bucket", pos=[2, -1, 2], face="up", player=[2.5, 0, 5.5], yaw=180, pitch=60), T(10),
        P("use", item="minecraft:bucket", player=[2.5, 1, 4.0], yaw=180, pitch=50), T(10),
        P("use_on", item="minecraft:lava_bucket", pos=[6, -1, 6], face="up", player=[6.5, 0, 3.5], yaw=0, pitch=60), T(30)])
sc("pl_item_use", "Bone meal on grass and a sapling, flint and steel on TNT and on stone, a hoe on dirt.", [0, -1, 0, 10, 10, 8],
   ["fill 0 -1 0 4 -1 4 minecraft:grass_block", "setblock 7 -1 2 minecraft:dirt", "setblock 7 0 2 minecraft:spruce_sapling", "setblock 2 0 7 minecraft:tnt", "setblock 9 -1 6 minecraft:dirt"],
   [P("use_on", item="minecraft:bone_meal", pos=[2, -1, 2], face="up", player=[2.5, 0, 5.5], yaw=180),
    P("use_on", item="minecraft:bone_meal", pos=[7, 0, 2], face="up", player=[7.5, 0, 5.5], yaw=180),
    P("use_on", item="minecraft:bone_meal", pos=[7, 0, 2], face="up", player=[7.5, 0, 5.5], yaw=180),
    P("use_on", item="minecraft:flint_and_steel", pos=[2, 0, 7], face="north", player=[2.5, 0, 4.5], yaw=0),
    P("use_on", item="minecraft:flint_and_steel", pos=[5, -1, 5], face="up", player=[5.5, 0, 3.5], yaw=0),
    P("use_on", item="minecraft:iron_hoe", pos=[9, -1, 6], face="up", player=[9.5, 0, 3.5], yaw=0), T(5), T(80)])
sc("pl_scaffolding", "Scaffolding placed up and out from a pillar (distance), the bottom broken and the rest falling (ScaffoldingBlock, the CI build's case).", [0, -1, 0, 10, 8, 4],
   [], [P("use_on", item="minecraft:scaffolding", count=16, pos=[1, -1, 1], face="up", player=[1.5, 0, 3.5], yaw=180),
        P("use_on", item="minecraft:scaffolding", count=16, pos=[1, 0, 1], face="up", player=[1.5, 0, 3.5], yaw=180),
        P("use_on", item="minecraft:scaffolding", count=16, pos=[1, 0, 1], face="up", player=[1.5, 0, 3.5], yaw=180),
        P("use_on", item="minecraft:scaffolding", count=16, pos=[1, 2, 1], face="east", player=[1.5, 0, 3.5], yaw=180), T(1),
        P("use_on", item="minecraft:scaffolding", count=16, pos=[2, 2, 1], face="east", player=[1.5, 0, 3.5], yaw=180), T(1),
        P("use_on", item="minecraft:scaffolding", count=16, pos=[3, 2, 1], face="east", player=[1.5, 0, 3.5], yaw=180), T(2),
        R("setblock 9 2 1 minecraft:scaffolding"), T(2), P("break", pos=[1, 0, 1], player=[1.5, 0, 3.5]), T(1), T(2), T(5), T(20)])
sc("pl_tripwire", "Two tripwire hooks with string placed between them (the CI build's case), the string cut, a hook removed.", [0, -1, 0, 8, 3, 4],
   ["setblock 1 0 1 minecraft:stone", "setblock 6 0 1 minecraft:stone"],
   [P("use_on", item="minecraft:tripwire_hook", pos=[1, 0, 1], face="east", player=[3.5, 0, 1.5], yaw=90),
    P("use_on", item="minecraft:tripwire_hook", pos=[6, 0, 1], face="west", player=[3.5, 0, 1.5], yaw=-90),
    P("use_on", item="minecraft:string", pos=[3, -1, 1], face="up", player=[3.5, 0, 3.5], yaw=180),
    P("use_on", item="minecraft:string", pos=[4, -1, 1], face="up", player=[4.5, 0, 3.5], yaw=180), T(1),
    P("use_on", item="minecraft:string", pos=[2, -1, 1], face="up", player=[2.5, 0, 3.5], yaw=180), T(1),
    P("use_on", item="minecraft:string", pos=[5, -1, 1], face="up", player=[5.5, 0, 3.5], yaw=180), T(2),
    P("break", item="minecraft:shears", pos=[3, 0, 1], player=[3.5, 0, 3.5]), T(2), T(10), P("break", pos=[6, 0, 1], player=[3.5, 0, 3.5]), T(2)])
# ---------------- saved state (unit SV2) ----------------
sc("sv_villager_poi", "A villager summoned next to a bed and a fletching table: it claims them (home, potential job site, job site) and saves its Brain memories.", [-12, -1, -12, 20, 6, 20],
   ["setblock 7 0 4 minecraft:white_bed[facing=south,part=foot]", "setblock 7 0 5 minecraft:white_bed[facing=south,part=head]", "setblock 2 0 5 minecraft:fletching_table"],
   [R("summon minecraft:villager 4.5 0 2.5"), T(1), T(20), T(60), T(100), T(200), T(400)])
sc("sv_tipped_arrow", "A dispenser shooting tipped arrows (slowness) into a wall: the arrow keeps its potion item until 600 ticks in the ground.", [0, -1, 0, 8, 5, 4],
   ["setblock 1 1 2 minecraft:dispenser[facing=east]", "fill 5 0 0 5 3 4 minecraft:stone",
    "item replace block 1 1 2 container.0 with minecraft:tipped_arrow[potion_contents={potion:\"minecraft:slowness\"}] 2"],
   [R("setblock 0 1 2 minecraft:redstone_block"), T(4), T(20), R("setblock 0 1 2 minecraft:air"), T(2), R("setblock 0 1 2 minecraft:redstone_block"), T(100), T(400), T(100), T(30)])
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__))); import catalogue_n1; catalogue_n1.add(sc, T, R)  # unit DT7: block behaviour
# ---------------- catalogue 2: entities and player actions (unit DT8) ----------------
def room(n=8, h=4, floor="minecraft:glass", fluid=None):
    """A closed glass room, inside 0..n-1 x 0..h-2 x 0..n-1 (box -1..n, -1..h-1), the floor at y -1."""
    c = [f"fill -1 -1 -1 {n} {h - 1} {n} minecraft:glass hollow"]
    if floor != "minecraft:glass": c.append(f"fill 0 -1 0 {n - 1} -1 {n - 1} {floor}")
    if fluid: c.append(f"fill 0 0 0 {n - 1} {h - 2} {n - 1} {fluid}")
    return [-1, -1, -1, n, h - 1, n], c
MOBT = [T(1), T(20), T(60), T(120)]
def mob(id, doc, kinds, n=8, h=4, floor="minecraft:glass", fluid=None, extra=(), steps=None, at=None):
    b, c = room(n, h, floor, fluid)
    xs = at or [f"{n / 2:g} 0 {n / 2:g}"] * len(kinds)
    sc(id, doc, b, c + list(extra), [R(*[f"summon minecraft:{k} {p}" for k, p in zip(kinds, xs)])] + (steps or MOBT))
mob("n2_cow", "A cow in a closed room: its idle goals (random stroll, look around) from the seeded random.", ["cow"])
mob("n2_sheep_grass", "A sheep on grass: strolling and EatBlockGoal (grass to dirt).", ["sheep"], floor="minecraft:grass_block", steps=[T(1), T(40), T(100), T(200)])
mob("n2_pig", "A pig in a closed room.", ["pig"])
mob("n2_chicken", "A chicken in a closed room: flapping fall, egg timer counting down.", ["chicken"])
mob("n2_rabbit", "A rabbit in a closed room: jump control.", ["rabbit"])
mob("n2_horse", "A horse in a closed room: random variant, attributes, idle.", ["horse"], n=10)
mob("n2_wolf", "A wolf in a closed room.", ["wolf"])
mob("n2_cat", "A cat in a closed room.", ["cat"])
mob("n2_fox", "A fox in a closed room (daytime: sleeping goals).", ["fox"])
mob("n2_bee_hive", "A bee with a hive and a flower: wandering, pollinating, entering the hive.", ["bee"], extra=["setblock 1 0 1 minecraft:beehive[facing=south]", "setblock 6 0 6 minecraft:poppy"],
    steps=[T(1), T(40), T(100), T(200)])
mob("n2_axolotl", "An axolotl in a water room (brain, swimming).", ["axolotl"], fluid="minecraft:water")
mob("n2_squid", "A squid in a water room (random swim directions).", ["squid"], fluid="minecraft:water")
mob("n2_cod", "A cod in a water room (fish swim goal).", ["cod"], fluid="minecraft:water")
mob("n2_dolphin", "A dolphin in a water room (air supply, swimming).", ["dolphin"], h=5, fluid="minecraft:water")
mob("n2_turtle", "A turtle on sand in a closed room.", ["turtle"], floor="minecraft:sand")
mob("n2_frog", "A frog in a closed room (brain, jumps).", ["frog"])
mob("n2_armadillo", "An armadillo in a closed room (brain, scute timer).", ["armadillo"])
mob("n2_camel", "A camel in a closed room (brain, sitting).", ["camel"], n=10, h=5)
mob("n2_sniffer", "A sniffer on moss in a closed room (brain).", ["sniffer"], n=10, floor="minecraft:moss_block")
mob("n2_goat", "A goat in a closed room (brain, ram cooldown).", ["goat"])
mob("n2_panda", "A panda in a closed room (genes, idle).", ["panda"])
mob("n2_llama", "A llama in a closed room (variant, strength).", ["llama"], n=10)
mob("n2_parrot", "A parrot in a closed room (flying wander).", ["parrot"])
mob("n2_bat", "A bat in a closed room (resting or flying).", ["bat"], h=5)
mob("n2_allay", "An allay in a closed room (brain, flying).", ["allay"])
mob("n2_snow_golem", "A snow golem on grass (snow trail).", ["snow_golem"], floor="minecraft:grass_block")
mob("n2_husk", "A husk in a closed room.", ["husk"])
mob("n2_drowned", "A drowned in a water room.", ["drowned"], fluid="minecraft:water")
mob("n2_skeleton_golem", "A skeleton and an iron golem: the golem attacks the skeleton, the skeleton shoots back.", ["skeleton", "iron_golem"], n=10, at=["2.5 0 2.5", "7.5 0 7.5"])
mob("n2_spider", "A spider in a closed room.", ["spider"])
mob("n2_cave_spider", "A cave spider in a closed room.", ["cave_spider"])
mob("n2_enderman", "An enderman in a closed room (random teleports in daylight).", ["enderman"], h=5)
mob("n2_slime", "A slime (random size) killed: it splits into smaller slimes.", ["slime"], steps=[T(20), R("kill @e[type=minecraft:slime,limit=1]"), T(1), T(20), T(60)])
mob("n2_magma_cube", "A magma cube in a closed room (jumping).", ["magma_cube"])
mob("n2_witch", "A witch in a closed room.", ["witch"])
mob("n2_phantom", "A phantom in a large room (circling).", ["phantom"], n=12, h=8)
mob("n2_blaze", "A blaze in a closed room (hovering).", ["blaze"], h=5)
mob("n2_ghast", "A ghast in a large room (random float).", ["ghast"], n=12, h=10, at=["6 3 6"])
mob("n2_piglin", "A piglin in a closed room (brain, zombification timer outside the Nether).", ["piglin"])
mob("n2_hoglin", "A hoglin in a closed room (brain).", ["hoglin"])
mob("n2_zoglin", "A zoglin in a closed room (brain).", ["zoglin"])
mob("n2_wither_skeleton", "A wither skeleton in a closed room.", ["wither_skeleton"])
mob("n2_endermite", "An endermite in a closed room (lifetime).", ["endermite"])
mob("n2_guardian", "A guardian in a water room.", ["guardian"], fluid="minecraft:water")
mob("n2_shulker", "A shulker in a closed room (peeking).", ["shulker"], at=["4 0 4"])
mob("n2_vex", "A vex in a closed room (flying through blocks, life ticks).", ["vex"])
mob("n2_pillager", "A pillager in a closed room.", ["pillager"])
mob("n2_vindicator", "A vindicator in a closed room.", ["vindicator"])
mob("n2_ravager", "A ravager in a closed room.", ["ravager"], n=10)
mob("n2_creeper_ignite", "A creeper lit with flint and steel by a player: swelling and exploding.", ["creeper"],
    steps=[T(1), P("interact", item="minecraft:flint_and_steel", target="minecraft:creeper", player=[4, 0, 2], yaw=0), T(1), T(10), T(30), T(10)])
mob("n2_cow_breed", "Two cows fed wheat by a player: love mode, a calf.", ["cow", "cow"], at=["3 0 4", "5 0 4"],
    steps=[P("interact", item="minecraft:wheat", target="minecraft:cow", player=[3, 0, 2]), P("interact", item="minecraft:wheat", target="minecraft:cow", player=[5, 0, 2]), T(1), T(40), T(100)])
mob("n2_sheep_shear", "A sheep sheared by a player (wool drops from the entity's random).", ["sheep"],
    steps=[T(1), P("interact", item="minecraft:shears", target="minecraft:sheep", player=[4, 0, 2]), T(1), T(20)])
mob("n2_sheep_dye", "A sheep dyed red by a player.", ["sheep"], steps=[T(1), P("interact", item="minecraft:red_dye", target="minecraft:sheep", player=[4, 0, 2]), T(1), T(20)])
mob("n2_pig_saddle", "A pig saddled by a player.", ["pig"], steps=[T(1), P("interact", item="minecraft:saddle", target="minecraft:pig", player=[4, 0, 2]), T(1), T(20)])
mob("n2_cow_attack", "A cow hit by a player's fist: knockback, panic.", ["cow"], steps=[T(1), P("attack", target="minecraft:cow", player=[4, 0, 2.5]), T(1), T(10), T(40)])
mob("n2_zombie_sword", "A zombie hit with an iron sword by a player: damage, knockback, retaliation target.", ["zombie"],
    steps=[T(1), P("attack", item="minecraft:iron_sword", target="minecraft:zombie", player=[4, 0, 2.5]), T(1), T(10), T(40)])
# damage and death
mob("n2_fall_damage", "A cow summoned 12 blocks up: falling, fall damage on landing.", ["cow"], h=16, at=["4 12 4"], steps=[T(1), T(10), T(20), T(10), T(40)])
mob("n2_kill_drops", "A cow killed by /kill: death animation, loot table drops.", ["cow"], steps=[T(5), R("kill @e[type=minecraft:cow]"), T(1), T(10), T(20), T(20)])
mob("n2_drown", "A zombie in a closed water column: air supply and drowning damage.", ["zombie"], n=1, h=4, fluid="minecraft:water", at=["0.5 0 0.5"], steps=[T(1), T(100), T(200), T(40)])
mob("n2_suffocate", "A pig with a block set into its head: suffocation damage.", ["pig"], n=3, at=["1.5 0 1.5"], steps=[T(2), R("setblock 1 0 1 minecraft:sand"), T(1), T(10), T(20)])
mob("n2_cactus", "A pig in a pit next to a cactus: contact damage.", ["pig"], n=2, floor="minecraft:sand", extra=["setblock 1 0 1 minecraft:cactus"], at=["0.5 0 0.5"], steps=[T(1), T(20), T(40), T(40)])
mob("n2_berry_bush", "A pig inside a sweet berry bush: slowed, damaged when moving.", ["pig"], n=3, floor="minecraft:grass_block", extra=["setblock 1 0 1 minecraft:sweet_berry_bush[age=3]"],
    at=["1.5 0 1.5"], steps=[T(1), T(20), T(40), T(40)])
mob("n2_magma_floor", "A zombie on a magma floor: hot floor damage.", ["zombie"], n=3, floor="minecraft:magma_block", at=["1.5 0 1.5"], steps=[T(1), T(20), T(40), T(40)])
mob("n2_lava", "A zombie in lava: fire, burning damage.", ["zombie"], n=3, floor="minecraft:stone", extra=["setblock 1 0 1 minecraft:lava"], at=["1.5 0 1.5"], steps=[T(1), T(10), T(20), T(40)])
mob("n2_fire_block", "A pig standing in fire: set on fire, burning damage.", ["pig"], n=3, floor="minecraft:netherrack", extra=["setblock 1 0 1 minecraft:fire"], at=["1.5 0 1.5"], steps=[T(1), T(10), T(20), T(40)])
# projectiles and items thrown by a player
b2 = [0, -1, 0, 12, 6, 12]
sc("n2_throw_snowball", "A player throws a snowball at a wall.", b2, ["fill 0 0 10 12 5 10 minecraft:stone"],
   [P("use", item="minecraft:snowball", player=[6.5, 0, 2.5], yaw=0, pitch=-10), T(1), T(3), T(10)])
sc("n2_throw_egg", "A player throws eggs (1 in 8 a chick from the egg's random).", b2, ["fill 0 0 10 12 5 10 minecraft:stone"],
   [P("use", item="minecraft:egg", player=[6.5, 0, 2.5], yaw=0, pitch=-5), P("use", item="minecraft:egg", player=[4.5, 0, 2.5], yaw=0, pitch=-5), T(1), T(5), T(10), T(40)])
sc("n2_throw_xp_bottle", "A player throws a bottle o' enchanting: experience orbs that merge.", b2, [],
   [P("use", item="minecraft:experience_bottle", player=[6.5, 0, 2.5], yaw=0, pitch=0), T(1), T(10), T(20), T(40)])
sc("n2_arrow_zombie", "A dispenser shoots arrows at a zombie in a pen: hit, knockback, the arrow dropping.", [0, -1, 0, 12, 4, 6],
   ["setblock 1 0 2 minecraft:dispenser[facing=east]", "item replace block 1 0 2 container.0 with minecraft:arrow 2", "fill 7 0 1 9 2 3 minecraft:glass hollow", "setblock 7 0 2 minecraft:air",
    "setblock 7 1 2 minecraft:air", "summon minecraft:zombie 8.5 0 2.5"],
   [T(1), R("setblock 0 0 2 minecraft:redstone_block"), T(4), T(10), T(20), T(40)])
sc("n2_fire_charge", "A dispenser shoots a fire charge (a small fireball) at netherrack.", [0, -1, 0, 12, 4, 4],
   ["setblock 1 0 2 minecraft:dispenser[facing=east]", "item replace block 1 0 2 container.0 with minecraft:fire_charge 1", "fill 9 -1 1 9 2 3 minecraft:netherrack"],
   [R("setblock 0 0 2 minecraft:redstone_block"), T(3), T(3), T(10), T(20)])
sc("n2_firework", "A dispenser launches a firework rocket.", [0, -1, 0, 6, 20, 6],
   ["setblock 2 0 2 minecraft:dispenser[facing=up]", "item replace block 2 0 2 container.0 with minecraft:firework_rocket 1"],
   [R("setblock 1 0 2 minecraft:redstone_block"), T(3), T(5), T(10), T(30)])
# vehicles and other entities
sc("n2_boat_water", "A boat summoned above water: falling in, floating and bobbing.", [0, -1, 0, 6, 4, 6],
   ["fill 0 -1 0 6 0 6 minecraft:water"], [R("summon minecraft:boat 3 2 3"), T(1), T(10), T(20), T(40)])
sc("n2_boat_ice", "A boat summoned above packed ice: landing and sliding (ice friction).", [0, -1, 0, 6, 4, 6],
   ["fill 0 -1 0 6 -1 6 minecraft:packed_ice"], [R("summon minecraft:boat 3 1.5 3"), T(1), T(10), T(20)])
sc("n2_cart_slope", "A minecart summoned on an ascending rail: rolling down and along a flat rail.", [0, -1, 0, 12, 4, 3],
   ["fill 0 0 1 2 0 1 minecraft:stone", "setblock 3 0 1 minecraft:rail[shape=ascending_west]", "setblock 2 1 1 minecraft:rail[shape=east_west]", "fill 4 0 1 11 0 1 minecraft:rail[shape=east_west]",
    "fill 0 1 1 1 1 1 minecraft:stone"], [R("summon minecraft:minecart 3.5 0.6 1.5"), T(1), T(5), T(10), T(20), T(40)])
sc("n2_cart_powered", "A minecart at rest on a powered rail next to a wall: pushed off and along a curve.", [0, -1, 0, 12, 4, 8],
   ["setblock 0 0 1 minecraft:stone", "setblock 1 0 1 minecraft:powered_rail[shape=east_west,powered=true]", "setblock 1 -1 1 minecraft:redstone_block",
    "fill 2 0 1 5 0 1 minecraft:rail[shape=east_west]", "setblock 6 0 1 minecraft:rail[shape=south_west]", "fill 6 0 2 6 0 7 minecraft:rail[shape=north_south]"],
   [R("summon minecraft:minecart 1.5 0 1.5"), T(1), T(5), T(10), T(20), T(40)])
sc("n2_cart_collide", "Two minecarts summoned on the same rail cell push each other apart.", [0, -1, 0, 12, 4, 3],
   ["fill 0 0 1 12 0 1 minecraft:rail[shape=east_west]"], [R("summon minecraft:minecart 6.5 0 1.5", "summon minecraft:minecart 6.6 0 1.5"), T(1), T(5), T(10), T(20)])
sc("n2_hopper_cart_chest", "A hopper minecart under a chest on a rail pulls its items.", [0, -1, 0, 6, 3, 3],
   ["setblock 2 0 1 minecraft:rail[shape=east_west]", "setblock 2 1 1 minecraft:chest", "item replace block 2 1 1 container.0 with minecraft:cobblestone 5"],
   [R("summon minecraft:hopper_minecart 2.5 0 1.5"), T(1), T(4), T(10), T(20)])
sc("n2_tnt_cart", "A TNT minecart on a powered activator rail: primed, exploding.", [-4, -4, -4, 10, 4, 6],
   ["setblock 3 0 1 minecraft:activator_rail[shape=east_west]", "setblock 3 -1 1 minecraft:redstone_block"],
   [R("summon minecraft:tnt_minecart 3.5 0 1.5"), T(1), T(20), T(60), T(10)])
sc("n2_falling_torch", "Sand falling onto a torch and onto a slab: one breaks into an item, one lands.", [0, -1, 0, 6, 8, 3],
   ["setblock 1 0 1 minecraft:torch", "setblock 4 0 1 minecraft:stone_slab"], [R("setblock 1 6 1 minecraft:sand", "setblock 4 6 1 minecraft:gravel"), T(1), T(5), T(10), T(20)])
# player actions on blocks
def act(id, doc, setup, items, box=B, tail=(T(1), T(20))):
    sc(id, doc, box, setup, [P(k, **a) for k, a in items] + list(tail))
U = lambda item, pos, face="up", player=None, yaw=180, **k: ("use_on", dict(item=item, pos=pos, face=face, player=player or [pos[0] + 0.5, 0, pos[2] + 2.5], yaw=yaw, **k))
act("n2_strip_log", "An axe stripping logs (oak, birch) and a wood block.", ["setblock 1 0 1 minecraft:oak_log", "setblock 3 0 1 minecraft:birch_log[axis=x]", "setblock 5 0 1 minecraft:oak_wood"],
    [U("minecraft:iron_axe", [1, 0, 1], "south", yaw=180), U("minecraft:iron_axe", [3, 0, 1], "south"), U("minecraft:iron_axe", [5, 0, 1], "south")])
act("n2_shovel_path", "A shovel making dirt paths from grass, a campfire put out.", ["fill 1 -1 1 5 -1 1 minecraft:grass_block", "setblock 3 0 4 minecraft:campfire"],
    [U("minecraft:iron_shovel", [1, -1, 1]), U("minecraft:iron_shovel", [3, -1, 1]), U("minecraft:iron_shovel", [3, 0, 4])])
act("n2_hoe_till", "A hoe on grass, coarse dirt and rooted dirt.", ["setblock 1 -1 1 minecraft:grass_block", "setblock 3 -1 1 minecraft:coarse_dirt", "setblock 5 -1 1 minecraft:rooted_dirt"],
    [U("minecraft:iron_hoe", [1, -1, 1]), U("minecraft:iron_hoe", [3, -1, 1]), U("minecraft:iron_hoe", [5, -1, 1])], tail=(T(1), T(40)))
act("n2_copper_wax_scrape", "Honeycomb waxing copper, an axe scraping oxidised copper and removing wax.",
    ["setblock 1 0 1 minecraft:copper_block", "setblock 3 0 1 minecraft:oxidized_copper", "setblock 5 0 1 minecraft:waxed_cut_copper"],
    [U("minecraft:honeycomb", [1, 0, 1], "south"), U("minecraft:iron_axe", [3, 0, 1], "south"), U("minecraft:iron_axe", [5, 0, 1], "south")])
act("n2_cauldron", "Water into a cauldron from a bucket, a bottle taken out, a cauldron of lava.", ["setblock 1 0 1 minecraft:cauldron", "setblock 4 0 1 minecraft:cauldron"],
    [U("minecraft:water_bucket", [1, 0, 1]), U("minecraft:glass_bottle", [1, 0, 1]), U("minecraft:lava_bucket", [4, 0, 1])])
act("n2_place_door_bed", "A door and a bed placed by a player (two halves each, the bed's block entity).", [],
    [U("minecraft:oak_door", [1, -1, 1]), U("minecraft:red_bed", [4, -1, 2])], tail=(T(1), T(2)))
act("n2_place_sign_banner_head", "A sign, a wall sign, a banner and a skull placed by a player.", ["setblock 3 0 0 minecraft:stone"],
    [U("minecraft:oak_sign", [1, -1, 2], yaw=160), U("minecraft:oak_sign", [3, 0, 0], "south"), U("minecraft:white_banner", [5, -1, 2], yaw=200), U("minecraft:skeleton_skull", [6, -1, 5], yaw=135)],
    tail=(T(1), T(2)))
act("n2_portal_ignite", "An obsidian frame lit with flint and steel: a nether portal.", ["fill 1 0 2 4 4 2 minecraft:obsidian", "fill 2 1 2 3 3 2 minecraft:air"],
    [U("minecraft:flint_and_steel", [2, 0, 2], "up", player=[2.5, 0, 5.5])], tail=(T(1), T(20)))
act("n2_place_vehicles", "A boat on water, a minecart on a rail and a chest minecart placed by a player.", ["fill 0 -1 0 2 -1 2 minecraft:water", "setblock 5 0 1 minecraft:rail", "setblock 5 0 4 minecraft:rail"],
    [U("minecraft:oak_boat", [1, -1, 1], player=[1.5, 0, 4.5]), U("minecraft:minecart", [5, 0, 1], player=[5.5, 0, 6.5]), U("minecraft:chest_minecart", [5, 0, 4], player=[5.5, 0, 6.5])],
    tail=(T(1), T(10), T(20)))
act("n2_place_hanging", "An item frame, a painting and an armor stand placed by a player.", ["fill 0 0 0 7 3 0 minecraft:stone"],
    [U("minecraft:item_frame", [1, 1, 0], "south"), U("minecraft:painting", [4, 1, 0], "south"), U("minecraft:armor_stand", [6, -1, 4])], tail=(T(1), T(20)))
act("n2_end_crystal", "An end crystal placed on obsidian, then hit by a player: its explosion.", ["setblock 3 -1 3 minecraft:obsidian"],
    [U("minecraft:end_crystal", [3, -1, 3]), ("attack", dict(target="minecraft:end_crystal", player=[3.5, 0, 5.5]))], box=[-3, -4, -3, 9, 5, 9], tail=(T(1), T(5)))
act("n2_silverfish_block", "A player breaking infested stone: a silverfish comes out.", ["setblock 3 0 3 minecraft:infested_stone"],
    [("break", dict(pos=[3, 0, 3], player=[3.5, 0, 5.5]))], tail=(T(1), T(20), T(40)))
act("n2_bonemeal_sapling", "Bone meal on a birch sapling until it grows.", ["setblock 3 -1 3 minecraft:dirt", "setblock 3 0 3 minecraft:birch_sapling"],
    [U("minecraft:bone_meal", [3, 0, 3])] * 4, box=[0, -1, 0, 7, 10, 7], tail=(T(1),))
act("n2_pumpkin_carve", "Shears carving a pumpkin (seeds pop), a flower pot filled.", ["setblock 2 0 1 minecraft:pumpkin", "setblock 5 0 1 minecraft:flower_pot"],
    [U("minecraft:shears", [2, 0, 1], "south"), U("minecraft:poppy", [5, 0, 1], "up")], tail=(T(1), T(20)))
import catalogue_n3; catalogue_n3.add(sc, T, R)  # unit DT11: player movement
import catalogue_n4; catalogue_n4.add(sc, T, R)  # unit DT14: item frames, paintings, armor stands
import catalogue_fid; catalogue_fid.add(sc, T, R)  # unit fid (TASK-094): spreadplayers, entity selectors
import catalogue_deaths; catalogue_deaths.add(sc, T, R)  # unit deaths (TASK-094): a player next to zombie, skeleton, creeper
import catalogue_unload; catalogue_unload.add(sc, T, R)  # unit unload (TASK-094): entities of FULL chunks outside entity ticking
for s in S:
    with open(os.path.join(OUT, s["id"] + ".json"), "w") as f: json.dump(s, f); f.write("\n")
print(len(S))

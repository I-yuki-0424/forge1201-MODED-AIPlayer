"""Catalogue n4: item frames, paintings and armor stands (unit DT14, docs/proposed/fabric-engine/unit-DT14.md). Called by catalogue.py; every id
starts with n4_."""
def add(sc, T, R):
    B = [0, -1, 0, 7, 4, 7]
    def U(item, pos, face, player, yaw=180, **k): return {"use_on": dict(item="minecraft:" + item, pos=pos, face=face, player=player, yaw=yaw, **k)}
    def I(target, player, item=None, **k):
        d = dict(target="minecraft:" + target, player=player, **k)
        if item: d["item"] = "minecraft:" + item
        return {"interact": d}
    def A(target, player): return {"attack": dict(target="minecraft:" + target, player=player)}
    WALL = "fill 0 0 0 7 3 0 minecraft:stone"
    F = [3.5, 0, 2.5]                       # a player in front of the wall at x 3
    # ---------------- item frames ----------------
    sc("n4_frame_faces", "Item frames placed by a player on the six faces of a block (ItemFrameItem.mayPlace, the box and rotation by face).", B,
       ["setblock 3 1 3 minecraft:stone"],
       [U("item_frame", [3, 1, 3], "north", [3.5, 0, 1.0], 0), U("item_frame", [3, 1, 3], "south", [3.5, 0, 5.5]), U("item_frame", [3, 1, 3], "west", [1.5, 0, 3.5], -90),
        U("item_frame", [3, 1, 3], "east", [5.5, 0, 3.5], 90), U("item_frame", [3, 1, 3], "up", [3.5, 0, 5.5], pitch=60), U("item_frame", [3, 1, 3], "down", [3.5, 0, 5.5], pitch=-30), T(1)])
    sc("n4_glow_frame_place", "A glow item frame placed on a wall and one where nothing supports it (survives refuses).", B, [WALL],
       [U("glow_item_frame", [3, 1, 0], "south", F), U("glow_item_frame", [5, -1, 4], "up", [5.5, 0, 6.5]), U("glow_item_frame", [1, 0, 3], "south", [1.5, 0, 5.5]), T(1)])
    sc("n4_frame_put_item", "A player puts a stack's item into a frame (ItemFrame.interact: one taken, setItem).", B, [WALL],
       [U("item_frame", [3, 1, 0], "south", F), I("item_frame", F, "diamond", count=5), T(1)])
    sc("n4_frame_rotate", "A framed item rotated nine times (DATA_ROTATION, 8 steps).", B, [WALL],
       [U("item_frame", [3, 1, 0], "south", F), I("item_frame", F, "stick")] + [I("item_frame", F)] * 9 + [T(1)])
    sc("n4_frame_take_out", "A hit takes the item out of a frame (dropItem without the frame, ItemDropChance's draw, the item's position).", B, [WALL],
       [U("item_frame", [3, 1, 0], "south", F), I("item_frame", F, "apple"), A("item_frame", F), T(1), T(20)])
    sc("n4_frame_break", "A hit breaks an empty frame (BlockAttachedEntity.hurt: kill, the frame item dropped).", B, [WALL],
       [U("item_frame", [3, 1, 0], "south", F), A("item_frame", F), T(1), T(20)])
    sc("n4_frame_two_hits", "Two hits on a frame with an item: the item, then the frame.", B, [WALL],
       [U("glow_item_frame", [3, 1, 0], "south", F), I("glow_item_frame", F, "emerald"), A("glow_item_frame", F), A("glow_item_frame", F), T(1), T(20)])
    sc("n4_frame_support_gone", "A frame with an item whose block goes: it drops on the 101st tick (checkInterval).", B, [WALL],
       [U("item_frame", [3, 1, 0], "south", F), I("item_frame", F, "bread"), R("setblock 3 1 0 minecraft:air"), T(99), T(1), T(1), T(1), T(20)])
    sc("n4_frame_space_filled", "A block set into a frame's cell: the frame breaks at its next check.", B, [WALL],
       [U("item_frame", [3, 1, 0], "south", F), R("setblock 3 1 1 minecraft:glass"), T(100), T(1), T(20)])
    sc("n4_frame_fixed", "A summoned fixed frame with an item: hits and interactions do nothing, it outlives its block.", B,
       [WALL, 'summon minecraft:item_frame 3 1 1 {Facing:3b,Fixed:1b,Item:{id:"minecraft:clock",count:1}}'],
       [A("item_frame", F), I("item_frame", F, "stick"), R("setblock 3 1 0 minecraft:air"), T(101), T(1)])
    sc("n4_frame_invisible", "Summoned frames with Invisible and ItemRotation tags, and their saved keys.", B,
       [WALL, 'summon minecraft:item_frame 2 1 1 {Facing:3b,Invisible:1b}', 'summon minecraft:glow_item_frame 4 1 1 {Facing:3b,Item:{id:"minecraft:compass",count:1},ItemRotation:5b}'],
       [T(1), T(20)])
    sc("n4_frame_drop_chance", "A frame with ItemDropChance 0: a hit takes the item and drops nothing.", B,
       [WALL, 'summon minecraft:item_frame 3 1 1 {Facing:3b,Item:{id:"minecraft:apple",count:1},ItemDropChance:0.0f}'],
       [A("item_frame", F), T(1), T(10)])
    sc("n4_frame_comparator", "A comparator behind a wall reads the frame on its far side (rotation + 1; ComparatorBlock.getItemFrame).", [0, -1, 0, 7, 4, 7],
       ["setblock 3 0 2 minecraft:stone", "setblock 3 0 3 minecraft:comparator[facing=north]", "setblock 3 0 4 minecraft:redstone_wire", "setblock 3 0 5 minecraft:redstone_lamp"],
       [U("item_frame", [3, 0, 2], "north", [3.5, 0, 0.5], 0), T(4), I("item_frame", [3.5, 0, 0.5], "stick"), T(4), I("item_frame", [3.5, 0, 0.5]), I("item_frame", [3.5, 0, 0.5]), T(4),
        A("item_frame", [3.5, 0, 0.5]), T(4)])
    # ---------------- paintings ----------------
    sc("n4_painting_large", "A painting on a wide wall: the largest variants that fit, one drawn (Painting.create).", [0, -1, 0, 9, 6, 4],
       ["fill 0 0 0 9 5 0 minecraft:stone"], [U("painting", [5, 2, 0], "south", [5.5, 0, 3.5]), T(1)])
    sc("n4_painting_small", "A painting in a niche one block wide and two high (only 1 x 1 and 1 x 2 fit).", [0, -1, 0, 7, 4, 4],
       ["fill 0 0 0 7 3 0 minecraft:stone", "fill 2 0 1 2 3 1 minecraft:stone", "fill 4 0 1 4 3 1 minecraft:stone", "setblock 3 2 1 minecraft:stone"],
       [U("painting", [3, 0, 0], "south", [3.5, 0, 3.5]), T(1)])
    sc("n4_painting_floor", "A painting cannot go on a floor or a ceiling face; the item is kept.", B, ["setblock 3 2 3 minecraft:stone"],
       [U("painting", [3, -1, 3], "up", [3.5, 0, 5.5]), U("painting", [3, 2, 3], "down", [3.5, 0, 5.5]), T(1)])
    sc("n4_painting_break", "A hit breaks a painting: the painting item at its centre.", B, [WALL],
       [U("painting", [3, 1, 0], "south", F), A("painting", F), T(1), T(20)])
    sc("n4_painting_support_gone", "A painting whose wall is cut away drops at its 101st tick.", B, [WALL],
       [U("painting", [3, 1, 0], "south", F), R("fill 0 0 0 7 3 0 minecraft:air"), T(100), T(1), T(20)])
    sc("n4_painting_summon", "Paintings summoned with variant and facing tags (saved keys variant, facing, TileX / Y / Z).", [0, -1, 0, 7, 4, 7],
       ["fill 0 0 0 7 3 0 minecraft:stone", "fill 7 0 0 7 3 7 minecraft:stone", 'summon minecraft:painting 1 1 1 {variant:"minecraft:kebab",facing:0b}',
        'summon minecraft:painting 6 1 4 {variant:"minecraft:wanderer",facing:1b}'], [T(1), T(101)])
    # ---------------- armor stands ----------------
    sc("n4_stand_rotation", "Armor stands placed with several player yaws (snapped to 45 degrees) and one on a slab.", B,
       ["setblock 6 0 2 minecraft:stone_slab"],
       [U("armor_stand", [1, -1, 2], "up", [1.5, 0, 4.5], 37), U("armor_stand", [3, -1, 2], "up", [3.5, 0, 4.5], -100), U("armor_stand", [5, -1, 5], "up", [5.5, 0, 7.5], 170),
        U("armor_stand", [6, 0, 2], "up", [6.5, 0, 4.5], 0), T(1), T(5)])
    sc("n4_stand_blocked", "An armor stand refused where its box meets a block or another stand.", B, ["setblock 2 1 2 minecraft:stone"],
       [U("armor_stand", [2, -1, 2], "up", [2.5, 0, 4.5]), U("armor_stand", [4, -1, 2], "up", [4.5, 0, 4.5]), U("armor_stand", [4, -1, 2], "up", [4.5, 0, 4.5]), T(1)])
    sc("n4_stand_fall", "A summoned armor stand falls and lands (LivingEntity.travel without AI).", [0, -1, 0, 6, 8, 6], ["summon minecraft:armor_stand 3 6 3"],
       [T(1), T(5), T(10), T(20)])
    sc("n4_stand_equip", "Armour put on an armor stand by a player's interaction (interactAt: the item's slot).", B, ["summon minecraft:armor_stand 3 0 3"],
       [I("armor_stand", [3.5, 0, 5.0], "iron_helmet", at=[0, 1.8, 0]), I("armor_stand", [3.5, 0, 5.0], "diamond_chestplate", at=[0, 1.2, 0]),
        I("armor_stand", [3.5, 0, 5.0], "golden_boots", count=3, at=[0, 0.2, 0]), I("armor_stand", [3.5, 0, 5.0], "stick", at=[0, 1.0, 0]), T(1)])
    sc("n4_stand_take", "An empty hand takes armour off by the clicked height (getClickedSlot).", B,
       ['summon minecraft:armor_stand 3 0 3 {ArmorItems:[{id:"minecraft:iron_boots",count:1},{id:"minecraft:iron_leggings",count:1},{id:"minecraft:iron_chestplate",count:1},{id:"minecraft:iron_helmet",count:1}]}'],
       [I("armor_stand", [3.5, 0, 5.0], at=[0, 1.2, 0]), I("armor_stand", [3.5, 0, 5.0], at=[0, 0.2, 0]), I("armor_stand", [3.5, 0, 5.0], at=[0, 1.9, 0]), T(1)])
    sc("n4_stand_disabled", "DisabledSlots: the head may not be taken, the chest not filled; the arms shown take a sword.", B,
       ['summon minecraft:armor_stand 3 0 3 {ShowArms:1b,DisabledSlots:528384,ArmorItems:[{},{},{},{id:"minecraft:leather_helmet",count:1}]}'],
       [I("armor_stand", [3.5, 0, 5.0], at=[0, 1.9, 0]), I("armor_stand", [3.5, 0, 5.0], "iron_chestplate", at=[0, 1.2, 0]),
        I("armor_stand", [3.5, 0, 5.0], "iron_sword", at=[0, 1.0, 0]), T(1)])
    sc("n4_stand_hits", "Hits on an armor stand: a wobble, another after 10 ticks, then one within 5 ticks breaks it with its armour.", B,
       ['summon minecraft:armor_stand 3 0 3 {ArmorItems:[{},{},{},{id:"minecraft:iron_helmet",count:1}],HandItems:[{id:"minecraft:stick",count:1},{}],ShowArms:1b}'],
       [A("armor_stand", [3.5, 0, 5.0]), T(10), A("armor_stand", [3.5, 0, 5.0]), T(2), A("armor_stand", [3.5, 0, 5.0]), T(1), T(20)])
    sc("n4_stand_flags", "An armor stand summoned with Small, ShowArms, NoBasePlate, Invisible and a Pose; a marker that does not fall.", [0, -1, 0, 7, 6, 7],
       ['summon minecraft:armor_stand 2 0 2 {Small:1b,ShowArms:1b,NoBasePlate:1b,Pose:{Head:[10f,20f,0f],RightArm:[-60f,0f,0f]}}',
        'summon minecraft:armor_stand 5 0 5 {Invisible:1b}', 'summon minecraft:armor_stand 5 4 2 {Marker:1b}'],
       [T(1), T(10)])
    sc("n4_stand_dispense", "A dispenser puts armour on the armor stand in front of it (ArmorItem.dispenseArmor); a second helmet drops.", B,
       ["setblock 1 0 3 minecraft:dispenser[facing=east]", "item replace block 1 0 3 container.0 with minecraft:iron_helmet", "item replace block 1 0 3 container.1 with minecraft:iron_helmet", "summon minecraft:armor_stand 2 0 3"],
       [R("setblock 0 0 3 minecraft:redstone_block"), T(4), R("setblock 0 0 3 minecraft:air"), T(2), R("setblock 0 0 3 minecraft:redstone_block"), T(4), T(10)])

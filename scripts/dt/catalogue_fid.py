"""Unit fid (TASK-20261208-094, docs/proposed/sim-real/unit-fid.md): spreadplayers and the entity selector over entities.
spreadplayers draws from RandomSource.create() (seeded from the wall clock on the real server, not seedable): every scenario here is
built so that the outcome does not depend on the draws (one safe cell in range, or none)."""
def add(sc, T, R):
    pool = ["fill 3 0 3 13 0 13 minecraft:stone", "fill 4 0 4 12 0 12 minecraft:water", "summon minecraft:armor_stand 3.5 1 3.5"]
    # a coast corner: land where x >= 9 and z >= 9; around the centre 8.5, 8.5 with range 1 the cells 7..9 hold one dry cell, 9, 9
    sc("fid_spread_coast", "spreadplayers of an armor stand on a coast corner: only the one land cell in range is safe (no liquid under the spawn).", [0, -1, 0, 15, 4, 15],
       pool + ["fill 9 0 9 12 0 12 minecraft:stone"],
       [R("spreadplayers 8 8 0 1 false @e[type=minecraft:armor_stand]"), T(1), T(10)])
    # open water only: every position is unsafe, after 10000 rounds the command fails and nothing moves
    sc("fid_spread_sea", "spreadplayers over water only: could not spread, the armor stand stays where it was.", [0, -1, 0, 15, 4, 15],
       pool, [R("spreadplayers 8 8 0 1 false @e[type=minecraft:armor_stand]"), T(1), T(10)])
    # a slab under two air cells and a block above it: getSpawnY's scan from maxHeight + 1 (the stand lands on the slab under the roof)
    sc("fid_spread_under_roof", "spreadplayers onto one cell under a roof, with `under` 10: getSpawnY's scan, the roof above maxHeight ignored.", [0, -1, 0, 15, 14, 15],
       pool + ["setblock 9 0 9 minecraft:stone", "setblock 9 1 9 minecraft:oak_slab", "setblock 9 12 9 minecraft:glass"],
       [R("spreadplayers 8 8 0 1 under 10 false @e[type=minecraft:armor_stand]"), T(1), T(10)])
    # the selector over mobs and armor stands: kill the nearest stand, setblock under the others (execute at forks), a test of a zombie in range
    sc("fid_select_mobs", "Entity selectors over mobs: kill @e[type=..,limit=1,sort=nearest], execute at @e[type=..] forks, execute if/unless entity with x/y/z/distance.", [0, -1, 0, 15, 4, 15],
       [],
       [R("summon minecraft:armor_stand 2.5 0 2.5", "summon minecraft:armor_stand 6.5 0 6.5", "summon minecraft:armor_stand 12.5 0 12.5", "summon minecraft:zombie 10.5 0 3.5"), T(1),
        R("execute positioned 7 0 7 run kill @e[type=minecraft:armor_stand,limit=1,sort=nearest]"), T(1),
        R("execute at @e[type=minecraft:armor_stand] run setblock ~ ~-1 ~ minecraft:gold_block"),
        R("execute if entity @e[type=minecraft:zombie,x=10,y=0,z=3,distance=..6] run setblock 0 0 0 minecraft:diamond_block"),
        R("execute unless entity @e[type=minecraft:skeleton] run setblock 1 0 0 minecraft:emerald_block"),
        R("execute if entity @e[type=!minecraft:armor_stand,type=!minecraft:player,distance=..2,x=0,y=0,z=0] run setblock 2 0 0 minecraft:iron_block"),
        R("execute as @e[type=minecraft:armor_stand,sort=furthest,limit=1,x=0,y=0,z=0] at @s run setblock ~ ~1 ~ minecraft:glass"), T(1)])

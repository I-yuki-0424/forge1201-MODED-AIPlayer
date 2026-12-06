"""Catalogue 3: player movement (unit DT11, docs/proposed/fabric-engine/unit-DT11.md). Called by catalogue.py; every id starts with n3_.
A player `dtp` joins ({"join": {pos, yaw, pitch}}) and sends one move packet per tick ({"move": [entry, ...]}, an entry [x, y, z, ground] or
{"pos", "ground", "yaw", "pitch", "cmd": [...], "noconfirm", "still"}); the positions are the scenario's, plausible or wrong on purpose."""


def add(sc, T, R):
    B = [0, -1, 0, 7, 4, 7]

    def J(x, y, z, yaw=0, pitch=0): return {"join": {"pos": [x, y, z], "yaw": yaw, "pitch": pitch}}
    def M(*entries): return {"move": [e for es in entries for e in es]}
    def stand(p, n, ground=True): return [[p[0], p[1], p[2], ground] for _ in range(n)]
    def walk(a, b, n, ground=True):
        return [[a[0] + (b[0] - a[0]) * k / n, a[1] + (b[1] - a[1]) * k / n, a[2] + (b[2] - a[2]) * k / n, ground] for k in range(1, n + 1)]
    def fall(x, z, y0, y1):
        """A fall from y0 to y1 with the client's gravity (v = (v - 0.08) * 0.98 a tick), the last entry on the ground at y1."""
        out, v, y = [], 0.0, y0
        while True:
            v = (v - 0.08) * 0.98; y += v
            if y <= y1: out.append([x, y1, z, True]); return out
            out.append([x, y, z, False])
    def jump(x, z, y0, dx=0.0, dz=0.0):
        """One jump from the ground at y0 (0.42 up, gravity), moving (dx, dz) a tick, back on the ground at y0."""
        out, v, y = [], 0.42, y0
        while True:
            y += v; v = (v - 0.08) * 0.98; x += dx; z += dz
            if y <= y0: out.append([x, y0, z, True]); return out
            out.append([x, y, z, False])
    def cmd(e, *c): e = list(e); return [{"pos": e[0][:3], "ground": e[0][3], "cmd": list(c)}] + e[1:]
    P = (3.5, 0, 3.5)
    def WAIT(p): return M(stand(p, 61))   # ServerPlayer.spawnInvulnerableTime: 60 ticks after joining nothing but falls hurts

    # ---------------- the connection: accepted, refused, teleports ----------------
    sc("n3_stand", "A player standing still for 40 ticks: the server's own motion (gravity on the ground), food timer, nothing refused.", B, [],
       [J(*P), M(stand(P, 40))])
    sc("n3_walk", "A player walking 5 blocks at walking speed (no food exhaustion for walking).", B, [],
       [J(1.5, 0, 3.5, -90), M(walk((1.5, 0, 3.5), (6.5, 0, 3.5), 23)), M(stand((6.5, 0, 3.5), 3))])
    sc("n3_sprint", "A player sprinting 5 blocks (Player.checkMovementStatistics: 0.1 exhaustion a metre).", B, [],
       [J(1.5, 0, 3.5, -90), M(cmd(walk((1.5, 0, 3.5), (6.5, 0, 3.5), 18), "start_sprinting")), M(stand((6.5, 0, 3.5), 3))])
    sc("n3_sneak_walk", "A sneaking player walking 2 blocks (crouch statistics, the shift state).", B, [],
       [J(1.5, 0, 3.5, -90), M(cmd(walk((1.5, 0, 3.5), (3.5, 0, 3.5), 30), "press_shift_key")), M(stand((3.5, 0, 3.5), 3))])
    sc("n3_jump", "Three jumps in place (Player.jumpFromGround: 0.05 exhaustion each, the fall distance reset while rising).", B, [],
       [J(*P), M(jump(3.5, 3.5, 0), jump(3.5, 3.5, 0), jump(3.5, 3.5, 0)), M(stand(P, 3))])
    sc("n3_sprint_jump", "Sprint jumps forward (0.2 exhaustion a jump plus the sprint distance).", B, [],
       [J(0.5, 0, 3.5, -90), M(cmd(jump(0.5, 3.5, 0, 0.3), "start_sprinting"), jump(4.1, 3.5, 0, 0.3)), M(stand((7.7, 0, 3.5), 3))])
    sc("n3_sprint_jump_ticks", "The sprint jumps of n3_sprint_jump with a dump after every tick (the exhaustion and the server's motion tick by tick).", B, [],
       [J(0.5, 0, 3.5, -90)] + [M([e]) for e in cmd(jump(0.5, 3.5, 0, 0.3), "start_sprinting") + jump(4.1, 3.5, 0, 0.3) + stand((7.7, 0, 3.5), 3)])
    sc("n3_too_fast", "A move of 12 blocks in one tick: 'moved too quickly', a teleport back, the client confirms and walks on.", B, [],
       [J(1.5, 0, 3.5, -90), M(walk((1.5, 0, 3.5), (2.5, 0, 3.5), 5), [[14.5, 0, 3.5, True]], stand((2.5, 0, 3.5), 2), walk((2.5, 0, 3.5), (3.5, 0, 3.5), 5))])
    sc("n3_wall", "A move into a stone wall: 'moved wrongly' / colliding with something new, a teleport back.", B, ["fill 5 0 0 5 2 7 minecraft:stone"],
       [J(3.5, 0, 3.5, -90), M(walk((3.5, 0, 3.5), (4.6, 0, 3.5), 4), stand((4.6, 0, 3.5), 2), stand((4.2, 0, 3.5), 3))])
    sc("n3_noconfirm", "A refused move whose teleport the client does not confirm: moves are ignored, the teleport is sent again after 20 ticks.", B, [],
       [J(1.5, 0, 3.5, -90), M([[13.5, 0, 3.5, True]], [{"pos": [2.5, 0, 3.5], "ground": True, "noconfirm": True} for _ in range(25)], stand((2.5, 0, 3.5), 3))])
    sc("n3_float_kick", "A player hovering in the air (no blocks around, allow-flight off): kicked for flying after 80 ticks.", B, [],
       [J(3.5, 6, 3.5), M(stand((3.5, 6, 3.5), 90, False))])
    sc("n3_sneak_edge", "A sneaking player walking over the edge of a one-block drop: Player.maybeBackOffFromEdge stops it, the packet is refused.", B,
       ["fill 5 -1 0 7 -1 7 minecraft:air"],
       [J(3.5, 0, 3.5, -90), M(cmd(walk((3.5, 0, 3.5), (5.5, 0, 3.5), 8), "press_shift_key"), stand((4.7, 0, 3.5), 3))])
    sc("n3_slab_step", "A player walking up onto a bottom slab (Entity.collide's step-up).", B, ["fill 4 0 0 7 0 7 minecraft:stone_slab"],
       [J(2.5, 0, 3.5, -90), M(walk((2.5, 0, 3.5), (3.6, 0, 3.5), 5), walk((3.6, 0.5, 3.5), (5.5, 0.5, 3.5), 8), stand((5.5, 0.5, 3.5), 3))])

    # ---------------- falls and the block landed on ----------------
    sc("n3_fall_4", "A fall of 4 blocks onto stone: 1 damage (fall distance - 3).", B, [], [J(3.5, 4, 3.5), M(fall(3.5, 3.5, 4, 0), stand(P, 3))])
    sc("n3_fall_10", "A fall of 10 blocks onto stone: 7 damage, the hurt time.", B, [], [J(3.5, 10, 3.5), M(fall(3.5, 3.5, 10, 0), stand(P, 5))])
    sc("n3_fall_hay", "A fall of 10 blocks onto a hay bale: HayBlock.fallOn takes a fifth.", B, ["setblock 3 0 3 minecraft:hay_block"],
       [J(3.5, 11, 3.5), M(fall(3.5, 3.5, 11, 1), stand((3.5, 1, 3.5), 3))])
    sc("n3_fall_slime", "A fall of 8 blocks onto slime: no damage, SlimeBlock.updateEntityAfterFallOn bounces the server's motion.", B, ["setblock 3 0 3 minecraft:slime_block"],
       [J(3.5, 9, 3.5), M(fall(3.5, 3.5, 9, 1), stand((3.5, 1, 3.5), 3))])
    sc("n3_fall_bed", "A fall of 8 blocks onto a bed: half the damage, the bed's bounce.", B,
       ["setblock 3 0 3 minecraft:red_bed[facing=south,part=foot]", "setblock 3 0 4 minecraft:red_bed[facing=south,part=head]"],
       [J(3.5, 8.5625, 3.5), M(fall(3.5, 3.5, 8.5625, 0.5625), stand((3.5, 0.5625, 3.5), 3))])
    sc("n3_fall_honey", "A fall of 8 blocks onto a honey block: HoneyBlock.fallOn takes a fifth.", B, ["setblock 3 0 3 minecraft:honey_block"],
       [J(3.5, 8.9375, 3.5), M(fall(3.5, 3.5, 8.9375, 0.9375), stand((3.5, 0.9375, 3.5), 3))])
    sc("n3_fall_water", "A fall of 10 blocks into water two deep: the water resets the fall, no damage.", B, ["fill 2 -2 2 4 -1 4 minecraft:water"],
       [J(3.5, 8, 3.5), M(fall(3.5, 3.5, 8, -2), stand((3.5, -2, 3.5), 3))])
    sc("n3_fall_cobweb", "A fall of 6 blocks through cobwebs: makeStuckInBlock resets the fall.", B, ["fill 3 0 3 3 1 3 minecraft:cobweb"],
       [J(3.5, 6, 3.5), M(fall(3.5, 3.5, 6, 0), stand(P, 3))])
    sc("n3_fall_ladder", "A fall of 8 blocks down a ladder column: the climbable block resets the fall.", B,
       ["fill 3 0 4 3 4 4 minecraft:stone", "fill 3 0 3 3 3 3 minecraft:ladder[facing=north]"],
       [J(3.5, 8, 3.5), M(fall(3.5, 3.5, 8, 0), stand(P, 3))])
    sc("n3_fall_vines", "A fall of 8 blocks through vines: climbable, the fall resets.", B,
       ["fill 3 0 4 3 4 4 minecraft:stone", "fill 3 0 3 3 3 3 minecraft:vine[south=true]"],
       [J(3.5, 8, 3.5), M(fall(3.5, 3.5, 8, 0), stand(P, 3))])
    sc("n3_fall_twisting", "A fall of 8 blocks through twisting vines: climbable, the fall resets.", B,
       ["fill 3 0 3 3 1 3 minecraft:twisting_vines_plant", "setblock 3 2 3 minecraft:twisting_vines"],
       [J(3.5, 8, 3.5), M(fall(3.5, 3.5, 8, 0), stand(P, 3))])
    sc("n3_fall_scaffold", "A fall of 7 blocks onto the top of a scaffolding column: full damage.", B, ["fill 3 0 3 3 2 3 minecraft:scaffolding[distance=0]"],
       [J(3.5, 10, 3.5), M(fall(3.5, 3.5, 10, 3), stand((3.5, 3, 3.5), 3))], )
    sc("n3_fall_powder_snow", "A fall of 6 blocks into powder snow: no damage (PowderSnowBlock.fallOn), stuck in it.", B, ["setblock 3 0 3 minecraft:powder_snow"],
       [J(3.5, 6, 3.5), M(fall(3.5, 3.5, 6, 0), stand(P, 5))])
    sc("n3_farmland", "Landings on farmland from 2 blocks: FarmBlock.fallOn draws Level.random against the fall to trample it.", B,
       ["fill 2 -1 2 4 -1 4 minecraft:farmland"],
       [J(3.5, 2, 3.5), M(fall(3.5, 3.5, 2, 0), stand(P, 2)), {"run": ["tp dtp 3.5 2 3.5"]}, M(fall(3.5, 3.5, 2, 0), stand(P, 2))])
    sc("n3_creative_fall", "A creative player falling 10 blocks: no fall distance, no damage.", B, [],
       [J(3.5, 10, 3.5), {"run": ["gamemode creative dtp"]}, M(fall(3.5, 3.5, 10, 0), stand(P, 3))])

    # ---------------- blocks the player touches ----------------
    sc("n3_plate", "A player walking onto a stone pressure plate, standing, leaving: the plate's power and its 20-tick check.", B,
       ["setblock 4 0 3 minecraft:stone_pressure_plate", "setblock 4 0 4 minecraft:redstone_lamp"],
       [J(2.5, 0, 3.5, -90), M(walk((2.5, 0, 3.5), (4.5, 0.0625, 3.5), 8), stand((4.5, 0.0625, 3.5), 25), walk((4.5, 0.0625, 3.5), (6.5, 0, 3.5), 8)), T(25)])
    sc("n3_tripwire", "A player walking through a tripwire between two hooks.", B,
       ["setblock 3 0 0 minecraft:stone", "setblock 3 0 6 minecraft:stone", "setblock 3 0 1 minecraft:tripwire_hook[facing=south,attached=true]",
        "setblock 3 0 5 minecraft:tripwire_hook[facing=north,attached=true]", "fill 3 0 2 3 0 4 minecraft:tripwire[attached=true,north=true,south=true]"],
       [J(1.5, 0, 3.5, -90), M(walk((1.5, 0, 3.5), (5.5, 0, 3.5), 16), stand((5.5, 0, 3.5), 15))])
    sc("n3_redstone_ore", "A player walking onto redstone ore: RedStoneOreBlock.stepOn lights it.", B, ["setblock 4 -1 3 minecraft:redstone_ore"],
       [J(2.5, 0, 3.5, -90), M(walk((2.5, 0, 3.5), (4.5, 0, 3.5), 8), stand((4.5, 0, 3.5), 5)), T(40)])
    sc("n3_turtle_egg", "A player walking back and forth over turtle eggs: TurtleEggBlock.stepOn's 1 in 100 draw each step.", B, ["setblock 4 0 3 minecraft:turtle_egg[eggs=4]"],
       [J(2.5, 0.4375, 3.5, -90), M(*[walk((2.5, 0.4375, 3.5), (5.5, 0.4375, 3.5), 10) + walk((5.5, 0.4375, 3.5), (2.5, 0.4375, 3.5), 10) for _ in range(6)])])
    sc("n3_magma", "A player standing on magma: MagmaBlock.stepOn hurts (1 a hit, the 10-tick cooldown).", B, ["setblock 3 -1 3 minecraft:magma_block"],
       [J(*P), WAIT(P), M(stand(P, 30))])
    sc("n3_magma_sneak", "A sneaking player on magma: stepping carefully, no damage.", B, ["setblock 3 -1 3 minecraft:magma_block"],
       [J(*P), WAIT(P), M(cmd(stand(P, 30), "press_shift_key"))])
    sc("n3_cactus", "A player walking into a cactus: CactusBlock.entityInside hurts.", B, ["setblock 5 0 3 minecraft:cactus"],
       [J(3.5, 0, 3.5, -90), WAIT((3.5, 0, 3.5)), M(walk((3.5, 0, 3.5), (4.76, 0, 3.5), 5), stand((4.76, 0, 3.5), 25))])
    sc("n3_berry_bush", "A player walking through a sweet berry bush: stuck in it, hurt while moving.", B, ["setblock 4 0 3 minecraft:sweet_berry_bush[age=2]"],
       [J(2.5, 0, 3.5, -90), WAIT((2.5, 0, 3.5)), M(walk((2.5, 0, 3.5), (5.5, 0, 3.5), 30), stand((5.5, 0, 3.5), 3))])
    sc("n3_campfire", "A player standing on a lit campfire: CampfireBlock.entityInside hurts.", B, ["setblock 3 0 3 minecraft:campfire"],
       [J(3.5, 0.4375, 3.5), WAIT((3.5, 0.4375, 3.5)), M(stand((3.5, 0.4375, 3.5), 25))])
    sc("n3_fire", "A player standing in fire: fire ticks and in-fire damage, then walking out.", B, ["setblock 3 0 3 minecraft:fire"],
       [J(2.5, 0, 3.5), WAIT((2.5, 0, 3.5)), M(walk((2.5, 0, 3.5), P, 4), stand(P, 15), walk(P, (6.5, 0, 3.5), 10), stand((6.5, 0, 3.5), 25))])
    sc("n3_lava", "A player standing in a lava pit: set on fire for 15 s, lava damage.", [0, -2, 0, 7, 4, 7], ["setblock 3 -1 3 minecraft:lava"],
       [J(1.5, 0, 3.5), WAIT((1.5, 0, 3.5)), {"run": ["tp dtp 3.5 -1 3.5"]}, M(stand((3.5, -1, 3.5), 25))])
    sc("n3_dripleaf", "A player standing on a big dripleaf: it tilts (BigDripleafBlock.entityInside).", B, ["setblock 4 0 3 minecraft:big_dripleaf[facing=west]"],
       [J(4.5, 0.9375, 3.5), M(stand((4.5, 0.9375, 3.5), 30))])
    sc("n3_cobweb_walk", "A player walking into a cobweb at walking speed: the stuck move is shorter, refused.", B, ["setblock 4 0 3 minecraft:cobweb"],
       [J(2.5, 0, 3.5, -90), M(walk((2.5, 0, 3.5), (5.5, 0, 3.5), 12), stand((5.5, 0, 3.5), 3))])
    sc("n3_soul_sand", "A player walking over soul sand (the block speed factor on the server's motion).", B, ["fill 3 -1 0 5 -1 7 minecraft:soul_sand"],
       [J(1.5, 0, 3.5, -90), M(walk((1.5, 0, 3.5), (6.5, -0.125, 3.5), 25), stand((6.5, 0, 3.5), 3))])

    # ---------------- health, food, air ----------------
    sc("n3_drown", "A player standing at the bottom of a pool 3 deep: the air runs out, then drowning damage.", [0, -4, 0, 7, 1, 7], ["fill 2 -3 2 4 -1 4 minecraft:water"],
       [J(3.5, -3, 3.5), M(stand((3.5, -3, 3.5), 100)), M(stand((3.5, -3, 3.5), 100)), M(stand((3.5, -3, 3.5), 140)), M(walk((3.5, -3, 3.5), (3.5, 0, 3.5), 4), stand(P, 20))])
    sc("n3_suffocate", "A player whose head cell becomes stone: suffocation damage.", B, [],
       [J(*P), WAIT(P), {"run": ["setblock 3 1 3 minecraft:stone"]}, M(stand(P, 25))])
    sc("n3_void", "A player below the world (y -140): 4 damage a tick through the hurt cooldown until it dies.", B, [],
       [J(3.5, -140, 3.5), M([{"still": True} for _ in range(30)])])
    sc("n3_hunger", "A player with the hunger effect standing: exhaustion from the effect, the food level drops.", B, [],
       [J(*P), {"run": ["effect give dtp minecraft:hunger 30 9"]}, M(stand(P, 60)), M(stand(P, 60))])
    sc("n3_regen", "A player hurt by a fall heals: natural regeneration from saturation (FoodData.tick).", B, [],
       [J(3.5, 9, 3.5), M(fall(3.5, 3.5, 9, 0), stand(P, 40)), M(stand(P, 60))])
    sc("n3_sprint_food", "A long sprint back and forth: exhaustion over 4 eats saturation, then food.", [0, -1, 0, 15, 4, 7], [],
       [J(0.5, 0, 3.5, -90), M(cmd(walk((0.5, 0, 3.5), (15.5, 0, 3.5), 54), "start_sprinting"), *[walk((15.5, 0, 3.5), (0.5, 0, 3.5), 54) + walk((0.5, 0, 3.5), (15.5, 0, 3.5), 54) for _ in range(3)])])

    # ---------------- items and experience ----------------
    sc("n3_pickup", "A player walking over two items (no pickup delay): ItemEntity.playerTouch puts them in the inventory in order.", B,
       ["summon minecraft:item 5.5 0 3.5 {Item:{id:\"minecraft:cobblestone\",count:3},PickupDelay:0s}", "summon minecraft:item 6.5 0 3.5 {Item:{id:\"minecraft:oak_planks\",count:5},PickupDelay:0s}"],
       [J(2.5, 0, 3.5, -90), M(walk((2.5, 0, 3.5), (6.5, 0, 3.5), 16), stand((6.5, 0, 3.5), 5))])
    sc("n3_pickup_delay", "An item under a standing player with a pickup delay of 30: picked up when the delay ends.", B,
       ["summon minecraft:item 3.5 0 3.5 {Item:{id:\"minecraft:stick\",count:2},PickupDelay:30s}"], [J(*P), M(stand(P, 40))])
    sc("n3_xp_orb", "An experience orb near a standing player: it moves to the player and is picked up (XpTotal, XpLevel, Score).", B,
       ["summon minecraft:experience_orb 5.5 0.5 3.5 {Value:7s}"], [J(*P), M(stand(P, 40))])

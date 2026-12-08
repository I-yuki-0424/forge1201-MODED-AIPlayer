"""Unit deaths (TASK-20261208-094, docs/proposed/sim-real/unit-deaths.md): a player standing still on Normal at night next to the monsters that
killed the real move_a bots (zombie, skeleton, creeper). The player `dtp` joins, waits out the 60 ticks of spawn invulnerability, then stands
(one move packet a tick, the knockback velocity ignored as a still client does); the dumps hold its Health, HurtTime, AbsorptionAmount and
food fields and the mob's state, so the damage timeline is compared step by step."""


def add(sc, T, R):
    P = (1.5, 0, 3.5)
    def J(x, y, z, yaw=-90): return {"join": {"pos": [x, y, z], "yaw": yaw, "pitch": 0}}
    def M(n): return {"move": [[P[0], P[1], P[2], True] for _ in range(n)]}
    night = ["time set 18000"]
    # the zombie scenarios end before the player dies: a dead player's own ticks (DeathTime, its travel, the removal after 20) are not
    # modelled (pmove.rs) and a bot respawns at once
    alive = (10, 10, 10, 10, 20, 20, 20, 40, 40)
    def fight(id, doc, box, *mobs, tail=(10, 10, 10, 10, 20, 20, 20, 40, 40, 60)):
        # the mob comes after the 60 ticks of spawn invulnerability, so its first attack meets a player that can be hurt
        sc(id, doc, box, night, [J(*P), M(61), R(*mobs)] + [M(n) for n in tail])
    fight("dd_zombie_player", "A zombie summoned 5 blocks from a still player on Normal at night: approach, melee hits (damage 3), the 20-tick cooldown, knockback.",
          [0, -1, 0, 9, 4, 7], "summon minecraft:zombie 6.5 0 3.5", tail=alive)
    fight("dd_skeleton_player", "A skeleton 8 blocks from a still player on Normal at night: RangedBowAttackGoal, arrow damage and spread, the hit rate.",
          [0, -1, 0, 11, 4, 7], "summon minecraft:skeleton 9.5 0 3.5")
    fight("dd_creeper_player", "A creeper 3 blocks from a still player on Normal at night: swell, explosion damage to the player, then natural regeneration.",
          [0, -1, 0, 9, 4, 7], "summon minecraft:creeper 4.5 0 3.5", tail=(10, 10, 10, 10, 10, 20, 40, 80, 80))
    fight("dd_two_zombies", "Two zombies at a still player: two attackers inside one invulnerability window, down to a few hearts.",
          [0, -1, 0, 9, 4, 7], "summon minecraft:zombie 6.5 0 2.5", "summon minecraft:zombie 6.5 0 4.5", tail=alive)

    # a walking player (n3's walking speed, about 0.216 a tick): back and forth along z at x 1.5, a dump every 23 ticks (one leg)
    def leg(z0, z1, n=23): return [[1.5, 0, z0 + (z1 - z0) * k / n, True] for k in range(1, n + 1)]
    def walking(legs): return [{"move": leg(1.5, 6.5) if i % 2 == 0 else leg(6.5, 1.5)} for i in range(legs)]
    def walk_fight(id, doc, box, *mobs, legs=8):
        sc(id, doc, box, night, [J(1.5, 0, 1.5, 0), {"move": [[1.5, 0, 1.5, True] for _ in range(61)]}, R(*mobs)] + walking(legs))
    walk_fight("dd_skeleton_walker", "A skeleton 8 blocks from a player walking back and forth across its line of fire on Normal at night: aim at a moving target, hits and misses.",
               [0, -1, 0, 11, 4, 7], "summon minecraft:skeleton 9.5 0 3.5")
    walk_fight("dd_zombie_chase", "A zombie chasing a player walking back and forth on Normal at night: pursuit, reach and the attack cooldown against a moving target.",
               [0, -1, 0, 11, 4, 7], "summon minecraft:zombie 8.5 0 3.5")
    fight("dd_witch_player", "A witch 5 blocks from a still player on Normal at night: thrown potions (harming, poison, slowness, weakness), the magic damage.",
          [0, -1, 0, 9, 4, 7], "summon minecraft:witch 6.5 0 3.5", tail=(10, 10, 10, 10, 20, 20, 20) + (2,) * 40)

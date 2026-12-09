"""Unit unload (TASK-20261208-094, docs/proposed/sim-real/unit-unload.md): chunk ticket levels. The real side forceloads chunks -2..2
(level 31): they tick entities; chunks 3 and 4 around them are BLOCK_TICKING / FULL only, so their entities are in TRACKED sections,
not in the entityTickList: they stay as they are (no gravity, no fuse, no AI). `wide` 4 makes the Rust side load chunks -4..4 with the
same ticket levels (serve/dt.rs, tools/sim/src/tickets.rs)."""
def add(sc, T, R):
    # chunk 3 is x 48..63: a pig in the air there stays put; the same pig in chunk 1 falls (the real side also keeps a primed TNT's fuse
    # and freezes an arrow at the border, x 48.06: the Rust /summon reads no TNT or arrow tags, so they are not in the scenarios)
    sc("ul_border_frozen", "Entities in a FULL chunk next to the forced ones (chunk 3: BLOCK_TICKING, not ENTITY_TICKING) do not tick: a pig hangs in the air; a pig in chunk 1 falls.",
       [0, -1, 0, 63, 6, 15], [],
       [R("summon minecraft:pig 56.5 4 8.5", "summon minecraft:pig 24.5 4 8.5"), T(1), T(30)], wide=4)
    # a falling pig teleported from chunk 2 into chunk 3 stops there (its motion kept), and ticks again once teleported back
    sc("ul_border_tp", "A pig falling in chunk 2 is teleported into chunk 3 (stops ticking, mid-air) and back (falls on).",
       [32, -1, 0, 63, 6, 15], [],
       [R("summon minecraft:pig 40.5 5 8.5"), T(2), R("tp @e[type=minecraft:pig] 56.5 5 8.5"), T(10), R("tp @e[type=minecraft:pig] 40.5 5 8.5"), T(10)], wide=4)

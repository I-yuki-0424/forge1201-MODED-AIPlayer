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
    # the whole ring: chunks -3 (BLOCK_TICKING) and 4 (FULL, level 33), a corner (-3, -3); a pig in chunk 2 (entity ticking) falls.
    # (A teleport across the border is not here: the Rust /tp moves players only; the real side zeroes the pig's motion and sets OnGround.)
    sc("ul_border_ring", "Pigs in the air in chunks -3, 4 and (-3, -3) around the forced -2..2 hang there; the one in chunk 2 falls.",
       [-48, -1, -48, 79, 6, 15], [],
       [R("summon minecraft:pig -40.5 4 8.5", "summon minecraft:pig 72.5 4 8.5", "summon minecraft:pig -40.5 4 -40.5", "summon minecraft:pig 40.5 4 8.5"), T(1), T(20)], wide=4)

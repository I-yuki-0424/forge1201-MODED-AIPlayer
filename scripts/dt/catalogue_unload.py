"""Unit unload (TASK-20261208-094, docs/proposed/sim-real/unit-unload.md): chunk ticket levels. The real side forceloads chunks -2..2
(level 31): they tick entities; chunks 3 and 4 around them are BLOCK_TICKING / FULL only, so their entities are in TRACKED sections,
not in the entityTickList: they stay as they are (no gravity, no fuse, no AI). `wide` 4 makes the Rust side load chunks -4..4 with the
same ticket levels (serve/dt.rs, tools/sim/src/tickets.rs)."""
def add(sc, T, R):
    # chunk 3 is x 48..63: a pig and a primed TNT in the air there stay put; the same pig in chunk 1 falls
    sc("ul_border_frozen", "Entities in a FULL chunk next to the forced ones (chunk 3: BLOCK_TICKING, not ENTITY_TICKING) do not tick: a pig and a primed TNT hang in the air; a pig in chunk 1 falls.",
       [0, -1, 0, 63, 6, 15], [],
       [R("summon minecraft:pig 56.5 4 8.5", "summon minecraft:pig 24.5 4 8.5", "summon minecraft:tnt 60.5 5 4.5 {fuse:3}"), T(1), T(30)], wide=4)
    # a pig pushed from chunk 2 towards chunk 3: it slides over the border and stops ticking there (its motion kept)
    sc("ul_border_cross", "A pig with motion crosses from chunk 2 (entity ticking) into chunk 3 and stops there, its last motion kept.",
       [32, -1, 0, 63, 4, 15], [],
       [R("summon minecraft:pig 46.5 0 8.5 {Motion:[1.5d,0.0d,0.0d],NoAI:1b}"), T(1), T(5), T(20)], wide=4)
    # chunk 4 (FULL, level 33) and a summon in chunk 2 with an arrow flying out into chunk 3
    sc("ul_arrow_out", "An arrow shot from chunk 2 into chunk 3 freezes in flight at the border.",
       [32, -1, 0, 79, 8, 15], [],
       [R("summon minecraft:arrow 44.5 4 8.5 {Motion:[1.2d,0.1d,0.0d]}"), T(1), T(10), T(20)], wide=4)

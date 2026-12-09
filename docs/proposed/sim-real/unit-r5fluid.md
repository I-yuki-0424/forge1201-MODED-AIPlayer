# mine_b fluid gap at the world spawn: the Rust server dropped generation's fluid ticks (TASK-20261208-094, unit r5fluid, 2026-12-10)

The real and Rust-server fluid counts in mine_b's box differed because the Rust server dropped the fluid ticks that vanilla world generation schedules. The water cell of r5 that differs is a decoration-order effect that vanilla itself does not repeat. The first cause is fixed here, and it is proven exactly on q6.

## Question

Two mine_b lines in `/mnt/data/forgeaip-play/t26/out/b2-gap-placeb-mineb.md` differ between the real server and the Rust server:

| line | seed | box | real scan | Rust server scan (sweep-b2a) |
|---|---|---|---|---|
| real-mnb-q6 | 9208748567382084859 | chunk 0,0, top 72 | lava 666, water 140 (`mine_b-b2v-1207-2152/mine_b-w6.json`) | lava 739, water 19 |
| real-mnb-r5 | 6787335518947524859 | chunk 0,0, top 131 | ring: lava 1 (`mine_b-b2v-1208-0146/mine_b-w5.json`) | ring: water 1 (`sweep-b2a/lines/real-mnb-r5`) |

The scan is `scripts/t26/mine_b.js` lines 60-68. It counts fluid blocks by name over x, z -1..16 and y bottom..top, before the job starts.

## 1. Generation is the same, in the order the oracle uses

The real server's generation was dumped with the oracle:
`OUT_ROOT=/mnt/data/forgeaip-play/wg/oracle/r5fluid scripts/wg/oracle.sh SEED overworld -1..1,-1..1`, which decorates row by row, as the Rust server does.
Fluid blocks in box + ring at the FEATURES stage (`post` is the same):

- **q6:** box lava 587 + ring 152 = **739**, and box water 14 + ring 5 = **19**. These are exactly the Rust server's numbers.
- **r5:** one fluid cell, **water at 3,31,-1**. It is placed by FEATURES: the cell is stone at noise, surface and carvers. It has dripstone below, stone on four sides and air above, so it is a DripstoneClusterFeature pool, not a spring, which needs rock above. The Rust server's bot left its `lake` temp block on this same cell (`temps [[3,31,-1,"lake"]]`).

So the Rust server's fresh generation equals the real server's for both seeds.

## 2. The decoration order changes r5's water pool (vanilla non-determinism)

Vanilla decorates chunks in the order its worker threads happen to finish them (wg-oracle.md, "Checked against saved worlds"). The oracle was rerun with seven `featuresOrder` permutations of the 5 x 5 around 0,0: column-major, outside-in, reversed rows, centre-first spiral and three random shuffles. Request files: `/tmp/r5f/req/`, output in `/mnt/data/forgeaip-play/wg/oracle/r5fluid/ord/`.

| seed | orders with the pool | orders without it |
|---|---|---|
| r5 (water at 3,31,-1) | col, outin, rnd1 (rnd1 also has a second ring water cell) | rev, rnd2, rnd3, spiral |
| q6 water | col, outin, rnd1: 19 | rev, rnd2, rnd3, spiral: 2 |

q6 lava is 739 in all seven orders.

So r5's ring water depends on the decoration order. The real world can lack it when the Rust server has it, and neither side is wrong. It is not a server gap: no deterministic port can match a race. The real worlds themselves are gone: the `forgeaip-w121-N` volumes now hold other seeds.

## 3. The server gap: fluid ticks scheduled during generation never ran

The real q6 numbers (+121 water, -73 lava) mean the fluids had flowed before the scan. Vanilla 1.21.1 schedules fluid ticks during generation:

- `SpringFeature` calls `scheduleTick(pos, fluid, 0)` for every spring it places.
- `GeodeFeature` calls it for each fluid next to a crack.
- `StructurePiece.placeBlock` calls it for a placed state that holds a fluid. This covers the nether fortress lava too.

Through `WorldGenTickAccess` these ticks go into the `ProtoChunkTicks` of the chunk that holds the position: `SavedTick` delay 0, once per (position, fluid).
`ChunkMap.prepareTickingChunk` runs `postProcessGeneration` and then `ServerLevel.startTickingChunk`, which calls `LevelChunkTicks.unpack(gameTime)`. The ticks are then due at once.

The Rust server ported the post-processing marks, but not these ticks. Its springs and geode cracks stood still until a neighbour changed. That is why the sim's q6 scan saw the fluids as generated, and why r5's water only moved once the bot opened it.

**Fix** (`tools/sim`):

- `wg/feature/region.rs`: `FChunk.fluid_ticks`, `World::schedule_fluid`, `fluid_type`.
- The three call sites: the spring in `features.rs`, the geode crack in `features2.rs` (neighbours in Direction order) and `pieces.rs` `place_if`.
- `serve/wgen.rs`: the ticks are carried to FULL and scheduled in `finish_chunk` right after the post-processing, due at the current game time.
- `serve/wgen.rs`: the ticks are also carried through the features-status proto save and load as `fluid_ticks`, written only when there are some.
- **Not ported:** `LakeFeature`'s `scheduleTick(pos, AIR)` is a block tick of air, which does nothing.
- **Approximation:** vanilla gives unpacked ticks sub-tick orders -n..-1. The Rust server's counter is unsigned, so they take the next orders, as ticks loaded from a saved chunk already do.

**Proof** (`serve::wgen_tests::r5fluid_generation_fluid_ticks_flow`, no /mnt/data needed):

- **q6:** a fresh server with a player at 0,0, then the level's scheduled fluid ticks for 600 game ticks.
  - Box + ring: `generated lava 739 water 19, after 600 ticks lava 666 water 140`.
  - Before the fix nothing scheduled these springs: the sweep scanned 739/19.
  - **This is the real scan, exactly.** The flow settles by tick 300: lava 739 -> 731 -> 666, water 19 -> 39 -> 72 -> 140 at ticks 100, 200, 300.
- **r5:** the same procedure.
  - At tick 300, lava appears in box + ring: 0 -> 6 cells. That is the lava spring at 11,22,18, two cells south of the ring, flowing in.
  - The real scan saw lava 1 there. The difference in cell count is not explained. Candidates are the moment of the scan (mid-flow) and the decoration order (section 2). Both are left open.
  - The water pool stays: it is a still source in a closed pocket.

## What this means for B2

- **q6:** the sim now scans what the real world scanned.
- **r5:**
  - The sim's water at 3,31,-1 is a legitimate vanilla outcome, found in 3 of 7 orders.
  - The real run happened not to have it. The bot's 140-minute breath/rescue loop on that water is a **bot fault** that a real world can trigger too (unit page `b2-gap-placeb-mineb.md`, "rescue loop never gives up").
  - To compare one seed fairly, sweep more seeds rather than chase this cell.
- **Every generated world changes:** springs now flow on the first tick a chunk is FULL. So `[det]` hashes of the simulated CI and of sweeps change, and simulated mine_b, move and place lines now see flowing springs, as real worlds do.

## Open

- A real ticked world for r5, to pin its lava cell. `scripts/sim/regions.sh` is not allowed between 03:00 and 06:00 JST and needs a free slot. Then `scripts/wg/region_compare.py`.
- Sub-tick order -n..-1 of unpacked ticks. This only matters when two ticks of the same trigger and priority meet.
- `wg7_oracle` on the r5fluid oracle sets was not run. The FEATURES blocks are untouched by this change: ticks are side data. The scan counts above match the oracle dumps directly.

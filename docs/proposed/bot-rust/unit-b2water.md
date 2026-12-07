# Unit b2water: a journey crosses open water on a bridge at the surface, not by swimming (B2, move_a)

The Rust walker now bridges over a lake, river or sea at the surface (one temporary block per step, taken away behind it) instead of
swimming across, never plans a pillar for a body in water, and stops repeating a placing step that failed twice at the same cell.
REMAINING-WORK item B2, test move_a (required 100 %); branch `b2water`, task TASK-20261206-093.

## Cause (evidence)

T26 move_a on real Fabric 1.21.1 worlds, 2026-12-07 22:00 (`t26/out/move_a-b2v-1207-2152`), 8/12; all four failures were about water:
MvE1 died 8 times "impaled by Drowned", MvS1 twice, then stuck at y 63; MvS2 shot twice, then stuck; MvW3 started next to water at
[254,63,-6] and failed 9 segments in a row at step `pillar`, reason `not_confirmed`, at the same cell [254,63,-7], then "8 segments without
getting closer".

The planner (aipcore `nav.rs`, a port of plan.js) has no way to stay out of water:

1. **No bridge over water.** The edge move bridges only over air with nothing under it (`!landed && k == Air`); water under the next
   cell counts as "landed", so the only move offered is a drop into it, and the swim costs `SWIM` = 2.5 a block against `BRIDGE` = 12.
   A beach (water level with the floor) is worse: no move enters the water from it at all except **a pillar on the beach and a drop from
   the top of it**. The test `b2water_a_lake_level_with_its_beach_is_bridged_not_swum` shows the old plan: walk, `Pillar` at the shore,
   `Drop` into the lake, 36 swim nodes. Every journey across a lake was a long swim among drowned (MvE1, MvS1, MvN3 of the earlier run).
2. **Pillars in water.** `clear()` treats a water cell as free, and a start that is not a node is forced to a standing one when the floor
   under it is solid, so a bot at the bottom of water two or more deep gets a pillar planned (its only move); with the beach rule above,
   the pillar at the water's edge is also the way into every lake. MvW3's 9 identical `pillar`/`not_confirmed` failures at one cell are
   that pillar. (Why the server did not confirm the block there could not be reproduced without the world; the change below removes the
   pillar from the plan in water and bans a cell after two failures whatever the cause.)
3. **No memory of a failed placing step.** The walker replanned the same pillar at the same cell after each failure; only "8 segments
   without getting closer" ended it.

## The change

- aipcore `nav.rs`: `Opts::water` (off for the JS/wasm searches, which keep their exact parity). With it:
  - a swum block costs `SWIM_FAR` = 5.0 (was 2.5);
  - a standing node (or a placed one) whose neighbour cell has water under it, level with the floor (a beach) or deeper below (a bank),
    gets a `Bridge` move into that cell, the block into the water cell (or the air over it) against the floor's side face, cost
    `WATER_BRIDGE` = 2.5 (dearer than a walk: a way round on land up to 2.5 times as long still wins; a small pond is walked round);
  - no `Pillar` when the feet or head cell holds water.
- `nav/plan.rs`: `NavRun::water(on)` passes the option; with it a plan on foot that swims more than `SWIM_OK` = 4 nodes is not taken
  at once: the search with every move runs and its plan wins when it swims less (and is complete, or the foot plan is partial too).
- `nav/go.rs`: the walker's searches run with `water(true)`. A failed `pillar` or `bridge` step counts against the cell its block was
  going into (`place_cell`: the pillar's first block, the bridge block after the bot's cell); after two failures that cell goes into the
  walk's `no_place_at`, folded into the planner's keep rule (no block is placed there for the rest of the walk), so the next plan is a
  different move. The bridge step itself is unchanged: `work/bot/bridge.rs` already places into a water cell and takes each block away
  behind it (`unlay`, own `bridge` records only); the walker's `tidy` takes the last one after the next walk, so the end scan's
  temporary-block rule holds (`tempScanLeft` 0, no registered temps in the simulator runs).

Shared files: `rust/aipcore/src/nav.rs` (a new field of `Opts`, default false; its only other users are the wasm entry and the tests),
`rust/aipbot/src/nav/plan.rs` (a builder method; `PlanOpts` unchanged, so the pit and build callers are untouched).

## Tests

- `tests/nav_water_b2water.rs` (planner, synthetic worlds): a lake level with its beach is bridged at the surface, 36 blocks into the 36
  water columns, no swim (old: pillar + drop + 36 swims); a swimmer 3 blocks out goes back to the beach and bridges (<= 5 swim nodes;
  old: > 25); a 3 x 3 pond is walked round; a body at the bottom of water three deep gets no pillar (old: a pillar); `place_cell` names
  the pillar's and the bridge's cell.
- `tests/b2water_sim.rs` (the Rust server, `journey` as in move_a, kit: iron tools, 64 pumpkins as the only temporary block
  (`TEMP_BLOCK=pumpkin`), bread; a lake 44 blocks wide, 3 deep, walled so that the way round is a climb and 60 blocks longer):
  - from the near shore: arrives in 1428 ticks, 0 ticks in the water, never more than 3 blocks off the straight way, no pumpkin left in
    the lake, no temporary block registered; with the option off the walker went round over the wall;
  - from the bottom of the lake 3 blocks from the near shore (the MvW3 case): arrives in 1449 ticks, 40 ticks in the water (up and back
    to the beach), then over the bridge; with the option off it swam the whole lake (195 ticks in the water).
- Unchanged and passing: lib tests, nav_l3 / nav_l4 / sliced (the JS parity levels; the option is off in their searches or their
  recordings have no water crossing).
- Acceptance `b2test.sh b2water b2water 3 "move_a move_b mine_b"` on 0d16da71: fmt, clippy, lib 268/268, 7 tests named b2water pass;
  simulated CI move_a 4/4 (309 s), move_b 1/1 (217 s), mine_b 1/1 (323 s).

## What to look for in the next T26 run

- move_a / move_b logs: `bridges` > 0 in the nav detail of journeys that met water, few `reflex breath` lines, no "impaled by Drowned"
  while crossing (a drowned can still hit a bot on a bridge one block over the water from below, less often).
- A bot that starts in water swims only to the nearest shore. In open sea far from any solid face it still has to swim (a block needs a
  face to be placed against).
- `pillar into [..] failed twice (...)`: the walker banned a cell; if a walk then still ends "N segments without getting closer", the
  cause is not the pillar (look at the failed step after the ban).
- The pumpkins: each bridge block is broken behind the bot and its drop picked up (the bot stands one block on); a long crossing with
  drops lost to the current may run short, then the planner's `blocks` limit (the pack's count) stops the bridge and the bot swims the
  rest.

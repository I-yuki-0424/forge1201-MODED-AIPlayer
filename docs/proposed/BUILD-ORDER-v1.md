# BUILD-ORDER-v1: the build order planned before anyone moves, judged by the Rust server, learned without labels

`TASK-20261206-092`. Owner's decision of 2026-12-06: the goal is a correct and efficient build order; human labelling of circuit classes
(CIRCUIT-CLASSES-v1) is no longer a prerequisite, and the Rust server simulator is the judge. This replaces the claim loop's greedy order
(CONSTRUCT-FAULTS-v1 section 4: "plan before moving").

## 1. Why

TASK-090's 150-minute run of CI-build (2026-12-05) stalled at about 1 650 of 1 908 cells while temporaries climbed to 37 700: cells closed
in before they were placed (the order looked at support, not at click access), circuits held by waits that never cleared, temporaries
without a stance to remove them. Patches moved the 60-minute number only within noise. Everything the circuit classes were meant to add can
be read from the blueprint (container contents) or seen in a simulation (a circuit that fires, a block that pops, a fluid that runs).

## 2. The judge: the dry build (`rust/aipbot/src/build/sequence/dry.rs`)

The Rust server (`forgeaip_sim::serve::Server`) in memory: a flat world, stone under the blueprint's y 0, the blueprint's cells set one at a
time (`setblock` with neighbour updates), each followed by ticks until two are quiet. Faults:

| fault | meaning |
|---|---|
| Disturbed | a built cell no longer holds its state (decided properties): popped, pushed, switched by a circuit |
| Spill | a cell not yet built got a block: a fluid ran in, a piston head, a falling block |
| Outside | a block appeared outside the blueprint |
| Final | after the last cell and 60 ticks of settling, the cell is wrong |
| Refused | the server does not know the state (a newer version's block) |

Not modelled yet: block entity contents (filters), the bots' bodies (a bot standing in a cell), entities (items, minecarts).

## 3. The planner (`plan.rs`)

A greedy rollout. A cell can be placed now when it has something to click (a neighbour that stands, or the ground) and a stance: a cell
within reach (eye to cell centre <= 4.5) reached from it through air, with air above, on a floor or on a pillar of temporary blocks (its
height is the cost). Among those, a linear policy over 16 features picks the next cell (height, layer lag, pillar, travel, support, cells it
would close in, redstone component, power source, observer whose watched cell is unbuilt, fluid, gravity, needs a floor, density, cells
above, piston, open sides). The world after each placement is read back from the dry build ("the world is the truth"): a cell that popped is
open again (three tries at most). Output per step: the cell, its stance and pillar height: the tour bots follow.

The loss per cell: 100 x stuck + 20 x faults (disturbed, spill, outside, final) + 1 x pillar blocks + 0.05 x travel (blocks between
consecutive stances).

## 4. Training (`train.rs`)

An evolution strategy over the 16 weights: antithetic Gaussian perturbations, rank-shaped fitness, Adam on the mean; each generation scores
every candidate on a random batch of blueprints. Blueprints named by `--hold` are never trained on; the current mean and the layer baseline
are scored on them every `--every` generations. Runs on the owner's PC (owner 2026-12-06: PC resources authorised), all threads, the corpus
being every litematic the owner gathered (schematics/, 67 files) up to `--max-cells`.

```bash
aipbot sequence plan <bp.litematic> [--weights w.json] [--out order.jsonl] [--show 20]
aipbot sequence eval <dir|file>... [--weights w.json] [--max-cells N]
aipbot sequence train <dir|file>... --out DIR --hold CI-build [--gens 200 --pop 16 --batch 6 --sigma 0.5 --lr 0.1 --every 10]
```

## 5. First results (2026-12-06)

Dry build of CI-build (1 908 cells) with the layer policy (untrained): 16 stuck, 101 disturbed, 65 spill, 36 outside, 364 pillar blocks,
11 s on the PC (identical with the per-cell feature cache). iron-farm-34 (9 350 cells): 1 512 stuck, 4 562 disturbed, 158 s.

The builder following that order (`BUILD_ORDER`, 8 bots, CI-build on the Rust server, one run each, same binary a02dab50):

| order | wrong cells at the end | ground / high |
|---|---|---|
| the claim loop's own (no plan) | 960 | 67 / 893 |
| plan, window 64 | 1 155 | 44 / 1 111 |
| plan, window 256 | 1 335 | |
| plan, window 512 | 1 425 | |

One plan is one tour; handed to 8 bots as a window it is worse than the claim loop (the height window and `top_at` are off under a plan,
and a wide window lets bots chase ranks across the site). `BUILD_ORDER` stays off by default. The training started on the PC at 03:52
(run-1206-0352: 50 blueprints up to 4 000 cells, CI-build held out, 16 per generation, batch 8, about 3 min per generation).

## 6. Next

1. The builder follows the plan: the job's claims in plan order (a cell is claimable when the cells before it within a window stand), the
   stance from the plan, one tour per bot over consecutive steps; then CI-build on the Rust server (`scripts/sim/ci.sh TESTS=build_ci`).
2. Multi-bot tours (split the order into areas), one supply trip per tour.
3. Block entity contents in the dry build (a filter goes in while its hopper is reachable).
4. Circuit classes (CIRCUIT-CLASSES-v1) only as hints: a recognised unit may reuse an order that is known to work.

## 7. Where it stands (2026-12-06, stopped at the owner's request)

The order is solved per blueprint as a constraint search (Fable's design, the evolution strategy was dropped: after 110 generations the
held-out CI-build scored worse than the untrained order): hard edges from block semantics (`graph.rs`), a topological order with stance,
temporary-block and travel tie-breaks and cycle breaking (`plan.rs`), and counterexample repair from the dry build's faults (`solve.rs`).
CI-build: faults 202 -> about 71; the rest are rails that reshape each other (temporary rails are their remedy) and states a running machine
sets. The builder follows it as a partial order (`BUILD_ORDER`, off by default).

The crew's time, measured (build_ci, 8 bots, game minute 14): walking 62 %, climbing and descending about half of all bot time, waiting
negligible. Access columns (`access.rs`, builder `drive/column.rs`, kit `SCAFFOLDS=n`) are raised but the claim loop never chooses a stance in
one (0 of 82 climbs; 971 column candidates accepted, 0 chosen: the final choice is the largest batch). Best result: 910 wrong (partial order +
access columns) against 960 for the builder alone; CI-build does not finish.

Next: replace the per-claim stance search with per-area tours (stations from the plan's stances, columns inside each area, a batch per
station, tours sized by inventory); merge main (d56c8172 or later: fingerprints change) before new numbers. Measure with the ledger keys
(walk, walk_up, walk_down, untemp) and the stats climbAccess/climbOther, colAccepted/colRej:*, stationAccess, walkAccessOk/Fail.

## 8. Per-area tours (A1)

Unit A1 of `docs/proposed/REMAINING-WORK-20261206.md` (branch `a1-tours`, base `t092-plan-order` = main b4768141). Code: `rust/aipbot/src/build/job/tour.rs`,
the claim loop `job/claim.rs`, the tour's bill in `job/stage.rs` (`sector_needs`), the trip in `drive/trips.rs`, the wait in `drive/run.rs`. `TOURS=0`
switches tours off (the claim loop's horizontal sectors as before); one bot never tours (its claims stay those of the JS port).

### Design as built

- **Areas.** At the first place-stage claim of a crew of two or more (and again when the crew grows) the place, fix and clear tasks inside the box
  (weights 1, 1, 0.25; cells of a raised scaffolding column excluded: the column is raised from its foot in one go) are cut into one area per bot.
  The blueprint's height bands (`bands_of`) are merged until none holds less than half an even share of the work (`tour_merge_bands`), get bots
  in proportion to their work (D'Hondt, `tour_allot`), and each band's ground plan is cut k-d at the weighted median of the longer side into as
  many columns as it has bots (`tour_cut`). The lowest band reaches down and the highest up without limit, so every cell has exactly one area.
  CI-build, 8 bots (log line `tour areas for 8 bots`): the five height bands (-60..-47, -46..-35, -34..-5, -4..257, 258..259) merge
  into two, the ground up to y -35 with 3 areas (work 143 to 155 each) and everything from y -34 up with 5 areas (183 to 310).
- **Keeping an area.** A bot keeps its area while work is left in it (checked every 5 s); an empty area sends it to an area nobody works in,
  else to the one with the most work left per bot (`tour_pick`, stat `tourMoved`).
- **Claims.** The k-d buckets that meet the bot's area come first; a task outside the area costs 3 000 in the batch score (400 for the old
  sector); of the 12 seeds of the stance search at most two lie outside the area. Outside its area a bot sees only ready cells within 6 blocks
  of its feet (`TOUR_HELP_DY`); with nothing ready in its area or at its height it waits where it is (`tourWait`, no walk to the bench).
- **Supply.** One trip per tour: when nothing in its area can be done with what it carries, the bot is sent for its area's ready work at most
  once a minute (`TOUR_NEED_MS`, stat `tourNeed`); the trip's bill (`sector_needs`) is the area's lowest `TOUR_CELLS` place cells (default
  128). Tried and reverted: putting back on every tour trip what the tour does not want (f3ba2ea2, 90228ab6) and 256 cells per tour.
- **Diagnostics.** Once a minute `[tours] place tasks wait for: {...}` (why the place tasks are not ready); idle seconds by the claim's last
  reason as `idleBy:<reason>` in the stats line; stats `tourIn`/`tourOut` (work claims inside/outside the area).

### Results (build_ci on the Rust server, CI-build.litematic, 8 bots, 15 game minutes, one run per commit: the run is deterministic per commit)

| commit | change | wrong cells |
|---|---|---|
| A0 (b4768141, builder alone) | no tours | 912 |
| 3646d605 / 273bb114 | tours, first version (areas, area first, area supply) | 1 069 |
| f9d14f67 | a tour carries for its area's lowest 64 cells, one area trip per minute | 766 |
| ee0b4f68 | the target's raised scaffolding column is no area's work | 859 |
| aa97d261 | outside its area only within 6 blocks of its height | 908 |
| 4edc3480 | outside its area only cells near its height, waits at height | 752 |
| 5579766b, 49ea0230 | no trip for items the chest is out of / short for 90 s (reverted) | no change |
| a1eb928d | a tour carries for its area's lowest 128 cells | **739** |
| 08acc104, ddfe841c | diagnostics only (`[tours]` histogram, `idleBy:`) | 739 |
| c17f1b14 | observers / power sources waiting for their machine do not hold the layer window (reverted) | 943 |
| 0bea150c | a bot idle 20 s moves to the area with the most ready cells per bot (reverted; moved once) | 788 |
| f3ba2ea2 | every tour trip puts back all items not still to fetch | 780 |
| 90228ab6 | a tour trip puts back only items the crew is out of and its tour does not want | 749 |
| 10690565 | a tour carries for 256 cells (with 90228ab6) | 1 085 |
| 3604346c | 10690565, 90228ab6, f3ba2ea2 reverted: the code of ddfe841c (branch head) | 739 |

Small changes move the result by up to about 50 cells either way (one run per arm), so only the large steps are signals: the tour's bill
(64 -> 128 cells: 766 -> 739, 256 cells: 1 085 because the first trips empty the chest) and the wait at height (908 -> 752).

**Time split of the best run** (a1eb928d = 08acc104 = ddfe841c, game minute 14, bot-seconds of 8 bots, about 6 300 in all):

| walk | walk_up | walk_down | trip | idle | peer | place | untemp (walk to dig) | dig |
|---|---|---|---|---|---|---|---|---|
| 990 | 2 073 | 390 | 997 | 1 076 | 287 | 436 | 63 | 10 |

43 trips, 1 152 blocks placed, 2 188 temporary blocks dug (`untemp` stat). Climbing is still a third of all bot time. Idle by reason
(ddfe841c): 1 037 of 1 076 s "the ready work needs items other bots carry": a tour's first trip takes whole stacks for its 128 cells
(50 droppers for 17 wanted, 41 sticky pistons, 64 observers for 48), the chest holds what the blueprint needs and little more, so other areas
find sticky pistons, droppers and chests marked out (`out_of`, 180 s) while the supply count says 53, 91 and 30. Putting back what the crew is
out of (90228ab6) halves idle (533 s) but the saved time goes to walking and hand-overs (peer 546 s): placed blocks did not rise
(1 139 against 1 152), and with a 256-cell tour idle rose again to 1 244 s, all of it for items other bots carry.
The `[tours]` histogram: most place tasks wait "above the window" (the layer window over each tile's lowest open cell), 80 to 480 cells are
ready at any minute, about 200 observers and 40 power sources wait for their machine (placed late on purpose; taking them out of the window
made it worse, c17f1b14).

### What is left

- **Climbing.** Each trip from height digs the bot's pillar down (`release` at the trip's start) and the return rebuilds it: `untemp` digs are
  about supply trips x pillar height (2 188 dug for 1 152 placed). A trip that leaves the pillar standing needs a way down that does not dig
  it (a scaffolding access column per area, raised once, `drive/column.rs`: today 0 of the climbs use one), or the supply brought up by a
  hand-over instead of a descent.
- **Hoarding.** Fetches take whole stacks; the bill of a tour should be capped per item by the crew's remaining need of that item, or the
  fetch should take only the count wanted.
- **A2: temporaries owned per area.** Today the ledger owns temporary blocks per bot (`ledger.of(name)`), released at a step's end or a trip;
  with tours the area should own its pillars, bridges and scaffolding: kept while the area has work at that height, removed by the area's bot
  (or whoever takes the area over, `tour_pick`) when the area is done, so no temporary outlives its area and none is rebuilt beside a dug one.
  `Tours::of` (bot -> area) and `Area::has` are the hooks for it.

## 9. Temporaries and repairs (A2)

Unit A2 of `docs/proposed/REMAINING-WORK-20261206.md` (branch `a2-temps`, base `a1-integration` = main 59e4317c + A1). Code:
`rust/aipbot/src/build/drive/temps.rs` (`sweep`, `sweepable`, `sweep_rank`, `adopt_strays`, `leaving`), the idle branch of
`drive/run.rs`, the block feed `drive/feed.rs`, `BuildJob::repair` in `job/stage.rs`, `DriveShared::sweeping` in `drive.rs`.

### What was left, and why

The A1 run (build_ci, 739 wrong) ended with 12 temporary pumpkins: `orphaned (left the crew), not tried yet` 9, `under its placer
(no way down)` 2, `no entry` 1. All of them come from the end of the run, not from the build: build_t.js gives the crew a 2-minute
wrap-up (`WRAP_MIN=2`) after the 15 game minutes, then pauses the job, and every bot leaves the crew at once. Three gaps:

- **Released, not dug.** A block released by its bot's step is offered to the crew as an untemp task. `leaving` dug only blocks whose
  step was still open (`release` returns at once when there are none), so released blocks still standing were orphaned when the bot
  left; with the whole crew leaving, nobody was there to adopt them.
- **The column under the bot.** `release` refuses the block under its placer's feet (`under its placer (no way down)`); a bot paused on
  its own pillar left the pillar's foot.
- **Strays.** A temporary kind put there outside the ledger (a fall reflex, a dig the server undid while its bot was dying) was only
  logged (`[temps] unregistered ...`, cause `a: no entry`).

Per-area ownership as sketched at the end of section 8 was not needed for these: the crew never had too few owners while it worked; it
had none at the end. The sweep below adopts every orphan and released block near the bot doing it, whichever area it lies in.

### Design as built

- **Sweep** (`temps::sweep`). The column under the bot goes first (`unpillar` with `any`: whoever placed it, the bot stands on it, so
  nobody else can take it). Then, nearest first (`sweep_rank`: squared distance, at most 24 columns and 64 layers away), every block
  `sweepable` takes: placed, not kept, not a fill, not a blueprint cell a place task will overwrite (`offerable`), and either the crew's
  (released, or orphaned by a bot that left) or, while wrapping up or leaving, the bot's own. A block out of reach is walked to (goal:
  a stance whose eye reaches it with a face of the block open to the air on the eye's side (`open_face`), a block on solid ground also from on top of it; 20 000 nodes, two tries, at most 12 walks per sweep);
  a walk that ends without a stance is undone at once (`unpillar` of the column it raised), and the column under the bot goes last on
  a short time of its own (`SWEEP_LAST_MS` 8 s), so a sweep leaves no new block. Sweeping bots share the block each goes for
  (`DriveShared::sweeping`): before that, several bots climbed toward the same high scaffold and left their columns (30 left).
- **When.** A bot with nothing to claim in the wrap-up (or the end game) sweeps every fifth idle turn (`SWEEP_MS` 20 s, the old
  step-off-the-ledger walk as the fallback when it dug nothing); `leaving` (a bot leaving the crew alive, e.g. the pause at the end)
  sweeps after its own release, also when none of its own blocks are left, within `LEAVE_MS`. During the build nothing changes: the
  runs below place exactly the A1 run's 1 152 blocks by game minute 14.
- **Strays.** The block feed registers a temporary kind the blueprint does not want as a released `stray` of the bot beside it, or of
  any bot when the ledger had removed one there before (`hist`); each wrap-up/leave sweep also scans the box for such blocks
  (`adopt_strays`, stat `straysFound`).
- **Repair on block updates** (`BuildJob::repair`, called by the feed for every update inside the box): a blueprint cell that held its
  block and lost it to air or a fluid is a place task again at once (stat `repaired`), as `reopen` already did for a block the crew
  dug; the place task then waits for its support and order like any other (the plan's hard edges hold through the claim's readiness).
  Cells within 2 blocks of a piston, slime or honey block of the blueprint are left to the survey (a machine moves them). In build_ci it
  fires 0 times on the unchanged course (the misplacements there are wrong states, not lost blocks), once in a changed one.

### Results (build_ci, CI-build.litematic, 8 bots, 15 game minutes + 2 wrap-up; one run per commit, deterministic per commit)

| commit (subject) | change | wrong cells | temporaries left (causes) |
|---|---|---|---|
| A1 (bac6665c) | before A2 | 739 | 12 (9 orphaned not tried, 2 under its placer, 1 no entry) |
| sweep (905e0934) | sweep in the wrap-up and on leaving, strays near a bot | 733 | 5 (a 4-high column a sweep raised toward an unreachable scaffold, the scaffold) |
| no column of its own + repair (4a1a9dc6) | failed walks undone, column under the bot last, repair on block updates | 730 | 2 (the scaffold 45,-26,12 out of the 24-layer range, 1 orphan) |
| 64 layers alone (9acdc947, before the one-sweeper rule) | sweep reaches 64 layers | 757 | 30 (bots raced to the same scaffold, columns left) |
| + scaffolds released at the batch's stance, one sweeper per block (38ae8552 / 6435333b) | | 775 | 1 (a pumpkin that came back while its bot was dead) |
| strays scanned, batch-end scaffold release undone (15fde45b) | | 728 | 1 (a pillar's foot with no stance beside it) |
| a block on solid ground dug from on top (ab5ebdaa) | | 728 | 1 (the same foot: the walk ended at a stance in reach whose faces were hidden) |
| the walk's goal wants a face open on the eye's side (2385ea82) | | **727** | **0** |

Before -> after: 739 -> 727 wrong cells (the same course to minute 14; the difference is the wrap-up's last placements), 12 -> 0
temporaries left; build_t passes at every kept commit.

The commits after 4a1a9dc6 were rewritten once (a commit message fixed: 9acdc947 -> 4ef88b57, 38ae8552 -> 85fc32b8, 6435333b -> 42c92c94); the run labels (`simci-*-a2-<sha>`) keep the ids at
run time. The batch-end scaffold release (a scaffold released while its bot still stands at the stance that used it) removed the last
high scaffold but changed the build's course (1 118 blocks placed by minute 14 instead of 1 152, 775 wrong): any change during the build
moves the result by up to about 50 cells, so A2 keeps its changes to the wrap-up and the end, and the course stays the A1 one.

**Time split** (game minute 14, bot-seconds of 8 bots): unchanged from section 8 for the kept commits (walk 990, walk_up 2 073,
walk_down 390, trip 997, idle 1 076, peer 287, place 436, untemp 63, dig 10). The wrap-up: 17 to 19 temporary blocks at its start;
before A2 the crew idled in it (`nothing ready in stage cleanup` 60 to 75 s per bot) while released blocks had no stance, and 12 were
left; with the sweep 1 to 2 are in the ledger when the job is paused and the leave sweeps take the rest.

### What is left

- **High temporaries mid-build.** A scaffold released while the crew works lower (45,-26,12) is parked with no stance until the end;
  the end sweep climbs to it. Releasing it at the stance that used it fixes that but changes the build's course; to be measured over
  several fixtures, not one run.
- **Repairs.** The block-update repair only re-queues lost blocks. Wrong states (rails that reshape, pistons extended before their
  neighbours, observers fired early) still wait for a survey; a state repair needs the machine's phase (`survey.rs` `Over`) to tell a
  wrong state from a moving one.
- **Parked "no stance" cells** were not retried from the area's stations (item 3 of A2, not started).
- **The wrap-up's time.** 2 minutes are enough for 17 to 19 blocks with the sweep; a run that ends with bots high on long pillars
  depends on the leave sweep's 30 s (`LEAVE_MS`) and the column-last time (8 s).

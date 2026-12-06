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

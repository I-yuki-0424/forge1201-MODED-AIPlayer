# BOT-RUST pit jobs: the open pit (rows, sweep, expert) in Rust, with the JS as the oracle

`TASK-20261201-087`, stage 3, part "pit and gather jobs" (docs/proposed/BOT-RUST-v1.md section 5): `rust/aipbot/src/work/jobs/pit*.rs` port
src/work/jobs/{pit,pit_expert,pit_lake,pit_sweep,pit_trees}.js; `rust/aipbot/src/work/bot/{water,exit,enddump}.rs` port the bot-side
files that need the pit (handed over by the work-bot part 3). This document says what is ported, how it is checked, and what is open.

## 1. Files

| Rust | Port of | What |
| :-- | :-- | :-- |
| `jobs/pit.rs` | pit.js (pure) | `plan_pit` (regions, lanes, the haul road, errors as the JS messages), `lane_boxes`, `ring_path`, `plan_road`, `stations_of`, `unit_cells`, `line_cells`, `seal_plan` / `order_fill` / `exposed` / `is_fluid`, `cell_state`, `audit` over [`PitLedger`], `PitState` (the plan's shared fields: accepted, trees, lake fill, floor pending, wrap-up) |
| `jobs/pit_env.rs` | pit.js's `env` | `PitEnv`: every JS `env.x && ...` test is a `has_x`; results are the JS objects as JSON; `Obj` (a JS object filled field by field, `undefined` fields kept in place and left out of JSON) |
| `jobs/pit_unit.rs` | pit.js runUnit, goToStation, stairDown, sweepDrops; pit_expert.js runExpert | `run_unit` over `PitEnv`; the plan's state is `Shared` (locked only between awaits, so the bots of one job see each other's tree-pass marks as in the JS) |
| `jobs/pit_expert.rs` | pit_expert.js (pure) | `build_model`, `hop_station`, `footing_station` |
| `jobs/pit_lake.rs` | pit_lake.js | `component`, `has_support`, `blocked`, `choose_station`, `fill_lake` (the walk to a fill station is a `StationGo`: the unit's goToStation or a plain move_to), `seal_item` |
| `jobs/pit_trees.rs` | pit_trees.js | `scan`, `ground_of`, `columns_for`, `clear_trees` over a `Look` (the tree scan, or the end's hanging blocks) |
| `jobs/pit_job.rs` | createPitJob, checkLayer, pit_sweep.js, cleanTrees / cleanHanging / cleanLakeBlocks, unitTidy; temps.js cleanTemps / toTerrain | `PitJob<L>`: the worker's `Job` (work/bot/worker.rs) over any crew ledger `L: Ledger + PitLedger`, wrapped (`Wrapped`: wrap-up = nothing claimed, finished) |
| `jobs/pit_live.rs` | env.js parts, moves.js cleanTemp, bridge.js bridgeToward, pit.js supportsBody / stepOffSupport | `PitEnv for BotEnv` (the live env); the fall guard's support test runs over the bot's world view with the cell taken away |
| `bot/water.rs` | water.js | `in_water`, `shore_cell`, `flood_plan`, `rescue` (the job's `rescue`) |
| `bot/exit.rs` | exit.js | `sides`, `ground`, `in_pit`, `leave_pit`; wired into the script env (`leave_pit`, `in_pit` over the pit worker's `within`) |
| `bot/enddump.rs` | enddump.js | `kept`, `dump_site`, `plan_dump`, `end_dump` |

`gather.js` was ported by the work-bot part 3 (`jobs/gather.rs`, merged before this part); it is not duplicated here.

## 2. Parity

### 2.1 L3, pure parts (`tests/pit_l3.rs`, fixtures `scripts/bot/pit_fixtures.js`)

Exact on every check: 600 plans (rows / sweep / expert, lanes, tiles, road, the JS errors: empty box, non-integer value, road too long, bad
method, bad tile, the unit cap) with 6 units' cells each; 200 lineCells; 150 worlds x 20 sealPlan / exposed / isFluid; 120 audits over the
crew ledger (6 calls each: cursor, budget, full, maxReopen, the state after each call) and cellState; 120 worlds x 10 water.js
shoreCell / floodPlan / inWater and exit.js sides / ground / inPit; 200 enddump.js planDump.

### 2.2 L3, behaviour (`tests/pit_runs.rs`, fixtures `scripts/bot/pit_run_fixtures.js`)

The JS runUnit runs over a FAKE env on a generated ground world (terrain, water pockets and lakes, trees, bamboo, plants, lava, bedrock;
the bot starting beside the box, high on a pillar, under it, or 70 blocks away; with or without bridges and a void below). The fake env's
physics is random (seeded), and every env call is logged with its arguments, its result and what it changed (cells, pack, position, the
clock, the temp view). The Rust `run_unit` runs over a scripted env that answers from the log: same calls, same order, same arguments
(deadlines included: the clock only moves inside env calls in both), the same result and the same plan state afterwards.

**767 of 767 units exact, 29 097 env calls** (400 runs, 1-3 units each with the plan state carried over): mine 12 697, place 4 302,
harvest 3 016, move_to 2 917, nav 1 175, recover/pause 1 166, pickup 1 109, items 735, travel 309, lift 234, gapOn 179, bridge 41,
rejoin 19, pillar 11, descend 9, cleanTemp 9, tunnel 5. The expert method uses the repository's models/experts/pit.json (copied into the
fixture: the test container does not mount models/).

### 2.3 L4 and the A/B: not reached (section 4)

## 3. JS behaviours kept for parity (each to change in both runtimes, after the switch)

| Behaviour | Where |
| :-- | :-- |
| a failed unit's detail is `{...r}` (a shallow copy): `r.lake`, `r.expert`, `r.walkFails` inside it are the live objects, so the result shows their values at the unit's END, not when it failed | pit_unit.rs `live_objects` |
| the tree pass's `again` flag is never set: a region's tree pass runs once per job (again only after a fatal end dropped its mark); TREE_PASSES is dead | pit_unit.rs |
| `stairFail` / `walkFail` / `liftFail` / `descendFail` are assigned `undefined` when the call gives no reason: the key takes its place in `r` and is left out of JSON | `pit_env::undef` |
| `r.bridged += br.placed` (NaN when a bridge result has no `placed`) | pit_unit.rs |
| pit.js's UNBREAKABLE test reads the name with its prefix (pit_expert.js strips it) | pit.rs `unbreakable` |
| the expert's `observe` gets the station count `t` as the loop's value, `lastN` the last station's dug count | pit_unit.rs |
| laneBoxes' shape score uses `Math.log` (Rust `ln`; equal on the 600 L3 plans) | pit.rs |

## 4. Open

- **The crew ledger (jobs/crew.js)** is the build-crews part's (in progress on its branch). The pit job is generic over it: once it merges,
  `impl PitLedger for crew::Ledger` (regions' rows / n / doneN / state, `requeueUnit`, `reopen`) is all that is needed, then
  `create_pit_job(&box, &opts, |plan| { let mut l = Ledger::new(PIT_LEDGER); for r in &plan.regions { l.add_region(r) }; l })`.
- **The host's createPit** (service/jobs.js `createPit`: the box against the dimension's limits, method expert unless `pitExpert` is off,
  road only for rows, plants, the job's policy, `env.within` / `__mineBox` for its workers) needs the ledger above and the host's job registry
  (`host: service::jobs`, not on main): not wired. remote.js is unchanged.
- **L4 on the corpus**: the FORMAT 5/6 mine_b runs record the action-layer commands a unit issues, not the units themselves; a replay needs
  the recorder to write each `runUnit` as a `work` command with the plan's shared state at its start (accepted, tree marks, lake fill,
  floor pending) and the env facts the unit reads that are not packets (others, items, the temp view). Not done: the FORMAT 7 extension and
  new mine_b recordings wait for the host to run pit jobs (BOT_RUNTIME=js recordings alone cannot be checked against a Rust unit runner
  that the host cannot start yet). The scripted-env L3 above checks the same decisions on 29 k generated calls.
- **The mine_b A/B (sim and real)**: needs the ledger, the host's createPit and the worker loop wired to a pit job: not run.
- Not in the live env: `env.surface` (jump up through deep water; water.rescue goes as the JS without it), `navFree` (the rescue's NAV uses
  the unit's cancel, the JS the operator's), the router's `deadline` for routed instructions (the JS passes `o.deadline` to the router;
  here only plain instructions get the ticks left), the brain trace of `pit.station`.
- endDump is ported but not called: workers.js's end pass after a finished job is the host's (service).

# BOT-RUST pit jobs: the open pit (rows, sweep, expert) in Rust, with the JS as the oracle

`TASK-20261201-087`, stage 3, part "pit and gather jobs" (docs/implemented/BOT-RUST-v1.md section 5): `rust/aipbot/src/work/jobs/pit*.rs` port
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

### 2.3 L4 and the A/B: section 5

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

## 4. The pit job in the host (stage 3/4, 2026-12-02)

| Rust | Port of | What |
| :-- | :-- | :-- |
| `jobs/crew.rs` (impl only) | crew.js as the pit reads it | `impl PitLedger for crew::Ledger` (rows / n / doneN, `state[u]`, `requeueUnit`, `reopen`) |
| `jobs/pit_job.rs` | createPitJob's ledger, common.js PIT_LEDGER | `pit_ledger(plan, clock)` (PIT_LEDGER with createPitJob's `lookahead: 2`, every region in plan order), `CrewPit` |
| `bot/worker.rs` (trait) | worker.js | the `Ledger` trait's `claim` takes `batch` as f64 (Infinity passes) and `Claim` / `Check` carry the region's `meta` (`MetaJson`: crew.js hands the meta out as is) |
| `host/service/pit.rs` | service/jobs.js createPit / startJob / pauseJob / cancelJob / _register / _assign / _release; workers.js _startWorker, _workerEnded, _maybeFinish, _endPass, wrapJob, _endDump, _watchWaiting, _watchResume, _watchRepair, _toolScript, _canBreak; views.js _jobView / jobDetail; script.js BUILT_IN / toolClassesOf / craftClassFor / fetchScript; operator.js _pollDifficulty | the registry of pit jobs and the pit side of each bot (worker, retired, waitFor, cool-down, end pass); one `brain::Kind::Job` order per worker (the env of the job's dimension through a tagged gate first, `within`, the mine box and planNodes 6000 in its rules, the guard, stock-tools when a tools site exists, `run_worker` with the job's policy, pollMs 1000 and the missing_tool / missing_item handlers); `HostJob` clears the wrap-up's stop after the unit, before unitTidy |
| `host/service/brain.rs` | worker.js's heartbeat interval; env.js `unitCancel` | `JobRun::pulse`: called at every physics tick of a job's task before the task sees it: the lease heartbeat (`Heart`) and the unit's stop (`UnitWatch`: operator, wrap-up, an attack while `defend` is on, drowning; not sticky, as the JS getter) |
| `host/service/pit.rs` `HostPitWork`, `pit_factory`; `construct.rs` | construct.js `pitWork`, job.js planPit's createPitJob | the construct job's pit phase: the build job's factory keeps each round's pit in a slot the crew shares; every bot of the construct job gets a pit worker for its drive (`PitWork::run`: the worker env as construct.js makes it, policy none, pollMs 1000; `take_temps`: the hand-over of its temporary blocks around the box) and the construct order's pulse |
| `work/jobs/pit_scripts.json` (`scripts/bot/pit_scripts.js`) | script.js BUILT_IN | replace-tool, make-room, stock-tools, replace-sword / -axe / -shovel as the JS validates them (a test compares the file with the Rust validator's output) |
| `bot/water.rs` `surface`, `swim` | env.js `surface`, `navFree` | deep water first goes up (jump, look up, the roof dug once); the swim to the shore walks under the operator's cancel only (drowning stops units, not the walk out) |
| `jobs/pit_live.rs` `Deadline` | env.js `exec(name, args, {deadline})` -> `command` | a routed instruction with a deadline goes through the router with `deps.deadline` (its chain ends there and its travel carries it) |
| `src/work/service/remote.js` | | `createPit`, `startJob`, `pauseJob`, `_jobView`; the pit jobs' views pushed with the `views` event into `svc.jobs`; the host's `AIPBOT_MODELS` (this checkout's models/experts) |

**Defects of the host found by the first runs (fixed).** (1) The host read the experts' models from the path of the tree it was compiled in
(`/w/models/experts` of the build container), absent at run time: the pit planned `greedy` where the JS plans with the network (`pit3`).
remote.js and scripts/bot/sim_run.sh now pass `AIPBOT_MODELS`. This concerns every expert of the host (move3, unstick, route), not only the
pit. (2) The host never polled the server's difficulty (operator.js `_pollDifficulty`), so the walkers' night rule sheltered on Peaceful:
mine_b on the simulator waited out the night inside one cell (`mine` 558 s; the run 1144 s against the JS's 314 s). Now 3 s after the start
and every 120 s over the host's RCON (`difficulty` added to rcon_link's closed list).

**Not ported in the host** (each answers as the JS service without it): autoKit's restock over RCON (`kitBot`; the setting is off by
default), the operator's own scripts in dataDir/scripts (the built-in ones only), the problem log and the health row, the worker env's
`avoid` (other jobs' boxes) and the bots' spots, `env.need` for the scripts, `takeCancelCause` in the unit event, `range` in createPit,
`assign` / `unassign` / `deleteJob` / `repairJob`, the rebuild of pit jobs after a host restart, the brain trace of `pit.station`,
`__builderOwns` around the construct job's pit phase.

## 5. L4 and the mine_b A/B

**Recorder** (corpus.md section 2.8, FORMAT 8): `pit_plan` once per job and connection, each unit as a `work` command `pit_unit` with the
plan's shared state at its start. **Recordings** (`/mnt/data/forgeaip-play/corpus-pending/pits2/`, test world 8, plan.txt's seed
8573729881198107154, DEPTH=8, JS runtime, this branch's recorder): `corpus-1202-1753-mine_b` (method expert, the default; PASS; 4 units), `corpus-1202-1817-mine_b-sweep`
(METHOD=sweep; PASS; 128 units), `corpus-1202-1823-mine_b-rows` (METHOD=rows; FAIL: the road keeps its cells, 8 dirty layers, the JS's own
verdict for rows on this box; 128 units); `README.txt` there has one line each (scripts/bot/corpus/run.sh and scripts/bot/pit_record.sh).

**L4** (`tests/pit_l4.rs`, `scripts/bot/pit_l4.sh`: the repository mounted so the expert reads models/experts/pit.json): every `pit_unit`
runs as the Rust unit (`run_unit`, then `unit_tidy`) on a fork of the recorded bot from the recorded state, the plan from its `pit_plan`,
the shared state from `opts.st`; its action-layer commands and work moves are the Rust ones (their packets compared in total order with the
recorded ones), its walks applied as recorded, its children compared in order (layer, name, arguments), the walk planner's slices given at
the recorded `turn` markers, the temps registry as the recording shows it. Results:

| Method (recording) | Units | Exact | Equal but for wall-clock measurements | Packets equal to the unit's end | Children equal |
| :-- | --: | --: | --: | --: | --: |
| expert (corpus-1202-1753-mine_b) | 4 | 0 | 4 | 4 | 4 |
| sweep (corpus-1202-1817-mine_b-sweep) | 128 | 9 | 119 | 128 | 128 |
| rows (corpus-1202-1823-mine_b-rows) | 128 | 6 | 119 | 125 | 128 |
| **all** | **260** | **15** | **242** | **257** | **260** |

39 219 packets compared equal in total order. Report: `/mnt/data/forgeaip-play/t26/out/pit_l4-1202-183720.txt`. The 3 rows units that
diverge share one pattern: a blind mine of a plant cell is refused (`not_visible`, too far without a line of sight); the JS then recovers with
a jump (env.recover level 2, escape.js `pick`), the Rust unit is in a tick wait instead (no jump) and is still running at the recorded end.
Not isolated yet (the children up to there are equal, the recovery history is equal at the unit's start: no recovery before it in the run).
Two replay facts were needed beside the recording's packets: the server's difficulty (`fact` difficulty, the walkers' night rule: without
it the replay sheltered at night on Peaceful and dug a hole) and the walk planner's slices at the recorded `turn` markers.

What "timing only" means: the result's wall-clock measurements (`ms`, `...Ms`, `slowCell`) differ and nothing else; the packets are equal to
the unit's end and every child equal. They are `Date.now()` differences inside synchronous JS code (`planMs` is the expert's planning time),
which the replay cannot reproduce (its clock is the recorded one and stands still there), plus JS's integer `Date.now()` against the Rust
clock's fractions (`trees.ms` 7988 against 7989.3). Recommended (question to the owner): accept them as noise of the replay.

**The divergence it found (fixed).** The JS router's `decide` reads reach with `reachableAsync`, sliced: before a routed `move_to` the event
loop had 8 turns, a physics tick among them; the Rust router waited one turn for all, so the step started one tick early (unit 1 diverged at
packet 21). `stack/router.rs` now waits one slice per boundary when slices are live or marked (the live host and these replays; `Whole`
unchanged). That file is outside this part's list: its own commit (430e1a2f), for the orchestrator to take or drop. With it, every unit is
packet-exact to its end.

**A/B** (the test's own graders; plan.txt's seed, DEPTH=8): 

| Where | Runtime | Verdict | Time | Detail |
| :-- | :-- | :-- | :-- | :-- |
| simulator (scripts/bot/work_simci.sh, SIM_SPEED 20) | rust | PASS | 19 s wall, `sec` 370 | 4 units, each first time; host 345 s game, rss 105 MB, cpu 3.0 s |
| simulator | js | PASS | 24 s wall, `sec` 311 | |
| test world 8, new world of the seed (scripts/bot/work_ab.sh) | rust | PASS | 152 s, `sec` 135 (binary before the router fix); 141 s, `sec` 123 (final, 430e1a2f) | dirty layers 0, temps left 0, deaths 0, server moves 0 |
| test world 8 | js | PASS | 141 s, `sec` 123; 160 s, `sec` 141 (same commit) | |

Same verdict in both places (the test's own graders: the server's `execute if blocks` per layer, the temp scan, the control). Before the two
host fixes above the simulator run passed too but took 1144 s (greedy planning, night shelter on Peaceful): the verdict alone would not have
shown them. Not judged at the T26 scale (three new random-seed worlds on a quiet host, BOT-RUST-v1 section 8).

## 6. Open

- The 3 rows units of section 5 (the recover jump after a refused blind mine of a plant cell).
- The replay's clock stands still inside synchronous code and has fractions where JS's `Date.now()` is whole: the wall-clock measurements
  of a unit's result are reported apart (question to the owner).
- The reach of the router's `decide` is still read on the world of the first slice (the JS reads it across its slices): equal on these
  recordings; a packet that changes reach between two slices would differ.
- The L4 covers dry boxes only (mine_b's chunk has no fluid): the water rule, the lake fill and the rescue are checked by the scripted L3
  (section 2.2) and not yet on a recording; a wet box (a coast or aquifer seed) recorded the same way is the next L4.
- mine_b's fixtures grader (`refusal` on the bot object) sees a RemoteBot under BOT_RUNTIME=rust: no fixture is kept there (test-reads.md
  open issue 2); this seed's box has none.
- The kept JS quirks of section 3 and the ones listed in section 4 ("not ported in the host").

## 7. Integration (2026-12-02)

- Merged with the build crews part and the builder: the construct job's drives are made by the crews' `construct.rs` `order_drive` (also on a
  reconnect and after a restart), each with a `HostPitWork` and its pulse (build-crews.md section 10); the crews' interim `construct_pit.rs` is gone.
- `pause_job` of a pit job is `pit_pause` (None for any other job, which then goes to the construct registry); `start_job` stays the pit's.
- The iron farm's pit phase under the Rust host now clears its 2 448 units in 840 s of game time, as the JS (840 / 850 s): build-crews.md
  section 10. The corpus-pending/pits2 recordings are in the shared corpus.
- Real test world 8, mine_b after the merge: Rust PASS (125 s), JS PASS (137 s).

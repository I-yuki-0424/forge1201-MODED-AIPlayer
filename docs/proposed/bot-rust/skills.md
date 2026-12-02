# BOT-RUST skills and stack: the action layer and the command router in Rust, with the JS as the oracle

`TASK-20261201-087`, stage 3 (docs/implemented/BOT-RUST-v1.md section 5). `rust/aipbot/src/skills/` ports src/skills (runner, world, geometry, planner glue,
motion, preconditions, options, fixtures, the 17 commands; not the LLM path `intents.js` / `llm_prompt.js`), `rust/aipbot/src/stack/` ports src/stack
(router, explore, obtain). The binding architecture is docs/implemented/COMMAND-STACK-v1.md (atomic instructions, remedies only in the router);
docs/implemented/SKILLS-v1.md is the command reference. Parity: every recorded command of the FORMAT 4 corpus replayed by the Rust command (L4),
the pure helpers against the JS on generated cases (L3).

## 1. Files

| File | Port of | What |
| :-- | :-- | :-- |
| `skills/mod.rs` | index.js | `execute`, `start`, `validate_args` (the closed schema), `walk_ticks` / `budget`, `ExecOpts`, `COMMANDS` |
| `skills/exec.rs` | (the JS event loop) | `Task` (one async command or router run), `Io` (the bot slot and the signals), `NextTick`, `Turn`, `Job` |
| `skills/runner.rs` | runner.js | `Ctx` (`tick`, `idle`, `until`, `during`, `phase`, `turn`), `Reason` / `REASONS` (closed), `Fail`, `Outcome`, the trace, `finish` |
| `skills/options.rs` | options.js, fixtures.js, the `bot.__*` fields | `Rules`, `Site`, `Opts`, `MineBox`, `Temp`; box / bed / container-top names, `dim_of`, `is_worn` |
| `skills/world.rs` | world.js | `Wv` (kindAt, shapesAt, outline, nameAt, sid, avoidFloor over the bot's own view: `snapshot_for(bot)` + its predictions), `standable`, `swimmable`, `climbable`, `find_states` |
| `skills/geometry.rs` | geometry.js | `look_angles`, `angle_diff`, `aim_points`, `dist_to_box`, `entity_box` (viewDir / rayBox / raycast are act::inputs') |
| `skills/planner.rs` | planner.js glue | `plan` / `reachable` through aipcore::walk (the search the JS runs on Fabric 1.21.1), the slices it gave back (`yields`) |
| `skills/motion.rs` | motion.js | `follow` / `walk`, `cell_goal`, `ReachGoal`, `approach_until`, `approach_block`, `aim_at_block`, `clear_of_entities`, `support_cell`, `step_off_cell` |
| `skills/preconditions.rs` | preconditions.js | `unmet` (each condition decidable from the state, with the measured value) |
| `skills/commands/{block,item,entity,gui,container}.rs` | commands/*.js | the 17 commands; gui.rs also mineflayer's `activateBlock` (forced look, block_place, swing) and `bot.craft` as a job |
| `skills/l4.rs` | | `SkillActor`: the action layer as the actor of rec::follow's L4 replay; `compare` (result fields, numbers bit for bit) |
| `stack/router.rs` | router.js | `Deps`, `decide` (pure over a `View`), `run`, `perform`, `target_of`, `stand_cells_of` (aipcore::stack, as the JS on 1.21.1), `aim_table` |
| `stack/explore.rs`, `stack/obtain.rs` | explore.js, obtain.js | `Goals`, `Finder`, `surface`, `prospect`, `back`; `obtain`, `free_cells`, `find_block` (mineflayer's `findBlock`, octahedron order) |
| `tests/skills_l4.rs`, `scripts/bot/skills_l4.sh` | | L4 on the corpus |
| `tests/skills_l3.rs`, `scripts/bot/skills_fixtures.js`, `tests/fixtures/skills_*.jsonl.gz` | | L3 fixtures and replay |
| `tests/skills_unit.rs` | test_skills_pure.js, test_stack_pure.js | schema, budgets, reasons, the router's control loop with a scripted environment |

## 2. API

```rust
// what only the caller knows (the work layer fills it; an RL bot takes Rules::default()):
let rules = Arc::new(Rules { opts: Opts { plan_nodes: 6000.0, ..Opts::default() }, mine_box: Some(pit), ..Rules::work(my_site) });
// a top-level command as a task (not polled yet)
let mut task: Task<Outcome> = skills::start(&bot, rules.clone(), "mine", &args, ExecOpts { atomic: true, ..ExecOpts::default() });
task.run_turns(&mut bot, 64);          // its first synchronous part, as JS runs it inside execute()
// each physics tick (host::sched's Brain): bot.step(at); task.physics_tick(&bot); bot.update(at); task.run_turns(&mut bot, 64); bot.flush();
// after each batch of packets (a craft's click, a window's contents): task.run_turns(&mut bot, 64)
if let Some(o) = task.take() { o.ok; o.reason; o.detail; o.ticks; o.ms; o.phases; o.trace; o.to_json() }
// inside other async code over the same Io (the router, the jobs):
let o = skills::execute(io.clone(), rules.clone(), "place", &args, ExecOpts::default()).await;
let o = stack::run(&mut my_deps, "mine", &args).await;     // the router: Deps gives travel, escape, obtain, night, cancel, deadline
```

`Outcome` has the JS result's fields (`ok, reason, detail, ticks, ms, phases, trace`; `detail`, `phases` and trace rows are `proto::json::Json` with
the JS key order). `ExecOpts` = `{atomic, max_ticks, cancel, body, cancel_at}` (`body`: the number of the bot's skills body, one per bot as
`bot.__skillBody`; `cancel_at`: replays only).

**`Rules`** (skills/options.rs) replaces every fact the JS planners and commands asked JS for: `opts` (options.js: retireWorn, wornReserve, wornMin,
toolPolicy, planNodes), `no_vines` (`bot.__noVines`), `max_drop` (`__maxDrop`), `avoid_floor` (whether `__avoidFloor` is set), `mine_box`
(`__mineBox`), `placed` (`__placed`, shared by a service's bots, not per dimension, as in JS), `temps` (whether `__temps` is set), `preempt`
(`__preempt`, set by a reflex), and `site: Arc<dyn Site>`, the work layer's data model: `fixture(name, cell)` (options.js `fixture`, the
service's `isFixture`), `temp` / `add_temp` / `remove_temp` (the temps registry), `avoid_floor(me, dim, cell)` (bots.js: another bot's temp
block of a CLEAN_NEAR kind). Every method has the answer of a bot without a work layer (`NoSite`). `Rules::work(site)` is what bots.js sets.

**How a command runs.** Commands are `async fn`s written line for line like the JS; their awaits are the JS awaits. `Ctx::tick(frame)` applies the
frame now (`Bot::frame`: the body's packets in order) and waits for the next physicsTick (`NextTick`); the driver resumes the task after the tick's
position update (the JS runner resumes in a microtask after mineflayer's tick callback). Waits that are not ticks are `Turn`s (the planner's
`setImmediate` slices). Promise chains that run beside the command (mineflayer's `activateBlock` continuation after its look is sent, `bot.craft`'s
clicks) are `Job`s, resumed after the command at every resume. While a task runs it holds the bot: `Task::resume` swaps the driver's `Bot` into the
task's `Io` (no unsafe; no lock across an await; the futures are `Send`, so a Brain on a worker thread can own them).

**Router dependencies** (`stack::Deps`): `io`, `rules`, `here` (default: the feet cell), `exec` (default: `skills::execute`), `travel` (required:
env.travel, NAV legs and the movement expert), `escape`, `obtain`, `night` (default: absent, the JS answers), `cancelled`, `deadline`, `clock`,
`unmet` (an override of preconditions.rs). The goal layer adds `stack::explore::Goals` (`command` = an instruction through the router, `gather`,
`survey`, `workable`, `nearest_ore`, `say`).

## 3. Parity

### 3.1 L4: every recorded `execute` of the FORMAT 4 corpus

`scripts/bot/skills_l4.sh` (release, 8 threads, 2026-12-02, all ten FORMAT 4 runs): each top-level `execute` runs as the Rust command on a fork of
the recorded bot (rec::follow::l4); the recording gives it no frame, look, click or logic packet; the fork's packets are compared with the
recorded ones in total order until the result, then the result: ok, reason, ticks, and detail, phases and the per-tick trace (numbers bit for bit).

| Command | Run | Exact | Packets equal |
| :-- | --: | --: | --: |
| mine | 10 874 | 10 874 | 91 285 |
| move_to | 2 669 | 2 668 | 86 533 |
| place | 704 | 704 | 2 092 |
| equip | 252 | 252 | 303 |
| withdraw | 102 | 102 | 2 660 |
| pickup | 82 | 82 | 37 |
| set_contents | 65 | 65 | 1 320 |
| activate | 12 | 12 | 25 |
| eat | 4 | 4 | 128 |
| craft | 2 | 2 | 33 |
| pour | 1 | 1 | 6 |
| **all** | **14 767** | **14 766** | **184 422** |

The one divergence: ironfarm 0000 Bd7g cmd 2072 (move_to): its seventh phase plans 22 cells where Rust plans 20 through (27,77,15) - (28,78,15).
Same world, same search; the only other input of the JS search is the work layer's avoid-floor rule (`bot.__avoidFloor`: other bots' temporary
blocks, eight builders in that run), which the corpus does not record; the replay runs with `NoSite`. Not a defect of the port (section 5).

Not in the corpus (no recorded command, so no L4): look_at, tunnel, attack, toss, smelt, deposit, craft at a table; the work layer's `run`
commands (bridge, pillar, descend, depositMany, takeMany ...) belong to the work port.

Negative controls: planNodes 3 (instead of 6000 / 20000) on tags + place_b: 8 of 177 commands diverge (results, phases, packets); bot_l4's
own control (frames withheld) still catches.

What the replay feeds the actor besides the inbound stream: the moments the JS command ran (each of its recorded events resumes the task, with all
event-loop turns given; a tick wait still needs its tick), the caller's cancel (`cancel_at` = the recorded `ticks` of a `cancelled` result: the
tick where JS threw, 10 commands of move_a), the skills body's number (the first recorded frame of the command), and the per-bot settings the
corpus does not hold: `Rules::work(NoSite)`, planNodes 6000 for the job runs (mine_b, build_t, ironfarm, container_b: workers.js /
construct.js configure it), 20000 for the others.

Changes to rec::follow it needed: `Actor::input_at` (the actor gets the bot and the moment at its command's events; defaults to `input`); an
event of the command under test runs the tick's pending position update first (JS resumes the command after mineflayer's updatePosition; before
this, the first attributed packet of a tick could be applied ahead of the update: 3 mine commands sent look where JS sent position_look); an
actor that owns its logic packets is compared on mineflayer's activateBlock `block_place` (worldBorderHit) too. bot_l4 (Recorded) unchanged.

### 3.2 L3: the helpers against the JS on generated cases

`scripts/bot/skills_fixtures.js` (node 20, `CORE_RUST=0`, the main checkout's node_modules read-only), `tests/skills_l3.rs`; every float bit for bit:

| Fixture | Oracle | Cases |
| :-- | :-- | :-- |
| skills_states | world.js `kindOf`, `shapesOf`, `isInteractive` on every 1.21.1 state; gui.js `fuelValue` on every item | 26 684 states, 1 333 items |
| skills_world (60 random worlds with 43 kinds of blocks, unloaded columns) | world.js standable / swimmable / climbable, `shapesAt.outline`, nameAt; planner.js nodeKind, plan (JS search), reachable; motion.js clearLine, supportCell, stepOffCell, feetCell; geometry.js aimPoints, raycast, viewDir, lookAngles, angleDiff, distToBox; block.js supports, tunnelCells, tunnelProblem, faceToward, overlaps; preconditions.js cubeDist | 3 600 cells, 1 500 lines, 1 500 aim searches, 1 500 rays, 1 500 boxes, 720 tunnel steps, 360 plans, 360 reach searches |
| skills_decide | router.js `decide` (the JS standCells and reach search) on random goals, unmet sets and router states | 360 decisions (25 kinds of chains and failures) |

All equal. Negative control: one aim point moved (0.25 -> 0.3) fails the world test.

### 3.3 Unit tests (`tests/skills_unit.rs`)

The schema (closed arguments, one-of and all-or-none groups, recipes, contents), the closed reasons, the trace keys, `Math.round`'s signed zero, the
walk budget, and the router's loop with a scripted environment: equip then the instruction again; the same unmet condition at the same place after two
attempts (`stuck`); an unknown need (`invalid_args`, "no rule for ..."); the goal layer first and a missing tool ends it; cancel; the caller's
deadline (no step after it); a far target travels once, then `unreachable`. The motion scenes of test_skills_motion_sim.js (swim, ladders,
stairs on prismarine-physics) are covered by the corpus' 2 668 exact walks on real terrain, not ported.

## 4. JS behaviours kept for parity (each to change in both runtimes, after the switch)

| Behaviour | Where |
| :-- | :-- |
| Wall-clock time where the JS uses it: the result's `ms`; the router's caller deadline (`deps.now || Date.now`); explore's 600 ms settle wait (`setTimeout`); the craft machine's 1 s slot wait (client::inv); mineflayer's look task (activateBlock waits for the look to be sent). Waits in ticks are scaled by the clock's rate as runner.js does (`until`: ticks x scale). LESSONS L16 wants tick clocks: after the switch | runner.rs, router.rs, explore.rs, gui.rs |
| `ctx.during(promise)` always costs one empty tick: JS sees a settled promise only after its then-callback, so the first check is false | runner.rs `during` |
| `const pos = bot.entity.position` held across awaits keeps the values of that moment (prismarine-physics replaces the object every tick) | motion.rs `walk`, entity.rs |
| `Math.round` gives -0 for -0.5 <= x < 0: the traces show it (aipcore::jsmath::round gives +0 there; skills use `js_round`) | runner.rs |
| prismarine `getProperties` gives every non-boolean property as a string (`"delay": "1"`) | block.rs activate |
| mineflayer `findBlock` (station within 5 blocks for obtain) searches sections in octahedron order and finishes the layer it began | obtain.rs `find_block` |
| `count` (item.js) includes the off hand, obtain.js `have` does not; `heldItem` with no quick bar slot reads slot 36 | item.rs, obtain.rs |
| `bot.__placed` keys are cells without the dimension | options.rs |
| The walk's unwedge moves `bot.entity.position` directly (a few hundredths of a block) | motion.rs |
| A sliced search yields once per 600 expansions: the command continues on a later turn (the corpus shows where); the number of turns is invisible | motion.rs `plan_from` |

## 5. Open

- **attack** ends on mineflayer's `entityDead` (entity_status 3). client::State does not report it; until it does (an `Event::EntityDead(id)`,
  client's part), a kill reads as the entity gone, i.e. `target_lost`. Not in the corpus.
- **runner.js's "no physics tick for 3 s" -> disconnected** (a wall-clock timer on the tick promise) is not ported: the host's driver knows when a
  bot's physics stops (`Bot::step` returns `stepped == false`); to be decided with the host (stage 4).
- **Observers not ported**: `bot.__onPhase` (the work display), `__moveTag`, `__lastCmd` (the fall reflex's log), `__planStats`, the router's
  `brain.record` (the console's Brain page). They change nothing a command does; the work and host ports decide where they live.
- **The temps registry is not in the corpus** (section 3.1: Bd7g). A FORMAT 5 recorder could write `__avoidFloor` answers or the registry's
  adds and removes; then the replay can be exact for multi-bot runs too.
- `rust/aipbot/src/build/` is matched by the root `.gitignore` (`build/`): main's `lib.rs` declares `pub mod build` but the file is not in git; this
  worktree compiles with an untracked stub. The build port must add it with `git add -f` or the rule must be narrowed (orchestrator).
- L4 covers 11 of the 17 commands; the router, explore and obtain are tested by L3 and the unit tests only (they are not recorded as commands).

**Questions for the owner** (each with the recommended answer):

1. Accept Bd7g cmd 2072 as explained by the unrecorded avoid-floor rule? Recommended: yes for now; record the temps registry's changes in FORMAT 5
   when the work layer is ported, and require exactness then.
2. The replay feeds the caller's cancel as `cancel_at` (the recorded tick of a `cancelled` result). Keep? Recommended: yes; it is input from outside
   the command, like the inbound stream, and only replays set it.
3. Port the JS's 3-second no-physics-tick timeout into the runner, or let the host end commands of a bot whose physics stopped? Recommended: the host
   (it sees every bot's clock; a per-command wall timer is what L16 asks to remove).

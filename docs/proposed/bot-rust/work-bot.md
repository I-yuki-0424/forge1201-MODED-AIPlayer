# BOT-RUST work bot: the work layer's moves, scripts, upkeep and pure rules in Rust, with the JS as the oracle

`TASK-20261201-087`, stage 3, part "work behaviour" (docs/implemented/BOT-RUST-v1.md section 5): `rust/aipbot/src/work/bot/` ports src/work/bot on top of
the merged data model (work-data.md), the action layer (skills.md), nav and the experts (nav-experts.md). This document says what is ported, how it is
checked, what the three open nav walks turned out to be, and what is left.

## 1. Files

| Rust (`work/bot/`) | Port of | What |
| :-- | :-- | :-- |
| `mod.rs` | tempblocks.js module state, `bot.__reserve` | `Pack` (the operator's temporary blocks and the job's hold-back: `free_held`, `choose`, `is_temp`, `reserved_of`), `held`, `dim_of` |
| `moves.rs` | moves.js | `pillar`, `descend` (+ `descend_step`), `harvest_block`, `mine_hand`, `harvest`, `take_usable` (+ `pick_usable`, `worn_out`), `deposit_many`, `take_many`, `take_shulker` (+ `shulker_holds`), `stash_worn`, the tick budgets, `run_move` (runMove) |
| `bridge.rs` | bridge.js (the moves) | `bridge`, `sneak_walk` (extend, fellIf, the unlay of the block behind) |
| `abyss.rs` | abyss.js, bridge.js (the planning) | `below`, `over`, `line`, `plan`, `stand_cells`, `plan_toward`, `gap_on`, `launch_cells`, `gap_ahead` |
| `escape.rs` | escape.js | `pick` (the history as an ordered list, most recent last), `area_key`, `fresh_direction` (V8's sort with the random comparator) |
| `force.rs` | force.js | `Force` (unit, decide, did, reset), `is_high`, `is_abyss` |
| `problems.rs` | problems.js | `heading_of`, `surroundings`, `Problems` (record, recent, common); the glow and the JSONL file are the service's |
| `route.rs` | route.js | `leads_to`, `gates`, `gate_to`, `plan` (the Nether shortcut) |
| `janitor.rs` | janitor.js (the planner) | `Policy` (pitPolicy), `plan` (+ `merge_ops`), `restock`, `inventory_of`, `shulker_spot`, `free_spots`, `attach_spots` |
| `script.rs` | script.js | `validate`, the conditions, `run_script` over the `ScriptEnv` trait (cmd, if, take, take_tool, gather, make_planks, put_away, station, release_station, leave_pit, go_back, return, log), `placeStation` / `recallStation` |
| `v8sort.rs` | V8's Array.prototype.sort (< 64 elements) | the comparator called in V8's order (CountAndMakeRun, BinaryInsertionSort): needed where the JS sorts with a random or inconsistent comparator |
| `l4.rs` | | `MoveActor` (a work move as rec::follow's L4 actor), its prescan, `ReplayTemps` (the registry as a `Site`), `corpus_pack` |
| `env.rs` (part 2) | env.js `botEnv` | `BotEnv`: the work env of one bot; implements `nav::env::Env`, `stack::router::Deps`, `reach::ReachEnv`, `script::ScriptEnv`; `Work` (per service: lines, misses, other bots, settings), `PerBot` (`bot.__stations`), `Feed` (how children run: live, or the L4 replay's recorded bodies and walks), `Misses` (script.js), `WsTemps` (the shared registry as `TempList`), the line (`queued`, `visit_begin/end`, `reserve_turn`, `send_away`), `travel` / `nav_go` / `expert_move` / `expert_escape` / `night_guard` / `command`, `pick_cell`, `lift_to`, `back_to`, `go_back`, `step_aside`, `crowded`, `recover` (escape.js fixes) |
| `queue.rs` (part 2) | queue.js | `Gates` / `Ticket` / `Turn`: the line as a shared value with time as an argument (`expire` applies what the JS timers would have done), `by_name` |
| `reach.rs` (part 2) | reach.js | `approach`, `walk_to` over `ReachEnv` |
| `upkeep.rs` (part 2) | janitor.js `maintain`, discard.js, temps.js `uncover` | `maintain` (groups per site, one `deposit_many` window per group under one visit, three rounds over full containers, bad boxes given up), `dispose`, `dump_spot`, `uncover`, `policy_of` (pitPolicy from its JSON), `op_json` |
| `climb.rs` (part 2) | moves.js `climbTo`, `finishPillar`, `approachCells` | the operator's move_to that climbs |
| `reflex.rs` (part 2) | reflex.js (pure parts) | `drop_below`, `escape_cell`, `ceiling_above`, `air_near` |
| `l4_work.rs` (part 2) | | `WorkActor`: a recorded work-layer command (`script`, `maintain`) run as the Rust runner over a `BotEnv` with the replay's `Feed`; `sites_of`, `site_spec` |

`bot.__*` fields became explicit state: `__temps` is the action layer's `Rules::site` (when `Rules::temps`), `__reserve` and `TEMP_BLOCK` are `Pack`,
`__mineBox` / `__avoidFloor` / `__noVines` / `__maxDrop` / `__preempt` stay the action layer's `Rules`. No callbacks: a move reads them as values.

Tests: `tests/work_bot_l4.rs` (`scripts/bot/work_bot_l4.sh`), `tests/work_bot_l3.rs` (fixtures from `scripts/bot/work_bot_fixtures.js`), the unit tests
in the modules (`scripts/bot/test.sh --lib work::bot`), and nav L4 (`scripts/bot/nav_l4.sh`), which now runs the walker's moves as these Rust moves.

## 2. Parity

### 2.1 L4 of the moves (FORMAT 5 corpus, test worlds 7-9, 2026-12-02)

Each recorded `run` of a work move is forked from the recorded bot and run as `run_move`; packets compared in total order, then the result (ok,
reason, ticks, detail, phases, trace). The registry at its start and its changes come from the `temps` events, the per-bot rules from `bot`,
`TEMP_BLOCK` = pumpkin (the T26 harness).

| Move | exact / run |
| :-- | --: |
| pillar | 240 / 240 |
| descend | 134 / 134 |
| takeMany | 30 / 30 |
| depositMany | 6 / 6 |
| takeUsable | 1 / 1 |
| bridge | 37 / 147 |

The 110 bridges left are all place_c's Fm7 and Fm7b (Fm7a's 34 are exact): the first packet differs at the block choice (the Rust bot swaps another
stack into the hotbar). The build job holds materials back from temporary use (`bot.__reserve`, builder/run.js) and FORMAT 5 does not record it; FORMAT 6
does (section 3). Report: /mnt/data/forgeaip-play/tmp/work_bot_l4-1202-1.txt.

On the FORMAT 6 recordings (corpus-1202-0638-tags, corpus-1202-0641-place_c, same seeds, the hold-back recorded): **300 of 300 moves exact**
(bridge 126/126, pillar 74/74, descend 46/46, takeMany 45/45, depositMany 8/8, takeUsable 1/1). The hold-back was the whole cause.
Report: /mnt/data/forgeaip-play/tmp/work_bot_l4-1202-f6.txt.

### 2.2 nav L4 with the Rust moves

With the walker's pillar, bridge and descend run as Rust moves (no longer applied as recorded): 543 / 616 walker commands exact. Every ironfarm walk with
its pillars and descents is exact as before; the 70 new divergences are place_c's walks that call one of the bridges above (Fm7 53/89, Fm7b 33/67), plus
the three known walks. `AIPBOT_NAV_MOVES=recorded` restores the old replay. Report: /mnt/data/forgeaip-play/tmp/nav_l4-1202-workmoves-1.txt.
On the FORMAT 6 place_c recording, with the Rust moves and the recorded hold-back: **214 of 214 walks exact** (Fm7 78/78, Fm7a 71/71, Fm7b 65/65;
report /mnt/data/forgeaip-play/tmp/nav_l4-1202-f6-place_c.txt); the FORMAT 6 tags run's walks, which run inside its scripts: 5 of 5.

### 2.3 L3 (generated cases, exact)

`tests/work_bot_l3.rs`: 36 748 of 36 748 checks equal: 120 generated worlds x 25 cases (abyss below / plan / standCells, planToward, gapOn, launchCells,
isHigh, isAbyss, descendStep, the janitor's shulkerSpot / freeSpots / attachSpots), 300 pickUsable, 60 Force sequences, 40 escape.pick sequences,
200 headings and 30 problem logs, 400 janitor plans (with and without a depot, tagged sites, storeMin, the make-room targets, worn tools), 400 scripts
through `validate`.

### 2.4 L4 of the work-layer commands (FORMAT 6, part 2)

`scripts/bot/work_bot_l4.sh` (the same test, tests/work_bot_l4.rs, now with `WorkActor` for each top-level `work` command): the script runs as
`script::run_script` over a `BotEnv` on the fork; its own commands and moves (takeUsable, withdraw, depositMany ...) are the Rust ones (their
packets compared in total order), the walks it asks for (nav `go`, checked by nav L4 on its own) applied as recorded and their result handed back;
every child the Rust script issues is compared in name, arguments and (walks) near / nearY with the recorded child. corpus-1202-0638-tags:
**script 2/2 exact** (ci-supply: take_tool + take; ci-store: put_away, i.e. the janitor's `maintain` with three deposit trips), 263 packets equal,
no child missed. Report /mnt/data/forgeaip-play/tmp/work_bot_l4-a0c6-tags.txt. (`maintain` runs nested in the script here; a top-level `maintain`
is run the same way by `WorkActor`.) The whole corpus with part 2 (report /mnt/data/forgeaip-play/tmp/work_bot_l4-a0c6-all.txt): every FORMAT 6
command exact: **script 3/3** (the two tags scripts and a place_c Fm7a script), the moves of the FORMAT 6 place_c run 296/296 (bridge 126, pillar 74,
descend 46, takeMany 45, depositMany 5); the tags run's takeUsable and depositMany now run inside its scripts. The 110 FORMAT 5 bridges of place_c
0429 stay as in 2.1 (the hold-back is not recorded there): 975 of 1085 in all.

### 2.5 The tags test through the host (BOT_RUNTIME=rust vs js)

Seed 1082013240725284109 (the CI seed), 2026-12-02. tags.js is unchanged: script.js `runScript` hands the script to the remote env's
`runRemote` (`run_script`).

| Where | rust | js |
| :-- | :-- | :-- |
| real test worlds (NEW worlds, w1 rust / w2 js in parallel, x1) | **2/2** | **2/2** |
| simulator (`aipbot sim serve` / front.js, x20, the CI's container) | **2/2** | **2/2** |
| container_b in the simulator (rust) | **PASS** (1/1) | (unchanged JS path) |

Both runtimes' script logs and server findings are identical (supply: 1561-use diamond pickaxe from ci-tools, 16 torches from ci-free, decoy at 16;
storage: raw iron 32 + coal 20 in ore, gravel 64 in trash, torches 16 + pearls 8 in any, nothing left). Logs: /mnt/data/forgeaip-play/t26/out/
tags-real-rust.log, tags-real-js.log, simci-a0c6-tags-{rust,js}-1202-091214/, simci-a0c6-container_b-rust-1202-091214/.

## 3. Corpus FORMAT 6 (corpus.md section 2.4)

The recorder adds the work layer's scripts and upkeep as commands (layer `work`: `script` with the sites and the policy, `maintain`), `bot.__reserve`,
and the walkers' event-loop turns (`timer` kind `turn`). Backward compatible: older readers skip FORMAT 6 files (`rec::corpus::FORMAT`), this branch reads
them. Recorded on test world 7: corpus-1202-0638-tags (2/2, the two scripts and the upkeep as `work` commands) and place_c (section 6).

## 4. The three open nav walks (BOT-RUST-v1 section 8): one cause, a JS race

All three diverge where the Rust walk issues a different action-layer command than the recording (rec: the walk's `misses`), not inside the action
layer: every recorded `move_to` of these files is exact standalone (skills L4, `CMDS=move_to`, ironfarm + move_a: 1 513 / 1 513).

| Walk | First difference | What the recording shows between the plan's start and its first step |
| :-- | :-- | :-- |
| ironfarm Bd9c cmd 1605 | Rust `move_to {18,77,37}`, JS `{17,76,38}` | the plan took 52 ms; meanwhile a `block_change` set (27,76,45), next to the start (29,76,45), to air (another bot's dig) |
| move_a MvW7 cmd 1 | Rust `move_to {-176,64,1}`, JS `{-176,64,2}` (step 12 of a plan made at the walk's start) | the first plan took 5.1 s; 2 600 events arrived during it, chunks among them |
| move_a MvN7 cmd 1 | Rust `move_to {5,71,-480}`, JS `{12,72,-480}` | the plan made at k 3908 took 779 ms with chunks arriving |

JS's sliced search (plan.js `searchAsync`: `await setImmediate` every 700 expansions) gives the event loop back between slices, and the packets
handled there change the world the next slice reads (the Rust core in wasm reads the JS world live; aipcore clears its tile cache each slice). The
Rust replay runs every slice on the world as it was at the plan's start (nav-experts.md section 4, "A sliced search runs on one reading of the world"):
the plan differs where a late packet changed a cell the later slices read. Which packets fall between which slices is a race in the JS (network
timing against the planner's CPU time); FORMAT 5 does not record the slice boundaries, so no replay can be exact there. MvW7's twelve fights are a
consequence of the different route, not their cause (the "fight reflex timing" of section 8 was a guess).

The fix, both parts needed: (1) FORMAT 6 records the slice boundaries (`timer` kind `turn`, done) and move_a and ironfarm are re-recorded with it;
(2) `nav::plan` runs the search one slice at a time, awaiting `Env::plan_turns(1)` between slices and reading a fresh view of the world in each
(the replay's `plan_turns` waits for the recorded `turn` marker). (2) needs aipcore's `Search` to be held across an await: it holds `Rc<Table>` and a
borrowed world, so it is not `Send`; aipcore (not this part's to change) needs `Arc<Table>` and a way to give the search a new world per slice
(`Search::set_world` or a world handle it re-reads through). Live, the same change makes the Rust host's plans see the world as JS's did.

## 5. JS behaviours kept for parity (each to change in both runtimes, after the switch)

| Behaviour | Where |
| :-- | :-- |
| `deposit_many` tests `/destination full/` against a SkillError's message, which never contains it: only the second test (`not_confirmed`, less than asked, no room) decides | moves.rs `deposit_many_in` |
| `take_many` treats every failure of a kind (a cancel too) as "pack full" and stops | moves.rs `take_many_in` |
| pillar's and descend's centring swallow every failure (`.catch(() => null)`), a cancel included (the next tick throws it again) | moves.rs `centre_on` |
| a `harvest` move without `within` throws a TypeError (internal) | moves.rs `dispatch` |
| `pickUsable` compares `usesLeft` of a stack that does not wear out as 0 (`null - x`) | moves.rs `pick_usable` |
| a `take` step's failure lists `tried` as the same array as the log's reasons (it holds what was pushed after the result was made) | script.rs |
| escape.js `freshDirection` shuffles with `sort(() => rnd() - 0.5)`: V8's algorithm decides the order (v8sort.rs) | escape.rs |
| the upkeep's toss of a worn tool needs `env.discard` (RCON `clear`): without it the op is skipped silently, the tool stays | upkeep.rs |
| a `put_away` with a policy lacking keys: JS spreads `undefined` (no default), here the pitPolicy default fills the key | upkeep.rs `policy_of` |
| the line's waiter cancel is polled every 500 ms in JS, here at each tick (seen earlier; timeouts and evictions fire at the JS times) | queue.rs |
| send_away races the walk with a 9 s sleep and leaves it running (`Promise.race`); here the walk is cancelled at 9 s | env.rs `send_away` |

## 6. Open (part 1's list; part 2 below)

- **Not ported yet**: env.js `botEnv` as a `nav::Env` for a live bot (recover ladder, lift / rejoin / goBack, the queue lines, the expert wrappers,
  `travel` / `_travelChain`, stepOff / stepAside, surface, nightGuard, command / obtain / resumable), reach.js `approach`, the janitor's runner
  (`maintain`: groups per site, deposit_many visits, the full-box rounds, discard), queue.js `Gates`, worker.js, reflex.js, guard.js `attach`, water.js,
  voidnav.js, travel.js, exit.js, bedrock.js, bed.js, portal.js, enddump.js, discard.js, drops.js, trade.js, the behaviour of temps.js / sites.js.
  `script::ScriptEnv` and `janitor::plan` are the seams they plug into.
- **Service wiring**: the host's `run_script` / `envFactory` paths still answer `not_ported` (they need the env above). For the tags A/B the JS side
  needs a change outside this part: tags.js calls `scriptLib.runScript(.., svc.envFactory(bot))` in the harness process; under `BOT_RUNTIME=rust`
  either remote.js's `envFactory` returns an env whose scripts run in the host (a `run_script` method), or tags.js calls `svc.runScript`.
- **The three walks**: closed 2026-12-02 as unreplayable with cause proven (their FORMAT 5 files lack slice boundaries); the per-slice change (aipcore park/resume) and the re-recordings with markers replay exactly (nav-experts.md section 5: nav L4 769/770 on the new runs).
- **L4 of scripts**: the FORMAT 6 tags run holds both scripts and the upkeep as `work` commands; their L4 needs the env above.

## 7. Part 2: the work env in the host (2026-12-02)

**Done.** env.js `botEnv` as `BotEnv` (the seams above), reach.js, queue.js, the janitor's runner, discard.js `dispose` / `dumpSpot`, temps.js
`uncover`, moves.js `climbTo`, reflex.js's pure parts; the host's service wiring (service.md section 5): `run_script` (protocol v1, a `script`
event), the router over the work env (its travel is NAV), the operator's `move_to` by legs / climb, `deposit` / `withdraw` through the lines,
`build_bridge`, `surface`; remote.js `envFactory` (scripts run in the host), `_pitPolicy`, `bot.spawnPoint` mirrored.

**Tests.** Rust unit: queue (first come first served, eviction, wait timeout, cancel, slots, renew, by_name: test_work_queue_pure.js's line
cases), reach (test_work_queue_pure.js's approach cases), reflex (test_work_reflex_pure.js's pure cases), the mirror's spawnPoint; proto
(`run_script` valid / invalid); tests/host_service.rs (`run_script` refusals over the socket); L4 (section 2.4). JS: tests/test_work_remote_pure.js
(envFactory -> runScript -> run_script with sites and policy as data, the outcome before or after its waiter, a cancel sent once, 501 members,
spawnPoint).

**Plug points for the jobs, the crews and the builder.**
- A job's unit: one more `host::service::brain::Kind` run by the same `SvcBrain` over `WorkCtx::env(io, rules, cancel)`; set `BotEnv::within`
  (the pit's box for pillar / harvest), `job_dim`, `policy` (the job's pitPolicy, `upkeep::policy_of`), `box_`; `Work::worker = true` once the
  guard and the drowning check are ported (`BotEnv::unit` is then a cancel the brain sets from them).
- The worker loop (worker.js): `BotEnv::remember_good`, `recover(level, reason)`, `step_aside`, `crowded`, `send_away`, the upkeep
  (`upkeep::maintain`), scripts (`script::run_script(&sc, &mut env, None)`).
- Jobs call the router through `BotEnv::command(name, args)` and walk with `BotEnv::travel(Target, GoOpts)` (NAV) or `climb::climb_to`.
- Server moves: `BotEnv::rcon` (None in the host): `lift_to`, `go_back`, `back_to` and the upkeep's discard take it when the host gets RCON.

**Not ported yet** (each answers as the JS env answers without it; listed for the next part): worker.js (the loop that claims units), reflex.js's
watcher (fall, lava, breath in the host tick: `SvcBrain::tick` sets `Rules::preempt`, the reflex runs as a task before the command resumes),
guard.js (defence), water.js (the rescue), travel.js / voidnav.js / the learned walk / the chunk router (navigator `legacy` only: NAV is the
default and is ported), travel.js `digOut` (the router's escape staircase after a failed walk to the surface), exit.js (leave_pit, inPit),
bedrock.js, bed.js (set_spawn), portal.js / route.js's walking (journey), enddump.js, drops.js, trade.js, jobs/gather.js (a script's `gather`,
obtain), the RCON paths (lift by server move, rejoin, discard's `clear`), the problem log, the brain trace.


## 8. Part 3: reflexes, RCON, journey, gather / obtain, set_spawn, the worker loop (2026-12-02)

### 8.1 Files

| Rust | Port of | What |
| :-- | :-- | :-- |
| `work/bot/watch.rs` | reflex.js `attach` | `Watcher` (the physicsTick check: fall, breath, buried, lava, fight; counters `wet`, `buried`, `fightTick`; `hurtAt` from the health readings) and `Run` (each reflex a state machine whose `Wait`s are the JS awaits: `Micro` = the microtask checkpoint, `Sleep` = a `setTimeout`, `Tick` = inputs.js `tick`, `Dig` = `bot.dig`) |
| `work/bot/l4_reflex.rs` | | the reflex L4: rec::follow over a whole file with the reflexes' inputs taken out and produced by the Rust watcher (fire tick, kind, letting go, packets, state; FORMAT 7: timers, onEvent records) |
| `host/service/rcon_link.rs` | (service RCON) | the host's RCON: one `rl::rcon` connection on its own thread, closed command forms (`allowed`), password from `AIPBOT_RCON_PASSWORD` / `RCON_PASSWORD` |
| `work/bot/journey.rs` | commands.js `_journey`, `_serverJump`; portal.js; env.js `walkInto` | the operator's journey (route.js steps, travel, climb, cross), the server jump, `cross` / `leave` / `beside` |
| `work/jobs/gather.rs` | jobs/gather.js | `resolve`, `find`, `digPath`, `withHeadroom`, `workable`, `survey`, `gather` (`Via`: the operator's, a script's, obtain's) |
| `work/bot/bed.rs` | bed.js | `set_spawn` (the line at the bed, the touch, wake, the server's spawn point) |
| `work/bot/guard.rs` | guard.js | `Guard`, `threat`, `defend` |
| `work/bot/worker.rs` | worker.js | `run_worker` over `Ledger` and `Job` (the crew ledger and the jobs: the next port), `Heart` (the lease heartbeat the driver pulses) |
| `work/bot/travel.rs` | travel.js `digOut`, `hasExit`, `top` | the router's escape staircase |
| `work/bot/drops.rs` | drops.js | `items` |
| env.rs (additions) | env.js | `lift` / `back` / `goBack` / `rejoin` with RCON, `discard` (makeClear), `resumable`, `inWater`, Goals for stack::obtain (obtain over the work env), `Deps::obtain` |

Host: `SvcBrain` runs the watcher as the first physicsTick listener and its checkpoint, timers and digs in `after` before the command
resumes; the setting `reflex`; reflex notes and the bot view's `reflex`; `bot.__lastReflex` and guard.js's health readings per bot
(`PerBot`); every task searches one slice per pass (`Slices::Live`). The service: `--rcon host:port` (remote.js passes it, the password in
the child's environment only), the `moved` event (remote.js `_moved`); the operator's `journey`, `move_to` with `dim`, `gather`, `obtain`,
`set_spawn` (closed argument checks as commands.js `_checkArgs`). `aipbot sim serve` gives the host its RCON too.

### 8.2 Parity

- **Reflex L4** (`scripts/bot/work_reflex_l4.sh`, `tests/work_reflex_l4.rs`). FORMAT 7 (corpus-pending/work3: move_a 1104, move_b 1033):
  **28 of 28 reflex windows exact** (fight 11/11, breath 3/3, fall 14/14), 56 of 56 onEvent records equal, 0 false fires, every packet and
  tick state equal in the windows (rec::follow's checks). FORMAT 5/6 (the shared corpus and corpus-pending/per-slice): every fire tick
  and kind exact, 0 false fires; falls 145/145 exact; the 40 fights and breaths exact up to their first sleep (their later part has no
  recorded timers: `untimed`). Reports /mnt/data/forgeaip-play/tmp/work_reflex_l4-a05f-w3d.txt, -2.txt, -3.txt.
- **journey L4** (`work_bot_l4`, FORMAT 7 move_a 1104): **4/4 exact**, 27 048 packets (its walks applied as recorded and compared as
  children, nav L4 checks them).
- **L3** (`tests/work3_l3.rs`, fixtures of `scripts/bot/work3_fixtures.js`): 20 278 of 20 278 equal (reflex `dropBelow` / `escapeCell`,
  gather `digPath` / `withHeadroom`, portal `beside` on 150 generated worlds). It found `Math.hypot`: the work layer used the libm hypot,
  which differs from V8's in the last bit (escapeCell's distances); `work::js::hypot2` and every `.hypot(` of the work layer now use
  aipcore's V8 form.
- **act L2 on corpus-1202-0921-move_a** (corpus-pending/per-slice): 4 files, 25 568 packets, 0 mismatches. The reported MvS8 k 4752
  `position_look` was the replay's: a reflex's forced look inside the tick's listeners, the update alone sending nothing, was put after
  the update. The replays (rec::follow `hold`, act_l2's lookahead) now place such an input before the update when the update's packet
  follows it in the recording. The host itself runs the listener before the update (`Brain::tick`), as mineflayer.
- **Unit**: the watcher (test_work_reflex_pure.js's cases), RCON forms and `--rcon`, the clear reply, guard, gather, bed, the worker loop
  over a scripted ledger and job (`tests/work_worker.rs`: units done and the end pass, a retried unit, wrong dimension, a missing tool
  without a script, twelve failures, a cancel), host_service (journey / move_to dim / gather ported; trades not).

### 8.3 A/B (2026-12-02, one run each; `scripts/bot/work_ab.sh` real, `scripts/bot/work_simci.sh` simulated, both from the branch)

| Test | real rust (w5) | real js (w6) | sim rust (before / after Slices::Live / merged) | sim js (x2) |
| :-- | :-- | :-- | :-- | :-- |
| move_a | 2/4 | 3/4 | 4/4, 4/4, 4/4 | 4/4 |
| move_b | 1/1 | 1/1 | 1/1, 1/1, 1/1 | 0/1, 0/1 |
| tags | 2/2 | 2/2 | 2/2, 2/2, 2/2 | 2/2 |
| container_b | 1/1 | 1/1 | 1/1, 1/1, 1/1 | 1/1 |
| place_a | | | 4/4, 4/4, 4/4 | 3/4, 3/4 |
| mine_b, place_b | | | no result (`not_ported`: the pit / build jobs) | |
| build_t | | | 0/1 (the jobs) | |
| place_c | | | 0/1 (its own mineflayer client to `sim`; Syncmatica) | |

move_a is FAIL in both runtimes (the seed's history: 1-3 of 4). Real rust MvW5 and MvS5 died four times each in fights 175-180 blocks out
(9 interrupted steps each) and ran into the 20 min cap; real js MvW6 died once at 205 s and ended `died`: in the host a death during a
reflex (no instruction running) does not end the walk, as in JS, but the JS bot died inside an instruction. Not judged at the T26 scale
(three new random-seed worlds on a quiet host, BOT-RUST-v1 section 8). The JS bot's move_b 0/1 and place_a 3/4 in the simulator are the JS
front end's (both repeats the same), not the runtime switch's.

### 8.4 Not ported (with the reason)

| JS | Why |
| :-- | :-- |
| water.js (the rescue), exit.js (leave_pit, inPit), enddump.js | they read the pit (jobs/pit.js `orderFill`, `sealItem`, `lineCells`) and the job's box: the pit port's |
| moves.js `cleanTemp`, env.js `takeCancelCause` | the worker's per-unit cleanup and the unit event's cause: with the jobs |
| the problem log live (problems.js record/glow), the brain trace (src/debug/brain.js) | fed by the worker's unit failures and the router's / experts' hooks: with the jobs and the console deployment |
| trade.js, bedrock.js | WIP in the JS (owner-marked experimental); `trades`, `trade`, `break_bedrock` answer `not_ported` |
| voidnav.js, the learned walk as travel, the chunk router, travel.js legs | navigator `legacy` only (NAV is the default and ported) |
| bed.js's mineflayer `activateBlock`, reflex.js's `placeBlock` path | NATIVE_INPUTS is on for Fabric 1.21.1: the body's use button is the path |

# BOT-RUST nav and experts: the walker, the planner glue, the night shelter and the learned experts in Rust, with the JS as the oracle

`TASK-20261201-087`, stage 3 (docs/implemented/BOT-RUST-v1.md section 5). `rust/aipbot/src/nav/` ports src/nav (plan.js glue, go.js, shelter.js; rust.js was
only the wasm glue), `rust/aipbot/src/experts/` ports src/experts (move3, pit, route, the v2 skill experts, ground). The search itself is
aipcore::nav, the exact port the JS already ran (CORE-RUST-v1). Parity: L3 on generated and recorded inputs, L4 on the FORMAT 5 corpus.

## 1. Files

| File | Port of | What |
| :-- | :-- | :-- |
| `nav/env.rs` | go.js's `env` (work/bot/env.js `botEnv`) | `Env` (exec, run, here, spots, wrongDim, keep, temps, tempItem, packBlocks, packCount, within, minY, now, sleep, plan_turns, difficulty), `TempList` / `TempRec` (temps.js with `at`), `R` |
| `nav/plan.rs` | plan.js | `node_kind_of`, `dig_cost` (view.digCost), `sees_sky`, `sky_level`, `Goal` (cellGoal / surfaceGoal: the aipcore spec and the JS `is` / `h`), `NavRules`, `plan` (planAsync: on foot, then every move) with the slices it yielded |
| `nav/go.rs` | go.js | `go`, `tidy`, `sweep`, `steps`, `perform`, `clear_cell`, `step_off`, `progress_dist`, `DigCost` (digCostFor), `protected_for`, `own_temp`, `feed` |
| `nav/shelter.rs` | shelter.js | `is_night`, `set_difficulty` (process-wide as in JS), `can_dig_in`, `shelter` |
| `nav/l4.rs` | | `NavActor` (the walker as rec::follow's L4 actor), `ReplayEnv`, `Replica` (the registry from `temps` events), `prescan` |
| `experts/mod.rs` | index.js `expert` | `Models`: the model files read at run time (AIPBOT_MODELS, else `<repo>/models/experts`), each parsed once per process |
| `experts/jsx.rs` | | V8's `Math.exp` (fdlibm with V8's exp(1) case), `Rand` (Math.random: recorded draws or a local generator) |
| `experts/move3/{spec,rules,obs,policy,view,walk,stats}.rs` | move3/*.js | the learned cell-level walk: rules (the simulator's contract), observation, MLP, view over the bot's world and the registry, `walk3`, counters |
| `experts/pit/{model,policy}.rs` | pit/*.js | the open-pit station model and scoring network (`choose`, `choose_raw`) |
| `experts/route/{policy,router,stats}.rs` | route/*.js | the decision is aipcore::route (candidates, features, scores); `load` / `heuristic` vectors, the router loop, counters |
| `experts/{features,policy,runner,space}.rs` | features.js, policy.js, runner.js, space.js | the v2 skill experts (`move`, `unstick`): ctx / cands, the network, the runner loop, ExpertSpace's additions over SkillSpace (`Base`, the RL port's) |
| `experts/ground.rs` | ground.js | `column_top`, `ground_above` |

Tests: `tests/nav_l3.rs` + `tests/experts_l3.rs` (fixtures from `scripts/bot/nav_fixtures.js` / `experts_fixtures.js`; `scripts/bot/experts_l3.sh` runs
both with the repository mounted for the models and golden files), `tests/nav_l4.rs` (`scripts/bot/nav_l4.sh`), `tests/nav_experts_unit.rs`.

## 2. Models are data

`experts::Models` reads `move3.json`, `pit.json`, `route.json`, `features.json`, `move.json` / `unstick.json` from the directory on first use and keeps the
parsed model (an `Arc`) for the process; a missing file or one that does not fit the code gives `None` (route: the heuristic vector), as the JS
`defaultModel()` does. Nothing is compiled in. Inference keeps the JS float choices: move3's hidden layers are Float32Arrays (each `+=` is a double sum of
the stored f32 and an exact f32 x f32 product, rounded back to f32), its output layer and the pit's and v2 experts' layers are doubles; tanh and exp are
V8's (aipcore::jsmath, experts::jsx); every loop keeps the JS index order and its zero-input skips.

## 3. Parity

### 3.1 L3 (all exact, bit for bit)

| Fixture | Oracle | Cases |
| :-- | :-- | :-- |
| experts_l3: exp | Math.exp | 4 021 values (V8 returns E for exp(1), fdlibm's last bit differs: found and kept) |
| experts_l3: move3 | rules.results / fall / arrived / dist3, obs.observe (2 964 f32), policy.logits and act (greedy, banned, sampled with recorded draws) | 21 golden simulator states + 80 generated windows, 14 trainer checks |
| experts_l3: pit | model.observe (features, mask, idx, glob, candidates), policy.scores / choose (model, greedy, bans) | 12 golden + 80 generated chunks |
| experts_l3: skill | features.ctx / cands / inventory / targets, policy.forward / choose (greedy, sampled) | 28 recorded observations of move and unstick |
| experts_l3: route | policy.load / heuristicVector as flat vectors | route.json |
| nav_l3 | plan.js seesSky, skyLevel, nodeKindOf, view.digCost, planAsync (dig costs by name, protected cells, the structure, own temporary blocks, another bot's floor, maxDrop, blocks, foreignFloor, the walker's score, surface goals), go.js steps / progressDist / digCostFor, shelter.js canDigIn, ground.js | 60 generated worlds: 4 800 cells, 600 plans (403 full, 153 partial, 44 no start node; every move kind), 360 ground searches, digCostFor on every block with 8 packs |
| nav_l4: expert | pit `choose` on its recorded inputs | 69 of 69 decisions of mine_b |

### 3.2 L4 on the FORMAT 5 corpus (2026-12-02, test worlds 7-9, commit e1973a97's recorder)

`scripts/bot/nav_l4.sh` (release): each recorded top-level walker command runs as the Rust walker on a fork of the recorded bot. Its action-layer
commands are the Rust commands (body number and caller's cancel from the recording, as skills L4), the work layer's moves (pillar, bridge, descend:
not ported yet) are applied as recorded and their result handed back; packets compared in total order until the result, then the result
without its wall-clock fields (planMs, planCpuMs, moveMs, sweepMs).

| Run | go exact | sweep exact |
| :-- | --: | --: |
| ironfarm (8 bots, 20 min) | 363 / 364 | 15 / 15 |
| place_c (3 bots) | 214 / 214 | - |
| move_a (4 bots, 500-block journeys) | 2 / 4 | - |
| mine_b, move_b, place_b, build_t, tags, container_b | 14 / 14 | 5 / 5 |
| **all** | **593 / 596** | **20 / 20** |

(613 of 616 walker commands, 103 444 packets equal; report /mnt/data/forgeaip-play/tmp/nav_l4-1202-053226.txt. place_a recorded no walk.)
The three left: two of move_a's 500-block journeys (MvN7 after 3 202 equal packets at k 4 380, the Rust walk still running at the recorded
result; MvW7 after 1 364 at k 2 519, a walk with 12 fights: the fight reflex is the work layer's, applied as recorded, and its timing against the
walk's own `cancelled` steps is the open point), and one ironfarm walk (Bd9c cmd 1605: still running at the recorded result, 14 packets in; its
first move_to differs inside the action layer). Not traced yet. A replay rule found on the way (rec::follow `info_only`): a work-layer line without
`c` (a reflex's `__preempt` inside the tick's listeners) leaves the tick's position update pending; act L2 and the L4 replays use it.

How the replay drives the walk (what made it exact; each found on the corpus):

- the registry at the walk's start comes from the prescan (the `temps` lines before the fork), its changes from the stream; the walk's and its
  commands' own changes apply at once too (idempotent with the recorded ones);
- the facts the walk asked the work layer in JS (spots, wrongDim, packBlocks, packCount, tempItem, profile) are preloaded in order from the prescan,
  the timed ones (the caller's cancel, the difficulty) apply when their line comes;
- the walk's first part runs at its `cmd` line; after a nested command ends it runs only up to its next turn (`poll`); a sliced search's turns end
  when the recording starts a command of the walk that Rust has not started yet (`plan_turns`); its `sleep`s end at their recorded firing.

### 3.3 Unit tests

`tests/nav_experts_unit.rs`: the runner (walk until within reach; no progress: sampled PATIENCE times then `stuck`; cancel, a fatal reason, the step
budget), go.js `steps` (a pillar run is one step, the first walk after it its own) and `progressDist`; in the crate: rules (fall, arrival), digSet,
reach, the night rule per difficulty, masked choices, exp.

## 4. JS behaviours kept for parity (each to change in both runtimes, after the switch)

| Behaviour | Where |
| :-- | :-- |
| Wall-clock reads (`Date.now`) for deadlines, `firstFailAt`, the registry's LATE_MS and the timing fields; `sleep(ms)` timers | go.rs, shelter.rs, walk.rs, runner.rs (Env::now / sleep) |
| `${failed.why || failed.reason}` prints an object reason as "[object Object]" | go.rs `why_text` |
| The night rule's difficulty is process-wide (`setDifficulty` from the service's poll) | shelter.rs |
| `digCostFor` reads the pack once per plan and every tool name lazily; `bot.inventory.items()` (not the open window) | go.rs |
| features.js writes NaN where an input array is short (Float64Array of undefined); an item index past the vocabulary writes nothing | features.rs |

## 5. Sliced searches (2026-12-02)

The JS planners give the event loop back between slices of a search (plan.js `searchAsync` every 700 expansions, planner.js `planAsync` /
`reachableAsync` every 600, move.js `plan0` every 25 ms) and the next slice reads the bot's world as the packets handled in between left it (the
wasm core reads the JS world live; nav clears its per-slice caches). A Rust search that ran every slice on the world of its start diverged where a
late packet changed a cell a later slice read: the three walks of BOT-RUST-v1 section 8 (work-bot.md section 4).

**aipcore** (CORE-RUST-v1 section 3, note to rule 6): `nav::Search`, `walk::Plan` / `walk::Reach` and `crew::Search` hold the table as an `Arc`
and are `Send`; `park()` after a slice takes the world and the rules out (`Parked` = `Search<Gone, Gone>`, no borrow, cannot run) and
`resume(world, rules)` gives the next slice the world as it is then. What a search caches is unchanged: nav re-reads cells and re-asks rules in
every slice (tile epoch, `dig_cache`, rule memos per slice; the pack's dig cost per state for the search), walk keeps the kinds and avoid answers it
read for the search's life (as the JS run of the wasm core does: one world handle per search, cells cached in Rust), crew keeps what move.js's View
keeps (cells, diggable, deadly, lava) and its rule memo per slice. The wasm keeps its exports and results (rebuilt, new stamp).

**aipbot.** `nav::plan::NavRun` (planAsync: the search on foot, then the one with every move, the handover within one slice as in JS) and
`skills::planner::PlanRun` (planAsync of the walk) run one slice per call on the view they are given; the callers build that view (the bot's
`snapshot_for` with its predictions) and the rules afresh for each slice. The rules read live state when asked, as the JS closures do (the temps
registry, `__keep`, the refusals, `bot.__avoidFloor` per slice: rust.js `nav_step`); what JS captures once per plan is captured once (digCostFor's
pack and memo, `env.spots()`, the foreign-floor test). Between two slices:

| Driver | How the slices meet the world | Where |
| :-- | :-- | :-- |
| a task with `Io::slices() == Slices::Live` | the walker awaits `Env::next_slice` (default: one `exec::Slice`), the walk awaits a `Slice`; `Task::run_turns` gives at most one slice per call, so the driver's next pass (its packets applied) comes between two slices, as Node's I/O phase between two `setImmediate`s | nav/go.rs, skills/motion.rs, skills/exec.rs |
| `Slices::Whole` (the default of every task) | every slice on one reading, then the turns (the behaviour all replays were checked with) | the same |
| nav L4 on a file with FORMAT 6 `turn` markers of nav commands | `ReplayEnv::sliced()`; `next_slice` returns at the walk's next marker, after the packets before it were fed | nav/l4.rs |
| skills L4 and nav L4 on a file with `turn` markers of action-layer commands (recorder of 2026-12-02 10:00 on, same FORMAT) | `Slices::Marked`: a walk plan's slice waits are resolved only by `Task::slice()`, which the actor gives at each marker of the command | skills/l4.rs, nav/l4.rs, tests/skills_l4.rs |
| older files, work L4, rl | `Whole` (no boundaries recorded) | |

The recorder (scripts/bot/corpus/record.js) writes a `timer` kind `turn` for every `setImmediate` armed in a nav command's code and, since
2026-12-02 10:00, for every one armed by src/skills/planner.js inside any recorded command (`c` the innermost command; a reader tells the two
apart by the layer of `c`). Older readers record timers without resuming, so the same FORMAT 6 stays readable everywhere (corpus.md section 2.4's
`turn` row covers nav only; the action-layer markers are this addition). `stack::router`'s and `experts::route`'s reach searches
(`planner::reachable`, inside a synchronous decision) stay on one reading; crew has no Rust caller yet.

Two replay rules found on the new recordings (both in the actors, not in the walker): a walker's `sleep` ends at its recorded timer line (a `Turn`),
not at the next tick (a dead bot has none: move_a MvW8 of corpus-1202-0921 planned after its respawn one tick late, on a later world); and the L4
actors observe the bot after every inbound packet (`Actor::inbound`), so a death and a respawn between two ticks reach the running command as
mineflayer's `death` event does (MvS8 / MvW8 of corpus-1202-0906 ended `died` in JS while the Rust command kept running).

Tests: aipcore units (`a_parked_search_is_send_and_its_next_slice_reads_the_world_it_is_given`, walk / crew equivalents: parked after every slice
equals one run), `tests/sliced.rs` (slice waits one per pass, turn waits in a burst, the parked types are `Send`); every L3 / L4 above unchanged
on the older corpus; `scripts/bot/nav_l4.sh SLICES=whole` is the negative control (every slice on the world of the plan's start).

### 5.1 Results (2026-12-02)

Recordings (test worlds 8 and 9, scripts/bot/corpus/run.sh, FORMAT 6 with the nav `turn` markers; from 0949 on also the walk planner's markers),
kept in `/mnt/data/forgeaip-play/corpus-pending/per-slice/` until this branch merges (README.txt there): corpus-1202-0906-move_a, -0921-move_a,
-0931-move_a, -0949-move_a, -0959-move_a (move_a DIST=500, seed -3948922381433624433, 2/4 to 3/4 trials passed each, as before), -0906-ironfarm and
-0949-ironfarm (iron-farm-34, 8 bots, LIMIT_MIN=20, 0/1 by design). nav L4 (`CORPUS=... scripts/bot/nav_l4.sh`), reports in /mnt/data/forgeaip-play/tmp:

| Runs | sliced (this change) | `SLICES=whole` (negative control) | report |
| :-- | --: | --: | :-- |
| ironfarm 0906 + move_a 0906, 0921, 0931, 0949, 0959 | **389 / 390** (go 381/382, sweep 8/8) | 384 / 390 | nav_l4-1202-pending-{sliced,whole}.txt |
| ironfarm 0949 (walk markers too) | **380 / 380** (go 365/365, sweep 15/15) | 378 / 380 (Bd9c: 2 walks) | nav_l4-1202-pending-if49{,-whole}.txt |

The negative control diverges in 6 walks (ironfarm 0906 Bd9b, move_a 0921 MvN8 and MvW8, 0931 MvW8, 0949 MvW8, 0959 MvW8): the race happens in
about one 500-block journey in four, as in the FORMAT 5 recordings. With the slices at their markers all are exact but one: 0931 MvW8, recorded
before the walk planner's markers existed: two of its `move_to` commands replan with 33 slices (20 000 nodes) on a world that changes between them
(skills L4 cmd 68, 70: the steering yaw differs at the first tick after the replan, `AIPBOT_L4_DEBUG_PLANS` shows the 33-slice plan from exactly that
cell). The runs recorded with those markers (0949, 0959) have no such divergence. On the main corpus (no markers) every count is as before this
change (765 / 838 walker commands; skills L4 31 225 / 31 226; work moves 748 / 858: the known causes, BOT-RUST-v1 section 8 and work-bot.md).

The three walks of section 8 (ironfarm 0413 Bd9c cmd 1605, move_a 0413 MvN7, MvW7) stay as they are in their FORMAT 5 files (no boundaries
recorded); the same kinds of walk in the new recordings are exact.

On all seven pending runs: skills L4 20 761 / 20 763 (the two 0931 MvW8 `move_to`s above), work moves L4 457 / 457 (pillar 287, descend 166,
bridge 4).

**Open.** The live host gives every task `Whole` until its Brain sets `task.io().set_slices(Slices::Live)` (host/service/brain.rs, the
service port's file): one line, then `run_turns` already gives one slice per pass. `stack::router` / `experts::route` reach searches as above.

## 6. Open

- The work layer's moves (pillar, bridge, descend) and its env (`botEnv`: spots, wrongDim, tempblocks' pack rule, `__keep`, the registry with `at`)
  are the work port's: `Env` has a default for each; the work port implements it.
- `experts/space.rs` needs SkillSpace (`Base`) from the RL port; `drive` (index.js) is the runner over `Spaced<B>` once it exists.
- walk3, route and drive are not in the corpus as walks (the settings run nav; move3 and route are the legacy chain): they are L3 / unit only.
- go.js's `watch` health listener and `fight` are unused in go.js and not ported; `NAV_TRACE` lines go to `Env::say` (silent by default).
- The 3 diverging walks above: one cause, the JS sliced-search race; replayed exactly on recordings with the slice boundaries (section 5).
- go's scenario tests of test_nav_plan_pure.js run through the generated L3 worlds, not one by one.

# BOT-RUST nav and experts: the walker, the planner glue, the night shelter and the learned experts in Rust, with the JS as the oracle

`TASK-20261201-087`, stage 3 (docs/proposed/BOT-RUST-v1.md section 5). `rust/aipbot/src/nav/` ports src/nav (plan.js glue, go.js, shelter.js; rust.js was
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
| A sliced search runs on one reading of the world (the JS re-reads between slices); its turns are awaited after it | plan.rs |
| `${failed.why || failed.reason}` prints an object reason as "[object Object]" | go.rs `why_text` |
| The night rule's difficulty is process-wide (`setDifficulty` from the service's poll) | shelter.rs |
| `digCostFor` reads the pack once per plan and every tool name lazily; `bot.inventory.items()` (not the open window) | go.rs |
| features.js writes NaN where an input array is short (Float64Array of undefined); an item index past the vocabulary writes nothing | features.rs |

## 5. Open

- The work layer's moves (pillar, bridge, descend) and its env (`botEnv`: spots, wrongDim, tempblocks' pack rule, `__keep`, the registry with `at`)
  are the work port's: `Env` has a default for each; the work port implements it.
- `experts/space.rs` needs SkillSpace (`Base`) from the RL port; `drive` (index.js) is the runner over `Spaced<B>` once it exists.
- walk3, route and drive are not in the corpus as walks (the settings run nav; move3 and route are the legacy chain): they are L3 / unit only.
- go.js's `watch` health listener and `fight` are unused in go.js and not ported; `NAV_TRACE` lines go to `Env::say` (silent by default).
- The 3 diverging walks above.
- go's scenario tests of test_nav_plan_pure.js run through the generated L3 worlds, not one by one.

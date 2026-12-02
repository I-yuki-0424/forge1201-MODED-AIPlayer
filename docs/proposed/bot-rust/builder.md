# BOT-RUST builder: the Litematica station builder (src/work/builder) in Rust, with the JS as the oracle

`TASK-20261201-087`, stage 3, part "station builder" (docs/implemented/BOT-RUST-v1.md section 5): `rust/aipbot/src/work/builder/` ports
src/work/builder (the builder of jobs/build.js, used by place_c, place_b and the console's Litematica page). This document says what is
ported, how it is checked, and what is left.

## 1. Files

| Rust (`work/builder/`) | Port of | What |
| :-- | :-- | :-- |
| `mod.rs` | | `Dir` / `DIRS` (the order of preference of a support), `Key` (a plan cell's key, `w` for the water of a waterlogged block), the world as a [`View`] by state id (`sid`, `kind_of`, `name_of`, `prop_of`; implemented by `skills::world::Wv`, the bot's view of the shared store), `VWorld` (costsim.js's and test_build_plan_pure.js's virtual worlds) |
| `cells.rs` | cells.js | `Cell`, `item_for`, `kind_of`, `support_key`, `unbuildable`, `materials_of`, `ignitions`, `house`, `state_matches`, `use_mismatch` |
| `order.rs` | order.js | `partition`, `sturdy`, `partial`, `recipes_for`, `free_dirs`, `chunk`, `plan` (every Map / Set of the JS an insertion-ordered map: the ties of the order follow it) |
| `plan.rs` | plan.js | `plan_build` (`Plan`: cells in placement order, units of indices), `needs_of`, `extras_of`, `diff_build` |
| `stations.rs` | stations.js | `reach_to`, `line_clear`, `sees`, `SView` (viewOf), `body_fits`, `has_exit`, `serves`, `bridge_to`, `choose_station` (+ `Diag`) |
| `posts.rs` | posts.js | `Posts`, `post_of`, `allows`, `order`, `working`, `resting`; the ledger's states and bots through the `Units` trait |
| `gate.rs` | run.js (pure part) | `right`, `placed_name`, `present_at`, `cell_ready`, `ready_local`, `refresh_late`, `plain_open`, `gate_of`; `Crew` (the job state the crew shares: plan.lateOk, lastProgress, first, posts, waits ...) |
| `supply.rs` | supply.js (pure part) | `Pack` (the 36 slots and stack sizes), `remaining`, `wishes`, `slots_of`, `surplus`, `batch` |
| `policy.rs` | policy.js | `features`, `score`, `from_env` |
| `costsim.rs` | costsim.js | `simulate` / `simulate_on` (with the trace of its station choices) |
| `l4.rs` | | `plan_of_spec`, `station_json`, `replay_station`: the builder's L4 on the corpus |
| `run.rs` | run.js | `run_unit` (unstrand, runUnit0, clearOfPlan, reopenDamaged, buildWithTemp, buildCell, placeOriented, nearFor, fixUse, pourCell) over [`BotEnv`]; results as the JS objects in JSON (a cell in a detail as {x, y, z, block, props}) |
| `trips.rs` | supply.js (trips) | `restock`, `give_back`, `temp_wish`, `batch_for` (the pack from the bot's 36 slots); `unpack` / `boxSpot` not ported (`UNPACK` off by default) |
| `job.rs` | jobs/build.js | `create_build_job` -> [`Shared`] (the plan and the job's state `Core`, the crew ledger with region `b0` whose hooks are `gateOf` / `posts.order`), `BuildWorker` (worker.rs's `Job`: runUnit, idle fetch, sweep and tidy, cleanup), `BotLedger` (hands the claiming bot to the hooks) |
| `l4_unit.rs` | | the unit-level L4 actor (FORMAT 8 `builder_unit`) |

Also: `work/bot/env.rs` has the four builder rules (`keep` = `bot.__keep`, `set_dig_structure` per walk, `no_collect`, `step_off`, `reach_set`);
`work/jobs/crew.rs`'s region hooks got `gate_in` / `pick_in` with a [`LedgerView`] (the states, attempts and bots the JS hooks read through `job.ledger`).
The host: `host/service/builder.rs` (jobs.js `_buildFrom`, one worker per bot as a `brain::Kind::Job`, workers.js `_workerEnded`, `_maybeFinish` with
the quick repair passes, `_watchResume`; protocol method `build_from`; `job_detail` adds `cells {count, right, unloaded}` from the host's world store);
remote.js `_buildFrom` writes the blueprint as structure NBT into the host's data dir (`hello.dataDir`) and keeps `jobs` fresh from the host's `job` events.
Not ported in the host (each answered as the JS service without it): entering another dimension through a gate, `_watchRepair`, `_endDump`, auto-kit,
the replace-tool scripts of `missing_tool`, rebuilding a build job after a host restart (build jobs are not in state.json).

No callbacks into JS; the JS closures of `chooseStation` (`ok`, `first`, `reach`) are Rust closures over the view. A station search reads the
world through `View::sid` and the per-state table (no Block object per read; the JS spent ~21 % of place_c's CPU in `chooseStation`'s
`kindAt` / `sid` reads).

## 2. Parity

### 2.1 L3 (generated cases, exact): `tests/builder_l3.rs`, fixtures `scripts/bot/builder_fixtures.js`

**9 476 of 9 476 checks equal** (each check a whole structure): 79 plans (the owner's iron golem trap in five option sets, 36 generated
blueprints with portals, soul fire, fluids and flows, waterlogged stairs and slabs, beds, doors, torches, redstone, levers, floating pieces and
lava pits, x2 option sets each: zones 1-4, area / layer / zlayer, windows, learned weights, ground tops, unknown blocks; and a house) compared
in full (order, supports, seeds, levels, areas, pre, dirs, units, deps, centres, materials, unbuildable, levels per area); 154 costsim walks
(both virtual worlds) with **4 613 station choices compared call by call**; 410 direct `chooseStation` calls on partly built worlds with other
bots, failed stations, a reach predicate, `first` and the diagnostics; 246 ledgers with 13 158 `gateOf` calls on a fake clock (posts, layer
and area windows, plainOpen, late cells) and `posts.order`; 166 supply cases (needsOf, remaining, batch, wishes, surplus, slotsOf); 79 diffs
and extras. Negative control (the native station's cost per level 5 -> 5.5): 307 checks differ.

`tests/builder_unit.rs` is the Rust form of test_build_plan_pure.js (the iron farm plan's counts, the simulated builder placing all 1 288
cells, the areas, the layer gate, the late cells).

### 2.2 L4 on the corpus (FORMAT 7 builder kinds, `tests/builder_l4.rs`)

The recorder (record.js `hookBuilder`) writes, in the file of the unit's bot: `bplan` (the blueprint and options of a build job, once per
job and connection, with its units and supports), `bunit` (a unit begins / ends, with its result) and `bstation` (one `chooseStation` call of
run.js: the cells asked for as plan seqs, from, avoid, skip, plan.lateOk, the reach predicate's answers in the order asked, the answer and the
diagnostics). They are info only for rec::follow. The L4 replans each `bplan` and makes each `bstation` choice again on the recorded bot's
world at that line (rec::follow drives the bot through the file).

**corpus-1202-1253-place_c** (corpus-pending/builder, test world 7, seed 8905895637385764084, BOTS=3 LIMIT_MIN=15, commit 7e5ff694;
0/1 as every run on this seed, 682 / 1 288 cells right at minute 14): **plan 3 / 3 exact** (one per bot file), **station 192 / 192 exact**
(answer and diagnostics; Fm7 81, Fm7a 42, Fm7b 69), every reach query of the replay found in the recording; 184 units recorded (`bunit`,
not replayed: section 4). Negative control (the native station's cost per level 5 -> 5.5): 184 / 192.

## 3. JS behaviours kept for parity (to change in both runtimes after the switch)

| Behaviour | Where |
| :-- | :-- |
| `partition` picks a cut with `!best`: a cut at coordinate 0 is falsy and is replaced by the next candidate | order.rs `partition` |
| `later` (who waits for a key) is pushed on every `need` call, also when the key was already in the cell's set: `unlocksOf` counts duplicates (the order expert's feature) | order.rs `plan` |
| `job.first[z] || a`: a stored 0 counts as unset | gate.rs `gate_of` |
| `gateOf` reads `Date.now()` several times per call (posts, refreshLate, the windows); here one `now` per call | gate.rs |
| `c.dirs || DIRS`: an empty `dirs` (a block with no recipe) is kept as empty, it does not fall back to every direction | stations.rs `serves` |

### 2.3 Unit-level L4 (FORMAT 8 `builder_unit`, `tests/builder_unit_l4.rs`, `work::builder::l4_unit`)

Each recorded unit runs as the Rust `run_unit` on the fork of the recorded bot at its `cmd` line, from the job's recorded state (corpus.md
section 2.7: the crew's fields, the supply memory, the ledger's unit states, the sites), its walks applied as recorded, `env.others()` answered by
the recorded calls in order; compared: its children (name, arguments), its packets until the first divergence, its result (ok, reason, partial,
holdMs, the counters and words of the detail, a cell as x, y, z, block).

**corpus-1202-1802-place_c** (corpus-pending/builder2, test world 7, same seed and arguments, commit 43520976): **74 / 85 units exact**, result
equal 79 / 85 (Fm7 31/35, Fm7a 19/21, Fm7b 24/29). The 11 left, by class: (a) the first units of a bot (5): the walk to a chest diverges in the
body's first packets (Rust sends a look where JS did not), then a different supply chest is chosen (z -90 vs -87), so the later trips differ;
(b) the run's end (4): the harness cancels the units, Rust sends one more `entity_action` (sneak release) or one more child after the cancel;
(c) one unit's serves order (Fm7b cmd 977: a cell of the station placed in another order). Not yet traced to their causes.

## 4. Not ported in the station builder

- supply.js `unpack` / `boxSpot` (shulker boxes lifted out of chests by the bots: `UNPACK` off by default, the console unpacks into barrels).
- The host parts listed in section 1 (dimension gate, automatic repair rounds, end dump, auto-kit, replace-tool scripts, restart rebuild).

## 5. The A/Bs (BOT_RUNTIME=rust vs js), place_c and place_b

`scripts/bot/builder_sim.sh js|rust LABEL [TEST=place_b]` (the simulator from this checkout), `scripts/bot/builder_real.sh SLOT LABEL` (Rust on a new
test world), the JS side on real worlds from the corpus recordings. Cells right per game minute (the harness's progress line: the JS reads the bot's
own world, the Rust host its world store through `job_detail`), WRONG = cells the server's judge counts wrong after the run (`air` = a block where
the blueprint has air: temporary blocks left).

**place_c, real (Fabric 1.21.1 test worlds, speed 1, seed 8905895637385764084, BOTS=3 LIMIT_MIN=15; 0/1 in every run, as always on this seed):**

| Run | 2 | 4 | 6 | 8 | 10 | 12 | 14 min | WRONG (air) |
| :-- | --: | --: | --: | --: | --: | --: | --: | :-- |
| JS corpus-1202-1253 (w7) | 93 | 212 | 323 | 434 | 549 | 623 | 682 | 562 (11) |
| JS corpus-1202-1802 (w7) | 44 | 169 | 310 | 488 | 582 | 604 | 603 | 891 (239) |
| Rust real-r2 (w9, commit 448de203) | 94 | 242 | 370 | 503 | 579 | 652 | 721 | 684 (129) |

The Rust run is at or above the better JS run at every mark after minute 2 (+3 % to +14 %), slightly outside the two JS runs' spread; WRONG and
leftovers lie between the two JS runs. Two JS runs are a narrow spread: a third JS run (and a second Rust run) decide whether the Rust host is
faster (plausible: the JS spent ~21 % of place_c's CPU in `chooseStation`'s reads) or the same. A first Rust attempt on w8 ended before the build
(`T.posOf` null right after the server-has-bots check: a reconnect of a new world's first login; not a builder fault).

**place_c, simulator** (the same seed's cached world; JS on front.js at SIM_SPEED 1 and 20, Rust on `aipbot sim serve`, pace follow):

| Run | progress (game minute: cells right) | WRONG (air) |
| :-- | :-- | :-- |
| JS js1a (x1) | 2:69 4:79 6:94 8:114 10:117 12:121 14:121 | 1163 (9) |
| JS js1b (x1) | 2:69 4:79 6:94 8:114 10:117 12:118 14:118 | 1162 (6) |
| JS j1 (x20) | 2:69 4:79 6:90 8:104 10:115 12:118 14:117 | 1159 (3) |
| Rust r2 | 3:69 5:79 7:98 9:115 11:120 13:121 15:121 | 1158 (3) |
| Rust r3 | 3:69 5:79 7:93 9:110 11:121 13:121 15:124 | 1157 (6) |

Within the JS runs' spread. Both runtimes build far less on the simulator than on the real world (about 120 against 600-700 cells at minute 14):
a simulator limit for this test, not a runtime's (to be traced in the simulator's parity work). Before the host had workers.js `_watchResume`,
the Rust workers ended `stalled` at minute 12 and stayed idle (the JS supervisor restarts such workers after 6 s, 12 s ... 2 min).

**place_b** (the cottage through `_buildFrom`, seed -1779212649668294440, LIMIT_MIN=30, 1 bot): simulator at x3 JS 2/2 PASS (finished at game
minute 2, 0 wrong cells), Rust 1/1 PASS (minute 2, 0 wrong); real world (w9, speed 3) Rust 1/1 PASS (minute 1, 0 wrong; the replay was kept as
better than corpus-1202-0424-place_b's JS run, which also passed).

## 6. Corpus runs with the builder kinds

/mnt/data/forgeaip-play/corpus-pending/builder (FORMAT 7): corpus-1202-1253-place_c; /mnt/data/forgeaip-play/corpus-pending/builder2 (FORMAT 8):
corpus-1202-1802-place_c. Tests: `CORPUS=/mnt/data/forgeaip-play/corpus-pending/builder scripts/bot/test.sh --test builder_l4 -- --nocapture`,
`CORPUS=/mnt/data/forgeaip-play/corpus-pending/builder2 scripts/bot/test.sh --test builder_unit_l4 -- --nocapture`.

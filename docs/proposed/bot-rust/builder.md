# BOT-RUST builder: the Litematica station builder (src/work/builder) in Rust, with the JS as the oracle

`TASK-20261201-087`, stage 3, part "station builder" (docs/proposed/BOT-RUST-v1.md section 5): `rust/aipbot/src/work/builder/` ports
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

## 4. Not ported, and why

- **run.js's unit runner (`runUnit`: supply trip, station walk, blind placement with recipes, read back, polish, unstrand, clear of the
  plan) and supply.js's trips (`restock`, `giveBack`, `unpack`)**, and the job (jobs/build.js `createBuildJob`: ledger regions with the gate
  and the pick, idle fetch, sweep / audit / tidy). They plug into the worker loop (`work::bot::worker::Job`, merged) but need, first:
  1. the crew ledger (jobs/crew.js `Ledger` with per-region `gate(u, bot, pos)` / `pick(cands, {pos, bot})` and `requeueUnit`): being ported by
     the build-crews part (work/jobs/crew.rs, not on main); the builder's gate and pick are `gate::gate_of` and `posts::order` over `Units`;
  2. the work env's builder rules (`bot.__keep` = the plan's cells, `bot.__noCollect`, `digStructure` per walk, `env.stepOff`, `env.reachOf`):
     `BotEnv` (work/bot/env.rs, the work-bot part's file) implements `nav::env::Env::keep` / `no_collect` with the defaults (no rule), and has no
     `stepOff`. Without them a Rust builder's walks would dig its own structure and collect its scaffold drops, which the JS never does.
  Porting the runner before both exist would give code no test could run; the order is: crew ledger, the env's four rules, then run.rs with an
  L4 actor over `bunit` (the unit's children compared with the recorded ones, as work_bot_l4's WorkActor does for scripts).
- **place_c under BOT_RUNTIME=rust on the simulator**: needs the job above in the host, then the Syncmatica server side in sim_front (the
  placement list and file transfer; front/syncmatica.js, ~100 lines) and a loopback TCP game port in `aipbot sim serve` for place_c's own
  sharing client (`createBot` to MC_HOST). Neither is useful before the job runs in the host; neither is done.
- The A/B of place_c / place_b (BOT_RUNTIME=rust vs js): blocked on the same job.

## 5. Corpus runs with the builder kinds

/mnt/data/forgeaip-play/corpus-pending/builder (README.txt there): corpus-1202-1253-place_c. Test with
`CORPUS=/mnt/data/forgeaip-play/corpus-pending/builder scripts/bot/test.sh --test builder_l4 -- --nocapture`.

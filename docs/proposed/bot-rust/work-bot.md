# BOT-RUST work bot: the work layer's moves, scripts, upkeep and pure rules in Rust, with the JS as the oracle

`TASK-20261201-087`, stage 3, part "work behaviour" (docs/proposed/BOT-RUST-v1.md section 5): `rust/aipbot/src/work/bot/` ports src/work/bot on top of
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

## 6. Open

- **Not ported yet**: env.js `botEnv` as a `nav::Env` for a live bot (recover ladder, lift / rejoin / goBack, the queue lines, the expert wrappers,
  `travel` / `_travelChain`, stepOff / stepAside, surface, nightGuard, command / obtain / resumable), reach.js `approach`, the janitor's runner
  (`maintain`: groups per site, deposit_many visits, the full-box rounds, discard), queue.js `Gates`, worker.js, reflex.js, guard.js `attach`, water.js,
  voidnav.js, travel.js, exit.js, bedrock.js, bed.js, portal.js, enddump.js, discard.js, drops.js, trade.js, the behaviour of temps.js / sites.js.
  `script::ScriptEnv` and `janitor::plan` are the seams they plug into.
- **Service wiring**: the host's `run_script` / `envFactory` paths still answer `not_ported` (they need the env above). For the tags A/B the JS side
  needs a change outside this part: tags.js calls `scriptLib.runScript(.., svc.envFactory(bot))` in the harness process; under `BOT_RUNTIME=rust`
  either remote.js's `envFactory` returns an env whose scripts run in the host (a `run_script` method), or tags.js calls `svc.runScript`.
- **The three walks**: section 4 (aipcore change + re-recording of move_a and ironfarm with FORMAT 6's turn markers).
- **L4 of scripts**: the FORMAT 6 tags run holds both scripts and the upkeep as `work` commands; their L4 needs the env above.

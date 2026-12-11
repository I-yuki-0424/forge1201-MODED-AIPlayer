# REMAINING-WORK-20261206: everything still to do, ordered by what blocks what

This page lists all remaining work of the repository as of 2026-12-06 (main `c5c007d6`), one item each with its overview, scope and time,
priority, the failures the gap causes today, and its dependencies; priorities follow from the dependency chains, not from the size of an item.

Sources: every unit page's own "left / open" list (105 documents, about 530 items, extracted on 2026-12-06 and merged here), the reports
of the 2026-12-06 units, the TASK-092 wrap-up of the builder session, and the test results quoted in each item. Time figures are estimates
from how long comparable units took on 2026-12-05/06 (one unit = one agent in a worktree, 1 to 4 hours of work plus about 30 minutes of
validation on the owner's PC); they are not measured for the item itself.

## 1. How to read it

- **Dependency** is meant strictly: "X depends on Y" = X cannot be finished, or its result cannot be trusted, until Y is done. "Blocks" is
  the same relation read the other way.
- **Priority** is derived from that:
  - **P0** = blocks several other items or protects data, and is small: do first.
  - **P1** = on the chain to the owner's stated goal (a construction that finishes on the Rust server and then on a real server).
  - **P2** = completes the server or the tooling; nothing on the goal chain waits for it.
  - **P3** = improvement with no failure today.
- **Real-server limit** (owner 2026-12-08, binding, `CLAUDE.md`): at most one real-server run per large task; iteration happens on the Rust server (TASK-20261208-094).
- **Evidence rule** (binding, `CLAUDE.md`): rates count only on the T26 test worlds; the Rust server and the simulated CI are the fast
  check, never the evidence. Several items below exist only because that measurement has not been made.

## 2. The chains

```text
Goal G: CI-build.litematic finishes on the Rust server, then on a real Fabric 1.21.1 server (TASK-090), then larger builds (TASK-083)

G  <- A4 real-server confirmation   <- A1 per-area tours in the claim loop <- A0 merge the builder branches with main
                                    <- B1 T26 suite on main (is the bot sound on a real server at all?)
                                    <- A2 temporary blocks and repairs       <- A1
A5 main storage (196 716 blocks)    <- A1, A2, A3 (builds started and resumed from the Rust console), pace x3

B2 fix what the T26 suite shows     <- B1
B4 same verdict simulated vs real   <- B1, D1 (every CI test repeatable)
F2 learned experts that hold on real terrain <- F1 training environment on the exact Rust server <- (server exactness: done) , B1 (baseline)

Independent and small, do at once:  P0-1 full Rust suite, P0-2 .gitignore trap, P0-3 save-folder bug, P0-4 worktree node_modules
Server completeness (C1..C9) and efficiency leftovers (E1..E3) hang on nothing and block nothing on the goal chain.
```

## 3. Summary

| Id | Item | Priority | Size | Depends on | Blocks |
| :-- | :-- | :-- | :-- | :-- | :-- |
| P0-1 | Full Rust suite on final main | P0 | 1 h machine | none | trust in every later merge |
| P0-2 | `.gitignore` hides `rust/aipbot/src/build/` | P0 | 10 min | none | A1 (new builder files silently untracked) |
| P0-3 | Save with a save folder other than the world folder can restore an old chunk | P0 | 0.5 day | none | any use of saving outside tests |
| P0-4 | `ci.sh` in a worktree without `node_modules` | P0 | 0.5 h | none | every unit that runs the simulated CI |
| A0 | Merge the builder branches (t090, t092) with main | P1 | 0.5-1 day | P0-2 | A1 |
| A1 | Per-area tours with access columns in the claim loop | P1 | 3-5 days | A0 | A2, A4, A5, CI tests build_ci and place_c |
| A2 | Temporary blocks left, wrong cells not repaired, no clean finish | P1 | 2-4 days | A1 | A4, A5 |
| A3 | Builds from the Rust console (start, resume after restart, structure library) | P1 | 2-3 days | none | A5, the owner's own use |
| A4 | CI-build on a real Fabric 1.21.1 test world | P1 | 1-2 days | A1, A2, B1 | goal G |
| A5 | Main storage build (TASK-083) | P2 | weeks | A1, A2, A3 | none |
| B1 | T26 suite for the Rust bots on main | P1 | 1 day machine + 0.5 day reading | none | A4, B2, B4, F2 |
| B2 | Bring the T26 rates to the required values | P1 | 3-10 days (unknown until B1) | B1 | A4 on natural terrain |
| B3 | A real Fabric client on the Rust server; command parity rest | P2 | 2-4 days | none | people using the Rust server directly |
| B4 | Same verdict simulated vs real on every CI test | P2 | 2 days | B1, D1 | replacing the live CI by the simulated one |
| C1 | The two differing scenarios (first-packet exhaustion) | P2 | 0.5 day | none | catalogue at 361/361 |
| C2 | Catalogue cannot express item components or a held use | P2 | 1 day harness + 2-4 days fixes | none | finding differences in bows, tridents, fishing, enchanted tools |
| C3 | Player physics not modelled (currents, bubble columns, honey, powder snow freezing, elytra, flight) | P2 | 2-3 days | none | B3 |
| C4 | Players using blocks and menus by hand | P2 | 3-5 days | none | B3 |
| C5 | Triage of the older unit pages' 190 open items | P2 | 3-6 days | C2 for some | an honest "complete" claim |
| C6 | Chunk system leftovers (ticket levels, unsaved entity kinds, maps, flat features, POI timing) | P2 | 3-5 days | P0-3 | long-running worlds |
| C7 | JVM-exact math and unseeded randoms no scenario reaches | P2 | 1-2 days | none | rare last-bit divergences |
| C8 | Systems not ported: raids from bad omen, fishing, the rest of the dispenser list | P2 | 3-5 days | C2 | none |
| C9 | Normal mode (wrapped jar): bot debugging tools | P3 | 1 day | none | none |
| D1 | Last wall-clock dependencies of the simulated CI | P2 | 1 day | none | B4 |
| D2 | The gates run by hand | P2 | 1-2 days | P0-1 | none |
| E1 | Unbounded growth in the bot host; inflate without a limit | P2 | 1 day | none | week-long runs |
| E2 | Python ML changes unmeasured on the GPU; a broken CLI path | P2 | 0.5 day on the PC | none | F1 |
| E3 | Remaining speed candidates | P3 | 2-4 days | none | none |
| F1 | Training and evaluation environment on the exact Rust server | P1 for the research goal | 1-2 weeks | E2 | F2 |
| F2 | Learned experts that hold on real terrain; the LLM / policy split | P2 | weeks | F1, B1 | the owner's research direction |
| G1 | Stale "open" sections across unit pages | P3 | 1 day | none | none |
| G2 | Owner decisions waiting | P1 where named | minutes each | none | A3, B1, F2 |

## 4. P0: small, blocking or protecting data

### P0-1 Full Rust suite on the final main

**Done 2026-12-07:** `scripts/pc/rust.sh test` on `5db3d4e5` (on the VPS, 1 h 10 min at RUST_JOBS=5): fmt, clippy -D warnings, every `rust/aipbot` test including the corpus parity levels (body, bot, reflexes, crew claims on the corpus), `tools/sim` 937 passed / 12 ignored (benches), wg-all 986/986; exit 0. The one later code change (unit P03, `tools/sim` only) passed `scripts/pc/validate.sh p03save 5` on `ae79d04d`: `VERDICT: OK` (whole tools/sim suite, oracles 100 %, host_sim, DT 359/361 as before).

- **Overview:** `scripts/pc/rust.sh test` (fmt, clippy, every `rust/aipbot` test including the corpus parity levels, then every
  `tools/sim` test) has not been run on `c5c007d6`. The last full run was on `ad10c78d` in the morning of 2026-12-06 (green, 1 h 04).
  Every later merge was validated by `scripts/pc/validate.sh` plus targeted bot tests, which skip the long corpus parity tests.
- **Scope and time:** one run, about an hour on the PC; fixes if a corpus level moved.
- **Priority:** P0. It is the only check that covers the bot's replay parity against recorded real-server sessions.
- **Failure today:** none known; the risk is a silent drift in `rust/aipbot` after E1, E5, B1, SIMDET and DT13 touched it.
- **Dependencies:** none. Blocks: confidence in everything merged after it.

### P0-2 `.gitignore` hides `rust/aipbot/src/build/`

**Done before this list (checked 2026-12-07):** `.gitignore` has carried `!rust/aipbot/src/build/` since `0bd37629` (TASK-087, 2026-12-01); `git check-ignore` passes a new file there on main and on every builder worktree (t090-ci-build, t090-b2, t090-climb, t091, t092), and no source file anywhere in the tree is ignored (only Gradle `build/` outputs).

- **Overview:** the root rule `build/` matches the builder's source directory; files there were added with `git add -f`
  (`bot-rust/skills.md`, `work-data.md`).
- **Scope and time:** one line (`!rust/aipbot/src/build/`), ten minutes, plus `git status` to see whether anything is untracked now.
- **Priority:** P0 because item A1 adds files exactly there.
- **Failure today:** a new builder file is not committed and the build works only in the author's checkout.
- **Dependencies:** none. Blocks A0 and A1.

### P0-3 Saving into a folder other than the world folder can bring back an old chunk

**Done 2026-12-07 by unit P03** (docs/proposed/fabric-engine/unit-P03.md, branch p03-save-dir): the save folder is the world folder's copy-on-write overlay.

- **Overview:** found by unit W11: with a save folder distinct from the world folder, a later save copies the world's untouched region
  files again (`save.rs` `store_kind` reads the source), which can revert a chunk saved by an earlier unload. Tests save into the world
  folder itself, so none shows it.
- **Scope and time:** a test that reproduces it, then the fix in `tools/sim/src/serve/save.rs`; half a day.
- **Priority:** P0: silent loss of saved changes.
- **Failure today:** only with `SIM_SAVE` pointing elsewhere than the world; the CI worlds do not save.
- **Dependencies:** none. Blocks C6 and any real use of saving.

### P0-4 The simulated CI in a worktree

**Done 2026-12-07 (`ad116fed`):** `scripts/sim/ci.sh` and `scripts/bot/builder_sim.sh` use `NODE_MODULES` if given, else this checkout's `node_modules` when it holds `mineflayer`, else the main checkout's (`git worktree list`), and stop with exit 2 when none is usable. Checked from a fresh worktree with an empty `node_modules`: `TESTS=tags` passed 2/2, no `Cannot find module`.

- **Overview:** `scripts/sim/ci.sh` mounts `$HERE/node_modules`; a worktree has none (or an empty directory), and every test then fails
  with `Cannot find module`. Two units lost time to it and worked around it with a symlink.
- **Scope and time:** make `ci.sh` fall back to the main checkout's `node_modules` (it already accepts `NODE_MODULES=`); half an hour.
- **Priority:** P0: every bot-side unit runs this script from a worktree.
- **Failure today:** false "all tests fail" in agent worktrees.
- **Dependencies:** none.

## 5. A: the builder (the owner's goal)

State: `build_ci` and `place_c` are the two failing tests of the simulated CI (8 of 10). CI-build.litematic (1 908 cells, 8 bots) ends
with about 960 wrong cells at game minute 14 with the builder alone, 910 at best with access columns; no build of that size has finished.
The work lives on branches `t090-ci-build` and `t092-plan-order` (not on main).

### A0 Merge the builder branches with main

- **Overview:** `t092-plan-order` contains the unmerged TASK-090 builder and was last merged with main at `369de481`. Main has since
  gained the server-side player physics (drowning, exhaustion, two random draws per player per tick), chunk loading beyond the window,
  the bot's eating and flee changes, and the repeatable CI. The branch must not reach main until a run beats the builder alone.
- **Scope and time:** merge main into the branch, rerun its tests and one `build_ci` per arm (fingerprints change); 0.5 to 1 day.
- **Priority:** P1, first step of the goal chain.
- **Failure today:** results measured on the branch are on an older server and an older bot.
- **Dependencies:** P0-2. Blocks A1.
- **Done 2026-12-07** (main `b4768141`): main merged into `t092-plan-order` (no textual conflict; one semantic: the dry build's `Tile`
  gained `extra`, `6d19de3b`), the JS-oracle test `crew_claims_on_the_corpus` retired (the TASK-090 builder changes claims on purpose), every
  other aipbot test green, simulated CI 8/10 with nothing worse (`1207-0426-b4768141-a0-full`): `build_ci` 912 wrong (builder alone, main had
  1 078), `place_c` 1 156 (unchanged). Fast-forwarded to main; `BUILD_ORDER` stays off by default.

### A1 Per-area tours with access columns in the claim loop

- **Overview:** the measured bottleneck is travel, not order: walking is 62 % of bot time, climbing and descending about half of all
  bot time, waiting negligible. Access columns (scaffolding raised once per area) exist, but the claim loop never chooses a stance on
  them (0 of 82 climbs) because the final choice is "the largest batch". The remedy agreed between the sessions: replace the per-claim
  stance search by per-area tours (stations from the plan's stances, the area's columns and a walkway at the working band, a batch per
  station, tours sized by inventory, one supply trip per tour, areas balanced by estimated work).
- **Scope and time:** `rust/aipbot/src/build/job/claim.rs` and neighbours, the planner's exports (`sequence/`), the ledger counters
  that already exist (`climbAccess`, `stationAccess`, `colRej:*`); 3 to 5 days including A/B runs (one run per arm is valid now).
- **Priority:** P1, the largest single step towards the goal.
- **Failures today:** `build_ci` and `place_c` fail; 835 to 929 of the wrong cells are high machinery never placed in time.
- **Dependencies:** A0. Blocks A2, A4, A5.
- **Done 2026-12-07, first version** (main `727fbf4b`; design, every commit's number and the time split: `docs/proposed/BUILD-ORDER-v1.md`
  section 8): per-area tours in the claim loop (areas from height bands x the plan, a bot kept in its area, help outside only near its
  height, a tour carries for its area's lowest 128 cells). `build_ci` 912 -> 739 wrong cells; simulated CI 8/10, nothing worse
  (`1207-1057-727fbf4b-a1-int`; `build_t` passes but takes 187 s instead of 127 s); aipbot suite green. Not finished: climbing is still a
  third of bot time (a trip from height digs the pillar down and rebuilds it), tours hoard whole stacks so other areas wait for items
  (1 037 of 1 076 idle bot-seconds), and the access columns are still not used as the way down.

### A2 Temporary blocks left, broken cells not repaired, no clean finish

- **Overview:** faults 2, 4 and 5 of `CONSTRUCT-FAULTS-v1.md` and the handover of `BUILD-v2.md`: temporary blocks without an age limit
  stay (31 to 88 pumpkins per run), a wrong cell is noticed only by a rare survey, parked "no stance" cells, pistons extended before
  their neighbours, gravity blocks placed before their support, rails that reshape (TASK-090's temporary rails), containers' contents
  mostly unset. Earlier long builds ended at 99.9 % with 13 to 21 wrong cells, nearly all temporaries. `move_b` also still leaves one
  pumpkin (unit B1).
- **Scope and time:** ownership and removal of temporaries per area (comes with A1), a repair pass driven by block updates, the judge's
  derived properties (done on the branch); 2 to 4 days after A1.
- **Priority:** P1: without it a build never reaches "0 wrong".
- **Failures today:** no clean finish of any larger build; the owner's visual check found unlit portals and a farm that did not cycle.
- **Dependencies:** A1 (tours own the temporaries). Blocks A4, A5.
- **Done 2026-12-07, first version** (main `efc89f5f`; `docs/proposed/BUILD-ORDER-v1.md` section 9): `build_ci` 739 -> 727 wrong cells and
  12 -> 0 temporary blocks left. The leftovers all came from the end (every bot leaves the crew at the pause; released but undug blocks
  were orphaned): an end sweep (the bot's own column first, then the nearest own, released or orphaned temporary, one bot per block),
  stray pumpkins adopted into the ledger, and a blueprint cell that loses its block to air or a fluid re-queued at once (fired 0 times in
  build_ci). Simulated CI 8/10, nothing worse (`1207-1456-efc89f5f-a2-int`); aipbot suite green. Left: wrong states (rails, pistons,
  observers) still wait for a survey; parked "no stance" cells are not retried from the area's stations; high temporaries wait for the
  end sweep; the clean finish relies on the 2-minute wrap-up. `build_ci` still does not finish in 15 game minutes (727 wrong).

### A3 Builds from the Rust console

- **Overview:** on the Rust host these answer 501: starting a Litematica build (`createBuildFromPlacement`), the structure library,
  Litematica downloads, routines and stored scripts, some operator commands (`trades`, `trade`, `bridge`, `come`, `expert_*`,
  `teleport`); build and pit jobs are not rebuilt after a host restart (construct jobs are); `wrong_dimension` drive ends are not resumed.
- **Scope and time:** `rust/aipbot/src/host/service` and the job stores; 2 to 3 days.
- **Priority:** P1 for the owner's own use, P2 for the CI (tests start builds through the harness).
- **Failures today:** the survival console runs Rust bots but cannot start or resume a blueprint build; the creative console stays on
  the frozen JavaScript bots for that reason.
- **Dependencies:** none. Blocks A5 and retiring the JavaScript bots.
- **Done 2026-12-07** (main `864277b0`, deployed 08:11 JST; units a3a-a3d, pages `docs/proposed/bot-rust/unit-a3a.md` .. `unit-a3d.md`): the Rust
  host serves Syncmatica placements, preview and `createBuildFromPlacement` (construct builder; `builder: 'legacy'` stays 501), the material
  reads and supply over RCON, the structure library (in the console process) and `createBuild`, `deleteJob` / `repairJob` for build jobs,
  build and pit jobs rebuilt after a host restart with their progress, resume after `wrong_dimension`, assign / unassign / resumeBot,
  stored scripts and routines, and the operator commands say, teleport, come, expert_walk, expert_escape, bridge. Still 501: `trades`,
  `trade`, `break_bedrock`, the map / inventory / players pages, `leavePit`, `kitBot`, `deleteJob` / `repairJob` for pit and construct
  jobs (lists in each unit page). Simulated CI identical to A0 (`1207-0801-864277b0-a3-int`), JS suite 123/123, aipbot suite green after
  retiring four JS-oracle tests that the A0 builder changes on purpose (`build_job_matches_js`, `survey_and_place_equal_the_js`,
  `litematic_files_placements_and_targets_equal_js`, `states_recipes_orient_predict_equal_js`) and rebuilding `aipcore.wasm` (stale since
  A0). The creative console runs the Rust bots since `27af137c` (owner decision of section 11). Not yet exercised by a person on a live
  world: start a Litematica build from the creative console once.

### A4 CI-build on a real Fabric 1.21.1 test world

- **Overview:** the second half of TASK-090: the same build on a T26 test world, same result as on the Rust server.
- **Scope and time:** `scripts/t26/run.sh N build_t.js` with the CI-build settings, 1 to 2 days including a comparison of the ledgers.
- **Priority:** P1: it is the goal as the owner stated it.
- **Failure today:** not attempted on current code.
- **Dependencies:** A1, A2 (something that finishes), B1 (the bot's basic rates on a real world are unknown for today's code).
- **Runs 2026-12-07/08:** `TESTS=build_ci RANDOM_TEST=none scripts/ci/regress.sh` (live CI, test world 9, seed 88088, x1.0) executes end to end:
  `1207-1752-71a97106-a4-first` 781 wrong (Rust server 727), 2 672 placed (3 123), 1 temporary left (0), the machine loaded by builds;
  `1208-0647-c61ea975-a4-after-b2` 774 wrong, 3 398 placed, 16 temporaries left. Same verdict as the Rust server (timeout, about 6 % more
  wrong cells). A4's goal (the same finished build on both) waits for a build that finishes on the Rust server (A1/A2 follow-ups); the 16
  real-world temporaries are a difference to explain then.

### A5 Main storage (TASK-20261126-083)

- **Overview:** the owner's 196 716-block water-base storage with about 20 bots in about 6 hours (`MAIN-STORAGE-v1.md`); first step one
  region (east block, 67x29x29).
- **Scope and time:** weeks; needs a pace of 27 blocks per bot per minute against about 8 measured.
- **Priority:** P2 until A1 to A3 hold.
- **Dependencies:** A1, A2, A3.

## 6. B: measurement on real worlds

### B1 T26 suite for the Rust bots on main

- **Overview:** the binding standard (`TEST-WORLDS-T26.md`): three new random-seed worlds per test, server-graded. The last recorded
  results are of 2026-11-26 with the JavaScript bots (move_a 50 to 67 % against a required 100 %). Nothing has been measured there for
  the Rust host after 2026-12-03, nor for any change of 2026-12-06 (eating below 18 food, the breath reflex, fleeing creepers, not
  chasing over a drop).
- **Scope and time:** `scripts/t26/suite.sh <test> 3` for move_a, move_b, mine_a, mine_b, place_a, place_b; about a day of machine time
  (register it on the schedule), half a day to read the failures.
- **Priority:** P1: every statement about bot behaviour made on 2026-12-06 rests on the Rust server alone.
- **Failures today:** unknown, which is the point. The swim deaths were proven real-server behaviour by replaying the bot's packets, so
  the earlier real-world deaths in move_a may have had the same cause.
- **Dependencies:** none (the test worlds exist). Blocks A4, B2, B4, F2.
- **Done 2026-12-07** (main `2c9b14fb`, Rust host, worlds 1-6, `REPLAY=0`, runs `*-b1-1207-0358` in `/mnt/data/forgeaip-play/t26/out/`):

  | Test | Result | Required | Failures |
  | :-- | :-- | :-- | :-- |
  | place_a | 12/12 (100 %) | 100 % | none |
  | place_b | 3/3 (100 %) | 100 % | none |
  | mine_a | 10/12 (83 %) | 90 % | one `unreachable` at the 2 304 s timeout; one `raw_gold` step cancelled at 784 s |
  | mine_b | 0/3 | 100 % | w5 finished but 2 dirty layers (y 31, 33); w4 5 stuck cells and 1 pumpkin left; w6 timeout at 4 805 s |
  | move_a | 1/12 (8 %) | 100 % | 11 x `unreachable` ("no move gets the bot any closer", 9 000 nodes) after 20 to 85 s, 1 600-1 900 blocks short |
  | move_b | 2/3 (67 %) | 80 % | w5: the bot reported ok at y 74 with no sky above it |

  Reading: every `move_a` failure stops exactly on a chunk border of the travel axis (x 304, 192, 144, -176; z 400, 208, 144, -48) at
  y 61-64: most likely the Rust host's nav treats chunks the real server has not sent yet as closed and gives up instead of waiting
  (one plausible account, not tested); the simulated CI's `move_a` passes 4/4, so it does not model the real server's chunk sending
  pace. That is the first item of B2. First try (`*-b1-1207-0239`, logs in `/mnt/data/forgeaip-play/b1/try1/`) lost most worlds:
  ServerReplay's `/replay start players` stalled the server up to 76 s (`Running 76239ms or 1524 ticks behind`), RCON timed out and the
  bots were dropped; replays are therefore off for measurements until that stall is fixed (D-type item). The machine was also running
  four Rust builds of other units; the servers stayed at 6-40 % CPU.

### B2 Bring the rates to the required values

- **Overview:** acceptance since 2026-12-11 (owner): every T26 test runs end to end and reaches >= 80 % on an equal-seed Rust-server sweep, then the
  one real run agrees; what fails beyond that is a known issue (the earlier targets, move_a 100 %, move_b 80 %, mine_a 90 %, mine_b 100 %, place_a 100 %, place_b 100 %, are dropped). Known open causes:
  mine_b leaves a dirty bottom layer in a box with water (Rust 5 of 7 runs fail on one seed), deep caves in move_b, the fight reflex
  still chases archers on level ground (the bot survives by healing, not by cover), one seed where the bot cannot walk to the pit box.
- **Scope and time:** unknown until B1; from the history 3 to 10 days.
- **Priority:** P1.
- **Dependencies:** B1.
- **First pass 2026-12-07/08** (main `c61ea975`, deployed; unit pages `docs/proposed/bot-rust/unit-b2nav.md`, `unit-b2fight.md`, `unit-b2pit.md`,
  `unit-b2pittwo.md`): the walker waits up to 30 s for chunks at its loaded edge instead of "unreachable" (B1's move_a 1/12 was load: the same code
  made 10/12 on a quiet machine), the chunk-batch answer as vanilla's; shooters (skeleton, stray, bogged, pillager, trident drowned) are not chased
  across open ground; pit seals use dug blocks before temporaries, fluids with no solid neighbour are bridged, a parked unit goes back once, a
  leftover pass and an end scan of the box; move_b looks for its cave around four more points. T26 (REPLAY=0) after the merge set:
  mine_a 11/12 and 92 % (round 1), mine_b 2/3 (was 0/3), move_b 2/3; move_a on two identical seeds: main 5/8, this set 4/8 (noise: every
  failure in both arms is a death to zombies, skeletons or creepers on a night journey, then the respawn ends the journey); mine_a on two
  identical seeds: main 6/8, this set 6/8.
  **Not merged:** unit b2water (bridges over open water, no pillar in water; branch `b2water`): on the same seeds it made move_a 1/4 and mine_a
  0/4 (slow crossings of hundreds of blocks, 126 bridge pumpkins left by mine_b's walk, every mine_a bot on one world "unreachable").
  **Left:** (1) surviving a 2 000-block walk at night on Normal: the cause of every remaining move_a failure (fight or avoid zombies and creepers,
  cover from skeletons that works, a bed or shelter at night); (2) mine_b's lava lake near the bottom (40 min stall, pumpkins in the ring);
  (3) water crossings redone without b2water's costs (bridge only short gaps, pick the blocks up behind); (4) the harness: a death should be
  graded as such, the journey after a respawn is not a second trial.
- **Second pass 2026-12-11** (TASK-20261211-095, main `629c0dbe`; unit pages `docs/proposed/bot-rust/unit-b2night.md`, `unit-b2tidy.md`,
  `unit-b2mineb.md`, `unit-b2minea.md`; measured in `docs/proposed/sim-real/unit-fast-measure.md`). Changes:
  - b2night: a night shelter (a walled hole, dug again when breached, held until morning).
  - b2tidy: the build tidy pass digs only its box and the cells that were empty before the first unit.
  - b2mineb: the pit support check counts gravity columns; natural chests and beds are fixtures, under the 2026-11-28 ruling of `scripts/t26/fixtures_kept.js`, now applied to Rust bots; broken seals are refilled.
  - b2minea: ores take the pickaxe material; stance tie-breaks for bots at one spawn; prospecting continues after a failed way back.
  Equal-seed Rust-server sweep, 152 lines, before -> after:

  | test | before | after |
  | --- | --- | --- |
  | move_a | 78 % | 82 % |
  | move_b | 83 % | 83 % |
  | mine_a | 89 % | 90 % |
  | mine_b | 47 % | 57 % |
  | place_a | 100 % | 100 % |
  | place_b | 88 % | 100 % |

  **Left:**
  - move_a: drowned with tridents by day near water; nights with no walled cell.
  - mine_b: falls over cave bridges, coast timeouts with an endless water rescue, unreachable high wall cells, lake seals inside the box, and s007 (worse since b2minea).
  - mine_a: shaft sites that refuse "not standing on ground"; log searches cancelled at the step limit.
  - The B2 real run (one per task) is still to do.
  - Iterate with `SIM_FAST=1` except move_b.

### B3 A real client on the Rust server; the rest of command parity

- **Overview:** login and configuration replay a captured session; no real Fabric client has ever joined (`SIM-SERVER-v1.md`). Command
  parity against real recordings left 142 of 7 367 commands differing (`SIM-PARITY-v1.md`: stance choice on partial shapes, container
  take/withdraw timing); build parity was never measured.
- **Scope and time:** 2 to 4 days: join with a vanilla client, list what breaks (chat rendering, the painting packet's registry form,
  the arrow's effect colour, soul speed's attribute update are known), rerecord parity on today's server.
- **Priority:** P2 (the owner's mode table gives people the wrapped jar; the Rust engine is for full-test mode).
- **Dependencies:** none; C3 and C4 will surface there.

### B4 The same verdict simulated and real

- **Overview:** the acceptance target of `SIM-SERVER-v1.md`: every CI test gives the same verdict on the Rust server and on a real
  world with the same seed. Only now measurable, since the simulated side is repeatable.
- **Scope and time:** one real run per CI test next to the simulated one; 2 days.
- **Priority:** P2; it decides whether the hour-long live CI can be retired.
- **Dependencies:** B1, D1.
- **Measured 2026-12-09 (TASK-20261208-094, docs/proposed/sim-real/B4-RESULT.md):** the task's single real CI run against the simulated CI:
  6/11 same verdict. tags, place_b and container_b NO_RESULT were a harness bug, fixed on t094-b4diag: open() did not await ServerReplay's
  first `replay start`, which stalls a new world past the client's 30 s read timeout, so the bots dropped under the test's first read.
  place_a and move_b started at different places (the real join scatter is unseeded; move_b's cave scan also sees view 10 in the sim and 4 on the real server). place_a is undecided; move_b's bot was killed by a mob at once. place_c and build_ci
  have a sim throughput gap, cause not located: 2 units stuck, then `stalled`. Open. The sim set_slot window -1 encoding is fixed.
  The sim stands in for move_a, move_n, mine_b and build_t now. Left: the next real run to confirm the harness fix; pinned starts for
  place_a/move_b; the place_c stuck-unit trace.
 C: completing the Rust server

State: 361 differential scenarios, 359 identical in strict mode; world generation exact on 986 oracle chunks; served chunks, loot,
structure mobs exact; the level follows its players. What follows is what the documents still list.

### C1 The two differing scenarios

- **Overview:** `n3_dt13_mvs0`, `n3_dt13_swim`: the real server counts the food exhaustion (walk under water / swim) of the first move
  packet after a join when the eyes start under water; the Rust server has no base-tick flags before the player's first tick.
- **Scope and time:** `tools/sim/src/serve/pmove.rs`, half a day with the draw trace.
- **Priority:** P2. **Failure today:** 0.0002 to 0.002 of exhaustion per join under water.
- **Dependencies:** none.

### C2 What the catalogue cannot express

- **Overview:** a step cannot carry item components and the fake player cannot hold `use`, so nothing checks silk touch and fortune
  drops, name tags, potions with contents, bows, crossbows, tridents, fishing, shields.
- **Scope and time:** one day for the step format on both sides (`tools/dt-mod`, `serve/dt.rs`), then 20 to 40 scenarios and their
  fixes, 2 to 4 days.
- **Priority:** P2, but first among the C items: each earlier catalogue extension found dozens of real differences (117 block scenarios:
  54 identical at first; 93 entity scenarios: 14).
- **Failures today:** unknown differences in exactly the items bots use (enchanted tools, bows).
- **Dependencies:** none. Blocks C5 and C8 in part.

### C3 Player physics not modelled

- **Overview:** fluid current pushing players, bubble columns, honey sliding, powder snow freezing, elytra, creative flight, the
  respiration draw, the pose's block check; pistons do not push mobs or players; explosions and pistons do not move hanging entities.
- **Scope and time:** 2 to 3 days with the `move` step that exists.
- **Priority:** P2. **Failure today:** a bot in a current or on honey is not corrected as the real server would.
- **Dependencies:** none.

### C4 Players using blocks and menus by hand

- **Overview:** the crafter's own menu, brewing stands, jukeboxes, lecterns and campfires used by a player (dispenser and hopper paths
  are done), block entities of a loaded world that keep their saved tags without ticking, furnace XP when the block is broken, a
  dispensed arrow's pickup, maps in frames, armor on players from dispensers. The 2026-12-03 audit of the player path
  (`fabric-engine/audit-4-player.md`) still shows 18 of 21 items without a "fixed" mark; they must be re-verified, several were fixed by
  later units without the page being updated.
- **Scope and time:** 3 to 5 days.
- **Priority:** P2. **Failure today:** a person or bot using those blocks by hand gets the dispenser's 3x3 menu or nothing.
- **Dependencies:** none; C2's step format helps to check them.

### C5 Triage of the older unit pages

- **Overview:** the 34 unit pages before 2026-12-06 (9j, 9k, P0, M, SV, U1 to U16, W1 to W7) list 148 open items and the five audits 40
  more. Examples: a mob riding a mob does not steer it, vehicles are not in the entity sections, effects' identity-hash order, drowned
  use ground navigation in water, raid-side witch behaviour, loot `type_specific` predicates, luck 0. An unknown share was closed by
  later units (the cross-check found 22 contradictions between pages).
- **Scope and time:** per family one scenario group in the catalogue, then fix or strike; 3 to 6 days.
- **Priority:** P2: needed before the server can be called complete with a straight face.
- **Dependencies:** C2 for the items that need components.

### C6 Chunk system leftovers

- **Overview:** one load radius instead of vanilla's ticket levels and no lower-status border chunks; an unload saves the whole level;
  parked chunks (saving off) grow with the area visited; entity kinds not saved at all (llama spit, shulker bullets, wither skulls,
  lightning, evoker fangs, potions, clouds); a reloaded item gets a new UUID; map data files are not written; flat worlds with
  `features` or `lakes`; POI added when a chunk is FULL instead of at first use; chest minecarts from saved regions do not unpack loot.
- **Scope and time:** 3 to 5 days.
- **Priority:** P2. **Failure today:** memory growth on a long walk with saving off; small state losses at unload.
- **Dependencies:** P0-3.

### C7 JVM-exact math and unseeded randoms

- **Overview:** `Math.atan2`, `pow`, `exp` use Rust's libm, which can differ from the JVM in the last bit (`Mth.atan2` already uses
  the JVM's tables); vanilla randoms no scenario reaches are still clock-seeded on the real side (explosion, raid, fishing hook,
  enchanting menu, the villagers' brownian walk shuffle); one arrow pitch one float step off on a ground hit (cause not found).
- **Scope and time:** a StrictMath port of the three functions with a table test, the seeds as the scenarios reach them; 1 to 2 days.
- **Priority:** P2. **Dependencies:** none.

### C8 Systems not ported

- **Overview:** raids started by bad omen, fishing, spectral arrows and wind charges from dispensers, bone meal on the remaining
  plants, bees placed with generated hives, the five remaining fox goals, the frog's unseeded jump order, sculk patches.
- **Scope and time:** 3 to 5 days. **Priority:** P2. **Dependencies:** C2 for fishing and enchanted items.

### C9 Normal mode tooling

- **Overview:** on the wrapped jar (`aipserver run`) the bot debugging tools of the test worlds (ServerReplay recording, the `/dev`
  command) are not set up. **Scope:** 1 day. **Priority:** P3.

## 8. D: the test system

### D1 Last wall-clock dependencies

- **Overview:** `place_c` gave a different fingerprint once under three parallel jobs and the same one twice when run alone (its
  second client over TCP); the service's reconnect back-off and save debounce are wall time; `Date.now`-based limits in tests are game
  time on the simulator and wall time on a real server.
- **Scope and time:** 1 day. **Priority:** P2. **Blocks:** B4.
- **Wall-clock part done 2026-12-08 (TASK-20261208-094, unit clock, docs/proposed/sim-real/unit-clock.md):** the back-off, the debounce, the world store's
  handover window, the temp/crew ledger clock and the Syncmatica fetch timeout read the host's clock (game time under `aipbot sim serve`);
  the tests' wall-minute limits are game time on both backends; `scripts/sim/wallclock_lint.sh` guards it. Three JOBS=3 runs gave main's
  fingerprints on all ten tests; the place_c divergence of a2d47ddf was not reproduced and its cause is not identified (the 5 s wall handover window
  is the likeliest one removed). Left: net/mod.rs `batch_start` (unit chunks).
- **B4 check 2026-12-09:** no NO_RESULT or other disagreement of the real run comes from a wall-clock dependency or from a game-time limit.
  The simulated CI on t094-b4diag keeps every `[det]` fingerprint of main except place_c's and build_ci's (the set_slot encoding fix).
- **place_c fixed 2026-12-09 (unit pcdet, docs/proposed/sim-real/unit-pcdet.md):** the flapping hash came from its TCP sharing client. The
  harness granted on the outside counts of the previous tick, because the clock moved on the other connection. A tick's bytes also reached
  the client in one TCP read or in two. Both were fixed in `scripts/sim/front/follow.js`. place_c gave one hash in 6 of 6 runs, three of
  them under load. Two full simulated CI runs were identical on all 11 tests, with the base's verdicts. A late outside byte is now logged (`[det-late]`).

### D2 The gates run by hand

- **Overview:** `scripts/pc/validate.sh` and the simulated CI were run by the session before each merge; GitHub Actions runs only
  `npm test`; the live CI (`CI-v1.md`) takes an hour per commit on one world. The simulated CI now takes about four minutes and is
  repeatable: it can become the commit gate with history (`scripts/ci/history.js` already compares runs).
- **Scope and time:** a user timer or a hook that runs `validate.sh` and `ci.sh` on new commits of main and records the verdict in the
  knowledge-DB; 1 to 2 days.
- **Priority:** P2. **Failure today:** two merges of 2026-12-06 reached main before their checks were complete.
- **Dependencies:** P0-1 (know the full suite's state first).

## 9. E: efficiency leftovers

### E1 Unbounded growth and a missing limit in the bot host

- **Overview:** `Act::notes` gets one entry per dig and is never drained (grows for the bot's life); `World::sweep` must be called by
  the host or a log is trimmed only when its tracker gets another packet; `zlib::inflate` has no output limit (a hostile or broken
  server can exhaust memory).
- **Scope and time:** 1 day. **Priority:** P2. **Failure today:** memory per bot grows over days.

### E2 The Python ML changes on the GPU

- **Overview:** unit E4's gains (movement rollout 1.75x, pit rollout 4.3x) are CPU figures; part of the method avoids whole-batch work
  that is cheap on a GPU. `jnp.bitwise_count` needs a recent jax; the PC's version is unchecked. `rl3/cli.py eval --policy scripted`
  imports `rl3/baseline.py`, which does not exist.
- **Scope and time:** `scripts/bench/e4_rl3.py` on the PC (owner's permission, polite mode), the import fix; half a day.
- **Priority:** P2. **Blocks:** F1.

### E3 Remaining speed candidates

- **Overview:** world generation: Perlin sampling 13 % and the density dispatch 8 % of the noise stage, the aquifer's per-block loop;
  server tick with 50 players: entity tracking 10.7 %, entity lookups, spawn state; the simulated front end's JSON round trip; a faster
  JSON path in `moe/envio.py`.
- **Scope and time:** 2 to 4 days. **Priority:** P3: nothing fails; a chunk generates in well under a tick.

## 10. F: learning (the owner's research direction)

State: the goal page says an RL policy should pick actions and the LLM only translate an instruction into a goal. What exists: trained
experts for a cell-level walk and the pit's stations, a rule router, the JavaScript `AgentManager` that still plans with the LLM
(Forge era). Measured: the walk expert 100 % on worlds rebuilt with `/fill` and the real-terrain test at 50 to 67 %; the chunk-exit
router 74 % held-out with 0 to 2 of about 20 on cliffs and pits; the mixture-of-experts numbers are from a simulator its own page calls
lenient (mining 2.8 times too fast, placements never fail).

### F1 A training and evaluation environment on the exact Rust server

- **Overview:** the learners were trained on simplified simulators (`rl3/sim.py`, the old `tools/sim` shards), which is the stated
  reason their numbers do not transfer. The Rust server is now exact against the real one and cheap (3 to 20 million instructions per
  tick), and the bot host runs in lockstep with it. Use it as the environment: the skill environment of `rust/aipbot/src/rl` on Fabric
  1.21.1 exists but has no learner connected (a learner trained on the Forge vocabulary cannot be reused).
- **Scope and time:** an episode API over `aipbot sim` (reset to a seed and a start, step by skill, observation as the experts read
  it), a held-out set of natural-terrain starts, a baseline of the current experts on it; 1 to 2 weeks.
- **Priority:** P1 for the research goal, P2 for the construction goal.
- **Failures today:** every learned component is evaluated where it was trained; "movement only, and barely" is the honest state.
- **Dependencies:** E2. Blocks F2.

### F2 Experts that hold on real terrain, and the split between policy and LLM

- **Overview:** retrain or replace the walk and route experts against F1's environment (detours that need exploring, cliffs, pits,
  water), add the missing ones the pages name (fight, flee, eat, sleep: today hand-written reflexes), decide with the owner whether the
  LLM front-end and the removal of LLM planning (tasks 008, 009, 013 of the frozen state) are still wanted on the Rust host.
- **Scope and time:** weeks; pre-register each evaluation (the earlier pages note choices made after seeing results).
- **Priority:** P2. **Dependencies:** F1, B1 (the real-world baseline to beat).

## 11. G: documents and decisions

### G1 Stale "open" sections

- **Overview:** unit pages were written as the work went; 22 contradictions are known (an earlier page lists as open what a later unit
  closed). Status notes were added on 2026-12-06 to the main pages only.
- **Scope and time:** one pass over `fabric-engine/unit-*.md` and `bot-rust/*.md` adding a dated line where a later unit closed an
  item; 1 day, mechanical. **Priority:** P3.

### G2 Owner decisions waiting

- Switch the creative console to the Rust bots (needs A3) and accept the known JavaScript defects kept bit for bit, or fix them on
  the Rust side only (`BOT-RUST-v1.md` section 7).
- Whether game-time waits may shrink on real servers at speed factors above 1 (`bot-rust/harness-clock.md`).
- Whether the main storage's required contents are the filters only (`MAIN-STORAGE-v1.md`).
- Whether the LLM front-end is still a goal (F2).
- A scaffolding kit item for builds (`build_t` `SCAFFOLDS=n`, added on the builder branch) as a standing test setting.

**Owner decisions (answered 2026-12-07)**

- Switch the creative console to the Rust bots: decided, yes. The JavaScript bots are fully frozen as a result. Defects are fixed on the Rust side only.
- Shrinking game-time waits on real servers at speed factors above 1: permitted.
- Main storage required contents: state match is mandatory, including NBT match, filters included. Items other than filters are also specified because the non-filter contents of hoppers are often deeply involved in the circuits.
- LLM front-end: downgraded to a low-importance item. Reason: implementation is not very difficult, and the console is the primary means of operation. If implemented, it would only let the LLM interpret console operations from chat input and execute them. For example, "Strip-mine between X,Y,Z 0,70,0 and 16,-59,-16" would be interpreted as a Pit mining job over that range, and the corresponding command would be sent.
- Scaffolding kit item (build_t SCAFFOLDS=n) as a standing test setting: not specified. The correct criterion is whether building it into the standard tests brings a benefit; decide on that basis.
## 12. Suggested order

1. P0-1 to P0-4 (one day in total, in parallel).
2. B1 on the machine while A0 is merged; read B1 before believing any bot result.
3. A1, then A2; A3 in parallel (other files).
4. A4. If B1 shows failures on natural terrain, B2 before A4 on such a site.
5. C2 first among the server items, then C1, C4, C3, C5, C6 as units in parallel (they touch different files).
6. F1 once E2 is done; D1, D2, E1 fit between the larger items.

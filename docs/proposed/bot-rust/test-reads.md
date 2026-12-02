# BOT-RUST test reads: how the T26 tests read the world without the bot object (`svc.blockAt`, `svc.blocks`, RCON)

`TASK-20261201-087`, stage 4 (docs/implemented/BOT-RUST-v1.md section 8, "test scripts that read the world through the bot object"). Under `BOT_RUNTIME=rust` the bots live in a Rust host and the
proxy (`src/work/service/remote.js`) mirrors positions, health and the pack but not the world, so a test script cannot call `bot.blockAt`, `bot.on('blockUpdate')` or scan the bot's chunks.
This doc lists every such read in the tests of `scripts/ci/plan.txt` (and the other harness scripts), what each is for, and how it was changed so that the verdict stays the same.

## 1. The three kinds of read and what each uses now

| Kind | Used for | Now |
| :-- | :-- | :-- |
| **grading** | does the result stand (a cell, a layer, a pack, a position) | the SERVER over RCON, as the T26 standard says (`execute if block`, `execute if blocks`, `data get`). Nothing in a verdict is read from a bot's chunks any more. |
| **choosing / setup** | where to start (cave, box top, building site, chest spot), waiting for a chunk | `await svc.blockAt(x, y, z)`, `await svc.blocks(box)`, `T.region(svc, box)`, `T.reader(svc)` (scripts/t26/reads.js): answered by the work service from its bots' loaded chunks (JS service) or the host's world store (Rust). `null` = no bot has the chunk. |
| **diagnostic** | the temporary-block scans, what a wrong cell holds, the fluids around the box | the same service reads. They are reported in the trial's detail and never decide the verdict, with one exception (mine_b `unloaded`, section 4). |

## 2. The new service API (both runtimes, same shapes)

- `svc.blockAt(x, y, z, {dim?, bot?})` -> block name without namespace, or `null`. JS: `library.js`; Rust: `block_at` (now with the optional `dim` / `bot`).
- `svc.blocks({x0, x1, y0, y1, z0, z1}, {dim?, bot?})` -> `{palette: [name...], runs: [index, length, ...]}`: the box with x outer, z middle, y inner (ascending); index -1 = not loaded; a waterlogged
  state is its own palette entry `name[waterlogged=true]` (the one property the tests read). At most 131 072 cells per call (the host refuses more with `invalid`; the answer is run-length coded so it is bounded by that too).
  JS: `library.js` reading the state id from the bot's column (`region.js fastWorld`: the column once per run of cells, 27 ns a cell; `bot.blockAt` builds a Block, 1.5 us; a bot without a real world object, as a test's fake, is read through `blockAt`);
  Rust: `blocks` (`proto.rs encode_blocks`, answered from the world store through each bot's snapshot). Measured live on a real world, 418 176 cells in 4 slabs: JS 62 ms, Rust 36 ms.
- `dim` ("overworld" | "nether" | "end") answers only from bots in that dimension; `bot` only from that bot's world (what `bot.blockAt` was: its own chunks). Absent: the first bot that has the cell.
- `readRegion(svc, box, opts)` (`src/work/service/region.js`, also `T.region`) asks in as many slabs as the box needs and returns a `Region`: `at(x, y, z)` -> `{name, boundingBox, getProperties()}` or `null`
  (outside the box it throws). `boundingBox` is by block name from prismarine-registry (as before: the bot's blocks got it from the same registry); `getProperties()` knows `waterlogged` only.
- `T.reader(svc, {bot, dim})`: `await at(x, y, z)` for searches that cannot name their cells in advance; reads whole columns once (one call per column) until `fresh()` (called after every wait that lets chunks load).
- `T.watchTemps(svc, names, kinds)`: finds the placements of temporary blocks by polling (section 4, move_a).
- Protocol additions (host): `blocks`, and `dim` / `bot` on `block_at`; closed lists and size caps as every other method (`proto.rs`: unit tests, `tests/host_service.rs`, 20 000 generated requests still pass).

## 3. Every read, its purpose and its change

`b` = before (bot object), `a` = after. 

### move_a.js
| Read | Purpose | Change |
| :-- | :-- | :-- |
| `bot.on('blockUpdate')` collecting cells that turned into a temporary kind | diagnostic: tells placed cells from wild pumpkins in the end scan (`wildTempKinds`, `tempScanLeft`) | `T.watchTemps`: every 600 ms the cells around each bot (+-9 across, 3 below to 4 above its feet) are read through `svc.blocks({bot})`; a cell seen as another block before and as a kind now is "placed", a cell first seen as a kind is wild. `READS_CROSSCHECK=1` (JS runtime) runs the old listener beside it and prints both sets. Latency: a placement is known within 600 ms + one read, `flush()` before the end scan polls once more. Cost (4 bots, 465 s): 8.5 M cells, 8.5 s of poll time = 1.8 % of the run (17 % with `bot.blockAt` per cell, which is why the fast read exists). |
| `TB.scanBox(bot, area)` (49 x 41 x 41 around the end point) | diagnostic: temporary blocks left | `T.scanTemps(await T.region(svc, area, {bot: name}), area)`: same cell order, same `unloaded` count. One `blocks` call (98 000 cells). |

### move_b.js
| Read | Purpose | Change |
| :-- | :-- | :-- |
| `findCave`: `bot.blockAt` for tops, flood fill, standable cells | choosing the start (test setup, "test/harness only") | `scripts/t26/cave.js findCave(at, c)` with an async `at` = `T.reader(svc, {bot})`: whole columns are read once (one call each) and kept for one attempt (`rd.fresh()` before each of the 30 attempts, 2 s apart as before). The algorithm is unchanged line for line; tests/test_t26_reads_pure.js keeps the old code and shows both return the same cave on nine generated worlds. |
| `TB.scanBox` before / after (49 x 49 x 148) | diagnostic: temporary blocks left from the cave to the surface | `T.scanTemps` over `T.region` (3 `blocks` calls). |

### mine_b.js
| Read | Purpose | Change |
| :-- | :-- | :-- |
| `bot.spawnPoint` | choosing the box (the world spawn's chunk) | `T.spawnPoint(svc, name)`: the same value under JS; under Rust it throws a clear error (open issue 1: the proxy does not mirror it yet) instead of silently taking the bot's position. |
| `colTop` over the box (16 x 16 x 384) | choosing: the box top; waiting until the chunk is in the view | a `Region` of the box's columns (one call, 98 304 cells), read again at each of the 40 tries (1.5 s apart, as before). |
| `fluidAt` (18 x 18 x layers, `waterlogged`) | diagnostic: the fluid the pit meets (`fluid` in the detail) | one `Region` of the box and its ring; `getProperties().waterlogged`. |
| `bot.blockAt` waiting for the tools chest | setup: wait until the bot has the block | `await svc.blockAt(...)` every 200 ms, at most 50 times (as before). |
| `TB.scanBox(bot, scanArea)` | diagnostic, but `tempScan.unloaded` is part of the verdict | `T.scanTemps` over `T.region({bot})` (40 x 40 x layers + 28; 2 calls). The unloaded count is the service's for that bot's chunks, as it was the bot's. See section 4. |
| `bot.on('blockUpdate')` history of cells that turned into a temporary kind, with `bot.__moveTag`, `__lastCmd` | diagnostic: the cause table printed for each block the scan finds | JS runtime only (these are JS bot internals); under Rust the line says "history not available". |
| `fixturesKept` name of each cell of a dirty layer through `bot.blockAt` | **grading**: a layer whose only non-air cells are fixtures `mine` refuses counts as clean | the SERVER: `serverNameAt` asks `execute if block x y z #minecraft:air`, then the box names, `#minecraft:shulker_boxes`, `#minecraft:beds` (one command for air, at most 7 for another block; unloaded -> "That position is not loaded" -> null as before). The fixtures are confirmed by the server as before (a tagged block of another name: `execute unless block ... #minecraft:air`). |
| `refusal(bot, cell, name)` (skills/commands/block.js) | the rule itself, a JS bot's options | unchanged: it needs the work bot's options object, which the Rust host does not have until the work bot is ported (open issue 2). |

### build_t.js
| Read | Purpose | Change |
| :-- | :-- | :-- |
| `bot0().spawnPoint` | choosing the site | `T.spawnPoint` (as mine_b). |
| `at(x, y, z)` over the scout's chunks: `netherY`, the site draws (water, powder snow, ground, cost), `groundY`, the chest `spot` / `noLava`, `gatePair` (lava, the Overworld twin's ground) | choosing the site and the chest | `T.reader(svc, {bot: names[0]})`: `await at(...)`, whole columns (y -64..319) read once and kept until `rd.fresh()`, called after every `tp` + sleep and at each retry (draw tries, chest waits, the gate's ground). The functions became async; their logic is unchanged. |
| `scanTemps` / `tempReport` (96 x 92 x 96) | diagnostic: temporary blocks around the site, before and after | `T.region` over the box + ring (7 calls); the viewer is still the bot chosen as before (`VB.username`). |
| `VB.blockAt` for each wrong cell (`wrongHas`) | diagnostic: what a wrong cell holds | one `Region` of the box (2 calls). |
| `job.impl.build.leftover(VB)` | diagnostic through the JS job | unchanged: job internals (the Rust job port brings its own). |
| the judge (`judge`, `judgeContents`, the control) | grading | already RCON; unchanged. |

### place_c.js
| Read | Purpose | Change |
| :-- | :-- | :-- |
| `fromBot(viewer(svc))` in the 2-minute progress log and in "units left" (`j.impl.diff`, `R.right`, `R.gateOf`) | diagnostics inside the JS job's own objects | unchanged: they read the job's ledger and plan, which exist only in the JS service (`createBuild*` is not ported); each is in a try / catch and degrades to a log line. The verdict (`match`, `differing`, `execute if block`) is RCON only. |

### Tests that read nothing through the bot object
place_a, place_b, tags (the `svc.envFactory(rec.bot, ...)` is the work bot, not a read), container_a, container_b (`bot.registry` is static data: the proxy builds it from `MC_VERSION`).

### Not in plan.txt (listed so nothing is missed; unchanged, JS runtime only)
`scripts/t26/scan.js`, `smoke.js`, `probe_mine.js`, `move_bench.js`, the `*_probe.js` files, `scripts/real/lib.js` (`standCell`, `standableAt`) and `real_move.js`, `real_escape.js`, `real_cmd.js`, `real_pit.js`, `scripts/accept/t3t4_items.js`, `scripts/bot/skills_fixtures.js`
read the world through the bot object. They are probes and the history of the real-world copy; none is run by a plan or a suite on Rust. `scripts/native/make_golden.js` reads its own prismarine world, not a bot's.

## 4. Decisions inside the change

- **Diagnostics are not graded.** The T26 standard says a result is graded from the server. The temporary-block scans cover 100 000 to 850 000 cells, which RCON cannot read; they are read from the
  service and only reported. mine_b's pass condition includes `!tempScan.unloaded` (a scan that could not see its whole area is no clean scan): that number is the service's count for that bot's chunks, exactly the
  bot's before. Recommended: keep it (question 1).
- **Placed vs wild by polling.** The listener saw every block update; the poll sees the state every 600 ms. The two differ only for a cell placed and taken away between two polls (not in the end scan either) and for
  a cell a bot placed outside +-9 across / -3..+4 up of itself (no command places there). The cross-check runs (section 5) compare both sets: equal in every area of the three runs (for example 14 cells polled and 14 by the listener).
- **Verdict-affecting reads were mine_b's fixtures only** (and `unloaded`, above). Everything else that decides a verdict was RCON already.
- **Own chunks.** Every scan passes `{bot: name}`: the service reads that bot's world, as `bot.blockAt` did. A bot that died and was replaced is read by name (the replacement's chunks).

## 5. Verification (before / after, same seeds)

All runs: test world N of the profile (Fabric 1.21.1, x1), `up.sh N --new --seed S`, a new world each, `REPLAY=0`, the `before` copy = commit `f80f183e` extracted to a directory (`git archive`), the `after` = this
worktree (`REPO=` of `run.sh`). The simulated runs are `scripts/sim/ci.sh`'s `one()` against the same two trees (SIM_SPEED 20, one container at a time, order alternating). Seeds are plan.txt's. The host was loaded
(load average 12-17 from other sessions), which makes the walking tests flakier than usual: both columns show it.

**What decides "the same verdict".** A verdict of these tests depends on random things the reads do not touch (the bot's start spot, mobs at night on Normal, the planner's wall-clock budget under load), so a handful of runs
cannot show equality of the pass rate; they can show that the failure modes are the same and that nothing the reads decide differs. So the proof is two-sided: (1) **same-moment cross-checks**: with `READS_CROSSCHECK=1`
each test also runs its old bot-object read at a quiet moment and compares; (2) the **repeat counts** below, with the failures classified.

**(1) Cross-checks, live (JS runtime, the after tree)**

| Test (world, seed) | What was compared with the bot's own `blockAt` / old code | Result |
| :-- | :-- | :-- |
| move_b w5 (7909747904445256419) | the cave finder: old `findCaveBot` on the bot's chunks vs the service's; every cell around the cave (49 x 68 x 49 = 165 669) and the end scan area (357 749) | cave `{x -12, y -46, z -24, cells 20000, surface 87, depth 133}` **SAME**; 0 cells differ |
| mine_b w4 (8573729881198107154) | the box top (65), the 98 304 cells of the box's columns, the fluid ring (2 592), the scan area before and at the end (57 600 each) | top **SAME** (65 / 65); 0 cells differ in all five; trial PASS, detail fields equal to the before run (spawn, tempScan 0 / 0 unloaded, fluid 0 / 0) |
| mine_b CONTROL=noop w6 | the fixtures grader on 8 dirty layers: names from the bot vs from the server | dirty layers `[58..65]` **SAME**, 0 fixtures; the before run: `controlDirtyLayers 8, dirtyLayers 8, firstDirty [58..65]`, identical |
| build_t w6 (1910909542698516191, SEED_SITE=1) | every cell the site and chest choices read (100 x 100 x 261 = 803 880) and the temp scan area (90 168) | 0 cells differ; the site `box 28 88 25`, the chest `29 87 31`, `5 shulker boxes, 131 stacks` equal to the before run's; verdict equal (PASS; `strict false`, `wrong 0`, `dynamic 2` redstone_wire, 1.7 min both) |
| move_a w6 (-3948922381433624433), 3 runs | each bot's end area (98 441 cells) and the polled placement set against the bot's blockUpdate listener | 0 cells differ in all 12 areas; the two placement sets equal in every one (e.g. 14 cells polled / 14 listener, `onlyPolled []`, `onlyListener []`) |
| reads_probe w6, BOT_RUNTIME=js and **rust** (1082013240725284109) | 1 690 cells (a box of stone, water, a waterlogged slab and stairs, chest, bed, glass, lava turned obsidian ...) and 300 random `blockAt` against the SERVER (`execute if block`, also that the waterlogged flag is right), a box 5 000 blocks away (all unloaded), the `dim` / `bot` scopes, a 418 176-cell box in 4 slabs | **PASS on both**: 0 differ, same kinds count, far box not loaded, nether and other-bot scopes null |

Unit level (`tests/test_t26_reads_pure.js`, in the suite): each moved algorithm against the code it replaced on generated worlds (cave finder on 9 worlds, `scanTemps` vs `tempblocks.scanBox`, polling vs the
listener on a walk, the fast read vs `blockAt` on a real prismarine chunk world incl. unloaded columns and waterlogged blocks), both services and the Rust wire against a fake host. Rust: `proto.rs` tests (every
method, 21 refusals, `encode_blocks` runs / palette / unloaded), `tests/host_service.rs` (the whole protocol over a real socket, 20 000 generated requests). JS suite: all 120 files pass (node 20).

**(2) Repeats (seed fixed, a new world each time; PASS / runs)**

| Test | Before | After | The failures |
| :-- | :-- | :-- | :-- |
| move_b live (w4, w5; 7909747904445256419) | 6 / 13 | 5 / 14 (the first 10 runs with `blockAt` per cell in the service: 3 / 10; the last 4 with the final fast read: 2 / 4) | before 7 failures: a mob kills the bot 2, `stuck` after four failed steps 1, the climb ends short of the sky 1, the harness finds no cave within 56 blocks 3. After 9: a mob 5, `stuck` 2, short of the sky 2. The same causes (a death 2 / 10 completed runs before, 5 / 14 after: p = 0.65). |
| move_b simulated (seed 7909747904445256419) | 8 / 10 | 4 / 10 | one failure mode in both, bit for bit (`unreachable` at (-39, 58, 0) after 242 s, nav `pillars 6`; 2 failures before, 6 after), timing dependent (the planner's wall-clock budget under load). Every run found the same cave and start (24 of 24 logs). 2 runs of each half-way variant (old finder with the new scans, new finder with the old scans) fail the same way. |
| move_a live (w6; DIST=500) | 7 / 12 trials (3 / 4, 2 / 4, 2 / 4) | 8 / 16 trials (2 / 4 four times) | E and N always pass; S and W die to mobs in both (before 5 deaths in 12 trials, after 8 in 16). |
| move_a simulated | 8 / 8 trials (2 runs) | 8 / 8 (2 runs) | |
| mine_b live (w4, w6; DEPTH=8) | PASS | PASS | detail fields equal (section above); CONTROL=noop FAIL in both, same 8 dirty layers |
| mine_b simulated | 2 / 2 | 2 / 2 | |
| build_t live (w6, SEED_SITE=1) | PASS | PASS | same site, chest, verdict lines |
| build_t simulated | 1 / 2 | 2 / 2 | the before failure is `sb2b` (a failure of the before tree, not of the change) |

**What the numbers do and do not show.** The movement tests' pass rates are far below the standard in both columns on this loaded host (move_b 46 % and 36 %, move_a 58 % and 50 %), and the difference between the columns is
inside the spread (Fisher exact, move_b live 6 / 13 vs 5 / 14: p = 0.70; move_a live trials 7 / 12 vs 8 / 16: p = 0.72; move_b simulated 8 / 10 vs 4 / 10: p = 0.17). 12 to 14 runs per column cannot tell a change of a few points from the flake; they can tell a change that
flips most runs, and none does. The first 10 'after' move_b runs (reads through `blockAt` per cell) cost an estimated 1.4 s of event loop for the temp scan (about 4 us a cell: `bot.blockAt` 1.5 us measured on a column, plus `getProperties()` and the encoder) where the old code needed about 0.6 s; the bot stands in a cave at that
moment, so the fast read (the last commit) was made to cut it to a few ms and the later runs are the ones with it. I could not show an effect of that either way. Recommended: judge the pass rate of the movement tests at the
owner's scale (`scripts/t26/suite.sh <test> 3`) before and after the Rust switch on a quiet host, as the T26 standard says; this change only removes the reads that could not follow.

**Time added per test (measured).** Scans: a 360 000-cell scan was about 0.6 s of loop through `bot.blockAt` (1.5 us a cell, measured); it is now about 0.05 s (418 176 cells: 62 ms JS, 36 ms Rust). move_a: polling 1.8 % of the run, detection delay <= 600 ms
(the end scan flushes first). move_b: the finder makes one call per column (<= 384 cells) instead of a read per cell; no live Rust figure exists (the climb is a work-layer command, not ported), under Rust each call is one
socket round trip (about 0.1-0.3 ms): a few thousand columns, 1-2 s per attempt at worst, attempts 2 s apart as before. mine_b: no change (one call per try instead of a sync loop; the chest wait polls every 200 ms as before);
the fixtures grader adds 1 RCON command per air cell and at most 7 per other block, only for the layers the server calls dirty (the control run, 8 dirty layers: 20 s before, 23 s after, the cross-check included). build_t: the
site draw reads a column per call; run 144 s before, 146 s after (same site, same verdict).

## 6. Open issues

1. `bot.spawnPoint` is not in the proxy's mirror (the host's snapshot has no spawn field): mine_b and build_t refuse to run under `BOT_RUNTIME=rust` rather than pick another box. One field in `snap_json` and `RemoteBot._apply`.
2. mine_b's `refusal(bot, cell, name)` and every job-internal diagnostic need the work bot (stage 4 work-bot port); until then mine_b, place_c and build_t cannot run on Rust anyway (`createPit`, `_buildFrom`, `createConstruct` are 501).
3. The simulator cannot host `BOT_RUNTIME=rust` (service.md section 7), so the Rust side of the new reads is checked by unit tests (proto, host_service) and the pure tests against a fake host, not by a simulated test.

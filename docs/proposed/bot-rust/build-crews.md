# BOT-RUST build crews: the survival builder (src/build) in Rust, its parity checks, and what is left

`TASK-20261201-087`, stage 3, part "build crews" (docs/implemented/BOT-RUST-v1.md section 5). The data model (Target, recipes, the temp ledger, the
crew planner's facts) was merged before (work-data.md); this part ports the behaviour on top of it: the job, the survey, the click search, what a
dig gives back, the crew's walk, supply, the hand-over pool, item entities, pause accounting, the work layer's crew ledger, and (in progress)
the drive loop and the construct job in the host. The JS stays the oracle.

## 1. Files

| JS | Rust | State |
| :-- | :-- | :-- |
| src/build/job.js | `build/job.rs` (+ `job/stage.rs`, `job/work.rs`, `job/claim.rs`) | ported whole; L3 0 differences (section 2) |
| src/build/survey.js | `build/survey.rs` | ported whole; L3 0 differences |
| src/build/place.js, fastblock.js | `build/place.rs` | ported whole (`BotWorld` over the registry and the world snapshot); L3 0 differences |
| src/build/recover.js | `build/recover.rs`, `build/loot.txt` (minecraft-data 1.21.1 blockLoot, `scripts/bot/build_loot.js`) | ported whole; L3 0 differences |
| src/build/move.js | `build/mover.rs` (+ `mover/plan.rs`, `sight.rs`, `moves.rs`) | ported whole; planning L3 300/300 searches equal; the driving methods run on the simulator (walk, bridge, step up through a wall, pillar, way back, flood route), not yet compared with recordings |
| src/build/supply.js, pool.js, items.js, pauses.js | `build/{supply,pool,items,pauses}.rs` | ported whole; the pure parts L3 0 differences (52 242 checks); the parts that drive a bot (container trips, the hand-over) are structural ports, not yet run on a bot |
| src/work/jobs/crew.js | `work/jobs/crew.rs` | ported whole; L3 0 differences on 45 893 steps; implements `work::bot::worker::Ledger` |
| src/build/drive.js | `build/drive.rs` (+ `drive/*`) | ported whole (rules as `MoverHooks`, the real `JobBot`, the mover as supply's / pool's `Walker`, the loop with its event handlers as a pump before every poll); L3 of the pure parts (2 000 cases) 0 differences; not yet run end to end |
| src/work/service/construct.js, remote.js createConstruct | `host/service/construct.rs`, `brain::Kind::Job`, remote.js | `create_construct` (the .litematic read from `<data>/jobs/` by a closed file name), `job_detail` (with the build's detail, section 6), `pause_job`, `cancel_job`, `wrap_job`; one drive per bot; a bot back online gets its drive again; rebuilt after a host restart (section 6); state.json in the JS shape |
| src/work/jobs/build.js (the old builder's job) | none | its units live in src/work/builder (the Litematica builder part); the construct job does not use it |

`build/task.rs` is the task model: a JS task object shared by reference is a `TaskRef` (`ptr_eq` = `===`; a bucket entry is live while the map
holds the same object), a claim's batch entry is a copy (`Claimed { tk, way }`).

## 2. BuildJob: seams and the L3

The job reads the world only through the bot that lends its view: trait `JobBot` (world.js `seen`, move.js `feet` and `View`, place.js `botWorld`
/ `ways` / `clickable`, recover.js `getBack`, survey.js `survey`), generic over place.js's answers (`Way`, `Click`: opaque to the job). The facts the
crew planner reads (`JobFacts`) are a field of the job, kept in step with the job's maps by its writers (`set_task`, `del_task`, `set_kind`,
`claim_set`, `bot_set`), so `CrewRules` borrows them without a copy. The claim's `StanceView` is opened per seed (the click search between two seeds
needs the bot mutably); it reads the claim's one world snapshot, and the facts it reads live are read live by a new view too, so the answers equal
the one JS View's.

`tests/build_job_l3.rs` + `scripts/bot/build_job_fixtures.js`: job.js driven through seeded op sequences over real Targets (4 fixture litematics, 4
rotations) and generated worlds (fresh, half and mostly built sites, wet sites, unloaded patches, cleared sites in the place stage, the pit's
leftovers, the tail): surveys, claims, claimNext, reports with outcomes, world changes observed by the ledger, temporary blocks (intend, observe,
release, drop), orphans, wrap-up, stock, floods, `ready` / `whyNot` over the task list, leftovers, reopen. The JS and Rust sides share fixed fakes
for the seams (the world, the feet, the View's rules over cell names, a hash for the click search and getBack; the survey is the real survey.js,
its output handed to the Rust job), so only the job's own logic is compared. Compared after every op: the op's result, 21 state lines as FNV-1a
digests (stage and frontier, every task with its fields in map order, claims, parked, cool, fails, noStance, skips, scaffoldFor, untemps, buckets,
bots, parkedTk, unblocks, lost, sectors and areas, every ledger entry, the ledger's totals, stats, pocketed and probes) and the log lines.

**60 scenarios, 3 875 ops (468 work claims of 11 510 tasks: clear, place, seal, fill, scaffold, untemp, contents, ignite; 170 need claims; 1 422
ops in the place stage, 113 late, 109 cleanup, 52 settle), 0 differences.** Negative controls: STALL_MS 40000 -> 39000 (14 differences),
WINDOW 7 -> 6 (42), the no-stance cool 6000 -> 6001 ms (41), PER_SECTOR 2 -> 3 (41). Not caught (no case reaches the boundary): the untemp seed's
crowd weight, the descend depth 4 -> 3, the no-stance window age 15 s -> 14 s, the tail rule's start, the 1 s `_offerTemps` throttle.

## 3. JS behaviours kept (job)

- `resurvey` ends a settle with `_finish` and then sets the stage to `settle` again whatever `_finish` set (the next survey comes after `settleAt`).
- The pit's adopted temporary blocks are orphaned and released without counting `n.orphaned` / `n.released`; the seal released at the box's end
  likewise.
- `_park` from `report` parks the claim's copy (with its `way`), not the map's object; `_unpark` puts that copy back.
- `r.soft.includes(d)` is by value here (rules.js pushes the same array object to `deps` and `soft`; a duplicate dep of equal value would differ).
- A recipe room entry without a direction: the JS throws reading `d[0]`; here the cell has no way.
- The claim's time limits (60 ms scan, 250 / 400 ms seeds) read the job's clock as the JS reads `Date.now()`.

## 4. Live-runtime differences (not of the functions)

- The JS survey yields to the event loop every 8 000 cells, so packets land between its slices; the Rust survey reads one snapshot under the
  job's lock. The pit's adopted blocks are offered at the end of the survey (JS: a `setTimeout(0)` right after it).
- One lock per crew: every job method runs to its end under it, as a JS method ran to its end on the one thread.

## 5. Open (as of the stage 3/4 work below; section 9 has the current list)

- **Not run end to end yet.** The A/B (build_t on the simulator and a test world, the 8-bot iron farm on the simulator) was not run: scripts/t26/build_t.js
  reads the in-process JS job (`job.impl.build.status()`, `wrapUp()`, `leftover`, `pitPhase`, the pause table, the bot object's world) and expects a
  synchronous `createConstruct`; under `BOT_RUNTIME=rust` none of that exists. Either build_t reads the job through `job_detail` / `wrap_job` and grades
  through RCON / `svc.blocks` (test-reads.md), or a construct scenario goes into `aipbot sim run`.
- The pit phase: no pit job on this branch; `PitWork` is the seam where `run_worker` over the crew Ledger plugs in. Without it the drive behaves as the
  JS drive with `pitWork` null.
- The driving parts (Mover inputs, supply trips, the hand-over) are structural ports (the mover's moves ran on the simulator); L4 needs crew
  recordings: a FORMAT 8 recording each claim's inputs the corpus lacks (the shared job state at the claim, the scan clock) and its result.
- Drive deviations: other bots are read through snapshots their pumps publish each pass; block updates come from section-version diffs of the world
  around the box (a cell changed twice between passes is one update); no `spawnReset` event in the client; goals that read job state use a copy
  taken when the walk starts.
- The orchestrator's decision that work jobs run on worker.rs's loop: the JS construct job is a drive loop per bot, only its pit phase is a worker
  job; the port keeps that structure.

## 6. The construct job in the host: reads, pause, reconnects, restarts (stage 3/4)

- **build_t reads the job through the service** (BOT-RUST-v1 section 8): `jobDetail(id, {build, reset, sinceMs, leftover, cells, items})` gives what
  the harness read from the in-process BuildJob before (construct.js `buildDetail`): job.js `status()`, temps.js `status({reset})` (the progress
  line's period), the open ledger entries, `result`, `history`, the pit line, the pause table of the last `sinceMs`, `leftover(bot)`, `classify` of
  the scanned cells and the ledger's items; `wrapJob` wraps a construct job up (JS: `build.wrapUp()`; it used to be the pit's only), `pauseJob`
  stops the drives (each releases its own blocks first). The host answers the same shape (`construct.rs` `build_detail`, `status_json`,
  `ledger_status_json`); remote.js classifies the cells in calls under the 4 KiB argument cap. lib.js `tempTable` adds classified cells up as
  temps.js `table` (tests/test_t26_build_reads_pure.js). Differences: the host's `leftover` answers whyNot only for parked tasks ('?' for the
  others: the bots' worlds are not read from the service thread); the pause table is the crew's (JS: the process's, every crew of it).
- **The verdict does not change with BOT_RUNTIME=js**: plan seed 1910909542698516191, sorter cell, 2 bots. Simulator: before 9/9 PASS
  (1.4-3.5 game min), after 9/9 PASS (1.9-3.3 game min). Real test world 6 (fabric 1.21.1, x1, a new world of the seed per run): before 2/2
  PASS (185 / 191 s), after 2/2 PASS (206 / 173 s). Failure modes: none in 22 runs.
- **States as in JS**: a construct job is `finished` when the build is done and no drive is left (workers.js `_maybeFinish`); drives that end
  otherwise leave it `running` (JS: running with nobody working); `paused` by `pause_job`; `cancelled`.
- **A bot that comes online** (a reconnect, or the first time after a restart) gets its drive again when its job is running and it has no live
  drive there (workers.js `_resume` on `spawn`): `construct_resume`, from the service's pass. Not done: `wrong_dimension` (JS: back after 2 s through
  a tagged gate, `_enterDim`: the journey is the work layer's) and the JS's cool-downs of `unhealthy` worker ends (a drive does not end that way).
- **After a host restart** construct jobs are rebuilt from `jobs/<file>` and the placement (construct.js `_rebuildConstruct`; the world is the
  truth: a survey first): running comes back running (paused with `resumeJobs` off), finished and cancelled stay; a missing file is noted and
  the job left out (tests/build_crews_host.rs).

## 7. The crew claims' L4 (FORMAT 8)

The recorder writes each sampled claim of a JS build job with the job's state as data before it, the answers of every seam the claim read, the
job's clock reads in order, the answer, its log lines and the 21 state digests after it (corpus.md section 2.9). tests/build_crew_l4.rs builds a
Rust job from the state (`BuildJob::load`, build/job/load.rs; every JS field read, drive.js's own fields on the job object listed as not the
job's), answers the seams from the tape (a question the JS was not asked is a difference), gives the clock the JS's reads in order, and compares
the answer, the state after, the log lines and the number of clock reads.

The loader is checked on the generator too: scripts/bot/build_job_fixtures.js `--dumps` writes 80 dumps of the L3 scenarios, tests/build_job_l3.rs
loads each, compares its 21 state digests with the JS job's and continues the replay on the loaded job: 3 875 ops, 80 loads, 0 differences.
Negative controls: the loader without `cool` (42 differences at once), without the ledger (42); without `known` 0 (no scenario reads a
reach that a load would lose: the recordings check it).

**Found by it** (fixed in Rust; the JS was right): `avoided(name, f)` read the clock before looking for a mark (the JS reads Date.now only for
one), and the claim's stance loop evaluated it before the `blocked` tests the JS's `||` runs first (an expired mark was dropped even for a
blocked stance); machine.js keeps each machine's open-cells answer on the TARGET for 5 s, which the job's readiness reads: the dump carries it
(`machineCache`) and the loader sets it (`Machine::set_cache`).

**Measured (2026-12-02):** recordings `corpus-pending/crews2` (recorder 5108a0da; README.txt there): corpus-1202-1845-build_t (test world 6, plan
seed, 1/1 PASS, 26 claim + 17 claimNext records) and corpus-1202-1845-ironfarm (test world 5, 8 bots, LIMIT_MIN 20, CREW_FIRST 30 / EVERY 25 /
MAX 120: 113 claim + 37 claimNext records, 262 MB). **L4: claim 139 / 139 exact, claimNext 54 / 54 exact** (after the three fixes above and the
lazy `fits` of the untemp descent: the claim read `view.fits` over the seed once per seed, the JS only inside its two untemp conditions; no answer
changed, the reads did). Negative control: the no-stance cool 6000 -> 6001 ms gives claim 25 / 26 on build_t. The first build_t recording
(corpus-pending/crews2-old, before `machineCache` and the clock sites) is kept but not counted.

**Not covered by an L4 yet: the driving parts** (the mover's inputs, supply trips, the hand-over). They act on the bot through packets over many
ticks with the shared job state changing under them; an exact replay needs the job's answers to the drive taped as the claims' seams are (every
job call a drive makes, in its bot's file) and the bot replayed by rec::follow under it. Not done in this part.

## 8. The A/Bs (2026-12-02, fabric 1.21.1)

These A/Bs ran with the interim glue of `host/service/construct_pit.rs` for the pit phase (the worker's heartbeat pulsed from its polls, no
recovery scripts, no unit-event notes). The integration merge replaced it with the pit part's `HostPitWork` (section 10).

**build_t, plan seed 1910909542698516191 (sorter cell, 2 bots, LIMIT_MIN 15, SEED_SITE 1):**

| Where | JS (BOT_RUNTIME=js) | Rust (BOT_RUNTIME=rust) |
| :-- | :-- | :-- |
| Real test world 6 (x1, a new world of the seed per run) | 4 / 4 PASS (173-206 s wall; before the reads change 2 / 2, after 2 / 2) | **3 / 3 PASS** (153 s without the pit phase; 198 / 183 s with it; 0 wrong cells, 0 temporary blocks left) |
| Simulator (x20; JS on front.js, Rust on `aipbot sim serve`, follow pace) | 9 / 9 PASS before, 9 / 9 after (+ 1 traced) | **0 / 6 PASS with the pit phase** (1-2 wrong cells: the comparator at 29,89,28, the wire at 30,89,28; 0 / 5 without it); 2 / 2 PASS when slowed by tracing (SIM_TRACE=1 or BUILD_TRACE=1) |

The simulator verdict differs. Both runtimes get `got minecraft:air` for placements of these two cells on the simulator (the JS 6-12 failed
placements a run, recovering; BUILD_TRACE shows the same stations failing in both); the Rust drive, faster per game tick, uses up the 8 tries
of a cell and parks it ("after 8 tries: got minecraft:air", then "no stance reaches it"), the JS gets through between its slower tries. On the
real server the same placements succeed for both. The claims are equal (L4); the difference is in how fast the drive retries against the
simulator's answer to those clicks. Not resolved: the simulator's placement of a comparator / wire against a barrel and under leaves (tools/sim, the
Rust front end) and the drive's retry pace are both candidates.

**The 8-bot iron farm on the simulator** (iron-farm-34, seed -4836043745211547969, SITE_BOX=14,76,8, LIMIT_MIN 20 + WRAP_MIN 2, one CPU per
container, 2 runs each; `out/crew087/if-js-*`, `if-rp-*`):

| | JS 1 | JS 2 | Rust 1 | Rust 2 |
| :-- | --: | --: | --: | --: |
| pit phase (2 448 units) | done after 887 s | done after 926 s | 1 860 done at minute 19 | 2 127 done at minute 19 |
| stage at minute 19 | place | place | prepare (pit) | prepare (pit) |
| blocks placed by minute 19 | 286 | 237 | 0 | 0 |
| place tasks left at minute 19 | 7 296 | 7 368 | 7 609 | 7 609 |
| wrong cells at the end | 8 871 | 8 999 | 11 853 | 11 864 |
| wall s (whole test: setup, two judges of 138 240 cells, the build) | 366 | 348 | 830 | 824 |
| container CPU s (harness + bots) | 329 | 311 | 196 | 193 |
| container peak MB | 562 | 621 | 261 | 282 |
| the Rust host alone (its last line): RSS MB / CPU s | | | 175 / 109 | 188 / 108 |

Not equal: the Rust crews' pit phase clears ~0.6-0.7 of the JS's units per game minute (JS run-to-run spread: 887 / 926 s for the whole pit),
so no block is placed in the 20 minutes and the wrong cells are the unbuilt site's. CPU (1.6x less) and memory (2.1x less) are lower for the
whole container; the wall time is longer because every RCON command of the harness's two judges is a TCP round trip answered between simulator
ticks (`sim_rcon.rs`), where front.js answers in process. Open (section 9).

## 9. Open (current, after the integration of section 10)

- **The redstone block of build_t on the simulator** (section 10): in 7 of 10 Rust runs the drive's walk onto stance 27,89,26 ends with the bot
  sliding to x 27.71 (its box 0.005 into the cell 28,89,26), the server refuses the block (no body in the new block's box), 8 tries, parked,
  placed after the next survey; the verdict passes, the build takes 2.3 instead of 1.1-1.4 game minutes. Not seen in 10 JS runs. Not traced to
  a cause yet (the JS packets on the simulator are not recorded: record.js does not hook front.js's clients).
- **build_t's barrel contents on a real world** (section 10): one Rust run of six parked the contents of the barrel at 28,89,28 for "no stance"
  (the twelve best stances had no way to its faces); to be compared with JS runs at the T26 scale before the switch.
- **Driving parts' L4** (section 7).
- `wrong_dimension` drive ends are not resumed (JS: through a tagged gate after 2 s); the host's `leftover` gives whyNot for parked tasks only.

## 10. Integration (2026-12-02, merged with the pit part and the builder)

**Merge.** construct.rs keeps this part's structure (`crew_for`, `order_drive`, `construct_resume`, `construct_restore`, `pause_job`,
`job_detail` with the build's detail) and takes the pit part's pit phase: `pit::PitSlot` with `pit::pit_factory` on the job, one
`pit::HostPitWork` per drive (settings `scripts` and `defend`, the job's dimension, the registry, the unit notes into the job's lines) and its
`pulse` as the drive order's per-tick pulse (the lease heartbeat and the unit's stop); `BUILD_PIT=0` still leaves the pit out.
`construct_pit.rs` is gone. `pause_job` goes to a pit job first (`pit_pause`), then to a construct job.

**build_t on the simulator: the cause was the simulator, not the retry pace.** A SIM_TRACE of the Rust host showed the comparator's clicks:
`block_place` on the barrel 28,89,28, face east, sneaking (start_sneaking sent 5 ticks before), in reach, look east (the comparator faces west),
and the cell stayed air every time. tools/sim placed a comparator / repeater or redstone wire only when the top of the block below was clicked
(SIM-SERVER-v1 section 4); vanilla places them against any face when the block below holds them. Both runtimes hit it; the JS bots mostly reached
a stance that clicks the stone's top later, the Rust host's bots on this seed never did (claims rank the side clicks first from where they stood)
and parked both cells for "no stance". The retry pacing was checked as the suspected cause and is the same in both (sim.md section 3: the cool-down
`2000 x min(n, 5)` ms on the job's clock, 8 tries; the clocks differ by under a tick per retry). Fixed in tools/sim (place.rs, with a unit test).

| build_t, simulator x20, plan seed, sorter cell, 2 bots | JS | Rust |
| :-- | :-- | :-- |
| before (crews part, section 8) | 9 / 9 PASS | 0 / 6 |
| before, this merge | 2 / 2 PASS | 0 / 5 (both cells parked "no stance") |
| after the simulator fix | **10 / 10 PASS** (1.2-1.4 game min, no parked cell) | **10 / 10 PASS** (1.1 game min x3, 2.3 x7: the redstone block of section 9) |

**The 8-bot iron farm on the simulator with the real pit phase** (iron-farm-34, seed -4836043745211547969, SITE_BOX=14,76,8, LIMIT_MIN 20 +
WRAP_MIN 2, one CPU and 2 GB per container, 2 runs each, the host loaded by test builds and two real test worlds at the same time; logs
`/mnt/data/forgeaip-play/t26/out/integ087/if-*`):

| | JS 1 | JS 2 | Rust 1 | Rust 2 |
| :-- | --: | --: | --: | --: |
| pit phase, round 1 (2 448 units) | 840 s (175 units / game min) | 850 s (173) | 840 s (175) | 840 s (175) |
| blocks placed by minute 19 | 384 | 282 | 375 | 365 |
| placed per game minute after the pit | 76.8 | 58.3 | 75.0 | 73.0 |
| wrong cells at the end | 8 828 | 8 909 | 8 800 | 8 859 |
| wall s (whole test: setup, two judges of 138 240 cells, the build) | 295 | 242 | 836 | 861 |
| container CPU s (harness + bots + server) | 282 | 239 | 219 | 240 |
| container peak MB | 666 | 619 | 317 | 315 |
| the Rust host alone (bots + simulated server): peak RSS MB / CPU s | | | 219 / 138 | 231 / 153 |

Work is equal within the JS's own spread (the pit to the second, placed and wrong cells inside the JS range); the pit throughput gap of section 8
(0.6-0.7) was the interim glue. Memory is about half; CPU 15 % lower for the whole container. The wall time is the harness: ~311 000 RCON commands
of the two judges, each answered between simulator ticks (one paced tick at x20 each, 17 000 game s of the run), where front.js answers in
process (harness-clock.md question 2).

**Real test worlds** (fabric 1.21.1, a new world of the plan seed per run, scripts/bot/work_ab.sh, worlds 6 and 8, alternating runtimes):
build_t Rust 5 / 6 PASS (123-135 s; one FAIL at 210 s: the barrel's contents 28,89,28 parked "no stance reaches it", rejected way 12, blocked 7,
the barrel's top under birch leaves, one bot idle at 35,89,31), JS 6 / 6 PASS (135-183 s); mine_b Rust 2 / 2 PASS (124 / 125 s), JS 2 / 2 PASS
(137 / 137 s). With the crews part's 3 / 3 the Rust build_t stands at 8 / 9 against the JS's 10 / 10 on real worlds: not distinguishable at this
count (Fisher p = 0.47) and the failure is a claim situation the JS can reach too (the claim is L4-exact: section 7); open (section 9).

The crews2 recordings are in the shared corpus since the integration (BOT-RUST-v1 section 8).

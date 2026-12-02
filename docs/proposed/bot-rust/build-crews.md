# BOT-RUST build crews: the survival builder (src/build) in Rust, its parity checks, and what is left

`TASK-20261201-087`, stage 3, part "build crews" (docs/proposed/BOT-RUST-v1.md section 5). The data model (Target, recipes, the temp ledger, the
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
job's clock reads in order, the answer, its log lines and the 21 state digests after it (corpus.md section 2.7). tests/build_crew_l4.rs builds a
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

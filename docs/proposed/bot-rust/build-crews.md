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
| src/build/drive.js, src/work/service/construct.js, the construct job in the host, remote.js createConstruct | `build/drive.rs`, `host/service` | in progress (section 5) |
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

## 5. In progress / open

- drive.rs (the bot's loop over the job, the mover, supply, pool, items, pauses), the real `JobBot` and `MoverHooks`, the construct job in the
  host (`create_construct`, a job unit as a brain kind), remote.js createConstruct, and the A/B (build_t on the simulator and a test world, the
  8-bot iron farm on the simulator): a helper's branch, merged when its tests pass.
- L4 of the crew: FORMAT 7 (work bot part 3) does not record the crew's decisions. A FORMAT 8 would record, per bot, each claim's inputs that the
  corpus lacks (the job's state at the claim is shared by the crew and changed by the other bots; the claim reads `Date.now` for its scan budget)
  and its result, so that the Rust claim can be run on the recorded world and job state; not started.
- The orchestrator's decision that work jobs run on worker.rs's loop: the JS construct job is a drive loop per bot, only its pit phase is a worker
  job; the port keeps that structure (question in the return).

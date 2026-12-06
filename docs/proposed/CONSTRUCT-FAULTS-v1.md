# CONSTRUCT-FAULTS-v1: why the survival builder fails on the one-chunk CI sample

> **Status 2026-12-06 (TASK-092, branch `t092-plan-order`, not on main):** the build order is not the bottleneck. A constraint order with counterexample repair judged by a dry build on the Rust server cut order faults on CI-build from 202 to about 71, and a partial order in the claim loop placed 38 % more blocks, but the wrong count at minute 14 did not improve (960 builder alone, 910 best with access columns). A time ledger shows walking is 62 % of bot time and climbing plus descending about half of all of it; the claim loop never chooses a stance on an access column (0 of 82 climbs). The proposal of section 4 (per-area tours) is therefore the next step: `REMAINING-WORK-20261206.md` item A1. Section 3 D's placeholder: the simulator part of this analysis was never written; the Rust server's own state is in `FABRIC-ENGINE-v1.md`.

The owner's `tests/fixtures/CI-build.litematic` (16 x 320 x 16, 1 899 cells to place, 77 item types, one portal, 23 filled containers) run on flat ground with 8 bots, once per
runtime, on 2026-12-03 (TASK-20261203-088), with the faults sorted by origin.

## 1. Run

The JS column is the last comparison run: it only confirmed that the faults came over with the port. Every fault of section 2 was visible within the first minutes; the hour added counts, not causes.

`scripts/t26/up.sh N --new --flat --seed 88088`, `build_t.js LITEMATIC=/app/tests/fixtures/CI-build.litematic FLAT=1 BOTS=8 LIMIT_MIN=60`, box 32,-60,0.
Logs: `/mnt/data/forgeaip-play/t26/out/t088/ci-{rust,js}.log`. One run per runtime: differences below the size of the numbers themselves are not conclusive.

| | Rust (world 8) | JS (world 7) |
|---|---|---|
| wrong cells of the box (untouched site 1 899) | 1 058 | 1 055 |
| of those, tall scaffolding column never built | 320 | 324 |
| end | time limit | time limit |
| bot time walking / placing / supply trips / waiting for a crew member (minute 53) | 65 / 2.4 / 11 / 13 % | 70 / 2 / 9 / 15 % |
| temporary blocks placed / removed | 11 662 / 11 539 | 13 824 / 13 797 |
| temporary blocks standing after the 10 min wrap-up | 11 | 36 (18 in no ledger) |
| supply trips | 134 | 116 |
| containers with wrong contents | 22 of 23 | 22 of 23 |

## 2. The owner's five faults: cause in the code

All lines are in `rust/aipbot/src/build/`. The JS builder is frozen (owner 2026-12-03) and is not a place to fix any of this.

| # | Fault | Cause | Earlier instruction and what became of it |
|---|---|---|---|
| 1 | 8 bots in one chunk | `Job::sector_of` / `plan_sectors` (`job/stage.rs:1286,1340`) cut one area per bot, so the only limit, `PER_SECTOR = 2` per area (`job.rs:33`, `job/claim.rs:515`), never binds; areas of 4 x 8 are smaller than one stance's reach; `claim_next`, untemp and ignite claims do not check it | 2026-11-23 "an upper limit on how many bots can work simultaneously per area", "two bots are enough" for one chunk: implemented so that it cannot act |
| 2 | temporary blocks stay | no age limit in the ledger; a block is due only at its placer's next step (`drive/temps.rs:58`, `drive/run.rs:109`); other bots see it within 24 blocks (`job/claim.rs:441`); routes may cross another bot's temporaries and then forbid their removal; "skipped" retries for ever; a survey re-registers unknown pumpkins as the pit's and orphans them (`job/stage.rs:208`) | 2026-11-23 / 25: break at once, none left; 2026-12-03: nothing older than 30 s. No age rule exists |
| 3 | place one, go down; repeated trips; high work first | a claim is one seed cell and one stance, chosen greedily; the step ends and `release` takes the column down unless the next stance is on the same column; `claim_next` (`job/claim.rs:1495`) never steps onto a temporary block; stances are ranked by cells in reach, not cells that can be clicked (batch 2.1 of 4.8); bills are per area while claims are not (67 of 149 trips returned nothing); `WINDOW = 7` (`job.rs:28`) lets work rise past stuck low cells | 2026-11-12..25: router writes every command, everything in reach, whole area's materials, maximal runs. The builder never calls the router; no per-bot plan exists. The blocks need only 98 inventory slots |
| 4 | broken blocks left | block updates are watched only for temporaries; a wrong cell is noticed only by a survey (`resurvey`, `job/stage.rs:12`), which needs no claim held for 180 s (`exhausted`, `job/stage.rs:1123`) and with 8 bots rarely happens; parked after 60 s without a stance | 2026-11-22 / 25: change course at once, repair: only a bot's own dig is re-queued |
| 5 | white line above unfinished cells | the line is the scheduling window's frontier (`frontier_now`, `job/stage.rs:453`), which skips parked cells, cells with no stance for 15 s and a tile's lowest after 180 s; broken cells have no task and are invisible to it; "right x/y" updates only at a survey | 2026-11-09: completion check does not work. No layer gate exists |

## 3. Faults by origin

**A. From the Rust migration** (Fabric 1.21.1 default since 2026-12-03)

- **A Litematica build cannot be started from a Rust console**: `createBuildFromPlacement` answers 501 (`src/work/service/remote.js:536`) and it is the only route (`web/routes/jobs.js`). The survival server is on Rust. `createBuild`, repair, delete, assign, supply, stored structures and Syncmatica list / preview / stock are 501 too.
- Paused construct jobs cannot resume; build and pit jobs are lost on a host restart; no travel through a portal gate.
- The five faults of section 2 are **not** from the migration: the port copied the design, and the frozen JS builder did the same on the same seed.

**B. Known before, unresolved, both runtimes**

Temporary blocks left; parked "no stance" cells; no clean finish of any larger build; contents of containers mostly unset (they come after every block); `place_c` (station builder) never passes; see BUILD-v2.

**C. Found with this sample**

- Gravity blocks are lost or fall: sand placed before its support (out of stock after 3 lost, both runtimes), the anvil column fell onto rails.
- The harness line `[temps] over two: 0 bot-seconds` reads the pit's registry (`svc.temps`), not the build ledger, which measured 5 404 (Rust) and 7 152 (JS) s. The line is false for build tests.
- JS left 18 temporary blocks that no ledger holds (x 8, z -2, far from the box).
- A jukebox's record is never inserted (`has_record` is treated as derived, `state.js:21`), so such a cell cannot fail the judge.

**D. Simulator**

Not written (see the status note at the top of this page): the Rust server as it is now is described in `FABRIC-ENGINE-v1.md` and `fabric-engine/dt.md`.

## 4. What would remove them (proposal, not built)

More patches on the claim loop will not do it: faults 1, 3 and most of 2 follow from "greedy seed, one stance, tear down". The design needed is a plan made before moving:

1. Per bot an ordered tour of stations over a fixed cell list (bottom-up by support, gravity and attachment order), each station scored by cells it can really click; the column stays until the tour leaves it. `rust/aipbot/src/work/builder/{order,plan,stations,posts}.rs` already has parts of this.
2. Crew size by footprint (about one bot per 8 x 8 columns, an estimate) and a minimum distance between stations; spare bots supply or stay out.
3. One supply trip per tour, for exactly its list.
4. A temporary block older than 30 s that is not under its placer's feet is a fault: due at once, no route may lean on another bot's temporaries.
5. The world is the truth: every block update in the box re-checks its cell; the display's line is the lowest unfinished cell.

The measures that must hold on this sample before any larger build: temporaries per placed block, share of time walking, oldest temporary, trips per bot, wrong cells.

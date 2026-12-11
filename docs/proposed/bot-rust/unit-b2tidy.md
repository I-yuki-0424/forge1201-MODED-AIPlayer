# Unit B2TIDY: the build's tidy pass leaves natural terrain alone

After a build, the tidy pass now removes only stray blocks inside the blueprint box and blocks on cells that were empty (air or fluid) before the crew's first unit. Natural terrain round the site is no longer dug up.

## Cause (evidence)

- Earlier evidence: `/mnt/data/forgeaip-play/t26/out/b2-gap-placeb-mineb.md`, section "pb5 and s007".
- The rule: `plan::extras_of` (`rust/aipbot/src/work/builder/plan.rs`) counts as "left behind" every Solid/Partial block that is not a blueprint block. Its range is 6 cells round the box, from `ground_top + 1` to the box top + 6.
- How `BuildWorker::sweep` (`job.rs`) uses it: up to 20 rounds, mining 40 blocks per round, with a walk for each block.
- What place_b clears: a 2-cell margin. On a slope, the hillside left outside that margin (grass, dirt, stone, leaves) counts as extras.
- The baseline sweep `sweep-b2tidy-base` (main 2b2e9f6d, `BUILD_TRACE=1`) shows this:
  - pb5 / pb5z: tidy round 1 finds 1594 extras. At round 20, 843 are left. The bot digs a cliff, falls into its own hole and dies ("hit the ground too hard").
  - s007z (seed 489169472714242692, spawn 0,0): 1520 extras, 941 still left at round 15, test timeout with match=true.
  - The passing lines spend 1000-1800 game s tidying hillside: pb4 755 extras, s003 1507, s004 518, s010 547, pb6 377, pb7 466.
- What the tidy is meant to remove:
  - LESSONS.md "Tidy": leftovers on the deck and above the top.
  - build.js `extrasOf`: "temporary blocks left behind".
  - What place_b grades as match (`scripts/t26/place_b.js:47`): `execute if blocks` over the box only, air included. So only the box must be exact.
  - build_t's own end scan counts only "cells that hold one now and did not before" (`build_t.js:239`). This unit uses the same rule.

## The change

- `plan.rs`:
  - `in_box` (new).
  - `tidy_ground`: the cells of `extras_of`'s range outside the box that are Solid, Partial or not loaded.
  - `tidy_extras`: keeps every extra inside the box. Outside the box it keeps only extras whose cell is not in that ground. With no ground taken, it keeps none outside the box.
  - `extras_of` itself is unchanged, so the JS-fixture check in `tests/builder_l3.rs` still holds.
- `job.rs`:
  - `Core.ground` and `Shared::note_ground`: the ground is taken once per job, at the start of the first `run_unit` or `idle` whose bot has the box's middle loaded. It is taken before anything is placed.
  - `sweep` filters the extras through `tidy_extras`. A `BUILD_TRACE` line says how many extras were left alone.
- Fail-closed rule: a cell that was not loaded when the ground was taken counts as ground, so it is never dug outside the box.
- Unit test: `work::builder::plan::tidy_tests::tidy_leaves_natural_ground_alone`. A natural slope stays. Two crew blocks in the margin and one stray in the box are taken.

## A/B on equal seeds (Rust server, sweeps on the PC, plan `/mnt/data/forgeaip-play/t26/out/b2tidy-plan.txt`)

Before = `sweep-b2tidy-base` (main 2b2e9f6d). After = `sweep-b2tidy-after` (abce0d12). Both runs used `BUILD_TRACE=1`.

| line | test | before | after |
|---|---|---|---|
| pb5 (auto) / pb5z (0,0) | place_b | died (fall), 20 tidy rounds, 843 left, 1436 game s | **pass**, 74 game s, 1594 extras left alone |
| s007z (0,0) | place_b | timeout (match=true), 15 rounds, 941 left, 1816 game s | **pass**, 70 game s |
| pb4, pbs003, pbs004, pbs010 | place_b | pass, 976-1520 game s | pass, 70 game s each |
| pb6, pb7 | place_b | pass, 400 / 570 game s | pass, 70 game s |
| pbs001, pbs009 | place_b | pass, 70 / 78 game s | pass, 70 game s (pbs001 [det] identical: no extras) |
| pa1, pa9, pas005 | place_a | 4/4 each | 4/4 each, [det] identical |
| pc | place_c | timeout (pre-existing) | timeout, [det] identical |
| bt | build_t | timeout (pre-existing), 7858 game s | see below |

- place_b: 8/11 before, **11/11 after**. The median game time went from 1232 s to 70 s.
- No new failure class appeared.
- In no place_b line did the tidy find a crew block outside the box: every extra was already in the ground. The crew's temporary blocks in these runs were already taken away by `build_with_temp`, or sat inside the box.

### build_t

- build_t's job goes through `create_build_job` as well (`host/service/builder.rs`). Its tidy never runs, because the build times out before every cell is placed.
- The "after" bt container was killed at the wall cap (exit 137, 1228 s) while the PC was loaded. Its log equals the baseline's apart from the timing lines (same progress at 119-120 min, `right 128890/138240`).
- To separate load from the change, base and after were run at the same time with CAP=45 (`sweep-b2tidy-bt0` on 2b2e9f6d, `sweep-b2tidy-bt1` on abce0d12):
  - Host CPU was equal: 1230 s for 6532 game s on base, 1228 s for 6587 game s after.
  - The line logs are identical over the shared length; bt1 only got further before the cap.
  - Both were cut at the cap on the loaded PC.
- build_t's timeout is pre-existing and unchanged by this unit.
- The bt logs carry no `[build]` trace lines, so whether its ground was taken was not observed.

## Open

- The half that still removes crew blocks outside the box is covered only by the unit test with a fake View. In every after line the filter dropped all extras as ground. place_c and build_t never reach the tidy (they time out on both commits). The first build that finishes with a temporary block outside the box should be checked with `BUILD_TRACE=1` (`tidy: N of M extras ... left alone` with N < M).
- A job re-created after a host restart (`host/service/resume.rs`) starts with no ground and retakes it. Temporary blocks standing at that moment then count as ground and are left outside the box. The ground is not saved with the job.
- The newest baseline `sweep-t095-exact` did not exist while this unit ran. `sweep-t095-base` had no summary, so its place_b lines were not checked.
- Docs that describe the old tidy: `docs/LESSONS.md` "Tidy" (line 218) and the `plan.rs` row of `docs/proposed/bot-rust/builder.md`. They were not edited here (shared files).
- `scripts/bot/test.sh` needs about 32 GB of `/mnt/data` for its debug target. Two agents running it at once fill the disk (ENOSPC, lost output).

- A temporary block that a bot places outside the box on a cell that was solid at the start (it dug the cell first) stays after the tidy.
- When the ground is taken, a bot far from the site sees the margin as unloaded, and the tidy then never digs outside the box. That is the safe side.
- place_c still times out on its CI seed. That is unrelated and the same before and after.

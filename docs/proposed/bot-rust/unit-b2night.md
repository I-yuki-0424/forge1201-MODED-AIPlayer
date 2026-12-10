# Unit B2NIGHT: the walker's night shelter in move_a (walled hole, dig in again, out at 24000)

The Rust walker's night shelter now digs in only where the hole is walled on all four sides, steps down into it before closing it, digs in again
when a reflex or a blast takes the bot out, and stays until 24000: on 16 move_a seeds on the Rust server, journey deaths fell from 18 to 8 and
passes rose from 45/64 to 55/64 (TASK-20261211-095, branch `b2night`).

## Cause (evidence)

- move_a (scripts/t26/move_a.js: 4 bots walk 2000 blocks on Normal, required 100 %) fails almost only by deaths on the journey. The baseline sweep
  sweep-b2b (main 952a5d08, 30 lines) had 87/120 passes, and nearly every failure was a death: skeleton/stray, zombie/husk, creeper, drowned, enderman.
- The NIGHT_TRACE=1 trace (commits 6bee4baf, 810c1460; printed to stderr only, so the bot does nothing differently) on sweep-b2night-d1
  (12 lines, 6bee4baf = main fa36159f + the trace) showed these night causes:
  - `can_dig_in` checked only the cells it dug. A hole next to a slope, a cave or a ditch was open on one side, so bots that "sheltered" there
    were shot all night by skeletons and strays or fought zombies in the hole (8 of the 16 first deaths in d1).
  - A bot that stood across a cell edge stayed on the rim when the cell under it was dug. It closed the "cover" over an empty hole and waited
    in the open.
  - A reflex (a creeper or zombie hit) cancelled the digging (`shelter: dig .. failed Some("cancelled")`, 11 times on the S bots alone). The
    walker then walked on through the night instead of digging in again.
  - `NIGHT_TO` was 23400. Undead start to burn only at about 23460 (`Level.isDay`), and one bot that left at 23419 was shot by a stray at 23475.
  - The bot ate in the hole only at food <= 14. Vanilla heals only from 18 food up, so a bot hurt in the evening stayed hurt all night.

## The change (rust/aipbot)

- `nav/shelter.rs`: `walled()`: the two cells the bot stands in at the bottom (three and two below the floor) must be solid on all four sides
  (`can_dig_in` requires it). Before it closes the hole, the bot `move_to`s the bottom cell and gives up with `not_down` if it cannot get there.
  While it waits, a bot that is no longer at the bottom leaves with `reason: "breached"`. It eats by the walker's own meal rule (`go::wants_meal`).
  `NIGHT_TO` is now 24000. The trace lines (`shelter: none/dig failed/in/out`) go through `env.say`.
- `nav/go.rs` `walk`: a breached shelter sends the walker back to dig in again. A shelter cancelled by a reflex makes the walker wait until the
  reflex lets go (at most 15 s), then dig in again where the bot is, at most six times a walk. This is the walker deciding a remedy for its own
  step. The instruction layer does not retry.
- `host/service/brain.rs`, `work/bot/env.rs`: the trace hooks. `tests/nav_l3.rs`: the expectation follows the new `NIGHT_TO`.

A first version (4d2488ea, sweep-b2night-a1, 16 lines) did not yet step down from the rim or dig in again after a cancelled dig. It got 41/64,
with more zombie and skeleton deaths than the baseline. The two fixes in 7b995722 address exactly those deaths.

## A/B on equal seeds (Rust server, move_a, CAP=60, NIGHT_TRACE=1, all lines on the PC; runs are deterministic)

Before: 6bee4baf (the trace commit only; sweep-b2night-d1 for 12 lines, sweep-b2night-b0 for s000/s002/s004/s011). After: HEAD 7b995722
(sweep-b2night-a2: 13 lines finished before it was stopped; sweep-b2night-e1: the other 3 lines, s007/s018/m5).

| line | before | failures before | after | failures after |
|---|---|---|---|---|
| move_a-s000 | 4/4 | | 4/4 | |
| move_a-s001 | 3/4 | creeper | 4/4 | |
| move_a-s002 | 3/4 | drowned trident | 3/4 | drowned trident (day, in water) |
| move_a-s004 | 4/4 | | 3/4 | enderman |
| move_a-s005 | 2/4 | drowned trident, skeleton x2 | 2/4 | drowned trident (day), skeleton x2 |
| move_a-s007 | 3/4 | spider x8 | 4/4 | |
| move_a-s008 | 1/4 | skeleton, drowned trident, drowned trident x5 | 1/4 | drowned x2 (water), drowned trident, drowned trident x4 |
| move_a-s009 | 4/4 | | 4/4 | |
| move_a-s010 | 2/4 | skeleton, drowned (water) | 4/4 | |
| move_a-s011 | 3/4 | skeleton | 4/4 | |
| move_a-s013 | 3/4 | skeleton x3 | 3/4 | drowned trident x3 (day 2491-5978) |
| move_a-s018 | 3/4 | skeleton | 4/4 | |
| move_a-s019 | 3/4 | drowned trident x3 | 4/4 | |
| move_a-s022 | 3/4 | timeout (walk step x4) | 3/4 | timeout (same) |
| real-mva-m3 | 2/4 | stray, enderman x5 | 4/4 | |
| real-mva-m5 | 2/4 | drowned (water), creeper | 4/4 | |
| **total** | **45/64 (70 %)** | **18 deaths, 1 timeout** | **55/64 (86 %)** | **8 deaths, 1 timeout** |

Deaths by class, before → after: skeleton/stray 7 → 1, creeper 2 → 0, spider 1 → 0, enderman 1 → 1, drowned trident 5 → 5, drowned in
water 2 → 1. No new failure class appears. The one timeout (s022 MvN0) is the same before and after. The trace also shows the cost:
`shelter: none` and `dig .. failed unreachable` are much more frequent now (the walled rule rejects many cells), and on those nights the bot
walks on as before.

## Open points

- The deaths left are mostly drowned with tridents **by day** near water (s002, s005, s013 at day 2491-5978; s008). The night shelter does not
  cover them. They belong to the reflex in water (unit B2FIGHT's `Away` swim) and to the route's water crossings, not to this unit.
- s004 MvE0 has a new enderman death, a single case in a class the baseline already had.
- On nights where no walled cell is found, the bot still walks through the night. A search over more cells or a short pillar is the next step.
  This unit did not try it (no new designs).
- Not yet checked: the other B2 tests (the walker's shelter runs only on move_* journeys at night), a full-plan sweep, and the real-server rate
  (the coordinator's single real run).

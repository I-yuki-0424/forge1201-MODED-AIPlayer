# MS bench: builder throughput on the owner's main storage, on the Rust server (TASK-20261212-097, 2026-12-12)

`scripts/sim/msbench.sh` runs `build_t.js` on a superflat world of the Rust server with the owner's 369 x 57 x 369 main storage blueprint and prints ONE line: blocks placed per bot-minute of game time.
Every builder change from now on is judged by that number (target 25; the last real run, 12 bots, 211 minutes: 0.66).

## What it measures

`rate = stats.placed / (bots x game minutes)`, both from the build job's last `[progress]` line (`build_t.js` prints one more when the time is up, with `gameMs`, the exact game milliseconds since the job started).
`stats.placed` is the builder's own count of placements (the real run's 0.66 is 1 676 placed / (12 x 211 min)); the judge is off (`JUDGE=0`, as in the real run), so a placement is not
checked cell by cell. `right` is the builder's count of cells already right, air included (7 460 527 of 7 761 177 after the survey, with nothing built: the same number as in the real run).
`trip_s idle_s walk_s climb_s place_s` are the job's `time` table, bot-seconds summed over the crew (`walk` = level + downhill, `climb` = uphill, `trip` = going to the chest and back with materials).
The rest of the line: `wall_s` of the container, `speed` = game minutes per wall minute, `state` (`done` = GAME_MIN reached, `finished` = the job ended itself, `capped` = the wall cap killed it, `ended` = it stopped before GAME_MIN).

## How to run

```bash
export MS_LITEMATIC=/mnt/data/forgeaip-play/msbuild/app/msb/mainstorage.litematic   # the owner's file: NOT in the repository (it is public); unset = a clear error, exit 2
BOTS=12 GAME_MIN=30 CAP=25 scripts/sim/msbench.sh                                   # the whole blueprint
BOTS=12 GAME_MIN=30 REGION=138,0,138,233,56,233 scripts/sim/msbench.sh              # a 96 x 57 x 96 box of it: finishes in 20 wall minutes
```

Options (header of the script): `BOTS` 1..64, `GAME_MIN`, `REGION=x0,y0,z0,x1,y1,z1` (blueprint cells, cut by `scripts/sim/msb_crop.js`, checked cell by cell against the original),
`CAP` wall minutes, `CI_CPUS` (2) and `CI_MEM` (4 GB + 0.25 GB per bot), `MS_VIEW` (32), `BENCH_ENV="SIM_FAST=1 ..."`. Exit 0 = GAME_MIN reached (or the job finished), 1 = crashed, 2 = bad setup,
4 = stopped before GAME_MIN (wall cap or the harness's wall guard), 75 = a run with this BOTS and REGION is going.

How it works: the script makes a snapshot commit of THIS working tree (tracked and untracked files; nothing is pushed, no branch is made, only `refs/msbench/<tag>`), fetches it into its own clone
`/mnt/data/forgeaip-play/simci/repo-msbench`, and calls `scripts/sim/ci.sh` with a one-line plan (own CI home `t26/out/msbench/ci-<key>`, the world `t26/out/msbench/worlds/88088`: the level.dat of
the CI's flat world, no region files, the Rust server generates the flat chunks). So `ci.sh` builds the server and the host binary of that tree and runs the test in its container, as for any commit.
The log is `t26/out/simci-<id>/msbench-fixed.log`. Runs with different BOTS or REGION may go side by side (one tree: do not edit it between their starts). The first run builds both binaries (about 5 minutes).
Nothing of `scripts/t26/` is started and no container but the bench's own is touched.

Harness changes this needed (JS harness only): `build_t.js` takes `REGION`, up to 64 bots (names `x12`..`x63` after the twelve letters), and prints the final progress line (`MSBENCH=1`);
`lib.js` `budget()` takes `BUDGET_WALL_X` (default 1: no change for the other tests): its wall guard is the limit in WALL minutes, so a simulated server slower than real time (50 bots: 0.7x) stopped
`LIMIT_MIN=30` at 21 game minutes; the bench sets 20 and the container's wall cap is the bound.

## Baseline (commit of this branch on `ms-build`, 2026-12-12, host load average about 33 on 12 cores from other jobs, 2-3 bench runs side by side with 2 cpus each)

Rebased on main (compact chest stock layout, supply stock index, survey memory), whole blueprint, 30 game minutes asked, cap 25 wall minutes, host load about 28, `TOURS=0` (the real run's setting):

```
MSBENCH bots=1 game_min=30.0 placed=354 right=7460895 rate=11.80 trip_s=9 idle_s=0 walk_s=874 climb_s=110 place_s=241 wall_s=764 speed=2.36 state=done
MSBENCH bots=12 game_min=25.6 placed=1140 right=7460527 rate=3.71 trip_s=1831 idle_s=2341 walk_s=5893 climb_s=1828 place_s=1003 wall_s=1530 speed=1.00 state=capped
MSBENCH bots=50 game_min=13.3 placed=996 right=7460527 rate=1.49 trip_s=13435 idle_s=435 walk_s=2367 climb_s=1258 place_s=722 wall_s=1531 speed=0.52 state=capped
```

(`right` is the survey's count and does not grow in a run without the judge; `placed` is the builder's own count.) Target 25; the real 12-bot run 0.66 over 211 minutes (0.30 at 22 minutes).
Shares of bot time (sum of bot-seconds = bots x game seconds; the rest is time the table does not name: digging, claiming, waiting for a turn at the materials, which the `pauses` line counts):
1 bot: walk 49 %, place 13 %, climb 6 %, trip 0.5 %. 12 bots: walk 32 %, idle 13 %, trip 10 %, climb 10 %, place 5 %. 50 bots: trip 34 %, walk 6 %, climb 3 %, place 2 %, idle 1 %
(only 46 % of the time is named: at 50 bots most of the rest is the wait for a turn at the materials, 136 pauses of 75 s in the first 11 minutes of the earlier 12-bot line).
Speed of the simulated server with the host: 1 bot 2.36, 12 bots 1.0, 50 bots 0.52 game minutes per wall minute (2 cpus, a loaded machine): 50 bots do not reach 30 game minutes in 25 wall minutes.

The bench's default (tours on, the builder as shipped; the script no longer passes `TOURS=0`; the tree is the same builder code as above):

```
MSBENCH bots=1 game_min=30.0 placed=354 right=7460895 rate=11.80 trip_s=9 idle_s=0 walk_s=874 climb_s=110 place_s=241 wall_s=450 speed=4.00 state=done
MSBENCH bots=12 game_min=30.0 placed=1084 right=7460527 rate=3.01 trip_s=1031 idle_s=2898 walk_s=9041 climb_s=1945 place_s=935 wall_s=1300 speed=1.38 state=done
MSBENCH bots=50 game_min=15.5 placed=1528 right=7460527 rate=1.98 trip_s=16495 idle_s=798 walk_s=4061 climb_s=1595 place_s=1082 wall_s=1530 speed=0.61 state=capped
```

One bot is identical with and without tours (same numbers, only `wall_s` differs: the run is repeatable; one bot has no tour to share). 12 bots: walk 42 %, idle 13 %, climb 9 %, trip 5 %, place 4 % of 21 600 bot-seconds
(12 bots place 3.0 per bot-minute, one bot 11.8: the crew loses three quarters of the per-bot rate to walking and idling). 50 bots: trip 35 %, walk 9 %, climb 3 %, place 2 %, idle 2 % (cap at 15.5 game minutes).
Where the time goes, in short: 1 bot walks (49 %); 12 bots walk and idle; 50 bots queue at the chest/materials (trip + unnamed waits ~ 80 %). The rate falls with the crew size
(11.8 -> 3.0 -> 2.0) because of the shared supply, not because of the server.

The runs are repeatable: two runs of `BOTS=2 REGION=138,0,138,185,56,185 GAME_MIN=6` give the same `[det] 7d9901cccd6b1167` and the same numbers; only `wall_s` differs. (The identical 12-bot
trajectory also came out twice, at 21 game minutes: `placed=0`.)

The real run's curve for comparison (12 bots, `full.log`, same blueprint, same chest, `packed_mud`): placed 0 at 12 min, 78 at 22, 164 at 33, 278 at 43, 370 at 63, 837 at 113, 1 676 at 211 (rate 0.30, 0.41, 0.54, 0.49, 0.62, 0.66).

## Reading the numbers

- **The sim reproduces the real start.** Survey result (right 7 460 527 / 7 761 177), chest place (29 -60 -3), 12 332 stacks, the first 15-20 minutes with `placed = 0` and mostly trips and idling, and the
  list of out-of-stock items (observer, sticky_piston, note_block, repeater, chest, dropper, powered_rail ...) are the real run's. The 12-bot sim (7 placed at 28 min against the real 164 at 33) is slower
  than the real run, not faster: the bench is not flattering the builder.
- **A whole-blueprint run of 30 game minutes with 1 or 12 bots measures the start-up only** (placed 0..7): trips to the chest take 40-70 % of the crew's time (1 bot 71 %, 12 bots 44 %, 50 bots 43 %). Use `REGION` for a steady-state number
  (12 bots, 96 x 57 x 96: 2.47), the whole blueprint with 50 bots (1.8-1.9), or a long whole run (hours of game time) for the end-to-end number.
- **Top builder leads visible in these logs** (builder side, not fixed here): most of the 300 650 tasks are parked `out of stock` / `missing_item` although the 246 shulker boxes hold 313 803 items
  (the real run's `outOfStock` list is the same); `trip_s` is the largest share of every whole-blueprint line.

## Can the Rust server run 50 bots? Speed and blockers

Yes. 50 bots on the whole blueprint run in one container: rss of the host about 1.05 GB after 21 game minutes (the container was given 17 GB), 524 567 chunk packets and 23 MB of packets out, no crash, no OOM.
The speed is the limit: game minutes per wall minute (host overloaded, so these are the slow end):

| bots | region | game min per wall min |
| --- | --- | --- |
| 1 | whole | 1.9 |
| 2 | 48 x 57 x 48 | 1.1-1.3 |
| 12 | whole | 0.7-1.0 |
| 12 | 96 x 57 x 96 | 1.5 |
| 50 | whole | 0.66-0.78 |

So 30 game minutes of 50 bots take about 45 wall minutes; the 20-wall-minute budget of the brief reaches 16 game minutes with 50 bots and 20 with 12.

Blockers found and what was done:

1. **View distance (harness, fixed).** `ci.sh`'s `SIM_VIEW=10` shows a bot 160 blocks: `build_t` finds no place for the chest of a 369-block site (`no place for the chest`, or `not loaded` on the first `setblock`). The real run had
   `AIPBOT_VIEW_DISTANCE=32` and a server that sent that far; the bench sets `SIM_VIEW=32` (`MS_VIEW`).
2. **Wall guard of `T.budget` (harness, fixed)** as above.
3. **Shared clone race (harness, fixed).** Two bench runs fetch into one clone: `ci.sh`'s own `git fetch --prune` raced (`cannot lock ref`). The script holds a lock until `ci.sh` has printed its start line.
4. **Not blockers, differences from the real server.** The simulated `forceload add` has no limit of 256 chunks (the real server refuses 676; the real run force-loaded in parts by hand). The temp scan before the build
   reports 9.5 M cells `not loaded` in the sim against 33 k in the real run (informational only; the survey itself matches the real run exactly: probably sections of pure air that the bot does not count as loaded: not looked into).
5. **Server or bot side, found and NOT fixed:** none stops the run. `bots=50` shows `lag max 293 ms` of the harness event loop, `34.9 M search nodes`, 3 945 bot ticks that were thinking; the only per-tick cost
   above 1 game minute per wall minute is the host (cpu 1 126 s in 1 888 s wall). A faster bench needs host speed (the survey of 7.7 M cells and the 50-bot planning), not the server.

Never started: any `scripts/t26/*` world, any other container (`docker ps` is untouched; the containers are named `sim-ci-<id>-msb...-msbench`).

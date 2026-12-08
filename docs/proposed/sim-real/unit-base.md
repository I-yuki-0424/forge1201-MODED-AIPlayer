# Simulated runs against the real results on disk (TASK-20261208-094, unit base, 2026-12-08)

How far `aipbot sim serve` already agrees with T26 and CI runs on real servers, on the same seeds and commits, without changing bot or server code.

## Bottom line

- With two environment workarounds (below), `move_a` and `mine_a` on a simulated world behave much like the real runs: pass times of a 2000-block journey are close, and mining step times of bots that start in the same place are close (one bot almost to the second).
- `move_a` pass rates are close at 60363868 (6/8 simulated, 5/8 real) and fights with hostiles are as frequent (249 against 237), but the simulated bots died less there (1 against 7). At 2c9b14fb the simulation had 10 deaths. One run per seed on each side, and the simulation's own outcome moves with small input changes, so single trials cannot be compared.
- Without the workarounds the simulated server cannot run a T26 test on a new seed at all: a chunk that is not ready when first wanted is never sent (D1).
- The simulated CI's `move_a` never reaches night (D6).

## How the runs were made

`scripts/sim/seed_run.sh LABEL REF "name test seed x,z [NAME=value ...]"...` runs one T26 test per line through `scripts/sim/ci.sh` (new `PLAN`, `CI_CPUS`, `CI_MEM` overrides)
with the test's own defaults (`move_a` DIST=2000 LIMIT_MIN=90, `mine_a` 60 per item). No region cache and no real server: the world is a `level.dat` holding the seed plus an empty
region folder, and the Rust server generates the chunks. `scripts/sim/seed_probe.js` wraps the test (start time, a status line per game minute, forceload around teleports).

| setting | real | simulated | why |
|---|---|---|---|
| world spawn | server's | `spawn` of the real result JSON (a bot position, within the spawn radius) | the Rust server computes no spawn |
| day time at test start | not recorded; a new world, about 0-2000 | `START_TIME=1500` (estimate) | the simulated server starts at 6000 |
| view / simulation distance | 10 / 8 | `SIM_VIEW=4` (the default; `8` tried) | wall time |
| chunk generation | worker threads | `SIM_GEN_RADIUS=view+1 SIM_GEN_PER_TICK=1000` | workaround for D1 |
| teleport into new terrain | chunks follow | target's view square forceloaded first | workaround for D1 |

The probe is not passive: it sets the time, forceloads around teleports and gives hostiles Luck once a game minute (to count them).
The generated world is the real one as far as checked: arrival cells are identical (seed w2: E `1895,64,-23`, W `-2104,70`), and the mine_a bot of seed 7537244530522855402 that starts at the spawn takes nearly the same time at every step.

Runs are capped at 9 wall minutes (foreground limit). `move_a` with hostiles ran at about 55 ticks/s (under 3x real time) with two worlds at once, `mine_a` at about 100.
Both commits (60363868, 2c9b14fb) built; 20d62dff was not needed. Logs: `/mnt/data/forgeaip-play/t26/out/simci-1208-*-t094-*`.

## move_a at 60363868, Normal (real: `b2/ab-move_a-1208-0412`, arm A)

Simulated: `t094-full` (seed w2) and `t094-w3`, view 4. `sec` is game seconds.

| seed / bot | real verdict | real sec | real deaths | sim verdict | sim sec | sim deaths |
|---|---|---|---|---|---|---|
| -1273358801984586228 E | pass | 1304 | 0 | pass | 1341 | 0 |
| -1273358801984586228 W | pass | 1331 | 0 | pass | 1263 | 0 |
| -1273358801984586228 S | pass | 1336 | 0 | **fail** `stuck` (1258 left) | 1389 | 1 |
| -1273358801984586228 N | **fail** `stuck` | 1389 | 4 (skeleton, 3 zombie) | pass | 1349 | 0 |
| -8034250419589610173 S | pass | 1249 | 0 | pass | 1448 | 0 |
| -8034250419589610173 E | pass | 1490 | 0 | **fail** `stuck` (180 left, in water) | 1378 | 0 |
| -8034250419589610173 N | **fail** `stuck` | 1272 | 2 (creeper, zombie) | pass | 1521 | 0 |
| -8034250419589610173 W | **fail** `stuck` | 1475 | 1 (creeper) | pass | 1463 | 0 |
| **total** | **5/8** | mean of passes 1342 | **7** | **6/8** | mean of passes 1398 | **1** |

Single trials: the same harness and settings twice gave the same positions and health at the same game ages (`t094-mn`, `t094-full`), but a change in the probe alone changed who died
(seed w2's S bot is alive at day time 19500 in `t094-mva2` and dead by then in `t094-full`). So "3 of 8 trials agree" says little; compare rates over several runs.

Fights, counted as `reflex fight` starts in the completed logs:

| seed | real E / W / S / N | real total | sim E / W / S / N | sim total |
|---|---|---|---|---|
| -1273358801984586228 | 0 / 66 / 13 / 32 | 111 | 4 / 7 / 79 / 16 | 106 |
| -8034250419589610173 | 32 / 60 / 17 / 17 | 126 | 4 / 3 / 33 / 103 | 143 |

Real timing: both tests started at 19:18:13 UTC (result file time less `sec`), seconds after `up.sh` ended, so a start near day time 1500 is plausible. With it, night is 575-1125 s into the test.
The real deaths came at 492, 981, 1000, 1016, 1089, 1115 and 1161 s: five inside that window, one before (a creeper) and one just after.

Night in the simulation (measured):

- Night comes within the test: from a start at 1500, day time 13000 is reached after 575 s of about 1300.
- Hostiles spawn: about 270 zombies, skeletons, creepers and spiders loaded with four spread bots (monster cap 4 x 70), the same at view 4 and 8. Counts *near* a bot are not visible (D4); the fight counts above are the measure of contact.
- Bots lose health and can die. Death causes are not in the simulated log.
- **The bots almost stop for the night** (from about 13000-14000 until about 23500-0) and walk on after dawn; seen on both seeds, view 4 and 8, and in a second night (`t094-night`, start at 12000).
- Peaceful control, same seed and settings (`t094-mva2`): no stop; N, W, E arrived after 769-803 s against 1263-1349 s with hostiles. A second seed (`t094-mn`) also walked on past 17000.
- The real passes (1249-1490 s) fit "walk, wait out the night, walk on" and not 770-800 s. That real bots also stop is an inference from the times: the real logs hold no positions over time.

## mine_a at 60363868, Peaceful (real: `b2/ab-mine_a-1208-0502`, arm A)

Steps: wood, cobblestone, coal, raw iron, raw gold, in game seconds. The real worlds ran at x2.0 and report wall seconds, so real values here are doubled.
Simulated: `t094-mn2`, view 4, cut at about 2600-2800 game seconds.

| seed / bot | same start? | real steps | real | sim steps | sim |
|---|---|---|---|---|---|
| -5453055785745549264 Mn1 | yes (spawn) | 18, **timeout 3606** | fail | 17, **cobblestone never ends** | cut, same hang |
| -5453055785745549264 Mn2 | no (D2) | 62, 56, 24, 170, gold `unreachable` | fail | none finished (in the sea) | cut |
| -5453055785745549264 Mn3 | no (D2) | 72, 68, 18, 328, 262 | pass | 42, 10, 17, 146, 382 | pass |
| -5453055785745549264 Mn4 | no (D2) | 20, 196, 306, 600, 188 | pass | 1354, 34, 19, iron `unreachable`, 749 | fail |
| 7537244530522855402 Mn1 | yes | 504, 8, 24, 96, 868 | pass | 488, 7, 23, 94, 856 | pass |
| 7537244530522855402 Mn2 | no (D2) | 52, 12, 22, 768, 56 | pass | 1594, 656, 52, 134, gold running | cut |
| 7537244530522855402 Mn3 | yes | 10, 8, 12, 720, 212 | pass | 15, 8, 20, 180, 485 | pass |
| 7537244530522855402 Mn4 | yes | 10, 54, 28, 200, 922 | pass | 8, 52, 49, 626, 1325 | pass |

All four trials with the same start agree (three passes and the cobblestone hang of seed w2's Mn1). No deaths on either side.

## move_a at 2c9b14fb (real: B1 suite `move_a-b1-1207-0358`, loaded machine, 1/12)

Simulated: `t094-b1`, view 4. "default" = no workaround (view 4, one generated chunk per tick), only `START_TIME`.

| seed / bot | real | sim with workaround | sim default |
|---|---|---|---|
| 6649491490570166268 S | `unreachable` 47 s, z=400 | pass 1309 s | not run |
| 6649491490570166268 W | `unreachable` 60 s, x=192 | pass 1234 s | not run |
| 6649491490570166268 N | `unreachable` 85 s, z=144 | `died` 564 s (1 death) | not run |
| 6649491490570166268 E | pass 1500 s | `stuck` 1208 s (3 deaths) | not run |
| -7660229588409645703 S | `unreachable` 21 s, z=144 | cut, 55 blocks short | `unreachable` 29 s, z=160 |
| -7660229588409645703 E | `unreachable` 42 s, x=176 | pass 1371 s | `unreachable` 35 s, x=128 |
| -7660229588409645703 N | `unreachable` 64 s, z=-48 | `died` 1231 s (3 deaths) | `unreachable` 44 s, z=-16 |
| -7660229588409645703 W | `died` 1285 s (2 deaths) | `died` 1265 s (3 deaths) | `unreachable` 65 s, x=-48 |
| -6377408348661883887 S, N, W, E | `unreachable` 29-85 s | none; cut at about 1260 s, 1480-1880 of 2000 walked, 0 deaths | not run |

- `unreachable` on a chunk border appears in the default run (4/4) and in no trial with the workaround.
- Deaths with the workaround: 4 on seed 6649491490570166268, 6 on -7660229588409645703, 0 on -6377408348661883887 (B1 real: 2, in the one failed trial that got past the first 90 s).
- The default run looks like B1 but for a different reason: in the simulation the chunk is **never** sent (D1); B1's explanation is chunks that came **late** on a loaded server, which the walker of 2c9b14fb did not wait for. The simulation cannot show a late chunk.
- The same signature appeared at 60363868 with default settings (`t094-smoke`, DIST=100: 4/4 `unreachable` at the edge of the first generated square).

## The other B1 suites (real only, not simulated here)

All at 2c9b14fb, from `t26/out/<test>-b1-1207-0358`.

| test | result | seed: trials | failures |
|---|---|---|---|
| `mine_a` | 10/12 | -2740052961514427966: 3/4; -566245095949971302: 3/4; 3652564942819552592: 4/4 | raw gold cancelled; wood and cobblestone timeout. No deaths |
| `mine_b` | 0/3 | -5394121754121179656; -6260910299219824153; 7429636410057809290 | Pit4 24 of 62 units done at 4821 s; Pit5 all 65 done at 2597 s but not passed; Pit6 43 of 66 at 4805 s with `deaths: 1486` as recorded |
| `move_b` | 2/3 | 6197580434362453401 pass; -2122723119857412842 fail; -3291770579207380707 pass | Cave5: the command said ok after 37 s, the trial failed |

## build_ci (live CI A4 against the Rust server, from files on disk; seed 88088)

| run | commit | wrong cells | placed | temporaries left | contents wrong |
|---|---|---|---|---|---|
| real `a4-first` (machine loaded) | 71a97106 | 781 | 2672 | 1 | 22 of 23 |
| sim `a2-int` | efc89f5f | 727 | 3123 | 0 | 23 of 23 |
| real `a4-after-b2` | c61ea975 | 774 | 3398 | 16 | 23 of 23 |
| sim `b2-nw` | 5f4413d6 | 727 | 3123 | 0 | 23 of 23 |

Same verdict (timeout) and about 6 % more wrong cells on the real server. The sim runs are of neighbouring commits, not the identical ones. Nothing was re-run.

## The plan.txt CI and night

| CI test | day time at start | ticks | day time at end | night? |
|---|---|---|---|---|
| `move_a` DIST=500 (d9a16531) | about 6000 | 6198 | about 12200 | no |
| `move_a` DIST=500 (efc89f5f, 5f4413d6) | about 6000 | 5970 | about 12000 | no |

The server starts at day time 6000 (`serve/mod.rs`, `day: 6000`) and the harness sets no time, so the CI's walk ends before 13000. Its seed's chunks are pre-generated (r=40), so D1 does not show there either.

## Disagreements and the most likely missing piece

"Tested" = shown by a run or control here; "code" = read in the source and consistent with the runs; "plausible" = an account nobody has checked.

| # | disagreement | missing piece | status |
|---|---|---|---|
| D1 | Bots on a new seed stop `unreachable` at the edge of the generated area | `sim_front.rs` `send_chunks` records a column as sent (and caches "no column") before the chunk exists, so it is never sent later. Still on main. Fix: mark only what was sent, and pace sending in ticks as vanilla does | tested (default against workaround) + code |
| D2 | `mine_a` bots whose corner is refused on the real server are put into the sea in the sim | `spreadplayers` (`serve/commands.rs`) teleports to the top of the exact cell: no liquid check, no random spread, no "could not spread" | tested (y=61 on the sea; real bots stayed at spawn) + code |
| D3 | Day time at the start: 6000 against a new world's 0-2000 | the server does not start a new world at 0 | code |
| D4 | The harness cannot see mobs: `execute if entity @e[type=zombie]` finds nothing | `targets()` returns players only. The probe counts with `effect give @e[type=K]` | tested + code |
| D5 | Real chunk lateness (B1's failures) cannot happen | generation costs no game time; no chunk send rate per tick | code; the effect on bots is plausible |
| D6 | The CI never reaches night; `mine_b`, place and build tests are Peaceful or short | `move_a` DIST=500 ends near 12000; set the time or lengthen the walk | tested from CI logs |
| D7 | Fewer deaths at 60363868 (1 against 7), not fewer fights (249 against 237) | chance (one run each); or the damage side of a fight: the bot's thinking and the network cost no game time in lockstep, so it reacts sooner than on a real server. Mobs per loaded chunk are denser at view 4 (the cap counts 289 chunks per player, 81-121 are loaded: about 2.4-3.6 times), which would raise deaths, not lower them | fights measured; the cause is plausible, not tested |
| D8 | Sim `stuck` in water 180 blocks short (w3 E); real passed | not examined (could be a bot fault the real run did not meet) | open |
| D9 | `build_ci`: about 6 % more wrong cells and 1-16 temporaries left on the real server | server lag and latency | plausible |

Not run or not covered: `move_b`, `mine_b`, `place_a`, `place_b`; `move_a` at view 10; repeated runs to measure the spread of either side. A bare world also needs `level.dat`:
the generator takes its seed when the server opens, before `SIM_SEED` arrives (code, not run).

## What would help most, in order

1. Fix D1 (and with it model chunk arrival in ticks, D5): without it a new seed needs the workaround.
2. D2, D3: small server changes that make the harness's start equal to the real one.
3. Speed: a full `move_a` world takes about 9 wall minutes; D7 needs several runs per seed on both sides to be decided.

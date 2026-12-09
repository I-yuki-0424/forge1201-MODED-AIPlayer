# B2 fitness: can B2 be debugged on the Rust server alone, at its top speed (TASK-20261208-094, 2026-12-10)

Measured answer: yes for the failure classes of all six B2 tests, with two limits: move_a runs at only about 1.2x real time per line, and the
rates of mine_b, mine_a and move_b need one real run on the same commit before they count, because the real B2 runs used older bot code.

## How it was measured

- `scripts/sim/sweep.sh` (unit-sweep.md) runs one line per container over every VPS core and the owner's PC (WSL2, 16 threads). The same
  line gives the same `[det]` hash on both hosts. One table comes out with rate, Wilson interval, failure classes and speed.
- Plan `/mnt/data/forgeaip-play/t26/out/b2plan-1210b.txt`: the 40 seeds of the real B2/B1 runs plus 112 drawn seeds, full T26 parameters,
  152 lines and about 560 bot trials.
- Real side: `/mnt/data/forgeaip-play/t26/out/real-b2.tsv` and `real-b2-summary.txt` (181 trials, runs of 12-07/08).
- Server fixes made for this check, all landed on main:
  - unit-speed: a per-seed generation cache;
  - unit-worldspawn: the vanilla initial spawn, exact on 48 seeds (before it, 0,0 often put the start in an ocean);
  - unit-unload: vanilla chunk tickets and entity-ticking range;
  - unit-r5fluid: fluid ticks scheduled during generation now flow.

## Result (sweep-b2b, commit 952a5d08, 152 lines in 4789 s wall: PC 100 lines, VPS 52)

| test | Rust server | real (B2-era runs) | failure classes, both sides | game/wall per line | verdict |
| --- | --- | --- | --- | --- | --- |
| move_a | 87/120, 72 % (64-80) | 34/56, 61 % without the B1 runs under load | deaths on the journey: skeleton, zombie, creeper, drowned | 1.2x | usable for classes; slow |
| move_b | 24/30, 80 % (63-90) | 7/12, 58 % | death, no sky, unreachable | 5.7x | usable; the real n is small |
| mine_a | 106/120, 88 % (81-93) | 46/60, 76 % | `unreachable` (wood, raw gold) | 3.3x | usable |
| mine_b | 21/30, 70 % (52-83) | 3/13, 23 % | timeout on coast and water pits, dirty layers, fall deaths | 28x | classes usable; the rate is not comparable (see below) |
| place_a | 64/64, 100 % | 16/16, 100 % | none | 1.4x | usable |
| place_b | 15/16, 94 % | 4/4, 100 % | one fall death in the tidy pass (a bot fault, b2-gap-placeb-mineb.md) | 15x | usable |

The real seeds checked line by line (`/mnt/data/forgeaip-play/t26/out/b2-gap-placeb-mineb.md`):

- **mine_b r6, t4, t6:** the same fault on both sides. r6 left 123 dirty layers on both; t4 left 69 real against 68 sim.
- **place_b pb6, pb7:** both pass on both sides.
- **mine_b q4, t5 (inferred):** these pass in the sim because the real runs predate the bot commit 3843ef43 ("a pit ends only with its box clean").

## What is not settled

- **Rates against the same code:** every real B2 run is older than the sweep commit by 70+ bot commits. The higher sim rates of mine_b,
  mine_a and move_b are therefore not evidence of a server gap. B2's one real run (owner rule: at most one per large task) should run the
  same commit and seeds as one sweep, so that the rates can be compared directly.
- **move_a speed:** one full line (2000 blocks, 4 bots) runs at about 1.2x and holds about 1150 entity-ticking chunks, which vanilla ticks
  too. The tick runs on one thread in vanilla's order, so splitting it across cores would put identical results at risk. Throughput
  therefore comes from running many lines at once: 30 move_a lines take about 25 min on VPS + PC.
- **Order-dependent decoration:** the dripstone pool of mine_b r5 depends on the order of the real server's worker threads (unit-r5fluid).
  No exact port can match it, so a single seed can differ by chance.
- **GPU:** not used. The lockstep is branchy integer game logic with a byte-identical requirement, so CUDA would not speed it up.

## B2 work the Rust server shows (bot faults, reproducible here)

- move_a: deaths on the journey (skeletons, zombies, creepers, drowned with tridents). These are the cause of most failures, on both sides.
- mine_a: `unreachable` for wood and raw gold.
- mine_b: timeouts in coast and water pits, a water-rescue loop that never gives up (r5), and leftover layers.
- place_b and build: the tidy pass digs natural terrain (`work/builder/plan.rs` `extras_of`), which leads to fall deaths and timeouts.

## How to iterate

`scripts/sim/sweep.sh LABEL PLAN` with `REF` set to a pushed ref; `CI_SRC=/mnt/data/forgeaip-play/simci/repo-sweep` keeps it off the CI clone.
A full B2 round of the six tests takes about 80 min. A round of one test is bounded by its slowest line: move_b, mine_b and place_* take
2-10 min, mine_a about 37 min (median 8) and move_a about 30 min.

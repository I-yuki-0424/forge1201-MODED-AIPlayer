# Unit fast-gen: the CARVERS worker pool with the generation cache, and CPUs per sweep line (TASK-20261211-095)

This unit checks that the W8 worker pool writes correct entries into the per-seed generation cache and that `[det]` does not depend on a
container's CPUs. It also measures whether sweeps run faster with 2 cpus per line, and adds the `LINE_CPUS` knob to `scripts/sim/sweep.sh`.
Follows docs/proposed/sim-real/unit-speed.md ("Not done / open": the pool's cache writes had never been checked on a real run).

## 1. Identity: pool + cache (move_a DIST=2000, seed -3948922381433624433, spawn 0,0; commit eb4fcebe, `SIM_PROF=1`)

| run (label) | CI_CPUS | cache | wall cap | `[det]` marks | game s at wall 600 s |
| --- | --- | --- | --- | --- | --- |
| fg-base | 1 (0 workers) | off | 25 min (finished) | 12 marks + final `1bb93af67af887df` (29,174 ticks) | 516 |
| fg-pool | 4 (3 workers) | `gencache-fastgen`, empty: the pool wrote 10,456 entries | 10 min (cut) | 4, equal to fg-base | 564 |
| fg-pchk | 1 | the same folder, `SIM_GEN_CACHE_CHECK=1` | 25 min (finished) | 12 + final, all equal to fg-base | 486 (regenerates every hit) |
| fg-pst4 / fg-pst2 (37ef0c94: the counters below) | 4 / 2 | off | 10 min (cut) | 4, equal to fg-base | 575 / 552 |

- The pool wrote every entry. The old `spd-pool` label (6fe3b189) left a log that stops after 4 marks (its result JSON shows the test
  itself finished), and its check run was never started.
- The check run read all 10,456 entries: `cache=(10456, 0)`, every one regenerated and compared, no `SIM_GEN_CACHE_CHECK` stop.
  A wrong beard key would have shown up as a miss before 10,456; there were none. Misses start only beyond the area the pool run reached.
- `[det]` is the same with 1, 2 and 4 cpus, with the cache off, written by the pool, and checked. Full-length runs prove it for
  1 cpu against the check run (move_a) and for 1 against 2 cpus (the six sweep lines, section 3). The 4-cpu runs are proven only to
  tick 9,600 (their wall cap). So the CPUs and the cache leave the bots' packet streams unchanged.
- New unit test `sim_fastgen_gcache_pool_writes` (`tools/sim/src/serve/wgen_pool.rs`). Three workers make six chunks, which are taken
  in reverse order and stored the way `carvers_on_workers` stores them. Each stored chunk must equal the main thread's
  `generate_carved_post` and read back as a cache hit. The counters see every take.
  `scripts/pc/gate.sh gcache 1` reports `GATE: ok 2 tests match gcache`; `sim_speed_gcache_roundtrip` still passes.

## 2. Why more CPUs barely help a line: the pool works serially

New `SIM_PROF` counter `pool=PoolStats {asked, ready, waited, wait_ms, backlog, unasked}` (profiling only: the time is read only while
the main thread is blocked anyway, and the results are taken in the same order). Values at wall 600 s:

| | asked | taken ready | taken after a wait | main thread blocked | mean backlog per wait after minute 1 |
| --- | --- | --- | --- | --- | --- |
| 4 cpus (3 workers) | 10,671 | 2,238 (22 %) | 7,926 | 215 s (36 % of wall) | about 2 chunks |
| 2 cpus (1 worker) | 10,332 | 808 (8 %) | 9,031 | 233 s (39 % of wall) | about 2 chunks |

After the first minute almost every chunk is asked just before it is needed. The main thread waits about 30 ms for it, which is one
chunk's CARVERS on a worker, so the work is still serial. The workers only add the thread handoff. The tick's `gen` dropped
(140 → 76 s), but the front end's `deliverMs` rose (220 → 271 s). The front end makes the chunks a client asks for one at a time
(`sim_front.rs` `send_chunk` → `gen_chunks(&[k])`), and `w8_prefetch` runs only in `gen_tick`, around the generation radius. Result:
4 cpus = 1.09-1.11x, 2 cpus = 1.07x the game seconds of 1 cpu in the same wall time. The ceiling is the warm cache, where CARVERS costs
nothing: about 1.2-1.5x for move_a (unit-speed.md).

## 3. Sweep throughput: 6 lines at 1 cpu vs 3 lines at 2 cpus (VPS only, same 6 cores)

Plan `move_a x3`, `mine_a x3`, `SWEEP_SEED=95` (fresh seeds), `CAP=30`, `LINE_MEM=3g`, `JOBS=6`, a new empty cache folder per arm
(`gencache-fg-sw1`, `gencache-fg-sw2`), commit 37ef0c94. The VPS had load 10-16 of 12 cores throughout from other units' jobs, so the
wall times carry that noise.

| line (fresh seed) | game s | wall s, 1 cpu (sw1) | wall s, 2 cpus (sw2) | speed-up per line | final `[det]` (both arms) |
| --- | --- | --- | --- | --- | --- |
| move_a-s000 (-5497608126138448710) | 1259 | 1138 | 985 | 1.16x | `d065761c593bcfc7` |
| move_a-s001 (5514315043251945231) | 1345 | 1124 | 969 | 1.16x | `238ccbfa2eee7248` |
| move_a-s002 (7515903349970337384) | 1390 | 1115 | 968 | 1.15x | `57dff9b0328f54cc` |
| mine_a-s000 (-3968678417258125525) | 1370 | 428 | 259 | 1.65x | `1ee883e0550acfb3` |
| mine_a-s001 (-1156909621827801944) | 1090 | 407 | 236 | 1.72x | `988cca2b0b9efa90` |
| mine_a-s002 (4152338947659118303) | 5886 | 1516 | 1301 | 1.17x | `f7189ca13329ed34` |
| **sweep** (6 cores each) | 12,340 | **1521** (6 lines at once) | **2286** (3 at a time) | | game s per core-second of the sweep: **1.35** vs **0.90** |
| per allocated core-second (sum of line walls x cpus: 5,728 vs 9,436) | | **2.15** | **1.31** | | (what carries over to a 150-line plan) |

- Both arms gave the same results: on every line the final `[det]`, the game seconds and the verdicts (20/24 trials) are the same at 1
  and at 2 cpus.
- Arm 2 had the quieter box (load 4-10, against 10-16 for arm 1), and 1 cpu per line still finished the plan 1.5x sooner.
- The per-line speed-ups are mostly the load difference, not the second cpu. The process CPU in each line's last `[host]` line
  shows this. In arm 1 the lines got 0.82-0.93 of a core (`--cpu-shares 256` on a box loaded beyond 12 cores). In arm 2 they used
  1.0-1.1 cores, so the worker added at most about 0.1 core. Both totals include idle slots at the end (one long mine_a line runs
  alone), so the per-allocated-core figure is the one to compare. No `jobs.cut` in either arm: memory did not cut any slots.

## Recommended setting

`LINE_CPUS` (new, `scripts/sim/sweep.sh`, passed to `sweep_line.sh` as `SWEEP_CPUS`) stays at **1**. `JOBS` and `PC_JOBS` are still
counted in cores: a host runs `JOBS / LINE_CPUS` lines at a time. A second cpu buys a line 7 % (one worker), so when a plan has at least
as many lines as cores, 1 cpu per line gives the most game seconds per core. Use `LINE_CPUS=2` (or `CI_CPUS=2..4` in `ci.sh` /
`seed_run.sh`) only when there are fewer lines than free cores, for example one long move_a line to look at alone. The outputs are the
same either way (section 1).

## Open points

- **The pool is serial in practice** (section 2): 78-92 % of takes wait, and the main thread is blocked 36-39 % of the wall. To make
  fresh seeds faster with more CPUs, ask the chunks earlier and leave the order in which results are taken unchanged:
  - prefetch around the chunks the front end will send (the client's view plus the loader's FULL ring and their 5 x 5 CARVERS), not
    only the generation radius + 2 in `gen_tick`;
  - or ask a ring ahead of each moving player (needs eviction of untaken results: a line already reaches 1.4-1.6 GB).

  Any change there needs the identity proof again: pool run, `SIM_GEN_CACHE_CHECK=1` run, and `[det]` of a full line equal to 1 cpu.
- The remaining cost on a fresh seed is FEATURES and FULL on the main thread (about 35 + 50 s per 600 s of move_a), and the server tick
  (mobs, spawning: unit-speed.md).
- `CI_CPUS` in ci.sh is still 1 by default: correct for the CI's 3-6 parallel tests.
- `LINE_CPUS` was run only on the VPS. On the PC path it is passed the same way (`SWEEP_CPUS`, `PC_JOBS / LINE_CPUS` slots), but it
  was never run there.
- Code touched: `wgen.rs` `pub mod pool` (for the counters' type), the `[prof]` line in `rust/aipbot/src/host/sim.rs` (adds `pool=`;
  nothing parses that line).
- Left on disk: the `stage-fast-gen` ref, the clone `/mnt/data/forgeaip-play/simci/repo-fastgen` (a separate clone, because another
  unit's CI run had moved the shared one during a build), the cache folders `gencache-fastgen`, `gencache-fg-sw1` and `gencache-fg-sw2`
  under `/mnt/data/forgeaip-play/sim/`, and `t26/out/fg-cihome`.

# Unit clock: no wall clock on the simulated path (TASK-20261208-094)

Unit clock removes the wall clock from every path of a simulated run (`aipbot sim serve`, bots and server in lockstep) that can change what
the bots or the service do. It closes REMAINING-WORK item D1 as far as it can be checked: the D1 `place_c` divergence was not reproduced (section 4).
Owner rule of 2026-12-08: nothing on the simulated path may depend on wall time. A live host (`aipbot serve` against a real server)
keeps its wall clock exactly as before.

## 1. The clock abstraction (one, the existing one)

`rust/aipbot/src/host/sched.rs` already held the host's `Clocks` (`real` monotonic ms, `wall` epoch ms; `Clocks::virtual_in` = the lockstep's
game clock). Code that holds no `Clocks` value now reads the process's installed clocks:

- `sched::install(c)` / `sched::now_real()` / `sched::now_wall()`. `aipbot sim serve` installs its virtual clocks through the existing
  `service::wall_on`, which now calls `sched::install`. `service::wall()` delegates to `now_wall`. With nothing installed (a live host)
  `now_wall` is the system clock and `now_real` is monotonic wall ms since the process first asked.
- `Worlds::set_clocks(c)`: the world store's handover window runs on the host's clocks. The service sets them from `host.clocks`, and
  `aipbot sim run` from the lockstep's clocks. Tests that build a `Lockstep` with their own `Shared` keep the process clock.

## 2. What was wall time and what it reads now

| Place | Was | Now |
| :-- | :-- | :-- |
| `host/service/mod.rs` reconnect back-off (`retry_at`) | `Instant` + wall ms | `clocks.real()` ms (`backoff_due`), game time under sim |
| `host/service/mod.rs` save debounce (`dirty`, 500 ms) | `Instant::elapsed` | `sched::now_real()` ms (`save_due`) |
| `host/service/mod.rs` status `uptime` | `Instant::elapsed` | `clocks.real() - started` |
| `host/service/mod.rs` `wall()` | its own `GAME_WALL` global, else `SystemTime` | `sched::now_wall()` (same values) |
| `world/store.rs` handover window (5 s: a newly primary tracker replays the logs of the last 5 s) | `Instant` (wall) | the world's clocks (`World::clocked`, `Worlds::set_clocks`): game ms |
| `build/ledger.rs` `wall_clock()` (the default `Clock` of the temp ledger and `crew::Ledger::new`: `adopt` after a restart) | `SystemTime` | `sched::now_wall()` |
| `host/service/litematica.rs` Syncmatica fetch timeout (60 s) | `Instant` | `sched::now_real()` |
| `rl/events.rs` `now_ms` (RL env event and board stamps) | `SystemTime` | `sched::now_wall()` |

Kept as wall time, each marked `// wall: <reason>`. None of these changes what a tick does:

- `host/sim.rs`: holding the game clock to k x wall (`Pace::Speed`, `serve_pacing`, `hold`), the profiling timers (SIM_PROF, load/run
  time, the minute report), and the polls while the game stands still (follow) or stops. One exception changes behaviour:
  `SIM_PACE=speed` (A/B only) runs the service's pass thread on wall cadence. The CI default `follow` calls the pass on game time.
- `host/sched.rs`: the live scheduler's pass sleep (a simulated run drives its bots itself, `Host::external`).
- `host/service/mod.rs` `serve()`: the live host's pass cadence.
- Live-only commands: `host/live.rs` (`//! wall-file:`), `main.rs` `aipbot probe`, `rl/drive.rs` and `rl/run_skill_env.rs` (the live RL env),
  `rl/rcon.rs` (socket read deadlines).
- `work/world/maps.rs`: re-reading a region file the server is writing, compared with its file mtime (filesystem time).
- Profiling only: `build/sequence/mod.rs` (plan time), `tools/sim/src/serve/wgen.rs` (generation stats).
- File metadata: `tools/sim/src/serve/save.rs` stamps (session.lock, LastPlayed; `save.stamp` fixes them).
- The old file-IPC RL runner: `tools/sim/src/run.rs` (`//! wall-file:`).
- Listed exception: `rust/aipbot/src/net/mod.rs` (`batch_start`, unit chunks owns that file).

## 3. The lint and the harness

`scripts/sim/wallclock_lint.sh` exits 1 and lists `file:line` for every `Instant::now` / `SystemTime::now` / `thread::sleep` in
`rust/aipbot/src` or `tools/sim/src` that meets none of these conditions:

- it is in test or bench code (`tests.rs`, `*_tests.rs`, `*bench*.rs`, `tests/`, or after a file's first `#[cfg(test)]`);
- it is in `host/sched.rs`;
- it carries `// wall: <reason>` on its line or in the three lines above;
- it is in a file marked `//! wall-file: <reason>`;
- it is in a listed exception.

It prints each exempt file and each exception. A `#[cfg(test)]` on any item other than a `mod` (tools/sim/src/serve/mod.rs has one on a
`pub use`) does not end the scan.

`scripts/pc/gate.sh FILTER MIN` now also lists, runs and counts the `rust/aipbot` lib tests whose names contain FILTER. Before, only
`tools/sim` tests were counted. The change is compatible: a FILTER with no aipbot tests behaves as before.

Harness (`scripts/t26/clock.js`): `T.clock.limit(ms, {guardMs})` (game ms passed, or the real wall guard, default `ms`),
`T.clock.timeout(p, ms, value)` and `T.clock.wall()` (the real wall clock; on the simulator `front/clock.js` keeps it in
`__aipGameClock.real`).

- On the simulator the process's `Date.now` and timers were already the host's game time, so the converted limits run the same timers
  and grants as before. `timeout` is a single cleared `setTimeout` there, exactly as tags' old `withTimeout`.
- On a real server, `limit` follows the world age (`serverClock`) with wall time as the guard, as lib.js `budget` does.
- Converted: `WRAP_MIN` (mine_b, build_t), build_t's 40 s settle loop, `TOTAL_MIN` (native/container_b), `WALK_MIN` / `PIT_MIN` (swarm),
  and tags' `LIMIT_MIN` (`withTimeout`).
- lib.js `budget`'s wall guard now reads `T.clock.wall()` (real wall time on the simulator too), and `T.clock.now()` bounds it as well. The
  simulator's trip points are those of before, when `Date.now` was game time there.
- Kept: logins and the server-has-bot wait (`serverHas`, real-time work, wall by design), and the `sec` / `minutes` / progress-log measures.
- Untouched: probes that are not tests, `replay.js`'s lock, and `dev_watch.js`.

## 4. D1: place_c under JOBS=3

Evidence in `/mnt/data/forgeaip-play/t26/out`:

- One commit, a2d47ddf, gave two place_c fingerprints. Run `simci-1206-1620-a2d47ddf-w10` (the full suite, JOBS=3) gave `4e3341e9…/19212`.
  Runs `w10pc1` and `w10pc2` (place_c alone) both gave `eb3e5ec5…/19211`. The `[det] t=` lines already differ at t=2400, so the runs parted
  in the first two game minutes, around the sharing bot's TCP phase (t665-t700). That run had no trace. Its log shows no
  `outside client not settled` and no `a request during a grant` line.
- Since then, every commit with two or more simulated CI runs (JOBS=3, the full suite or a subset with place_c) gave one place_c fingerprint:
  6237f767 (next1/next2), d56c8172 (fin1/fin2), 6ca7ad46 (stage1/2) and b521604a (5 runs).
  The same `73e55344…/19211` came on 727fbf4b, 864277b0, efc89f5f, 798a553b, d9a16531, 5f4413d6 and this unit's three runs.
- Wall-time inputs to the bots on that path that this unit removed: the world store's handover window (5 s of wall time). Under CPU
  contention fewer game ticks fit into it, so whether a newly primary tracker replayed another bot's recent block updates depended on the
  machine. Also removed: the Syncmatica fetch timeout and the crew ledger's default clock (`adopt` only).
- Not reproduced. Runs on this unit's commit: 2 normal and 1 with 8 extra busy cores next to the 3 jobs. All gave the same place_c
  fingerprint. This does not prove the cause; it removes the wall inputs that could have caused it.
- The way to diagnose a future case: `CI_ENV="SIM_TRACE=2 SIM_DET_EVERY=200"` on both runs, then diff.

## 5. Results

Tests:

- `scripts/pc/gate.sh clock094 3` gives `GATE: ok 4 tests match clock094 (rust/aipbot: 4)`. The tools/sim suite passes and aipbot builds.
  - `clock094_backoff_advances_with_game_time_only`
  - `clock094_save_debounce_waits_500_game_ms`
  - `clock094_virtual_clocks_ignore_wall_time`
  - `clock094_handover_window_reads_the_host_clock` (a frozen game clock keeps a log for 60 ms of wall time; 51 game ms past a 50 ms window drop it)
- aipbot `cargo fmt --check` and `clippy --all-targets -D warnings` are clean.
- `tests/test_t26_clock_pure.js` passes, including the new limit/timeout test (4x server, frozen world, guard).
- The rest of rust/aipbot passes: `cargo test --release --lib` (275 tests), and the `host_sim`, `build_crews_host` and `host_scripts_a3d`
  integration tests.
- `npm test`: all 123 test files pass.
- `scripts/sim/wallclock_lint.sh` reports ok.

Simulated CI, pushed as `stage-t094-clock`, each run with `JOBS=3` and `CI_HOME=…/simci-t094-clock`:

- f8b87e1c: clk1, clk2, and clk3load with 8 extra busy cores.
- 4bd74a52 (the review fixes: lint, the game bound of `budget`, gate): clk4 (1208-2320) and clk5 (1208-2323), wall 147 s and 165 s.

All five runs gave the fingerprints in the table.

| Test | main's last (5f4413d6, `simci-1208-0517-5f4413d6-b2-nw`) | clk1 (1208-2231) | clk2 (1208-2235) | clk3load (1208-2239, +8 busy cores) | Verdict (clk4, clk5 the same) |
| :-- | :-- | :-- | :-- | :-- | :-- |
| mine_b | d169d667…/6470 | same | same | same | PASS |
| move_b | 6c1550fb…/4336 | same | same | same | PASS |
| tags | eb90e54f…/628 | same | same | same | PASS |
| place_a | 008f94b4…/896 | same | same | same | PASS |
| place_b | 82ab8021…/2586 | same | same | same | PASS |
| build_t | 81445163…/3746 | same | same | same | PASS |
| container_b | 33128494…/4536 | same | same | same | PASS |
| move_a | 6ee3d4c5…/5970 | same | same | same | PASS |
| place_c | 73e55344…/19211 | same | same | same | FAIL (1156 wrong cells, as main) |
| build_ci | d234234c…/21646 | same | same | same | FAIL (727 wrong cells, as main) |

Every run gives main's fingerprint for every test, and the verdicts are main's: 8/10, worse none, better none.

- No converted Rust path changed a decision in these runs: no reconnect, no handover log that aged differently, no fetch timeout.
- The harness limits that were reached ended at the same ticks as on main: place_c's and build_ci's `LIMIT_MIN` (state timeout), and build_ci's
  `WRAP_MIN` loop with its 40 s settle (`[wrap 1 min]` lines). On the simulator they read the same game clock as before.
- Wall time of the whole CI was 175 s, 165 s and 189 s, against 216 s for main's run.

## 6. What is left

- `rust/aipbot/src/net/mod.rs` `batch_start` (the chunk batch rate the client reports) is wall time. Unit chunks owns it; remove the lint
  exception when it lands.
- `SIM_PACE=speed` keeps its wall-cadence service pass (A/B only).
- The game-time back-off and debounce have no CI scenario that exercises them: no simulated test disconnects a bot. The unit tests cover them.
- On a real server at k > 1 the converted limits now end k times sooner in wall time, the same game time as at 1x. The T26 numbers of the live
  suite were measured with wall-minute `WRAP_MIN` / `TOTAL_MIN`. A live run at k > 1 that is compared with old numbers must take this into account.

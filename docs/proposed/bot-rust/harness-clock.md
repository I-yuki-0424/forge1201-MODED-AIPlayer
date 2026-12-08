# BOT-RUST harness clock: the T26 and CI test scripts wait on game time, so a simulated test runs as fast as the CPU allows

`TASK-20261201-087`, stage 4 (docs/implemented/BOT-RUST-v1.md section 0 "tests 3x faster or more", section 8 "the JS harness's wall-clock waits move onto
the game clock (L16)"). Before this, a simulated test with `BOT_RUNTIME=rust` had two clocks (sim.md section 8): the host's game clock at SIM_SPEED x wall
and the harness's own clock at the same factor (scripts/bot/sim_clock.js); neither could go faster than the harness could follow (above x50 the harness's
real-time costs became game time and container_b changed its verdict). Now the harness has one clock, the game's, and the simulated game runs unpaced
whenever the harness only waits.

## 1. Every wait and time limit of the test scripts

Scope: `scripts/t26/lib.js`, `scripts/real/lib.js` (as the T26 scripts use it), `scripts/t26/reads.js`, the nine tests of `scripts/ci/plan.txt`
(`move_a`, `move_b`, `mine_b`, `../ci/tags`, `place_a`, `place_b`, `place_c`, `build_t`, `../native/container_b`). `scripts/ci/history.js`, `tags.js`'s
helpers and the other `scripts/native/*.js` (golden makers, fake traces, reports) have no waits of their own. **Meaning**: G = game time (let the world and
the bots go on: a poll for a command's end, a settle after a teleport or a fill, fluids flowing), R = real time (protect against a hung process, a login,
chunks the server sends, a player joining). **Now**: `clock` = `T.clock.sleep` (section 2), `wall` = unchanged.

| Where | Wait / limit | Meaning | Now |
| :-- | :-- | :-- | :-- |
| lib.js `onSurface` | 1500 ms after `spreadplayers` | G (the player lands) | clock |
| lib.js `command` | poll every 1000 ms while the command runs | G | clock |
| lib.js `command` | 3000 ms after a cancel (the bot stops) | G | clock |
| lib.js `command` | CONTROL=noop: 5000 ms of nothing | G | clock |
| lib.js `budget` | `limitMin` game minutes from the world age, `limitMin` wall minutes as the outer bound | G + R guard | unchanged (already game time, SPEED-v1) |
| lib.js `serverHas` | poll 1000 ms, settle `SETTLE_MS` 6000, limit 240 s | R (login, reconnect ~37 s on a new world) | wall |
| lib.js `open` | `temps.sample` every 1000 ms | measure | wall (a sampler, not a wait) |
| lib.js `reporter` | `sec` = wall from the start | report | unchanged |
| real/lib.js `openService` | poll 300 ms, limit 180 s, settle 2500 ms after online | R (login) | wall |
| real/lib.js `connectRcon` | RCON timeout 60 s | R guard | wall |
| reads.js `watchTemps` | poll every 600 ms | diagnostic sampling | wall |
| move_a | 3000 ms after kit | G | clock |
| move_b | 2000 ms per cave-search try (30 tries) | R (chunks arriving) | wall |
| move_b | 2500 ms after the teleport into the cave | G | clock |
| mine_b | 1500 ms per box-top try (40 tries) | R (chunks) | wall |
| mine_b | 2500 ms after the pond fill | G (water) | clock |
| mine_b | 200 ms per try waiting for the tools chest (50 tries) | R (the block update arriving) | wall |
| mine_b | 2000 ms before the job, 3000 ms job poll, 3000 ms after, KILL_AFTER_MS, wrap poll 3000 ms | G | clock |
| mine_b | `WRAP_MIN` minutes, the 120 s progress log, `WHERE` 15 s | G limit / log | unchanged (`Date.now`: game time on the simulator, wall on a real server) |
| tags | 2500 ms after the teleport to the chests | R (the bot's world must have the chests) | wall |
| tags | 2500 ms after the kit, 1500 ms x3 after each script, noop 3000 | G | clock |
| tags | `withTimeout(LIMIT_MIN x 60 s)` around each script | G limit | unchanged (`setTimeout`: the process clock) |
| place_a | 3000 ms after the kit | G | clock |
| place_b | 2500 ms after the kit, 2000 ms job poll, 2000 ms before judging | G | clock |
| place_c | 20 s for Syncmatica `ready`, 1500 / 300 ms around the share, 500 ms x 40 for the placement to arrive | R (a second client's login and upload) | wall |
| place_c | 20 s and 15 s settle after prefill, 4000 / 2000 ms after the deck, 3000 ms job poll, 25 s settle before judging | G (fluids, redstone) | clock |
| place_c, build_t | progress logs every 120 / 60 s, `minutes` in the detail | log | unchanged |
| build_t | 9000 / 6000 ms after each scout teleport, 4000 ms per site draw, 5000 ms chest waits, 8000 ms after `forceload` | R (chunks) | wall |
| build_t | `WAIT_FOR` poll 3000 ms | R (a player joining) | wall |
| build_t | 5000 ms after the crew's teleport, 2000 ms job and wrap polls, 3000 ms after pause, the 40 s ledger quiet loop's 2000 ms, 8000 ms settle before judging | G | clock |
| container_b | 3000 / 3000 / 2000 ms settles | G | clock |
| container_b | `TOTAL_MIN` minutes over all rounds | G limit | unchanged (`Date.now`) |
| scripts/sim/ci.sh, run.sh | `timeout` of the plan's wall-minute cap per test container | R guard | wall (the outer guard of every simulated run: a hung host ends there) |

## 2. One clock per backend

`T.clock` (`scripts/t26/clock.js`, exported by lib.js): `now()` game ms, `sleep(ms)` ms of game time, `kind`.

| Backend | Source of game time | `sleep(ms)` | What it changes |
| :-- | :-- | :-- | :-- |
| simulator, `BOT_RUNTIME=js` (`node --require scripts/sim/front.js`) | the virtual clock front.js installs (front/clock.js: Date.now, performance.now and the timers are the game clock, one step per 50 / SIM_SPEED ms of wall) | a timer on it (kind `front`) | nothing: every wait of the process was already on this clock |
| simulator, `BOT_RUNTIME=rust` (`aipbot sim serve`, `SIM_PACE=follow`, the default of `scripts/sim/ci.sh` under rust) | **the host's lockstep clock**: `scripts/sim/front/follow.js` installs front/clock.js in external mode, moved only by the host's `clock` events | a timer on it (kind `host`) | the harness and the game have one clock, and the game runs unpaced while the harness only waits (below) |
| simulator, `BOT_RUNTIME=rust`, `SIM_PACE=speed` | the old two clocks (host at SIM_SPEED x wall, harness at the same factor) | a timer (kind `front`) | nothing (kept for A/B) |
| real server, either runtime | the world age the bots receive (JS: `update_time` every 20 ticks; Rust: the mirror's views), interpolated at the measured rate, at most one update period ahead | wait until **both** `ms` of wall and `ms` of game time have passed; guard: 10 x ms + 30 s of wall (kind `server`) | only a server that falls behind (fewer ticks than wall time promised) makes a wait longer; at the profile speeds of SPEED-v1 (1-4x) the wall floor is the longer one, so the waits are what they were |

**Why a real server keeps the wall floor.** A real server paces itself, so a game-time wait cannot make a real run faster except at k > 1, where it would
shorten the harness's settles k-fold. The T26 speeds of SPEED-v1 were validated with these waits in wall time, and the real-time parts of a world (chunks
sent after a teleport, logins, RCON) do not scale with the tick rate; shortening them is a test change of its own (question 1).

**The follow clock (BOT_RUNTIME=rust on the simulator).**

- Host (`rust/aipbot/src/host/sim.rs`, `service/clock.rs`): `aipbot sim serve --pace follow` (or `SIM_PACE=follow`). Protocol method `clock {until}` (game ms,
  closed validation: a number 0..1e13; 0 withdraws). While the game is paced (SIM_SPEED x wall, as before) the host broadcasts `{"ev":"clock","d":{"t"}}`
  every tick; with a grant pending it steps without pacing up to `until`, then runs the service pass (views, finished commands) and broadcasts one clock event.
  Every other request, every RCON command and every pushed event the harness may act on (`cmd`, `script`, state changes; not `views`, `note`, `clock`)
  withdraws the grant. The service pass runs on the simulation thread every `view_ms x SIM_SPEED` of game time (the cadence the pass thread had at that
  speed), so what the mirror shows at a game time does not depend on the wall clock. On a live host (`aipbot serve`) a grant is answered and ignored.
- Harness (`scripts/sim/front/follow.js`, loaded by `scripts/bot/sim_clock.js` when `SIM_PACE=follow`): its own connection to the host; the clock moves to
  the smaller of the two connections' times (the test's `RemoteWorkService` forwards the clock events it reads: `process.emit('aipbot:clock', t)`), so a
  timer never fires before the mirror it reads holds that time. In-flight requests are counted (wrappers on `Rcon.command` / `connect` and
  `RemoteWorkService._call`); when none is in flight, the service connection has handled every acting event the clock's connection saw, and the next timer
  is in the future, it grants that timer's tick. A host that goes away: the clock runs on at SIM_SPEED x wall by itself (the test fails on its requests
  instead of hanging); a hung host: the CI's wall cap.
- **Since unit SIMDET (2026-12-06, docs/proposed/efficiency/unit-SIMDET.md)** the game stands still while no grant runs (it no longer runs at
  SIM_SPEED x wall while the harness acts), the clock follows the service connection and moves after the lines before its clock line are
  handled, and the host prints a `[det]` fingerprint: every run of a commit is the same run. The two items below describe the earlier design.
- So the game time a test gets is the same as before: the game is paced exactly when the harness acts (a request in flight, an event to handle) and runs
  unpaced only to the harness's next timer, when nothing the harness could do happens earlier. What goes is the wall time the harness spent waiting.

Tests: `tests/test_t26_clock_pure.js` (the server clock's interpolation, both floors, the guard, wall time without bots; follow.js against a fake host:
timers fire only at the host's time, grants only when nothing is in flight, the slower connection wins, acting events hold the grant back, the stand-in
driver), `service::clock` unit test, `proto.rs` (`clock` accepted / refused forms). `npm test` (121 files) and `scripts/bot/test.sh` (fmt, clippy -D warnings, every test) green after the merge of main.

## 3. Verdicts before and after (2026-12-02)

All on this VPS with other agents' test worlds and builds running (load average 10-17 of 12 CPUs): wall times are noisy by tens of %, so every
comparison alternates before / after. Simulated runs: the `scripts/sim/ci.sh` `one()` way (container per test, `--cpus 1 --memory 2g`, no network,
JOBS 3, SIM_SPEED 20, the fixed seeds and cached worlds of `scripts/ci/plan.txt`) against a checkout of each side; "before" = a13aae9e (then main
d4e047f1 after the merge), "after" = this branch. Logs and the result lines: `/mnt/data/forgeaip-play/t26/out/hc-runs/` (`results.txt`, `real.txt`).

**BOT_RUNTIME=js, simulator (the conversion of the waits; the clock itself is unchanged there).** 3 full plan runs per side on a13aae9e, 5 more of the
three flaky tests, 1 full run per side after the merge:

| Test | Before (passes / runs) | After | Failure modes, before and after |
| :-- | :-- | :-- | :-- |
| move_b | 1/8 (+1/1 on main) | 3/8 (+0/1 merged) | the same two outcomes on both sides: `unreachable` ending at (-39, 58, 0), or PASS ending at (32, 76, -18) |
| place_a | 3/4 in 6, 4/4 in 2 (+3/4 main) | 3/4 in 7, 4/4 in 1 (+4/4 merged) | the same: BrE0 `missing_item` (no block to bridge with), fell, 1 death |
| build_t | 6/8 (+1/1 main) | 5/8 (+1/1 merged) | the same: one comparator at (1, 1, 3) missing (air) |
| mine_b, tags, place_b, move_a, container_b | pass 4/4 each | pass 4/4 each | |
| place_c | fail 4/4 | fail 4/4 | the same (`state: error`) |

No verdict and no failure mode changed; the pass-count differences (move_b 1/8 vs 3/8: Fisher exact p = 0.57) are the flakiness the earlier agent
found on this host (wall-time planner budgets inside the front end's sub-steps). This is what the code predicts: on front.js `T.clock.sleep` is the same
timer as the `sleep` it replaced.

**BOT_RUNTIME=js, real test worlds (worlds 1 and 2, the profile's speeds: place_a 4x, move_b 3x; the same two seeds per side; worlds purged after).**
place_a: before 7/8 and 7/8 (world 2 BrW2 left 2 and 1 gaps, the bridge said ok), after 8/8 and 8/8; move_b: before 1/2, after 1/2 (world 1 PASS on
both; world 2 FAIL on both: a different cave, because the join point moves with the run (SPEED-v1 section 7)). Expected no change: at 3-4x the wall
floor is the longer one, so the waits were exactly as before (the unit test shows it); the BrW2 gaps are the known bridge flake, on the before side.
Two worlds per side, not the owner's three: a check that nothing broke, not evidence of a rate.

**BOT_RUNTIME=rust, simulator: old clocks (`SIM_PACE=speed`, = before) against follow (after).** 3 full plan runs per side on main d4e047f1 vs the
merged branch, 5+6 container_b runs before the merge:

| Test | Speed (before) | Follow (after) | Game time of the run (host) | The test's own game seconds |
| :-- | :-- | :-- | :-- | :-- |
| container_b | PASS 61/61 x8 | PASS 61/61 x9 | 299-313 / 279-302 s | 294-303 / 239-246 s |
| move_b | PASS x3, all ending at (-24, 87, -27) | PASS x3, the same cell | 632-645 / 624-630 s | 677-699 / 571 s |
| tags | 2/2 x3 | 2/2 x3 | 52-53 / 42-43 s | |
| place_a | 4/4 x3 | 4/4 x3 | 75-76 / 63-64 s | 37-38 / 31 s |
| place_c | fail x6 (`EAI_AGAIN sim`: the share client needs TCP) | fail x6, the same | 555 / 569 s | |
| build_t | fail (`createConstruct` not ported) | the same | | |
| mine_b, move_a, place_b | `not_ported` | the same | | |

The game time the host ran is about the same on both sides (the follow side 2-10 % less); the test's own count of game seconds is 15-20 % lower
with follow. That is the old two-clock error, not a change of the bots: with `speed` the harness's clock ran at 20 x wall whatever the host did, so
it counted game time the host had not run (sim.md section 8); with follow the harness reads the host's time.

## 4. Wall time

Per test, seconds of wall time for the test's container (startup of node and the host included, about 3 s), medians of the runs above:

| Test | JS on front.js | Rust, old clocks x20 | Rust, follow x20 | Factor follow vs old Rust | Factor follow vs JS |
| :-- | --: | --: | --: | --: | --: |
| container_b | 18.1 (15.7-28.8, n 8) | 17.9 (16.9-18.5, n 8) | 6.8 (6.1-9.9, n 9) | **2.6x** | **2.7x** |
| move_b | 23 (21-44, n 18) | 35 (34-36, n 3) | 9.2 (8.1-10.3, n 3) | **3.8x** | **2.5x** |
| tags | 7.5 | 4.8 | 3.7 | 1.3x | 2.0x |
| place_a | 9.2 | 6.1 | 4.2 | 1.5x | 2.2x |
| container_b at SIM_SPEED 50 | | 11.2 (n 2) | 4.8 (n 2) | 2.3x | |

- **The whole simulated CI** (JOBS 3, 9 tests): JS 145 / 146 / 140 s before, 119 / 151 / 139 s after (no change: front.js is one process, its JS bots are
  CPU-bound at x20 and the clock was already one); Rust 42-47 s with the old clocks, 37-39 s with follow. The Rust total is not a measure of the
  target yet: five of nine tests end in seconds as `not_ported`, and place_c's 28 s (an early failure, then a judge of ~9 000 RCON commands, each one a
  paced tick) is the critical path.
- **Where follow's remaining wall time goes** (container_b): of 5 650 ticks, 3 739 ran on grants and ~1 900 paced, about one per harness request
  (562 RCON commands, 1 208 requests): a request costs one paced tick, 2.5 ms of wall at x20, as before. The host's own CPU is 2.2 s of the 5 s.
- **Real worlds**: no change and none intended; a real server paces itself (place_a 155-205 s, move_b 219-344 s per suite, world creation included,
  dominated by world creation and the profile's tick rate).

So: the 3x target is met per test on the long Rust tests (move_b 3.8x against the old Rust clocks; container_b 2.6-2.7x against the old Rust and JS),
not yet on the CI's total, which waits for the ports (jobs, place_c's share over the host) and is then bound by the slowest test.

## 5. Open

- ~~The harness's requests still cost a paced tick each~~ **Done 2026-12-03** (question 2, decided in BOT-RUST-v1 section 8): `aipbot sim serve` answers
  RCON inside its pacing wait and a grant ends the wait at once (`sim_rcon::SimReq`, `Gate::set_waker`). place_c before / after on the simulator
  (2 runs each): the same verdict and progress (121-124 vs 121-122 cells, WRONG 1157 vs 1156/1157), wall 42 -> 18 s, the run's game time
  1457 -> 1051 s; the 8-bot iron farm 836/861 -> 97/100 s of wall. Results: docs/implemented/BOT-RUST-v1.md section 9.
- ~~The host's reconnect back-off and the save debounce are wall time (`service::pass`)~~ **Done 2026-12-08** (unit clock, docs/proposed/sim-real/unit-clock.md): both read the host's clock; in a fast simulated run a reconnect waits more game time than
  at x20. No simulated test disconnects a bot today.
- ~~`Date.now`-based limits inside tests (`TOTAL_MIN`, `WRAP_MIN`, tags' `withTimeout`)~~ **Done 2026-12-08** (unit clock: `T.clock.limit` / `timeout`, game time on both backends) are game time on the simulator and wall time on a real server,
  as before; they were not converted.
- sim.md section 8's "two clocks" item is resolved by `SIM_PACE=follow` (the default of the Rust CI); `SIM_PACE=speed` keeps the old behaviour for A/B.

**Questions for the owner** (each with the recommended answer):

1. On real servers at k > 1, let the game-time waits (settles, polls) shrink to game time instead of keeping the wall floor? Recommended: no for now;
   only per test after an A/B on three new seeds at the test's speed, since the SPEED-v1 factors were validated with these waits.
2. Let the simulated host answer the harness's requests (RCON, socket) between ticks without stepping, so a request costs its real round trip instead
   of a tick? Recommended: yes, after the plan's tests run on the Rust host (it changes how much game time a RCON-heavy judge takes, which matters
   only once those tests run there; measure place_c's verdict before / after).

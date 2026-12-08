# Unit lat: packet latency and the bots' thinking time on the Rust server, in game ticks (TASK-20261208-094)

The lockstep host (`aipbot sim serve`, `rust/aipbot/src/host/sim.rs`) can now hold packets between the server and the bots for a fixed
number of game ticks in each direction. It can also make a bot "think": a pass that does a lot of path searching costs game time,
during which the bot reads nothing new and its packets reach the server late. Both come from the same profile as unit chunks'
(`SIM_PROFILE=quiet|loaded|<file>`; `SimProfile` gains three fields). Nothing reads wall time. The constants were measured once on this
VPS. With the measured numbers, **packet latency is 0 ticks in both profiles**, and thinking time almost never reaches one tick. The
model changes one CI test, `build_ci`. It does not close the deaths gap of unit base (D7): see "Acceptance" and "Reading".

## Why

In lockstep the bots react with zero delay, and their thinking costs no game time. Unit base (D7) counted 1 death in the simulation
against 7 real deaths, with the same number of fights, on `move_a`'s two seeds. Free reaction time was a plausible cause.

## What was built

- `tools/sim/src/serve/chunk_send.rs` `SimProfile` gains three fields (one struct, unit chunks'):
  - `s2c_ticks`: ticks between the server writing a packet and the client seeing it.
  - `c2s_ticks`: ticks between the client writing a packet and the server handling it.
  - `node_ns`: the bot host's time per search node.

  Profile-file keys have the same names, and `describe()` shows them. `no_latency()` is true when all three are 0.
- `rust/aipcore/src/work.rs`: a thread-local count of search nodes. It adds one per node expanded by walk's A* (`skills/planner`), one per
  cell settled by walk's reach, one per node of nav's A* (`nav/plan`, the walker), and one per node of the crew search (`build/mover`).
  It is a plain count: it reads no clock and changes no result. `src/core/aipcore.wasm` was rebuilt (`scripts/core/build.sh`) so that
  its source stamp matches (`tests/test_core_wasm_pure.js`: 6/6); the JS bots' behaviour is the same.
- `rust/aipbot/src/host/sim_lat.rs` (pure, tested):
  - `Delay`, one direction of one connection: each frame is stamped with the tick the lockstep would hand it over at today and released
    `ticks` later. Frames keep their order (a stream: a frame never overtakes an earlier one).
  - `Think`, one bot's work in the current tick: `floor(nodes x node_ns / 50 ms)` = d. If d >= 1, the bot thinks for d ticks: it runs
    no pass on the next d ticks and is back at tick t + d + 1.
- `rust/aipbot/src/host/sim_front.rs`:
  - Every frame to a client goes through `put`. That is direct when nothing is held, otherwise the client's `lat_down` queue. This
    includes the captured configuration frames, so nothing is reordered.
  - `exchange` puts a client's frames into `lat_up` when `c2s_ticks`, a pending think hold (`Front::hold`) or earlier held frames
    require it.
  - `release_due` at the start of a tick (and `pump` during the reaction rounds) hands over what is due.
  - The stamp is the driver's tick in the exchange, and tick + 1 during serve's tick, whose packets the bots read at the next tick
    today. So "N ticks of latency" means exactly N ticks later than today for both kinds of packet.
- `rust/aipbot/src/host/sim.rs` `Lockstep::passes`:
  - When the profile is not all zero, the node count is read around each pass and fed to the bot's `Think`.
  - A thinking bot is skipped, so its `rx` waits.
  - The frames of the pass that thought are held for d ticks (`Front::hold`).
  - On its first tick back, the bot runs its missed physics ticks in quick passes, as the live scheduler does (`sched.rs`: one physics
    tick per pass while 50 game ms are due). The cap is 200.
  - The end of a run prints `[lat] profile P: N search nodes, T passes thought a tick or more, K bot ticks thinking, H frames held`.
    `aipbot sim run` adds `nodes`, `thinks`, `thinkTicks` and `latHeld` to its JSON.
- With a profile that is all zero, the old code path runs: the passes are unchanged, no queue is used, and nothing is counted.

### Modelling choices (said plainly)

- **The tick budget.** Less than 50 ms of searching in a tick costs nothing: the tick has room for it, as on a machine with time to
  spare. The work of one bot's passes within one tick adds up (reaction rounds); a new tick starts from 0. Only whole ticks count
  (floor): a pass of 1.9 ticks of work is 1 tick.
- **Per bot, not per host.** The live host runs all bots on `cfg.workers` threads. Here each bot's work delays only that bot; a busy
  worker thread delaying the other bots on it is not modelled.
- **Only search nodes are counted.** Other brain work (the router, physics, the decoding of packets) is free, as before. The
  calibration below shows it is small per pass.
- The crew search yields on a clock (`now() - slice_start > 25` ms). On the virtual clock that never happens inside a pass, so in the
  simulation a crew search runs to its end in one pass. With this unit, that pass now costs its real time in ticks, which is close to
  what the live host's 25 ms slices add up to.
- A thinking bot's hold applies to everything in its pipe at the next exchange. That includes the housekeeping answers (keep-alive,
  chunk acknowledgement) its connection wrote in the round before. The front end keeps pumping a thinking bot's connection, so such
  answers are still written while it thinks. But they queue behind its held frames (one ordered stream), so they also reach the server
  late. On the live host the reader thread would send them at once.

## Calibration (measured once, 2026-12-09, this VPS: Ryzen 5 3600, 6 cores / 12 threads)

### Search cost

The bench is `cargo test --release --test nav_l3 bench_lat -- --ignored --nocapture` (added to `rust/aipbot/tests/nav_l3.rs`). It runs
every walker plan of the nav fixture (600 plans on generated terrain, the real `nav::plan::plan` with the fixture's rules) 20 times:
12 000 plans, 6 826 180 nodes. The number reported is wall time over the node count. `big` = only the plans of 1 000 nodes or more,
where the fixed cost of a search no longer counts.

The test binary was run directly on the host at nice 0, the bot host's priority. "Loaded" adds 24 busy loops at nice 10, i.e. four Rust
builds of 6 jobs each at `scripts/pc/rust.sh`'s nice 10: B1's machine.

| condition | node_ns (all) | node_ns (big), 3 runs | taken |
| :-- | :-- | :-- | :-- |
| this VPS as it is (load ~10: a nice-19 Python job on 6 threads, other agents) | 3 064 - 3 152 | 3 354 / 3 385 / 3 443 | quiet **3 400** |
| + 24 busy loops at nice 10 | 4 110 - 4 404 | 4 474 / 4 815 / 4 458 | loaded **4 500** |
| (bench itself at nice 10, same as the loops: not B1's case) | 10 091 | 11 101 | not used |
| (inside `rust.sh`'s container, 6 CPUs, nice 10, no extra load) | 3 045 - 3 088 | 3 334 - 3 385 | agrees with quiet |

The VPS was never idle during this unit: a nice-19 job always uses 6 threads. "quiet" is this VPS's normal state, which is also the
state the T26 worlds ran in.

A first try is not used: the `cmds` scenario's brain time over its search nodes gave 100 000 ns/node. That run had only 174 nodes in
600 ticks, so its brain time is almost all non-search work.

**Caveat.** The fixture's world is a hash map of cells, not the bot's chunk store (`skills::world::Wv` over the world snapshot). The
cost per node on the real store was not measured. The real results carry no CPU figure to check it against: `planCpuMs` is 0 in both
the real `A.log` and the simulated results, and `planMs` is game time including slice waits. For a 700-node slice to cross one tick,
a node would have to cost about 71 µs, about 20 times the measured cost.

At 3 400 ns, one tick is about 14 700 nodes in one bot's passes in one tick. The planners slice their searches (walk 600 nodes, nav 700
per slice, one slice per pass: `skills/exec` `Slice` waits). So a walker never gets near a tick; only an unsliced search does (the crew
search, see above).

### Packet latency

Wake-up delay of a sleeping thread (2 000 sleeps of 2 ms, `time.perf_counter` overshoot):

| condition | p50 | p90 | p99 | max |
| :-- | :-- | :-- | :-- | :-- |
| quiet, nice 0 | 0.062 ms | 0.065 | 0.075 | 1.0 |
| 24 busy loops at nice 10, nice 0 | 0.057 ms | 0.059 | 2.4 | 10.3 |
| the same, measured at nice 10 | 0.058 ms | 0.067 | 2.9 | 16.6 |

The bots and the server are on one machine: the network is loopback, well under a millisecond. Even the worst wake-up under load is a
fifth of a tick. So the measurements support **0 ticks in both directions for both profiles** (`LOADED_S2C_TICKS` = `LOADED_C2S_TICKS`
= 0). The lockstep already gives the best case of a real server's phase: a packet from serve's tick t is read at t + 1, and the answer
is handled at t + 1. On a real server, half the answers would land one tick later, depending on the bot's tick phase. That is not
modelled, because no measurement here says which half.

The latency fields exist and are tested (below) for profiles that want them, for example a remote bot host. A server that falls behind
(`Running ... behind`) is the next unit's subject (`load`), not latency.

| field | quiet | loaded |
| :-- | :-- | :-- |
| `s2c_ticks` | 0 | 0 |
| `c2s_ticks` | 0 | 0 |
| `node_ns` | 3 400 | 4 500 |

## Tests

`scripts/pc/gate.sh lat094 4`: **GATE ok, 5 tests match lat094** (rust/aipbot: 5). tools/sim builds without warnings and all its tests
pass. aipbot clippy `-D warnings` is clean, and `tests/host_sim.rs` passes (2/2).

`rust/aipbot/src/host/lat094_tests.rs` holds the five tests:

- `lat094_latency_delays_delivery_by_exactly_n_ticks`: N = 0, 1, 3, 20 deliver exactly at stamp + N and not one tick before; stream
  order is kept.
- `lat094_compute_cost_turns_into_the_expected_delay`: 25 000 nodes x 2 000 ns = 1 tick, 24 999 = 0, 75 000 = 3. A pass of 2 ticks
  at t = 100 skips 101 and 102 and is back at 103. Two passes in one tick add up; the same work spread over two ticks fits.
- `lat094_zero_profile_is_todays_behaviour`: all zero means `no_latency`, nothing held, never busy; any single field on turns the model
  on.
- `lat094_profile_keys_and_values`: parsing, `describe`, and refusal of bad values (negative, NaN).
- `lat094_same_work_gives_the_same_ticks`: the same work gives the same holds and resumes; another cost gives other ones.

End to end (`aipbot sim run --mode walk --bots 1 --ticks 60` on the CI world, `SIM_TRACE=1`, profile files `s2c_ticks = 3` and
`c2s_ticks = 2`):

| packet | zero profile | s2c 3 | c2s 2 |
| :-- | :-- | :-- | :-- |
| server `success` -> client `login_acknowledged` handled | t0 -> t0 | t0 -> t3 | t2 -> t4 |
| server `position` -> client `teleport_confirm` handled | t0 -> t0 | t6 -> t9 | t6 -> t8 |
| server `chunk_batch_finished` (serve's tick) -> `chunk_batch_received` handled | t0 -> t1 | t6 -> t10 | t6 -> t9 |

Each case is exactly N ticks later than the zero profile, for answers within a tick and for serve's end-of-tick packets alike.

## Acceptance

Run ids are the simulated CI's (`/mnt/data/forgeaip-play/t26/out/simci-<id>`). Commit `eaba6baa` = main `b3d23c6d` + this unit, pushed
as `stage-t094-lat`.

**(a) Gate.** Ok (above).

**(b) The full simulated CI twice with the default `quiet`.**

- Runs: `1209-0046-eaba6baa-lat-q1` and `1209-0049-eaba6baa-lat-q2`, and a third run of place_c alone, `1209-0053-eaba6baa-lat-q3pc`.
- Nine of the ten tests have the same `[det]` in both runs. **place_c did not**: bc17fcd83de55446 in q1 and q3pc, affd2f4ea8962612 in
  q2. The verdict, the wrong cells (1 156), the packet counts in and out (41 101 / 172 599) and the ticks (19 211) were the same; the
  hashes part at the first `[det]` line (t = 2400).
- In place_c the model did nothing: 0 passes thought, 0 frames held, the same 2 435 504 nodes in every run. So this unit's code took
  exactly the old path there.
- **Main shows the same two hashes.** Main `b3d23c6d` alone (run `1209-0108-b3d23c6d-lat-main`) gave place_c affd2f4ea8962612. The
  chunk unit's two runs at 0249a9ca gave bc17fcd83de55446 both times. So place_c's hash depends on something outside the game clock.
- Its sharing bot is a mineflayer client outside the host, over TCP (`sim_tcp.rs`); it is the likely cause, not confirmed. The
  machine was loaded at the time (load 20+, other units' CI runs at once): q2 needed 117 s wall against q1's 79 s.
- This is a determinism fault of place_c on main, not of this unit. It is not fixed here.

**(c) Verdicts against main's latest simulated CI.** Main `b3d23c6d` had no full simulated CI of its own, and `origin/main` is older.
The comparison therefore uses:

- the chunk unit's runs `1208-2306-0249a9ca-chk-quiet1/2` (branch t094-chunks, the same server and host code as main for these tests);
- for the two tests that differ, main itself: `1209-0108-b3d23c6d-lat-main`, with `TESTS="build_ci place_c"`.

| test | main | this unit (q1 = q2) | change |
| :-- | :-- | :-- | :-- |
| tags, mine_b, place_a, place_b, build_t, container_b, move_a, move_b | the chunk unit's `[det]` | the same `[det]`, same verdicts (move_b fails as on main since unit chunks) | none: no pass thought a tick (0 thinks, 0 frames held) |
| place_c | FAIL, 1 156 wrong cells | FAIL, 1 156 wrong cells | none (the hash flaps on main too, above) |
| **build_ci** | FAIL, 727 wrong cells, `[det]` 5ba646ae0bf8c230, 21 646 ticks | FAIL, **698** wrong cells, `[det]` 3902bb1cfba4dafc, 21 926 ticks | **changed**: 39 passes thought a tick or more, 567 bot ticks thinking, 63 frames held (6.5 M search nodes, mostly the crew search, which runs unsliced on the virtual clock) |

Search nodes per test, from the `[lat]` lines:

| test | nodes |
| :-- | :-- |
| move_a | 597 k |
| place_c | 2.4 M |
| build_ci | 6.5 M |
| container_b | 102 k |
| build_t | 86 k |
| mine_b | 59 k |
| place_b | 33 k |
| move_b | 5 k |
| tags | 86 |
| place_a | 0 |

Apart from build_ci, none of these reached a tick of thinking in one bot's tick.

**(d) `move_a` on the two seeds of the real run** `/mnt/data/forgeaip-play/b2/ab-move_a-1208-0412` (arm A, main 60363868).

Real result: 5/8 passed, 7 deaths (w2 N: skeleton and 3 zombies; w3 N: creeper and zombie; w3 W: creeper).

The simulated runs are main `b3d23c6d` + this unit, through `scripts/sim/seed_run.sh`: `START_TIME=1500`, the spawns of unit base
(-105,-24 and -4,-4), no other workaround. Runs: `simci-1209-0131-eaba6baa-lat2-quiet` and `simci-1209-0140-eaba6baa-lat2-loaded`.
The wall cap was raised to 35 / 55 minutes (the machine was loaded by other units: 1.4-2x game time per wall time).

| seed / bot | real | real deaths | sim quiet | quiet deaths | sim loaded | loaded deaths |
| :-- | :-- | :-- | :-- | :-- | :-- | :-- |
| -1273358801984586228 E | pass | 0 | pass (1346 s) | 0 | fail `timeout` (more than 80 segments, 425 left) | 0 |
| -1273358801984586228 W | pass | 0 | fail `stuck` (1394 left) | 1 | fail `timeout` (80 segments, 1998 left) | **8** |
| -1273358801984586228 S | pass | 0 | pass (1285 s) | 0 | fail `timeout` (373 left) | 0 |
| -1273358801984586228 N | fail `stuck` | 4 | pass (1308 s) | 0 | fail `timeout` (552 left) | 0 |
| -8034250419589610173 S | pass | 0 | pass (1105 s) | 0 | fail `timeout` (477 left) | 0 |
| -8034250419589610173 E | pass | 0 | fail `stuck` (181 left) | 0 | fail `stuck` (1251 left) | 1 |
| -8034250419589610173 N | fail `stuck` | 2 | fail `unreachable` (963 left, at 534 s) | 0 | fail `timeout` (1968 left) | 2 |
| -8034250419589610173 W | fail `stuck` | 1 | fail `stuck` (1348 left) | 1 | fail `timeout` (176 left) | 0 |
| **total** | **5/8** | **7** | **4/8** | **2** | **0/8** | **11** |

Real verdicts and deaths are from unit base's table (`b2/ab-move_a-1208-0412` A.log, deaths-w2/w3.txt).

Other counts:

- `reflex fight` lines: quiet 102 + 58; loaded 110 + 270. Real: 111 + 126.
- Thinking: **0 passes thought a tick or more in all four runs** (quiet 2.5 M and 2.7 M nodes, loaded 7.1 M and 7.2 M nodes). Not
  one packet was held.

## Reading

- **Thinking time does not explain D7.** The walker's searches are sliced (700 nodes a pass, about 2-3 ms at the measured cost), so no
  bot in `move_a` ever loses a tick to thinking, quiet or loaded. Packet latency, by measurement, is 0 ticks on this machine. In
  `move_a` the model changes nothing: the quiet runs are what main + unit chunks gives.
- The quiet runs show 2 deaths against 7 real, and a different set of failures. The gap stays. Where it comes from is still open:
  - the monsters' fidelity at night (unit fid's subject: selectors, density, view and simulation distance);
  - the server's own lag under load (unit `load`);
  - how real bots fight.
- `loaded` is far worse than the real run: 0/8 and 11 deaths, the passes running out of segments while waiting for chunks. Whether the
  real arm A run was made under B1's load is not recorded; it is assumed not (B1 was a separate night with four Rust builds running). `loaded` is the chunk unit's B1 fit (view 10, one chunk per 12 ticks), and its
  chunk delivery is what moves the result here, not this unit's 4 500 ns/node. Comparing `loaded` with arm A is comparing two different
  machines; it should be compared with B1-type runs.
- The profiles were not tuned toward the real numbers. The constants are the measured ones.

## What is not done

- Work outside the searches is free, and a host's threads shared by several bots are not modelled (per bot only).
- A real server's tick phase (half the answers one tick later) is not modelled; the latency stays 0.
- The server's own lag under load is not modelled (unit `load`).
- The real T26 bot host's `workers` and its container CPU limit were not measured; the loaded number is busy loops at nice 10, not real
  Rust builds (which also compete for cache and memory bandwidth).

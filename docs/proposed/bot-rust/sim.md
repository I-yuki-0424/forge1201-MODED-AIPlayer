# BOT-RUST sim: Rust bots against the Rust simulator in one process, in lockstep (`aipbot sim`, simulated CI with BOT_RUNTIME=rust)

`TASK-20261201-087`, stage 4 (docs/implemented/BOT-RUST-v1.md section 5: "the simulator linked in-process for tests"). The simulated CI
(`scripts/sim/ci.sh`, SIM-SERVER-v1) ran the JS bots against `forgeaip-sim serve` through the packet front end `scripts/sim/front.js`. This part runs
the Rust bots against the same server: tools/sim is a library, `aipbot` links it, the bots reach it over an in-memory transport below `net`, and one
thread steps bots and server together on a virtual clock. The JS test scripts drive the Rust host through `src/work/service/remote.js` as against a
real server.

## 1. Files

| File | What |
| :-- | :-- |
| `tools/sim/src/lib.rs`, `src/main.rs` | tools/sim as a library (`forgeaip_sim::...`); the `forgeaip-sim` binary is the same commands over it |
| `tools/sim/src/serve/mod.rs` | `serve::open` (the server without its pipe), `serve::DATA_1211` (the 1.21.1 tables built in); `serve::run` unchanged over them |
| `rust/aipbot/src/net/mem.rs` (+ `net/mod.rs`) | the in-memory transport: `mem::listen(addr)`, `Listener::accept`, `Peer::{send, pump, take, close}`; `Conn::connect` to a listened address takes it |
| `rust/aipbot/src/host/sim_front.rs` | the packet front end in Rust (the port of `scripts/sim/front/server.js` and `items.js`): login, configuration, packets <-> serve requests, chunks, items |
| `rust/aipbot/src/host/sim.rs` | `Lockstep` (one game tick of bots + server), `WorldOpts`, `Pace`, `aipbot sim run` (scripted scenarios) and `aipbot sim serve` (the host service over it) |
| `rust/aipbot/src/host/sim_rcon.rs` | RCON (vanilla RconClient's protocol) answered by serve, loopback only |
| `rust/aipbot/src/host/sched.rs` | `Clocks::virtual_in` (a clock a driver advances), `Host::external` (a scheduler whose bots an outside loop drives), `Handoff` |
| `rust/aipbot/src/host/service/mod.rs` | `Service::with_host` (the service over a given scheduler); `Service::new` is `with_host(Host::new(workers))` |
| `rust/aipbot/tests/host_sim.rs` | trials, determinism, pace independence (section 6) |
| `scripts/bot/sim_run.sh`, `scripts/bot/sim_clock.js` | one test with the Rust host in its container; the harness's clock at SIM_SPEED |
| `scripts/sim/ci.sh` | `CI_ENV="BOT_RUNTIME=rust"` runs the plan on the Rust host (section 5) |
| `scripts/bot/test.sh`, `build.sh` | mount `tools/sim` (the path dependency) read-only; test.sh also a cached world and the capture for tests/host_sim.rs |

## 2. The seam: packets over an in-memory pipe, below `net`

The bots exchange the same 1.21.1 packets with the simulated server as with a real one. `net::Conn::connect` looks the address up among the
in-process listeners first (`mem::listen("sim:25565")`); a listened address gets a byte pipe instead of a TCP socket. Everything above the bytes is
the TCP connection's own code: framing, the codec (`proto::v767`), login, configuration, the housekeeping (keep-alive, teleport confirm, chunk-batch
acks, brand and settings on `login`), `rx`. The only difference is who runs the reader: there is no reader thread. The server writes whole frames
(`Peer::send`) and runs the client's side over them on its own thread (`Peer::pump`: decoded, answered, delivered to the bot's `rx`, in order).
`Bot::connect`, `client::Session`, the action layer, the service: nothing above `net` changed or knows it is simulated.

Rejected: a `Conn` trait (every user of `Conn` would change, and the in-memory path would skip the codec the live path runs); a duplex pipe with the
reader thread kept (a thread decides when a bot sees a packet: not deterministic, and a lockstep driver would have to wait for 2 x N threads per tick).

**Where the translation lives: `aipbot/src/host/sim_front.rs`, not tools/sim.** It needs the protocol's packet types (`proto::v767`), which are this
crate's; tools/sim stays protocol-free (its interface is serve's JSON requests: the JS front end and the Rust one use the same), and the dependency
goes one way (aipbot -> forgeaip-sim). The port follows `front/server.js` request by request:

| front/server.js | sim_front.rs |
| :-- | :-- |
| `FakeClient` in play from the start; the captured registry_data / tags sent as events, then `login` | the real exchange: handshake, login_start -> success, login_acknowledged -> the captured configuration (11 registry_data, feature_flags, tags) and finish_configuration, then serve's `join`, the captured `login` with the entity id, the join's packets (`Capture::load`: the same capture file, CAPTURE) |
| `onPacket`: minecraft-protocol's objects -> serve requests | the decoded packet's JSON (`V767::to_json`, minecraft-protocol's shape) -> the same requests; mapped fields (entity_action, client_command) as numbers, as mineflayer writes them |
| `deliver`: changes to clients with the chunk, packets in order; chunks before a `position` | the same; packets built with `V767::from_json` from the same shapes (`shape`: window_items / set_slot items with components, open_window's menu index and title, system_chat, respawn, item and player entities, player_info, sneaking metadata) |
| chunks from a prismarine-chunk mirror of serve's world (`col.dump()`) | chunks encoded straight from serve's world (paletted containers: single value, indirect 4-8 bits, direct at the registry's width; biomes 0 as prismarine sends them), cached per column, dropped on any change |
| RCON in-process (`FakeRcon` -> `serve.ask(cmd)`) | RCON over TCP on 127.0.0.1 (`sim_rcon.rs`), commands run on the simulation thread between ticks |
| Syncmatica server side (`front/syncmatica.js`) | `sim_sync.rs` (the placement list, uploads checked by hash, downloads in 16 KiB chunks; greeting after `join`); unit test against the bots' own client (`net/syncmatica.rs`) |
| clients outside the process (mineflayer to `MC_HOST`) | `sim_tcp.rs`: `SIM_GAME_PORT=127.0.0.1:<port>` (loopback only) bridges each TCP connection onto an in-memory connection of the front end (whole frames both ways); place_c's sharing bot uses it (`--add-host sim:127.0.0.1` in its container, scripts/bot/builder_sim.sh) |

## 3. The virtual clock and the lockstep

One thread owns the server (serve is single-threaded: `Rc`) and every bot. `Lockstep::step` is one game tick at virtual time t:

1. every bot's pass as `host::sched` runs it (drain net's `rx`, timers, the physics step when 50 game ms are due, the `Brain` as the
   `physicsTick` listener, the position update, `Brain::after`, flush), at t;
2. serve handles what the clients sent (client by client, in order) and the answers are delivered and pumped; bots that got packets run another
   pass at t (a client reacts to a packet before the server's next tick); repeated while packets flow, at most 4 rounds (`ROUNDS`; a tick that
   hits the cap is counted, `capped`);
3. serve's tick (front.js: after the clients acted on the step); its packets are pumped and reach the bots at the next tick's pass;

then the clock moves to t + 50. Every time the bots read is the virtual clock (`Clocks::virtual_in`: `At.real` and `At.wall` from a cell the
loop advances; mineflayer's dig timers, the delayed position_look, the action layer's tick budgets, the snapshots), so a run gives the same packets
at any pace (section 6). Timers fire at the tick (quantized to 50 ms, as front.js fires them at its step).

**Date.now inside a pass (2026-12-02, integration).** front/clock.js gives the JS bots `Date.now()` = game ms + the wall ms since its last step
(at most 49.999), so synchronous JS code (a claim, a planner slice) sees its own CPU time as on a real 1x server; the Rust host's `At.wall` is the
virtual time and stands still inside a pass. A deadline read inside synchronous code can therefore trip in the JS on the simulator (by up to 50 ms
per step) and not in the Rust host. The build job's retry pacing reads that clock in both runtimes the same way (a failed task cools for
`2000 x min(n, 5)` ms on the job's clock, parked after 8 failures: job.js `report`, build/job/claim.rs `report`), so the spacing of retries differs by
less than one tick per retry. Checked as the suspected cause of build_t's simulator verdict (BOT-RUST-v1 section 8) and ruled out: the cause was the
simulator's placement rule for comparators and wire (SIM-SERVER-v1 section 4). Kept as is: on a real server both runtimes read the wall clock.

`Pace::Max` steps as fast as the CPU allows (`aipbot sim run`: scenarios, the 50-bot run, the determinism check). `Pace::Speed(k)` holds the game
clock at k times wall time, the equivalent of front.js's SIM_SPEED (`aipbot sim serve`, default SIM_SPEED or 20): a JS harness drives the host
there, and its own waits are wall time (made x k by `scripts/bot/sim_clock.js`, front/clock.js's clock), so the game must not race ahead of it. A
loop that falls more than 0.25 s behind its pace does not catch up in a burst (front.js: a late poll slows the game); the time it fell behind
is logged (`behind=`).

## 4. `aipbot sim`

```bash
# a scripted scenario (no service): N bots join one per tick, then idle | walk (forward 10 ticks, back 10) | cmds (scripts/bot/service_e2e.js's trials:
# a stone pad by RCON, each bot a move_to 8 blocks out and a mine of the floor two further through the router, graded from serve); one JSON line
rust/aipbot/bin/aipbot sim run --regions /mnt/data/forgeaip-play/sim/worlds/<seed>/region --spawn 0,77,0 --seed <seed> \
  --capture /mnt/data/forgeaip-play/t26/out/simrec/capture-1.21.1.jsonl --bots 50 --ticks 12000 --mode walk [--speed K] [--hash]
# the host service (protocol v1, service.md) on the simulated server; RCON on loopback (RCON_PASSWORD); world options also from REGIONS, SIM_SPAWN,
# SIM_SEED, SIM_R, CAPTURE, SIM_SPEED (the names front.js reads)
rust/aipbot/bin/aipbot sim serve --socket S --data D --rcon 127.0.0.1:25575 [--speed K|max] [--max-bots N] [--view-ms N]
# one CI test with the Rust host (inside the test container; scripts/sim/ci.sh does this)
scripts/bot/sim_run.sh scripts/t26/<test>.js
scripts/sim/ci.sh CI_ENV="BOT_RUNTIME=rust" [TESTS="..."]
SIM_TRACE=1      # every packet's name both ways on the host's stderr (diagnosis)
```

## 5. The simulated CI with BOT_RUNTIME=rust

`scripts/sim/ci.sh CI_ENV="BOT_RUNTIME=rust"` builds the commit's host (`scripts/bot/build.sh`) besides forgeaip-sim and runs each plan test as
`scripts/bot/sim_run.sh scripts/t26/<test>.js` in its container (no network, one CPU, 2 GB, as before): the host (`aipbot sim serve`, world and
pace from the same environment front.js reads) and the test, which reaches the host through `AIPBOT_SOCKET` (remote.js) and the server through
RCON on 127.0.0.1:25575 (the RCON password is the CI's fixed `sim`; the container has no network). No SIM_BIN (remote.js refuses it). RECORD=1
(record.js records the JS bot) is refused with rust. The history and the report are the same files as the JS runs (`backend=sim x20 rust-host`).

**Which plan tests run under BOT_RUNTIME=rust** (run `simci-1202-0659-81585404-rust-sim`, commit 81585404, JOBS 3, x20; the whole run 38 s wall
after the builds; history in its own CI_HOME, not the shared simci history):

| Test | Verdict | Why |
| :-- | :-- | :-- |
| container_b | **PASS** 1/1 (61/61 containers, 350 s of the test's game time) | action layer only (withdraw, set_contents through the router) |
| place_c | FAIL (`state: error` after setup) | the script shares the blueprint through a mineflayer bot of its own (`createBot` to `MC_HOST`, place_c.js line 35): `getaddrinfo EAI_AGAIN sim`, the sim has no TCP server; and the Syncmatica server side is not in the Rust front end (section 8) |
| mine_b, move_b, build_t | NO_RESULT, `not_ported` 501 | `bot.blockAt` through the bot object (the world reads being moved to `svc.blockAt` / RCON by another agent) |
| move_a | NO_RESULT, `not_ported` | the `journey` command (work layer) |
| place_a | NO_RESULT, `not_ported` | the `build_bridge` command (work layer) |
| place_b | NO_RESULT, `not_ported` | `_buildFrom` (jobs) |
| tags | NO_RESULT, `not_ported` | `envFactory` (the work bot's scripts) |

The same script on the JS front end and on the Rust host, the comparisons of section 7, also gives scripts/bot/service_e2e.js 9/9 on both.

## 6. Determinism

**A scenario run is byte-identical.** `aipbot sim run --hash` keeps per bot the FNV-1a hash of every packet it sent, with the tick it was sent in.
Same world, same arguments, separate processes (2026-12-02, world of seed 1082013240725284109, the tags seed, spawn 0,77,0):

| Run | Packets the bots sent | Result |
| :-- | --: | :-- |
| `--mode cmds --bots 4` (join, RCON setup, move_to + mine through the router, graded from serve; before the mapped-action fix of section 2) | 287 | 3 runs: the same hash for every bot |
| `--mode cmds --bots 8`, Max vs `--speed 20` vs Max | | the same hashes at both paces |
| `--mode walk --bots 50 --ticks 12000` (601 406 packets) | 601 406 | 2 runs: all 50 hashes equal |
| `tests/host_sim.rs`: `--mode cmds --bots 4` twice and once at `--speed 200` | | equal (part of `scripts/bot/test.sh`) |

So nothing in the bots, the front end or serve reads the wall clock, a thread's timing or a hash map's iteration order on these paths
(join, configuration, chunks, physics, walking, the router's move_to and mine, digging, item pickup, RCON fill / tp / give). Hash maps with
random seeds exist on both sides (serve's block entities, item entities; the bots' maps); none of them orders packets in these runs.

**A service run (`aipbot sim serve`, the T26 scripts) is not deterministic, by design**, like front.js: the harness is another process acting at
wall times, so a bot joins, an RCON command lands and a command starts at whatever tick the host is in when it arrives (the connect thread of
`Service::connect` hands the bot over through `Host::external`'s channel; the socket's reader thread queues orders on `Ctl`). Given the same
arrival ticks, the run is the same (the scenario runs above are that case).

## 7. Measured

All on this VPS, 2026-12-02 (load average 8-11 of 12 CPUs from other agents' test worlds: wall times are a few % noisy, CPU times less), Fabric
1.21.1 tables, the cached worlds of `/mnt/data/forgeaip-play/sim/worlds/`, the capture `t26/out/simrec/capture-1.21.1.jsonl`. "JS" = the JS bots
on front.js (`node --require scripts/sim/front.js`, forgeaip-sim serve as a child), "Rust" = `scripts/bot/sim_run.sh` (aipbot sim serve + the
test on sim_clock.js); both in the CI's container (`--cpus 1 --memory 2g`, no network); CPU and peak memory from the container's cgroup
(`cpu.stat`, `memory.peak`: the whole container, the JS harness process included in both).

**The same simulated test, JS vs Rust:**

| Test (world) | SIM_SPEED | Verdict JS / Rust | Wall s JS / Rust | CPU s JS / Rust | Peak MB JS / Rust | Game s of the test JS / Rust |
| :-- | --: | :-- | :-- | :-- | :-- | :-- |
| `scripts/bot/service_e2e.js` (4 bots: move_to + mine via runCommand; seed 1082013240725284109) | 20 | 9/9 / 9/9 | 9.8 / **4.4** | 8.7 / **2.5** | 296 / **124** | |
| same | 50 | 9/9 / 9/9 | 10.9 / **4.3** | 9.8 / **2.5** | 282 / **126** | |
| `scripts/native/container_b.js` (1 bot, 63 containers; seed 5477162645604014481) | 20 | PASS / PASS (61/61) | 17.1 / 18.4 | 11.0 / **4.3** | 289 / **146** | 216 / 301 |
| same | 50 | PASS / PASS (61/61) | 15.3 / **11.6** | 10.7 / **3.8** | 294 / **146** | 223 / 314 |

- **CPU: 3.5x less** on service_e2e, **2.6-2.8x less** on container_b, **3.9-4.0x less per game second** of container_b (JS 48-51 ms, Rust 12-14 ms of
  CPU per game second), with the JS harness counted on both sides. The Rust host alone (its last log line): 1.9 s for service_e2e, 2.5-2.7 s for
  container_b, of which ~1.4 s is loading the world (1 089 chunks of region files) and the capture.
- **Wall: the JS runs are CPU-bound** (one core; x50 is no faster than x20); **the Rust runs are bound by the pace** the harness can follow
  (`behind` 0-0.3 s): service_e2e 2.2-2.5x faster; container_b at x20 slower (it ran 301 game s against 216: the interim `move_to` travel,
  service.md section 5, walked longer and one set_contents ended `unreachable` and was redone), at x50 1.3x faster in spite of 41 % more game time.
  So the CI's wall time is now set by SIM_SPEED, not by the bots. **Above x50 the test changes, not only its speed** (tried with a scaled harness
  clock, not kept): container_b took 542 game s at x100 (PASS) and 695 at x200 (FAIL, 44/61): the harness's real-time costs (RCON round trips,
  socket and process latencies, a few ms each) become game time at that factor. x50 stays the ceiling (as for front.js), so the 3x target on the
  CI's wall time is not reachable by pace alone; it needs the harness's own waits in game time, or tests written as host scenarios.
- **Memory: 2.0-2.4x less** for the whole container (with the node harness on both sides). Rust host alone: 97-99 MB RSS for 1 or 4 bots, of which
  ~80 MB is the world, the tables and the capture before any bot.

**The host alone, as fast as the CPU allows** (`aipbot sim run`, Max pace, same world; one process, one thread; RSS = the process):

| Bots, mode, game time | Wall s | Game speed | CPU s | RSS MB (before bots -> end) | RSS per bot | Server -> bot packets |
| :-- | --: | --: | --: | :-- | --: | --: |
| 1 walking, 600 s (12 001 ticks) | 0.37 | **1 637x** | 0.36 | 79 -> 87 | 8.6 MB | 714 |
| 4 walking, 600 s | 0.85 | **708x** | 0.84 | 79 -> 96 | 4.3 MB | 74 862 |
| **50 walking**, 602 s (12 050 ticks) | 31.6 / 33.2 (2 runs) | **19x** | 31.6 / 33.2 | 79 -> 185 | **2.1 MB** | 14 757 959 |
| **50 idle**, 602 s | 4.0 | **149x** | 4.0 | 79 -> 184 | **2.1 MB** | 41 435 |

- 50 bots in one process on one core: all 50 joined within 50 ticks, 601 225 physics steps (50 x 12 024), 0 ticks whose reaction rounds hit the
  cap, 0 undecodable packets. RSS 185-190 MB for the whole process (the world store, serve's world, the 50 sessions); per bot 2.1 MB above the
  loaded world (the live 50-bot swarm, bot.md section 7, was 5.2 MB per bot with 50 TCP reader threads and their buffers, 265 MB).
- 50 walking bots cost 19x game speed, not 149x like idle ones: every walking bot is seen by 49 others, so serve sends 24 entity packets per bot per
  tick (14.8 M packets in 10 game minutes), each encoded by the front end and decoded by the bot's net. That is the vanilla traffic of 50 players
  in one view; it is what a test of 50 bots on one spot costs, not the bots' own work (idle: 4 s).
- JS on front.js has no 50-bot figure here (the JS harness is CPU-bound at 4 bots); the JS reference for memory stays BOT-RUST-v1 section 0
  (631 MB for the 8-bot iron farm, 79 MB per bot).

## 8. Open

- (done by the builder part, 2026-12-02) Syncmatica's server side (`sim_sync.rs`) and the TCP game port (`sim_tcp.rs`, `SIM_GAME_PORT`):
  place_c runs under BOT_RUNTIME=rust on the simulator (scripts/bot/builder_sim.sh; docs/proposed/bot-rust/builder.md section 5).
  scripts/sim/ci.sh sets both for its rust runs.
- **The two clocks of a JS-driven run are not one.** The host's game clock and the harness's (sim_clock.js) both run at SIM_SPEED x wall; when the
  host falls behind (CPU), the harness's waits and wall-minute budgets run on (front.js had one clock for both). The host logs the time it fell
  behind (`behind=` in its minute line and its last line). One clock would need the harness to read the host's game time.
- **Service runs are not deterministic** (section 6): the harness acts at wall times. A deterministic CI test would be a scenario on the host
  itself (`aipbot sim run`), which the T26 scripts are not.
- **What the plan tests need from other parts** (section 5): the work bot (envFactory, scripts, jobs: tags, mine_b, place_b, place_c, build_t,
  place_a's `build_bridge`) and the world reads through the bot object (move_a, move_b: `blockUpdate`, `scanBox`), both being ported by other agents.
- The interim `move_to` travel (service.md section 5) makes container_b take longer on the Rust host (section 7); it goes with the nav port.
- Not changed: the JS front end and its tests; `forgeaip-sim serve`'s pipe and every request it answers (the same `Server::handle` behind both).

**Questions for the owner** (each with the recommended answer):

1. Keep the simulated CI's RCON on a loopback TCP port inside the test container (no network, password `sim`), rather than a new method of the
   host's protocol? Recommended: yes; the T26 scripts keep their RCON client unchanged and the port exists only in the CI container's namespace.
2. Make one clock for a JS-driven simulated run (the harness reads the host's game time) before the Rust CI's verdicts are compared with the JS
   CI's? Recommended: only if a verdict differs for timing reasons; the host has kept its x20 pace in every run so far (`behind` 0).

# Unit SIMDET: the simulated CI gives the same run every time (same binary, world and seed), and why move_b still fails there

`TASK-20261206-093` (efficiency: wasted test time). Before this unit, `scripts/sim/ci.sh` with `BOT_RUNTIME=rust` gave different runs on the
same commit and fixed seed (2026-12-06, main ad10c78d: move_b passed 2 of 8 runs, build_t 8 of 9, move_b's game time 333-701 s), so a verdict
was a coin flip and a bisect flipped on a script-only commit. Now every run of a commit is the same run, down to every packet, and the host
prints a fingerprint of it.

## 1. The fingerprint

`aipbot sim serve` hashes every client's packet stream in both directions (FNV-1a over tick number and bytes, per client name; the server's
side is everything serve sent the bots, so a different world state shows there): `[det] t=<tick> <hash>` every 2400 ticks (2 game minutes;
where two runs part, the first differing line says when) and `[det] <hash> (ticks N, ...)` at stop, in the test's log with the `[aipbot]`
prefix (`host/sim_front.rs` `det()`, `host/sim.rs`). `SIM_TRACE=1` (`CI_ENV="SIM_TRACE=1"`) prints every packet with its tick (the fight
packets with their fields), and the harness clock's every request and grant (`[follow] t<tick> req|grant`): diff two logs to find the first
difference. A harness request that reaches the host while a grant runs is logged as `[det] a request during a grant` (it would take effect at a
wall-time tick).

## 2. Where run-to-run variation came from, and how each source was removed

| # | Source | Effect | Fix |
| :-- | :-- | :-- | :-- |
| 1 | Under `SIM_PACE=follow` the game ran at SIM_SPEED x wall whenever no grant was pending (the harness acting: a request in flight, an event being handled, its own CPU time) | how many ticks a request or the harness's handling cost depended on wall time and load: the main source | the game stands still unless a grant runs (`host/sim.rs` serve loop: no step without a grant; RCON is answered while it waits). A request takes effect at the tick the game stopped at; the game moves only to the harness's next timer when nothing is in flight |
| 2 | The host's own RCON commands (the work env's server moves) went over TCP to the simulated RCON thread; the bot polls the reply tick by tick | the reply's tick depended on thread timing during a grant | `RconLink::direct`: the commands of a tick are answered on the simulation thread before the next tick (`service::with_host(.., Some(link))`) |
| 3 | `service::wall()` was the system clock: the temp ledger's claims, state `since`, pit times, view timestamps | game behaviour depending on run speed | `service::wall_on(clocks)`: on the simulated host `wall()` is the game clock |
| 4 | The host's epoch was the start time; the work env seeds its `Math.random` from `at.wall` | a different random stream every run | `SIM_EPOCH_MS` (scripts/bot/sim_run.sh, default 1767225600000): host (`Clocks::with_epoch`) and harness (front/clock.js `opts.epoch`) count dates from it |
| 5 | front/clock.js in external mode added the wall ms since the last step to `Date.now()` | sub-tick wall noise in the harness's dates | external mode: `Date.now()` is exactly the host's game time |
| 6 | One connect thread per added bot (`Service::connect`) | the OS chose which bot joined first and at which tick (build_t: Bd0a and Bd0b swapped) | to an in-process simulated server (`net::mem::listening`) the connect runs inline, in request order (it does not block) |
| 7 | The harness clock moved to the smaller of its two connections' times, and moved inside the read callback | a timer at t fired before or after the events of t were handled depending on where the socket read split the lines (move_b: the command poll saw the command running or done; build_t: the online poll) | the clock follows the service connection once attached; a new host connection gets the game time at once (`Service::add_client`); the clock moves in a `setImmediate` after everything read before the clock line is handled (`scripts/sim/front/follow.js` `later`); no grant while the service connection is behind the other |

Checked and not a source here: the bots and the server already run on one thread in lockstep (`net::mem`, no reader threads); the service's
roster is a `BTreeMap`; the planners' budgets on the simulated host read the virtual clock.

## 3. Repeated runs (commit 4b80d5c5, `REF=origin/simdet-ci TESTS="move_b build_t" JOBS=2 scripts/sim/ci.sh`, 3 runs)

| Test | Fingerprint, run 1 / 2 / 3 | Ticks | Verdict |
| :-- | :-- | :-- | :-- |
| move_b | e245db5cecf772af / e245db5cecf772af / e245db5cecf772af | 2196 | FAIL x3 (death) |
| build_t | 22b3d042c4bac4a3 / 22b3d042c4bac4a3 / 22b3d042c4bac4a3 | 2426 | PASS x3 |

Before the behaviour changes of section 4 (commits 026f3128 to f31b2584): move_b 477465b4774244cd (656 ticks) in 7 of 7 runs (with
`SIM_TRACE`); build_t 22b3d042c4bac4a3 in all 10 runs from 026f3128 to 4b80d5c5 (peaceful: the feeding changes do not touch it). Before
fixes 6 and 7, the same hashes came in most runs but not all (move_b 2d8ee42b / 63c47ca6, build_t 6af24a49 / b94b52fa / a60647de / d50e9886). Wall time per test: move_b 8-15 s, build_t 8-12 s (was 16-36 s and 7-11 s).

## 4. move_b on the repeatable run

The test (scripts/t26/move_b.js) passes when the bot reaches the sky with no death and no server move. On the deterministic run the cave
(-12, -46, -24; surface 87, 133 blocks deep) holds skeletons, zombies and a creeper; the bot takes arrows from t243 on (before the kit).

- **First repeatable failure (477465b4)**: health 20 -> 0 at tick 606, dead 17 s into `surface`, never past y -38: the fight reflex
  (`work/bot/watch.rs` Fight) chased archers; `nav/go.rs` `feed` ate only between walk steps, its meal was cut by the reflex after 11 ticks
  (sword back in hand, use key let go) and not tried again; the bot died at 2 health with 31 cooked beef.
- **Fixes (Rust bot, small and local)**: `feed` eats again after a reflex took the body mid-meal (at most 3 tries) and also when hurt below
  18 food (vanilla heals only from 18 up); the Fight reflex eats when health <= 10, food < 20 and no foe is at arm's length (archers, a creeper
  still coming), at most 3 meals a fight, then takes the sword back.
- **Now (e245db5c)**: the bot eats in fights and heals, climbs from y -46 to about y -15, and dies at tick 2146 under the arrows of three
  skeletons (and a zombie) with food 19-20: sustained ranged fire outdamages regeneration while the fight reflex chases the archers in turn.
  The `surface` command then reports ok from the respawn point (sky), the test fails on the death.
- The temporary blocks named in the brief (`tempScanLeft 7`, 300-600 bot-seconds holding 3-4 temps) are the failure of the old, slower
  trajectories (300-700 s of game time). The repeatable run dies before it builds more than one pillar (left 0, removed 1): that cause could not
  be reproduced on this run, so it is not fixed here.

Pass rates on this seed: before 2/8 (move_b), 8/9 (build_t), each run a different game; after 0/3 and 3/3, each run the same game.

## 5. What is left

- move_b: the fight against several archers in a dark cave (retreat out of their line of sight, or pillar/wall off, instead of chasing each
  skeleton; eating earlier), then the stranded-temps case once a run gets that far. Each change to the bot moves the whole run; compare
  fingerprints and `SIM_TRACE` logs.
- The service's reconnect back-off and save debounce are still wall time (no simulated test disconnects).
- place_c's second client over TCP (sim_tcp) and other harness I/O that is not a counted request (a file read the test awaits) can still
  let a grant run while the harness works; the `[det] a request during a grant` line shows it.

## 6. Tried and backed out (2026-12-06)

- Not chasing an archer beyond 4 blocks (the walk to go on out of its line of sight): the bot died at tick 636 (09e84d8e), sooner.
- The fight's meal from 14 health down instead of 10: died at tick 536 (06d7157d). Kept: 10 (e245db5c, death at 2146).
Small changes move the whole run (one deterministic trajectory per commit); getting this cave's run to pass needs a fight policy against
several archers (cover, walls, pillars) rather than a threshold.

## SIMDET2: place_c and container_b repeatable too (2026-12-06)

After section 2, 8 of the 10 tests gave one fingerprint per commit; container_b (5d658062 / 1e52ff4f, 4536 ticks) and place_c
(2d23d69b / 23e77458, 19226 ticks) did not. New diagnostics: `SIM_TRACE=2` (`CI_ENV="SIM_TRACE=2"`) also prints every packet the server
sends with its length and FNV hash (`[sim] t<tick> <client> <# <name> <len> <hash>`), `SIM_DET_EVERY=N` prints `[det] t=` every N ticks
instead of 2400. Two traced runs diffed show the first tick and the first packet that differ.

| # | Source | Effect | Fix |
| :-- | :-- | :-- | :-- |
| 8 | `stop` set `stopping` first, then saved and flagged every bot's quit (service `Method::Stop`); the simulated host runs its last 10 ticks as soon as it sees `stopping` | the quits (and the cancelled commands) fell into one of the last ticks at a wall-time moment: container_b, whose test ends without remote.js's stop (scripts/bot/sim_run.sh sends it), differed in its final ticks | the quits and cancels are flagged before `stopping` is set |
| 9 | place_c's sharing bot (createBot over TCP to SIM_GAME_PORT, `host/sim_tcp.rs`) is no host request: its connect and packets reached the server at whatever tick the game had run to when the bytes crossed the socket | Sh0 joined at t665 in one run, t670 in the next | `net::mem::external_counts()` counts the outside connections' traffic (connections, closed, bytes in, bytes out); clock events carry it as `ext` once one has connected (`clock::event_ext`); a granted tick that sent an outside client anything ends the grant; scripts/sim/front/follow.js tracks the sockets to the game port (wraps `net.Socket.prototype.connect`) and grants only when every connect and end it made has reached the host, every byte it wrote is on the server's side and every byte the server queued is read |
| 10 | the server's bytes for that client and the host's clock event come on two sockets in either order | Sh0 read its share's answer before or after the clock moved to that tick, so its `sleep(1500)` (and the `request_download` after it) came a tick apart (t692 / t693) | follow.js holds the client's TCP data until the clock event that counts it has been applied (the same order as the host's own bots: a packet is read at the tick it was sent in) |
| 11 | `crypto.randomUUID()` in the harness: the Syncmatica placement id (src/transport/syncmatica.js `share`) travels in register_metadata, send_litematic, request_download | a new id, so new packet bytes, every run | scripts/bot/sim_clock.js: with SIM_EPOCH_MS set, `crypto.randomUUID` is a version-4-shaped hash of the epoch, SIM_SEED and a counter (harness only; the frozen JS bot body is untouched) |

Not wall-clock by nature, and not excluded: no packet field was left out of the fingerprint. Checked and not a source: keep-alive ids (the
simulated front end sends no keep_alive) and teleport ids (fixed values from the game state), the order of several clients in one tick (exchange runs clients in
connection order, the outside client's connection now joins at a fixed tick).

Three runs, commit b521604a (`REF=origin/simdet2-ci TESTS="container_b place_c tags build_t" JOBS=3 scripts/sim/ci.sh`, labels sd2r1-3):

| Test | Fingerprint, run 1 / 2 / 3 | Ticks | Verdict |
| :-- | :-- | :-- | :-- |
| container_b | 1e52ff4fe532bc25 / 1e52ff4fe532bc25 / 1e52ff4fe532bc25 | 4536 | PASS x3 |
| place_c | eb3e5ec57378a6da / eb3e5ec57378a6da / eb3e5ec57378a6da | 19211 | FAIL x3 (1156 wrong cells, builder) |
| tags | 9996da3e6fd7b2d8 / 9996da3e6fd7b2d8 / 9996da3e6fd7b2d8 | 628 | PASS x3 |
| build_t | d801fc62adf9b39d / d801fc62adf9b39d / d801fc62adf9b39d | 2466 | PASS x3 |

Plus two traced runs each before (container_b 1e52ff4f twice with the stop race still open: it showed only in some runs) and after the
fixes (place_c eb3e5ec5 twice). An outside client costs wall time: while Sh0 is connected every tick that sends it something is one
round trip (about 10 ms). A client whose socket dies unread cannot hang a test: after 5 s of wall time follow.js grants anyway and logs
`[det] outside client not settled`. Still open from section 5: the service's reconnect back-off and save debounce are wall time.

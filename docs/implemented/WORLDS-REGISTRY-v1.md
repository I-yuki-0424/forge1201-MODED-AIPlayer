# Worlds registry, port plan and load figures: how every Minecraft world is found and followed (TASK:20261129-085)

The owner's worlds (creative, survival, up to nine test worlds at once) describe themselves in one small file each, so the work console, the VPS dashboard and any other system find them by a fixed plan instead of by guessing container names.

## 1. The registry

`/mnt/data/forgeaip-play/worlds/<id>.json`, written by `scripts/t26/worlds.sh` when a world and its console start, removed when they stop (`up.sh N` / `down.sh N`, `console.sh test N` / `test-down`, `console.sh up` for the standing two). Mode 644, no secrets (names, ports, container names). Anything on the host may read the directory; the hub reads it **as untrusted input** (closed id pattern, http only, hostname pattern, 8 KB per file, 64 files, the file name must equal the id).

```json
{"v":1,"id":"test3","label":"Test world 3","kind":"test","slot":3,"mc":"1.21.1","profile":"fabric-1.21.1",
 "game":{"host":"100.77.246.23","port":25623},
 "containers":{"server":"forgeaip-w121-3","console":"fabric121-console-test-3"},
 "console":{"url":"http://fabric121-console-test-3:3020"},"started":1795957386,"seed":"-742197540009789874"}
```

`kind`: `creative` (slot 0), `survival` (slot 10), `test` (slot 1..9, the number of `up.sh N`). The ids are `creative`, `survival`, `test1`..`test9`.

## 2. The port plan (reserved)

`docker/tw/ports.json` is the plan; `tests/test_ports_pure.js` checks the compose files and the profile against it, `scripts/t26/ports.sh check` checks the running host (nothing but the tailnet address, or loopback for 3020, may listen in a reserved range; every registered game port inside the range and unique).

| Range | Use |
| :-- | :-- |
| **25620-25639** (reserved: Minecraft game ports, tailnet address `100.77.246.23` only) | 25620 creative · 25621-25629 test worlds 1-9 (profile `portBase` + N) · 25630 survival · 25631-25639 spare |
| 25590-25599 | the frozen fabric-26.1.2 profile's test worlds (legacy, not running; `up.sh` needs `PORT_PLAN=0` for it) |
| **3030-3039** (reserved: work consoles) | 3034 the one console (hub, tailnet) · `127.0.0.1:3020` the same hub on loopback, the origin of the Cloudflare tunnel route `bots.i-yuki.com`; the per-world consoles publish **nothing** (compose networks, port 3020 inside) |

The kernel's ephemeral range is 32768-60999, so no outgoing connection can take a reserved port; a kernel-level reservation (`ip_local_reserved_ports`) would add nothing and needs root. Docker publishes past `ufw`: the plan and `ports.sh check` are the guard.

## 3. Discovery and load figures (for the dashboard and anything else)

- **Files:** the registry directory above.
- **Docker labels** on the containers: `ai.forgeaip.world` (`creative`, `survival`, `test<N>`, `hub`), `ai.forgeaip.role` (`server`, `console`, `hub`), `ai.forgeaip.kind`, `ai.forgeaip.slot`, `ai.forgeaip.game-port`. Test servers and consoles carry them from their next start; the standing game servers when they are next recreated (adding labels recreates the container: not done while the owner may be playing). A dashboard that reads `docker stats` finds every world's server and console CPU / memory by these labels.
- **HTTP (tailnet / Access):** `GET /api/worlds` on the hub (`100.77.246.23:3034`): per world kind, slot, game address, containers, seed, `up`, bots, jobs, and from the console process: CPU %, memory, event-loop delay, the learned policies' inference load, and the game server's tick time. `GET /metrics`: the same as Prometheus text, `forgeaip_world_up`, `_bots`, `_bots_online`, `_jobs_running`, `forgeaip_console_cpu_percent` / `_rss_bytes` / `_heap_bytes` / `_loop_delay_p99_ms`, `forgeaip_inference_share_percent` / `_calls_per_minute` / `_p95_ms` (label `model`), `forgeaip_server_mspt`, `forgeaip_server_tps_target`, `forgeaip_hub_*`. Behind the same gates as the page (network or Cloudflare Access).
- The VPS dashboard is a separate repo with its own rules; nothing was changed there. It can read the registry files like it reads the collector's status files, or the hub's `/metrics`.

## 4. Up to nine test worlds at once

`up.sh N --new` per world (`suite.sh` starts `WORLDS` of them in parallel). Each world: a server (4 GB limit, 3 GB heap, 2 CPUs) and a console (1 GB, 1 CPU, state in a tmpfs: it goes with the world; `TW_CONSOLE=0` for none). `up.sh` refuses to start a world when the host's `MemAvailable` is below 5.6 GB (server + console + headroom), and when the game port is outside the reserved range. The hub joins each test world's network (`docker network connect`) and leaves it on `test-down` (else the network cannot be removed). Measured with eight at once: see section 6.

## 5. The Brain page (what the bots decide and what it costs)

`src/debug/brain.js`, per process (so per world). Events: the rule router's `decide` (unmet conditions → steps written), `step:*` and `run:*`; the walkers (`walk` with its layers `nav`, `voidnav`, `move3`, `route`, `legs`, tied together by one `cid`), the escape experts (`escape:*`), the pit expert's station choice (`pit.station`: candidates, banned, chosen by network / greedy / hop / footing). Aggregates per name (calls, ok, skipped, failed by reason, mean / p95 / max). Inference load: the three policies (`move3` MLP 2964-256-256-19, `route`, `pit`) are wrapped; the page shows calls, ms and the share of wall time of the last minute, beside the console's CPU, memory and event-loop delay. `GET /api/brain?since=&bot=&kind=&name=&bad=1&cid=&stats=1`. `BRAIN_TRACE=0` stops the events (the load figures stay). Tests: `tests/test_brain_pure.js`.

## 6. Measured (2026-11-29, 19:50-20:10 JST, Fabric 1.21.1, with creative and survival running)

- **Eight test worlds at once** (`up.sh N --new` for N = 1..8 in parallel, each with its console): all healthy after **80 s**; host memory 15.4 GB -> **42.0 GB used** (about 3.3 GB per server, 23 MB per idle console; 22 GB still available), load average 9.3 on 12 cores while they generated their spawn chunks, 11-12 % CPU per server afterwards, mspt 0.1. The hub listed ten worlds (`creative`, `survival`, `test1`..`test8`) with distinct seeds, each `up`; `ports.sh check` ok; a bot added in `test4` through the hub came online and `/w/test4/api/brain` answered. Teardown (`down.sh N --purge` x 8): no container, network or registry entry left, memory back to 15.4 GB.
- **Brain trace, live** (test world 1): a `move_to` 60 blocks away produced `expert/walk` and, inside it, `expert/nav` with the same `cid`, the failure reason (`unreachable: no move gets the bot any closer`) and 24 s; a `mine` on a block the instruction rejected produced `router/run:mine invalid_target`. The learned policies (`move3`, `route`, `pit`) did not run in these (NAV is the default mover, `move3` / `router` are settings, the pit expert needs a pit job): the Brain page shows their inference load when they do; their hooks are covered by `tests/test_brain_pure.js` (a wrapped policy counts its time) but the move3 / route walkers were not driven live.
- **Public name:** unauthenticated, the name answers 302 to the Access login, the origin gives 403 without an assertion; a signed-in request through the tunnel was not made (needs the owner's login).

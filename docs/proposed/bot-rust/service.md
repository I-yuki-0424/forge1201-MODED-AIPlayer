# BOT-RUST service: the seam between the JS console / harness and the Rust bot host (`aipbot serve`, `src/work/service/remote.js`)

`TASK-20261201-087`, stage 4 (docs/implemented/BOT-RUST-v1.md sections 1 and 5). The console stays JS (owner 2026-12-01); it and the T26 harness drive the
Rust host through the object they already use, the work service `svc`. With `BOT_RUNTIME=rust`, `require('src/work/service').WorkService` is
`RemoteWorkService` (remote.js): the same members, answered by one `aipbot serve` process over a unix socket. `BOT_RUNTIME=js` (default, or anything
else) keeps the JS service unchanged. This doc is the map of what callers use, the protocol, the host, the proxy, the security check and the tests.

## 1. Files

| File | What |
| :-- | :-- |
| `rust/aipbot/src/host/service/proto.rs` | the protocol: version, closed method list, argument validation, the wire forms (pure) |
| `rust/aipbot/src/host/service/mod.rs` | `Service` (roster, commands, views, settings, sites, temps, notes, state.json), `Config`, `serve` (`aipbot serve`) |
| `rust/aipbot/src/host/service/brain.rs` | `Ctl` (one bot's mailbox and snapshot), `SvcBrain` (runs the bot's command as a `Task` on the scheduler), `HostDeps` (router deps), `HostSite` (work facts for the action layer), `snap_json` |
| `rust/aipbot/src/host/service/state.rs` | state.json in the JS shape: defaults, sites / temps conversions, load, save |
| `rust/aipbot/src/host/service/socket.rs` | the unix socket: bind (0600), accept (at most 4 clients), per-client reader / writer threads |
| `rust/aipbot/src/host/sched.rs` | `Brain::after` added (default no-op): called after the position update, before the flush |
| `src/work/service/remote.js` | `RemoteWorkService`, `RemoteBot` (the mirror of a bot), `RemoteTemps` |
| `src/work/service/index.js` | the runtime switch (exports `WorkService` = the selected one, plus `JsWorkService`, `RemoteWorkService`) |
| `scripts/t26/run.sh` | `BOT_RUNTIME=rust` (env or argument): checks `rust/aipbot/bin/aipbot` of the mounted checkout, passes `AIPBOT_BIN` |
| `scripts/sim/ci.sh` | `CI_ENV="BOT_RUNTIME=rust"` is refused with the reason (section 7) |
| `scripts/bot/service_e2e.js` | the live end-to-end (section 8) |
| `rust/aipbot/tests/host_service.rs`, `tests/test_work_remote_pure.js` | the tests (section 8) |

## 2. What the callers use of `svc` (the map)

Callers: the console (`src/work/web/main.js`, `web/server.js`, `web/routes/*.js`), the hub (`src/work/hub`: it uses no `svc`, it proxies HTTP to
the world consoles), the debug feeds (`src/debug/harness_feed.js`, `src/debug/stuck.js`), the harness (`scripts/t26/lib.js`, `scripts/real/lib.js`
`openService`, `scripts/t26/*.js`, `scripts/ci/tags.js`, `scripts/native/container_b.js`). `scripts/sim/*.js` creates no service (front.js patches the
protocol client; the tests do). "rust" = what remote.js does today.

### 2.1 Service members

| Member | Used by | Sync / async, returns (JS) | rust |
| :-- | :-- | :-- | :-- |
| `new WorkService(opts)` (`dataDir, host, port, maxBots, reconnectMs, rcon, kit, known, display, worldDir, harness`) | web/main.js, real/lib.js | sync | same options; starts / connects the host (section 5) |
| `o.host, o.port, o.rcon, o.dataDir` | web/main.js, routes/brain.js, mine_b | fields | same (RCON stays with the JS side: the harness and the console talk to the server themselves) |
| `addBot(name, {job})` | routes/bots.js, openService, restore | sync, the bot view; throws Problem 400/409 | sync: checked locally (same rules), sent; a host refusal is a note and the record goes |
| `removeBot(name)` | routes/bots.js | sync | sync + sent |
| `status()` | routes/state.js, openService, lib.js `serverHas` | sync `{now, uptime, server, settings, rcon, temps, kit, maxBots, map, problems, bots, jobs, harness, log}` | sync, from the mirror (+ `runtime: 'rust'`; `jobs` empty) |
| `bots` (Map name -> rec) | harness (66 uses), routes/bots.js `has`, routes/brain.js, harness_feed, stuck.js | sync | the mirror (2.2) |
| `runCommand({bots, command, args})` | routes/bots.js, lib.js `command` | async `{started, refused, via?}`; afterwards `rec.cmd` is running | same; the started commands are in the mirror when it resolves |
| `botDetail(name)` | routes/bots.js | sync view + `held, history, cmdArgs, game` | async (the route awaits its handler) |
| `catalog()` | routes/bots.js | sync | the JS catalog (pure data) |
| `settings` (object; `Object.assign(svc.settings, …)`, `svc.settings.autoKit = false`) | openService, routes | sync field | a Proxy: a top-level write is sent (`set_settings`, closed keys on the host), a refusal is a note; nested writes are not sent (use `setSettings`) |
| `setSettings(s)` | routes/state.js | sync, returns settings | async |
| `listSites()` / `addSite(s)` / `removeSite(n)` | routes/state.js, tags.js, mine_b, place_c, build_t | sync (addSite throws Problem, checks the block is not air) | listSites async; addSite / removeSite sync on the mirror's `Sites` (same rules, same messages), then the host (which also does the air check); a host refusal rolls the mirror back and is a note |
| `sites` (a `Sites`) | tags.js (`env.sites`), commands | sync | a `Sites` rebuilt from the host's `sites` events (reads only) |
| `temps` (`list(pred)`, `size`, `counts()`, `sample(dt)`, `over`, `converted`, `add/remove` wrapped by mine_b) | lib.js `open`, move_a, move_b, mine_b | sync | mirror refreshed once a second (`temps`); `sample` asks the host and updates `over`; `add/remove` 501 |
| `log`, `note(level, msg)`, `on('event')`, `on('change')` | routes/state.js, web/server.js, build_t, stuck.js | sync | notes pushed by the host; `note` local |
| `problems.list`, `problemsView(n)` | mine_b, place_b, routes/state.js | sync | `{list: []}` (the problem log is the work bot's) |
| `harness`, `harnessBots()` | web/main.js, routes/brain.js | sync | same (the console's own HarnessFeed) |
| `known` | web/main.js | field | same |
| `restore()` | web/main.js | async | the host's `restore` (once, before any bot) |
| `stop()` | everything (lib.js wraps it three times) | async | `stop` on the host, then the child is waited for (killed after 8 s) |
| `_moved(name, m)` (wrapped by lib.js `countMoves`) | lib.js | sync | defined; the host makes no server moves (no RCON in the host) |
| `envFactory(bot, cancel)` | tags.js (`scriptLib.runScript(.., env)`) | sync, the work env | an env whose scripts run in the host: script.js `runScript` hands a script to `env.runRemote` (one line in script.js), which sends `run_script` with the env's `sites` and `policy` as plain data and resolves with the `script` event; a set `cancel.cancelled` sends `cancel` once. Its other members (exec, run, travel, ...) throw 501 (they run in the host) |
| `_pitPolicy(depot)` | tags.js | sync | the same pure janitor.pitPolicy over the mirror's sites and settings |
| `_envFor`, `_command`, `_jobView`, `_actView`, `_buildFrom` | mine_b, place_b, place_c, smoke | sync | **501 not ported** (jobs) |
| `jobs` (Map), `createPit`, `createConstruct`, `createBuild*`, `createLayout`, `previewLayout`, `startJob`, `pauseJob`, `cancelJob`, `wrapJob`, `deleteJob`, `repairJob`, `jobDetail`, `assign`, `unassign*`, `botsInRange`, `supply`, `syncPlacements`, `stageMaterials`, `material*`, `litematicPreview` | routes/jobs.js, mine_b, place_b/c, build_t | sync | `jobs` empty; the rest **501** |
| `runScript`, `startRoutine`, `leavePit`, `kitBot`, `resumeBot`, `inventory`, `moveStack`, `moveAllStacks`, `map*`, `enderStorage`, `players`, `surface`, `survey`, `containersNear`, `nearbyEntities`, structures (`listStructures` ...), scripts (`listScripts` ...), `checkRange`, `dimensionsList`, `rcon` | routes | mostly sync | **501** |
| `blockAt(x, y, z, {dim?, bot?})`, `blocks(box, {dim?, bot?})` (region.js `readRegion(svc, box)` in slabs) | the T26 tests' world reads (test-reads.md) | async | the host's world store: `block_at` (a name or null) and `blocks` (`{palette, runs}`, at most region.js MAX_CELLS cells); scope `dim`: only bots in that dimension, `bot`: only that bot's world (a bot that does not have the chunk: null); the JS service answers the same shapes from its bots (library.js) |

### 2.2 Bot records and bot objects (what callers read deep)

| Field | Read by | rust (mirror) |
| :-- | :-- | :-- |
| `rec.name, state, job, error, removed, since` | status users, harness_feed, lib.js | from the host's view |
| `rec.cmd.{id, name, args, status, started, result, progress}`, `rec.cmd.cancel.cancelled = true` | lib.js `command` (polls status every second, cancels on timeout), harness_feed | from views and `cmd` events; the `cancelled` setter sends `cancel {name, id}` once |
| `rec.bot.entity.position` (Vec3; `.floored()`, `.offset()`), `entity.onGround`, `velocity`, `yaw`, `pitch` | smoke, mine_b, place_c, build_t, move_b | snapshot; a new Vec3 per snapshot, so a held reference keeps its values as with prismarine-physics |
| `rec.bot.health, food, isAlive, game.{dimension, gameMode, minY, height}, time.age` | lib.js `budget`, place_c, build_t | snapshot |
| `rec.bot.spawnPoint` (Vec3) | mine_b, build_t (their start column) | snapshot (`spawnPoint` of the raw view: the spawn_position packet, 0 0 0 before it, as mineflayer) |
| `rec.bot.inventory.items(), slots, emptySlotCount()`, `heldItem`, `quickBarSlot`, items' `name, count, durabilityUsed, maxDurability` | views, scripts | snapshot (slot order as prismarine-windows) |
| `rec.bot.registry` | container_b | prismarine-registry of `MC_VERSION` (static data, built lazily) |
| `rec.bot.on('death')`, `on('spawn')`, `on('end')` | lib.js `countDeaths`, mine_b | emitted from the snapshots (deaths counted by the host's brain) |
| `rec.bot.on('blockUpdate')`, `bot.blockAt`, `bot.findBlocks`, `TB.scanBox(bot, …)`, `skills/world.fromBot(bot)`, `bot.__native`, `bot.__fallGuard`, `bot.chat` | move_a, move_b, mine_b, place_c, build_t, smoke | **not mirrored**: the world stays in the host. `blockAt` / `findBlocks` / `chat` throw 501; `on('blockUpdate')` never fires |

**Staleness bound of the mirror**: the brain refreshes a bot's snapshot every `SNAP_MS` = 50 ms of real time (after the pass's position update); the
service pushes changed views every `view_ms` = 100 ms; a worker pass is at most 10 ms (`PASS_MS`); the socket adds well under a millisecond. A value
read from the mirror is at most about 160 ms behind the host (three game ticks at x1), the temps list at most about 1 s. A command's state is
exact at the moment `runCommand` resolves (the answer carries it) and at its end (the `cmd` event).

### 2.3 state.json

The host reads and writes `<dataDir>/state.json` in the JS service's own shape and key order (`settings, seq, sites, placed, temps, bots, jobs`), so a
console can be switched between the runtimes on the same data. Settings unknown to the host are kept; jobs are not ported and are written back
verbatim (and listed with `notPorted: true`); a bot's `job` is kept when its job exists (as `restore` does). Written 500 ms after a change and on
`stop`, via a temporary file and a rename, mode 0600. Tested with a JS-shaped file (section 8).

## 3. Protocol (v1)

Transport: JSON lines over a **unix socket** (decision in section 4). Every line is one JSON value, `\n`-terminated, at most 64 KiB.

- Request: `{"v":1,"id":N,"m":"<method>","a":{...}}`. `v` must be 1 (else `version`), `id` an integer 1..2^53 the caller picks, no other top-level keys.
- Every request gets exactly one answer, in order: `{"id":N,"ok":true,"r":…}` or `{"id":N,"ok":false,"err":{"code","msg","status"}}`. A line that is not a
  request (not JSON, no valid id) is answered with id 0; the connection stays. A line over 64 KiB closes that connection.
- Error codes (closed): `bad_request` 400, `invalid` 400, `not_found` 404, `conflict` 409, `not_ported` 501, `unavailable` 503, `version` 400, `internal` 500.
- Events (no id): `script {name, id, result}` (a script ended), `views {t, bots: [{view, raw}]}` (changed bots only; `view` = bots.js `_botView` shape, `raw` = the mirror's snapshot), `cmd {name, cmd, ticks}`
  (a command ended), `note {t, level, msg}`, `settings` (the whole object), `sites` (the list), `removed {name}`.

Methods (closed, `proto::METHODS`); every argument object has a closed key list and typed values (`proto.rs`):

| Method | Arguments | Result |
| :-- | :-- | :-- |
| `hello` | `v` (must be 1), `client?` | `{v, runtime, version, pid, server, maxBots, viewMs, snapMs, settings, sites, notPorted}` |
| `restore` | — | `{bots, jobs}`; once, before any bot (`conflict` after) |
| `status` | — | the JS `status()` shape (+ `runtime`) |
| `add_bot` | `name` (3-16 of `[A-Za-z0-9_]`), `job?` | the bot view; `conflict` when it exists or `maxBots` is reached. No address: the host connects only to its `--server` |
| `remove_bot` / `bot_detail` | `name` | `{ok}` / view + `held, history, cmdArgs, via, game, since, attempts` |
| `run_command` | `bots` ("all" or 1..64 names), `command` (one of the 33 catalog names), `args` (object, at most 4 KiB as JSON) | `{started, refused, via?, cmds}`; `not_ported` for the work layer's commands and `move_to` with `dim`; the 17 action-layer commands' arguments are checked by `skills::validate_args` (a refusal per bot, as JS) |
| `cancel` | `name`, `id?` | `{cancelled}` |
| `set_settings` | keys of `proto::SETTINGS` only, each typed (booleans, enums, `tempBlock` text, ranges, `toolPolicy`, `display`, `endDumpEnder`) | the whole settings object |
| `list_sites` / `add_site {site}` / `remove_site {name}` | `site`: the closed site keys, short strings, coordinates in range; `Sites::add` checks the rest | listSites' shape / the site / `{ok}` |
| `temps` | `by?`, `area? {x0..z1}` | `{size, converted, list}` (at most 20 000 rows) |
| `temps_sample` | `dt?` (0..60) | `over` |
| `run_script` | `name`, `script` (an object script.js `validate` accepts, at most 16 KiB), `policy?` (janitor.pitPolicy's 14 keys only, 4 KiB), `sites?` (`{reach, list}`: at most 256 sites of the closed site keys) | `{id}` at once (`conflict` when the bot is offline or busy, `not_found`, `invalid`); the outcome comes as the event `script {name, id, result}` (`result` = runScript's `{ok, ended, steps, log, reason?, detail?}`); `cancel {name, id}` stops it |
| `notes {n?}`, `problems`, `block_at {x, y, z}`, `metrics`, `save`, `stop` | | log tail; `{list}`; name or null; `{rssKb, cpuS, clients, bots, ticks, passes, late}`; `{ok}`; `{ok}` then the host exits |
| the 14 job / work-bot methods (`create_pit` … `kit_bot`, without `run_script`) | not checked | `not_ported`, naming the JS module the port replaces and where it plugs in on the host |

## 4. Transport decision: a unix socket, not TCP

The consoles run in containers of rootless Docker as root inside, i.e. as `coder` on the host (docker/tw/console.yaml, creative.yaml: no `user:`), so a
unix socket in a directory both containers mount is reachable from a sibling container and protected by its mode (0600, same uid on the host). A unix
socket needs no port, cannot be published past ufw by docker and is not reachable from any network. Loopback TCP would be a port in the container's
namespace that any process of the namespace can reach, with nothing gained. So:

- **harness** (now): remote.js starts the host as a child process in the test container (`AIPBOT_BIN`, set by run.sh) with the socket in the service's
  data directory (`/tmp/real-live-*/aipbot.sock`, inside the container only); the host dies with the test (`stop`, else SIGKILL at exit).
- **consoles** (deployment, the orchestrator's): a sibling container `aipbot` per world on the world's compose network (it needs the game server by
  name), with a host directory mounted in both, e.g. `/mnt/data/forgeaip-play/aipbot/<world>/` (mode 700) -> `/run/aipbot`; the console gets
  `BOT_RUNTIME=rust AIPBOT_SOCKET=/run/aipbot/host.sock` and the host `serve --socket /run/aipbot/host.sock --data /work --server <server>:25565`. No
  compose file was added in this part (the production consoles were not to be touched); `aipbot` runs in the node image or `debian:bookworm-slim`.

## 5. The host (`aipbot serve`)

`aipbot serve --socket PATH --data DIR --server host:port [--max-bots N] [--reconnect-ms N] [--workers N] [--view-ms N]`. One process per world (as the
JS service: settings, sites, temps and state.json are per world). It owns the vanilla `Kit`, the shared world store (`client::Shared`), the work
registries (`WorkShared`: temps with the service's alive / others callbacks, sites, temp blocks; the bots' own boxes as the `Rules.placed` set) and the
scheduler (`host::sched::Host`). Threads: accept, one reader + one writer per client, the main loop (`Service::pass` every `view_ms`: states,
reconnects, finished commands, view events, the delayed save), one connect thread per connection attempt, net's reader per bot, the workers.

- **Roster**: `add_bot` connects in its own thread (`Bot::connect`, offline mode, `Options.fall_guard` from the setting `fallGuard`), then hands the bot
  and its `SvcBrain` to the scheduler. States `connecting` -> `online` (alive, physics running) -> `offline` when the brain leaves the worker (connection
  closed); reconnect with the JS back-off `reconnectMs * 2^min(attempts, 5)`, at most 60 s.
- **Commands**: `run_command` validates, follows site links (links.js: `site` -> coordinates, deposit / withdraw on a linked machine go to its
  container, smelt / craft on a machine refused), refuses busy / offline bots, and orders the brain: router.js `ROUTED` commands through
  `stack::router::run` (unless `rawCommands`), the others straight to `skills::execute`. The brain starts the task after the pass's position update,
  gives it `physics_tick` when the bot's physics stepped, resumes it every pass with the turns it asks for (`run_turns(64)`), and reports the
  `Outcome`; the service stores `rec.cmd.result` in the JS shape (`{ok, reason, detail: JSON cut to 240, ms}`) and the history (12).
- **The work layer** (work-bot.md section 7): every served bot's brain has a `WorkCtx` (the service's `Work`: the lines at containers
  `queue::Gates` with index.js's limits and `_slotsFor`, the shared `Misses`, the other bots' positions, the settings experts / navigator /
  stackJobs / teleport / chestSlots; the bot's `PerBot` stations). An order is a `brain::Kind`: `Instr` (the router's commands run over the work env
  `BotEnv`: its `travel` is NAV, `escape` the walker to the surface, `night` nav's shelter, as env.js `command`), `Op` (commands.js `_exec`: the
  operator's `move_to` walks in legs beyond 56 blocks and climbs (moves.js `climbTo`), `deposit` / `withdraw` at a cell through the container's
  line, `build_bridge`, `surface`), `Script` (`run_script`). `HostDeps` (the plain router) stays only for a brain without the work layer (the
  `aipbot sim run` scenarios).
- **Not in the host yet**: RCON (`lift`, `rejoin`, `goBack`, `back`, `discard`'s clear answer as env.js without RCON: refused / walk), reflexes (pure
  parts ported, the watcher not), the guard, the fall guard of the build, the physicsTick-gap warning, display, glow, the brain trace.
- **Where the rest plugs in**: a job's unit is one more `brain::Kind` on the same `SvcBrain` over the same `BotEnv` (`within`, `job_dim`,
  `policy`, `box_` set from the job; `Work::worker` for the guard and the drowning check); the job registry and the crew ledger live in a
  `service::jobs` module beside `Inner.jobs` (today the kept JSON); `proto::NOT_PORTED` names each method's JS module.

## 6. Not ported (answered `not_ported` / 501, by design of this stage)

Jobs (layout, gather; pit, construct and build jobs are ported, and since unit a3c they come back after a host restart and the crew members
`assign` / `unassign` / `unassignMany` / `resumeBot` answer: unit-a3c.md), `kitBot`, `leave_pit`, the operator commands `trades`, `trade` and `break_bedrock` (unit a3d:
docs/proposed/bot-rust/unit-a3d.md; the stored scripts, routines, `say`, `teleport`, `come`, `bridge` and `expert_*` are ported there), operator RCON helpers, maps, inventories pages, the problem log, the bot object's
world reads (`bot.blockAt`, `blockUpdate`: the tests read through `svc.blockAt` / `svc.blocks` or RCON, test-reads.md). Consequence for
the T26 tests: of the nine CI tests only those that use nothing but `addBot` / `runCommand` / RCON run on `rust` today (none of the nine: move_a reads
`blockUpdate` and scans blocks through the bot; tags runs a work script through `envFactory`; the others create jobs). `scripts/bot/service_e2e.js` is
the test that does.

Ported since (unit a3a, unit-a3a.md): the Litematica page: `syncPlacements`, `litematicPreview`, `createBuildFromPlacement` (construct builder;
`builder: 'legacy'` stays 501), `materialStock`, `materialCheck`, `stageMaterials`, `supply` (the last four over the console's RCON).

Ported since (unit a3b, unit-a3b.md): the structure library (`listStructures`, `structureDetail`, `structureFile`, `structureLayer`, `putStructure`,
`editStructure`, `deleteStructure`, `generate`: structures.js run in the console process over `<dataDir>/structures`), `createBuild` (ends in the
host's `build_from`; the crew is `spec.bots`), and `deleteJob` / `repairJob` of a build job (host methods `delete_job`, `repair_job`; pit and
construct jobs still answer `not_ported` there).

## 7. Harness

> **Superseded 2026-12-03 (the switch, docs/implemented/BOT-RUST-v1.md section 9):** BOT_RUNTIME defaults to rust on Fabric 1.21.1 (src/work/service/runtime.js);
> run.sh builds / checks the binary with scripts/bot/ensure.sh; scripts/sim/ci.sh runs the Rust host on the simulator by default (`aipbot sim serve`, sim.md);
> the consoles run one host container per world (section 4's plan, built: docker/tw/{creative,survival}.yaml `aipbot-<world>`, scripts/t26/console.sh test N).

- `scripts/t26/run.sh N script.js BOT_RUNTIME=rust` (or the variable in the environment): checks `rust/aipbot/bin/aipbot` of the mounted checkout
  (`REPO` or the main checkout; build it with `scripts/bot/build.sh`) and passes `BOT_RUNTIME=rust AIPBOT_BIN=/app/rust/aipbot/bin/aipbot`; remote.js
  starts the host next to the script in the same container. The binary is built on bookworm and runs in node:20-slim.
- `scripts/sim/ci.sh` with `CI_ENV="BOT_RUNTIME=rust"` exits 2 with the reason: the simulator's packet front end (`scripts/sim/front.js`) is a fake
  protocol client inside the node process, so there is no TCP server for the host; it becomes possible when the simulator is linked into the host
  (BOT-RUST-v1 stage 4, "the simulator linked in-process for tests"). remote.js also refuses `SIM_BIN` with the same reason.

## 8. Tests and results (2026-12-02)

- `rust/aipbot/src/host/service/proto.rs` unit tests: every method parses with valid arguments; 17 invalid argument cases refused `invalid`; the
  envelope (missing / zero / fractional id, wrong or missing version, unknown method, extra keys, non-objects, empty, truncated, over-long lines,
  over-large args); wire forms. `tests/host_service.rs` (real unix socket, no game server: connections to 127.0.0.1:1 are refused): every method
  over the socket incl. the 15 not-ported ones, the roster's offline / back-off and its notes, refusals with the right code, events (views, notes,
  settings, sites), malformed lines answered with id 0 and the connection kept, an over-long line closing only its own connection, a second client,
  socket mode 0600, state.json keys and mode; a JS-shaped state.json (settings with an unknown key, two sites with a link, placed with bad entries,
  temps, two bots, a pit job) restored and written back (job verbatim, bad `placed` dropped, the missing job's bot kept without its job); 20 000
  generated requests (random methods, keys, values, byte mutations) and 5 000 random byte strings plus deep nesting: every answer is JSON with a
  closed error code, nothing panics. All pass.
- `tests/test_work_remote_pure.js` (in `tests/suite.txt`): remote.js against a fake host on a unix socket (section 2 behaviours, cancel sent once,
  settings refusals as notes, sites rolled back, 501 members, stop, the runtime switch in index.js both ways, a missing socket / binary named).
  The JS suite: all 119 files pass (node 20, `npm test`).
- **Live end-to-end** (`scripts/bot/service_e2e.js`, test world 3, NEW world of seed 1082013240725284109, Fabric 1.21.1, x1): `BOT_RUNTIME=rust`: the
  harness's own `T.open` added 4 bots through remote.js (host started by remote.js in the test container), each sent `move_to` 8 blocks out and then
  `mine` of a floor cell two further through `runCommand`; the server (RCON) found every bot within 0.2 blocks of its target, every cell air and one
  cobblestone in each pack: **9/9** (8 bot trials + "the host adds no TCP listener": the only listener in the container's namespace was Docker's
  embedded DNS 127.0.0.11, there before the host started). The first run had the same 8/8 bot trials; its listener check compared with an empty list and flagged that DNS listener, so it now compares after with before. `BOT_RUNTIME=js`, same script, same world: **9/9**.
  Results: `/mnt/data/forgeaip-play/t26/out/e2e-rust2/`, `e2e-js/`.
- **Security**: the host listens on nothing but its socket (above); `ss -ltn` on the host before and after the runs: identical (34 lines; the
  harness container publishes nothing); `scripts/t26/ports.sh check` clean. The host's only outgoing connections are to `--server` (no request
  carries an address, `add_bot` takes a name only). Requests are closed lists with size caps (line 64 KiB, args 4 KiB, 64 bots, 4 clients, a
  bounded queue per client: a client that does not read is dropped, never blocks the host). No `unsafe`, no `unwrap` / `expect` / panics on socket,
  file or network data (the tests' generated input). The console's protections (hub X-Work + Origin, world consoles' session/CSRF, Host checks,
  proxy-header refusal, closed validation) are unchanged: remote.js sits under the same routes; the HTTP surface is still only the console.
- **tags A/B** (section 9).

## 9. tags with `BOT_RUNTIME=rust` vs js (same seed, a NEW world each, test world 3)

`scripts/t26/run.sh 3 ../ci/tags.js BOT_RUNTIME=js|rust LIMIT_MIN=6 REPLAY=0`, seed 1082013240725284109 (the CI seed), 2026-12-02 ~04:55 JST:

| Runtime | Verdict |
| :-- | :-- |
| js | **2/2** (supply: pickaxe and 16 torches from the tagged chests, decoy untouched; storage: raw iron + coal in `ore`, gravel in `trash`, pearls in `any`, none left) |
| rust | **no verdict**: the setup ran through remote.js (the bot came online in the host, the five sites were tagged through the host, RCON setup), then the test stopped at `svc.envFactory(rec.bot, cancel)`: `envFactory is not ported to BOT_RUNTIME=rust yet` (exit 1) |

**Not the same verdict.** tags is free of jobs but not of the work bot: its trials are work-layer scripts (`scriptLib.runScript` with the work env:
`take_tool`, `take` with reach / approach, `put_away` = the janitor). These are not this part's (the work-bot port is). The same A/B is the
acceptance check of that port. The job-free seam itself is shown equal by service_e2e (9/9 on both runtimes).

**After the work-bot port (2026-12-02, branch of the work-bot agent):** the same A/B, `scripts/t26/run.sh N ../ci/tags.js BOT_RUNTIME=rust|js
LIMIT_MIN=6 REPLAY=0`, NEW worlds of seed 1082013240725284109 (test worlds 1 and 2, in parallel, 09:3x JST): **rust 2/2, js 2/2**, the same server
findings and the same script logs (supply: pickaxe from ci-tools, 16 torches from ci-free, decoy untouched; storage: raw iron + coal in ore, gravel
in trash, torches + pearls in any, nothing left). Logs: /mnt/data/forgeaip-play/t26/out/tags-real-rust.log, tags-real-js.log. In the simulator
(work-bot.md section 2.5): tags rust 2/2 = js 2/2, container_b rust PASS.

## 10. Open

- The work bot (env, scripts, janitor, jobs) is the next port; until then the T26 tests other than service_e2e cannot run on `rust` (section 6).
- Simulated CI on `rust` needs the simulator linked into the host (section 7).
- The bot object's world reads (`blockAt`, `blockUpdate`, `scanBox` through the bot) are used by move_a, move_b, mine_b, place_c, build_t for their
  grading: either the tests read the world from RCON / `await svc.blockAt` (a change of the tests) or the mirror gets a block-update stream of
  watched areas (a protocol addition). Asked below.
- Console deployment (a sibling `aipbot` container per world, section 4) is the orchestrator's.

## 11. Work bot part 3 (2026-12-02, work-bot.md section 8)

- **RCON in the host**: `aipbot serve ... --rcon host:port`; the password only from the environment (`AIPBOT_RCON_PASSWORD`, else
  `RCON_PASSWORD`), never an argument. remote.js passes `--rcon` when the service has RCON (its own options, or the harness's
  `RCON_HOST` / `RCON_PORT` / `RCON_PASSWORD` when the harness injected its shared client), the password in the child's environment only.
  `aipbot sim serve` points the host's client at the simulated server's RCON. One connection on its own thread (`rcon_link.rs`); a bot's
  task waits for the reply tick by tick. **Closed forms only** (`rcon_link::allowed`): `tp <bot> <x> <y> <z>`, rejoin's
  `execute in <dim> if block … minecraft:air if block … minecraft:air run tp …`, the server jump's `execute in <dim> run tp …`,
  `clear <bot> <item>[{Damage:N}] <n>`, `data get entity <bot> SpawnX|SpawnY|SpawnZ`; names, items and numbers checked; anything else is
  refused before it reaches the server. `status().rcon` is true with it. The host listens on nothing new.
- **Events**: `moved {name, m}` (a server move the work env made: lift, back, goBack, rejoin); remote.js calls `_moved` (the harness's
  counter) and notes it as bots.js does. Reflex notes (`<bot>: reflex fight …`, `… over; the work goes on`) and the view's `reflex`.
- **Ported commands** (Kind::Op over the work env, argument checks as commands.js `_checkArgs`): `journey`, `move_to` with `dim`, `gather`,
  `obtain`, `set_spawn`; still `not_ported`: `trades`, `trade`, `break_bedrock`, `bridge`, `come`, `expert_*`, `say`, `teleport`, and the
  jobs.

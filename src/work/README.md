# src/work: the pure-bot work layer (bots that need no decisions)

Bots that dig pits, build structures, collect items and carry out one-off commands, beside the RL agent (nothing here is in the RL action space).
Spec and history: [WORK-CONSOLE-v1](../../docs/implemented/WORK-CONSOLE-v1.md), [WORKERS-v1](../../docs/proposed/WORKERS-v1.md). The page is `public/work/`.

```
console.js     entry point (node src/work/console.js); compose files point here
web/           the HTTP console: nothing here knows what a bot is, it calls the service
service/       WorkService: the one object everything goes through (a class in several files, one per concern)
jobs/          what a crew does together: the ledger and the job kinds
bot/           what ONE bot does: loop, environment, recovery, defence, upkeep, scripts, tagged blocks
operator/      what a person sees and sends: command forms, inventory pages
world/         the world as data: map from region files, NBT text
display/       the in-game display (lines: block_display entities)
escalation.js  request to the DPOD router (not wired into any job)
```

## "I want to change ..."

| I want to change ... | file |
| :-- | :-- |
| what happens when a command's precondition does not hold (far, wrong tool in hand, sealed in): the chain unstick / move / equip, the rule table / the preconditions of an instruction | `src/stack/router.js` (`decide`, `run`) / `src/skills/preconditions.js`; the top calls `env.command` (`bot/env.js`), `_command` (`service/commands.js`); settings `rawCommands`, `stackJobs`; spec docs/implemented/COMMAND-STACK-v1.md |
| how a pit is cut up, lanes, haul road, how a unit digs | `jobs/pit.js` |
| who gets which unit, leases, retries, stuck units | `jobs/crew.js` |
| how a structure is built by a creative crew (Litematica: flight, placement into the air, vanilla placement rules, survey, stages, repair) | `../build/` (job kind `construct`, `service/construct.js`; docs/implemented/BUILD-v2.md) |
| how a structure is built by a survival crew (scaffold, order) / edited | `jobs/build.js` + `builder/` (the old builder) / `jobs/blueprint.js` |
| "collect N of X" | `jobs/gather.js` |
| the loop of a bot at work: claim, run, wait, fix, retry | `bot/worker.js` |
| what a job may ask of a bot (execute, recover, discard, tools) | `bot/env.js` |
| moves only the work layer uses (climb, pillar) / leaving a pit | `bot/moves.js` / `bot/exit.js` |
| water rules / defence / problem log and glow | `bot/water.js` / `bot/guard.js` / `bot/problems.js` |
| what a bot keeps, throws away, puts in which chest | `bot/janitor.js`, `bot/discard.js` |
| scripts (recovery when a tool or item is missing; one tool script per class: replace-tool/-sword/-axe/-shovel) | `bot/script.js` |
| which containers a bot may use (the setting `reachChunks`, 50 chunks, Ender first) / getting it to a chest in another layer | `bot/sites.js` (`reachable`, `sources`, `setReach`) / `bot/reach.js` |
| the dump at the end of a finished job | `bot/enddump.js`, `_endDump` in `service/workers.js` |
| the final sweep of a pit (every chunk from the top, leftovers sent back) | `jobs/pit_sweep.js` |
| tagged blocks, purposes, labels, links, portals | `bot/sites.js` (rules), `service/library.js` + `service/links.js` (service) |
| Ender Storage (colours, what is inside) | `world/enderstorage.js`, `service/ender.js`; opening the chest: `transport/forge_windows.js` |
| what a bot never breaks / what it picked up again | `skills/fixtures.js` (rule), `bot/janitor.js` (the shulker depot) |
| long walks, portals, routes across dimensions | `bot/travel.js`, `bot/portal.js`, `bot/route.js`, command `journey` in `service/commands.js` |
| dimensions: names, limits, designated ranges, 1:8 conversion / jobs and commands in another dimension (a gate only; `move_to` with `dim`) / the server jump (off by default) | `world/dimensions.js` / `_dimSpec`, `checkRange`, `_enterDim` (`service/jobs.js`, `service/workers.js`), `_journey`, `_serverJump` in `service/commands.js` |
| server moves (RCON tp): the setting, who obeys it | setting `teleport` (off = none at all): `lift`, `rejoin` in `bot/env.js`, `_serverJump` / `teleport` in `service/commands.js`, `_watchDimension` in `service/bots.js` |
| how big a pit may be (100 x 100 chunks, the unit cap) | `MAX_CHUNKS` in `service/common.js`, `MAX_UNITS` in `jobs/pit.js` |
| work over an abyss (bridge, sneak walk back) / what is under a cell / a gap between the bot and its station (End platform to island) | `bot/bridge.js` (`workOver`, moves `bridge`, `sneak_walk`; `gapOn`, `planToward`, `bridgeToward`) / `bot/abyss.js` / `goToStation` in `jobs/pit.js` |
| a bot in another dimension than its job (died, respawned) | `env.jobDim` / `env.wrongDim` (`bot/env.js`), the check in `bot/worker.js`, `travel.js`, `goToStation`; the restart through the gate: `_workerEnded`, `_enterDim` (`service/workers.js`) |
| breaking bedrock (frame, WIP) / villager trades (WIP) | `bot/bedrock.js` (setting `bedrockExploit`) / `bot/trade.js` (commands `trades`, `trade`) |
| the layer gate (a layer is read before the layer below opens) / the check itself | `needCheck`, `checkDone`, `requeueUnit` in `jobs/crew.js` / `checkLayer` in `jobs/pit.js`, hook in `bot/worker.js` |
| the shared list of placed blocks (water seals, pillars ...): registered, forgotten when broken, cleaned up / beds and blocks over chests | `bot/temps.js` (+ `place {temp}` and `mine` in `skills/commands/block.js`) / `skills/fixtures.js` (`isBed`, `coversContainer`) |
| automatic retry of stuck units (setting `autoRepair`) | `_maybeFinish`, `_watchRepair` in `service/workers.js` |
| the map's layer view (Nether) and its controls | `sliceColumns` in `world/mca.js`, `public/work/map.js`, `dimPicker` / `sliceControl` / `selectTools` in `public/work/widgets.js` |
| the learned cell-level walk (setting `move3`: bridges, pillars, descents, digging inside the pit, recovery after a fall or a push) / its rules, observation, policy | `walk3` in `src/experts/move3/walk.js`, hooked at the top of `travel` in `bot/env.js`; `rules.js` / `obs.js` mirror `rl3/` (docs/implemented/MOVE-v3.md) |
| where a pit bot stands and what it digs from there (method `expert`, setting `pitExpert`: the unit is a band of two layers of a chunk) | `jobs/pit_expert.js` (the unit runner), `src/experts/pit/` (model, features, scoring network), `planPit` / `unitCells` in `jobs/pit.js` (docs/implemented/PIT-EXPERT-v1.md) |
| walking to a place (the chunk-exit router first, the old legs and the movement expert as fallback; setting `router`; counters in the health row) | `travel` in `bot/env.js`; the router in `src/experts/route/` ([ROUTE-v1](../../docs/implemented/ROUTE-v1.md)); the old legs `bot/travel.js`; level targets (`level`) in `bot/reach.js` and `jobs/pit.js` (`goToStation`) |
| the trained movement / stuck-escape experts (when they run, the setting, the commands) | `useExpert`, `expertMove`, `expertEscape` and the `return` / `lift` / `travel` hooks in `bot/env.js`; the experts themselves in `src/experts/` ([EXPERTS-v1](../../docs/implemented/EXPERTS-v1.md)) |
| reflexes (fall, lava) / how a stuck bot gets out | `bot/reflex.js` / `bot/escape.js`, `recover` and `lift` in `bot/env.js` |
| routines (a script repeated until Stop), tool durability policy | `runLoop` in `bot/script.js` + `service/library.js`; `skills/options.js` (`toolPolicy`), `bot/moves.js` (`stash_worn`) |
| lines at beds and containers (FIFO, time limit, sent away) / the bed command | `bot/queue.js` (`Gates`) + `queued` / `reserve` in `bot/env.js` / `bot/bed.js`, `_setSpawn` in `service/commands.js` |
| a floor, a wall or room walls of one block (the Place page) | `jobs/layout.js` (cells), `createLayout` / `previewLayout` in `service/jobs.js`, `public/work/page_place.js` |
| a pillar with no blocks (digs one from the undug pit) / a bot put back on its feet when it gives up | `harvestBlock` in `bot/moves.js`, `env.within` / `env.goBack` in `bot/env.js`, `bringBack` in `bot/worker.js` |
| the roster, reconnecting, bot views | `service/bots.js`, `service/views.js` |
| creating, starting, pausing jobs | `service/jobs.js` |
| the worker loop's reaction to failures (retire, cool down, restock) | `service/workers.js` |
| failure memory (same failure twice parks a unit, a failed unit on hold) / bots stranded far from the job | `failureSig`, `Ledger.fail` in `jobs/crew.js` / `env.rejoin` in `bot/env.js`, `goToStation` in `jobs/pit.js` |
| where the bot time goes (activity per bot, standing still, health row) / what the page shows a bot doing | `service/health.js` (`act`, `sub`, `phase`, `sample`), `bot/worker.js` (`act`), `_actView` in `service/index.js` / `botActivity` in `public/work/widgets.js` |
| how many bots use one chest at once | `Gate` slots in `bot/queue.js`, `_slotsFor` in `service/index.js`, setting `chestSlots` |
| picking bots by number (from..to) | `botsInRange`, `_withRange` in `service/jobs.js`, `botRangePicker` in `public/work/widgets.js`, Jobs page |
| one-off commands from the page | `service/commands.js` (forms: `operator/catalog.js`) |
| anything that needs RCON (kit, players, terrain) | `service/operator.js` |
| what is drawn in the game / how long a path is shown | `display/overlay.js` (what and when: keyed by what it shows, updated in place), `display/shapes.js` (lines, summon / update commands), `service/display.js` (the data) / `display/paths.js` |
| the inventory's pictures, names and durability bar / where the textures come from | `public/work/icons.js`, `public/work/inv.js` / `web/assets/store.js` (client jar, cache `WORK_ASSETS`), `web/assets/models.js`, `web/routes/assets.js` |
| what a page remembers for the next visit | `Keep`, `KeptSet` in `public/work/ui.js`; map views `makeMap({keep})` / `showMap` in `public/work/widgets.js` |
| a new HTTP route | `web/routes/*.js` (one file per area) and its test in `tests/test_work_console_pure.js` |
| authentication (none: network / Cloudflare Access), sessions, security headers of a world's console | `web/server.js`, `web/http.js`, `web/access.js` |
| the ONE console: the world picker, the proxy to each world's console, CI and Snapshots from the shared folders | `hub/server.js` (+ `hub/main.js`, `hub.js`), `public/work/work.js` (picker), `docker/tw/console.yaml`, `scripts/t26/console.sh` ([WORK-CONSOLE-v1](../../docs/implemented/WORK-CONSOLE-v1.md) v25) |
| what the router chose, what each expert returned, what the policies cost (the Brain page) | `src/debug/brain.js` (trace), hooks in `src/stack/router.js`, `bot/env.js` (`travel`, `nav`, `useExpert`), `jobs/pit_expert.js`, the three `experts/*/policy.js`; `web/routes/brain.js`, `public/work/page_brain.js` |
| the bots a test harness runs on the world (another process): listed read-only, their brain events merged | `src/debug/harness_feed.js` (writer started in `scripts/t26/lib.js` `open()`, reader `service.harness`, `harnessBots` in `service/views.js`), mount in `scripts/t26/console.sh test N` (WORK-CONSOLE-v1 v27) |
| which worlds exist, their ports and load for other systems | the registry `scripts/t26/worlds.sh` (docs/implemented/WORLDS-REGISTRY-v1.md), `docker/tw/ports.json`, `hub/server.js` (`/api/worlds`, `/metrics`) |
| the names of CI runs and snapshot runs | `src/debug/names.js` (wording), `scripts/ci/history.js` (CI), `meta.json` in `src/debug/stuck.js` (snapshots), `web/routes/ci.js`, `web/routes/stuck.js` |
| the page | `public/work/page_<name>.js` (one per page), shared pieces in `ui.js` and `widgets.js` |

## Rules of the layout

- A new feature gets its own file in the folder of its role, and a test file of its own (`tests/test_work_<feature>_pure.js`, added to `npm test`).
- A file has one job and says it in its first comment line. Past about 250 lines or two jobs, split it.
- `WorkService` parts are classes whose methods are copied onto the service (`service/index.js`): `this` is the service, so a part can call any other part.
- Routes return a value (sent as JSON 200) or `undefined` (not mine); only `web/server.js` writes responses.
- The tests need no server and no Node on the host: `docker run --rm --network none -v "$PWD":/w -w /w node:20-slim npm test`. Live checks against a real
  server: `scripts/work/*_live.js` (see WORK-CONSOLE-v1).

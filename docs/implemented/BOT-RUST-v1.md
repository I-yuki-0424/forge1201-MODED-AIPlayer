# BOT-RUST-v1: the whole bot in Rust (protocol client, world, client state, action layer, planners, jobs), one process for many bots

> **Status 2026-12-06:** section 9's simulated-CI figures are of 2026-12-03. Today the simulated CI is repeatable and gives 8 of 10 with only `build_ci` and `place_c` failing; `move_b` passes since unit B1 and the swim deaths found by the server's new player physics are fixed (`docs/proposed/efficiency/unit-B1.md`, `docs/proposed/fabric-engine/unit-DT13.md`). None of the bot changes of 2026-12-06 has been measured on a real test world. The 501 list, the restart gap and the JS defects of sections 7 and 9.6 are unchanged: `docs/proposed/REMAINING-WORK-20261206.md` items B and C.

**Status (2026-12-03): switched.** The Rust host is the default bot runtime on Fabric 1.21.1 for the T26 harness, both CIs and the consoles
(`BOT_RUNTIME=js` is the way back); section 9 is the result: what runs in Rust, the parity evidence by level, the targets as measured, the known
differences the owner accepted, the JS defects the port found, how to switch back. The part docs of the port are `docs/proposed/bot-rust/*.md`.

`TASK-20261201-087` (owner 2026-12-01). CORE-RUST-v1 moved the planners and the physics into WebAssembly inside the Node bot. The profile after it
(`/mnt/data/forgeaip-play/t26/out/prof086/`, LLM-records 2026-12-01 "bottleneck analysis") shows what is left: mineflayer's tick (36.5 % of the 8-bot iron
farm's CPU, half of it `new PlayerState` re-parsing the version), 36.6 M calls from Rust back into JS rules (14-28 %), `require()` in hot paths, prismarine
`Block` objects for every read, and one world copy per bot in JS plus one in Rust (RSS 243 -> 631 MB in 4.5 min, still rising). The owner's order:
port mineflayer and everything above it to Rust, one world store per world, keep the JS behaviour as the oracle, and structure it so mods (Forge/FML)
plug in later without rework.

## 0. Targets (owner, 2026-12-01)

| Target | Measured how |
| :-- | :-- |
| Existing tests stay consistent (pure randomness excepted, e.g. flint from gravel) | the T26 tests and the simulated CI give the same verdicts with `BOT_RUNTIME=rust`; every ported module has a parity test against its JS original |
| Memory per bot at most half of today's | RSS of the 8-bot iron farm (today 631 MB at 260 s) and of N idle bots, Rust host vs Node |
| Tests 3x faster or more | wall time of `scripts/sim/ci.sh` and of the iron farm on the simulator, same seeds |
| 50 bots on this server | **met**: 50 bots in one host on a real test world, two runs. After the view-distance fix (seed -7666191104526269987): joined in 15 s, idle 3 min 230 MB, 0.075 core; walking 10 min 247 MB peak (4.9 MB / bot), 0.23 core, 5 045 walks ok and 51 ended `stuck` (1 %); one pit job of all 50 bots, 24 x 24 x 3: 1 709 of 1 728 cells dug in 8 min (62 / 64 units); the server's tick 9.4 ms mean, the worst 30 s mean 19.8 ms (20 TPS held throughout). Before the fix (view 12, seed -1501374572409008891): walking 203 MB, 0.29 core, tick 11.2 ms mean (24.1 worst); idle 124 MB, 0.06 core; the pit 1 699 / 1 728 in 8.1 min, 137 MB. All 50 online throughout both | test world 4, Fabric 1.21.1, x1, MAX_PLAYERS 60, `scripts/t26/swarm.js BOTS=50 IDLE_MIN=3 WALK_MIN=10 PIT_MIN=8`; RSS from the host's own `metrics`, the tick from RCON `tick query` every 30 s |
| Same input from a real Fabric server gives the same result in JS and Rust, without rerunning JS each time | the corpus (section 4): recorded once from the JS bot on a real server, replayed into Rust as often as needed |

## 1. Decisions

| Question | Decision | Why |
| :-- | :-- | :-- |
| Process model | **one Rust host process (`aipbot`) runs many bots**; the JS console and the JS tests talk to it through `src/work/service` as a thin proxy over a loopback/unix socket (JSON lines) | the console stays JS (owner 2026-12-01); `svc` is already the seam every test and the console use, so the tests keep their code |
| Versions | **Fabric 1.21.1 (protocol 767) now**; the old Node runtime stays for Forge 1.20.1 and 26.x as history, not developed | owner 2026-12-01: full mod support is the end goal, postponed; no mod code now |
| Mod readiness (no mod code) | registries are **data**: block states, items, entities, shapes come from generated tables plus what the server sends (configuration `registry_data`, tags); unknown packets and payload channels pass through as raw bytes to registered handlers; the login phase has a plugin-request hook (FML3 later); per-version code sits behind one `Protocol` table | adding Forge later = one more protocol table, one login hook, one registry source; nothing above `proto/` knows a version or a mod |
| Dependencies | **std only** (as aipcore and tools/sim) | offline-mode servers: no encryption; zlib inflate exists in tools/sim, deflate can write stored blocks; no supply chain |
| Reuse | aipcore (crew, walk, nav, route, stack, physics, table, menu, dig) is linked natively as a library; the wasm build stays until the Node runtime is retired | the parity work of CORE-RUST-v1 is kept; the JS rule callbacks become Rust state (section 3) |
| JS after the port | **reference only**: the oracle of the parity tests and the recorder of the corpus; no runtime fallback in the Rust host | the owner: fallbacks keep the bottleneck; the JS code is the specification |
| `src/rl` | **ported too** (the bot side of the RL environment: env, controls, observation, goal, the DPOD file-API runner keep their contract); the Python/JAX training (`rl3/`, `moe/`, DPOD) stays Python | owner 2026-12-01: matrix work on one JS thread is slow; Python stays for its libraries |
| Out of scope | the console's HTTP server and UI (stays JS), the legacy LLM path (`agent_manager`, `bot_actuator`, `skills_bot`) | owner 2026-12-01 |

## 2. The crate (`rust/aipbot`, std only, depends on `../aipcore`)

```
proto/   codec of 767: varint/types, ItemStack with components, NBT, text; packets generated from minecraft-data 1.21.1 protocol.json (scripts/bot/gen_proto.js);
         states handshake/status/login/configuration/play; an unknown packet stays Raw{id, bytes}
net/     one TCP connection: framing, compression, login, configuration (registry_data, tags, known packs, custom payload), keep-alive, teleport confirm,
         chunk batch acks; Channel trait for plugin channels (Syncmatica, later FML) and a login-plugin hook
data/    generated tables of 1.21.1 (blocks, states, properties, shapes, items, materials, enchantments, foods, recipes, entities, effects) and the Registry built from them plus the server's data
world/   THE world store: one World per (server, dimension) shared by all bots of the host (section 3); implements aipcore's World trait
client/  per-bot state from packets: player (position, velocity, abilities, health, food, xp, effects), entities, inventory and windows, time, game mode, chat
act/     the per-tick loop: physics (aipcore), controls, look, dig, place, use, attack, swing; the body that turns input frames into packets
skills/ stack/ nav/ build/ experts/ work/ rl/    ports of src/skills, src/stack, src/nav, src/build, src/experts, src/work (bot, jobs, builder, service logic), src/rl
host/    N bots, the scheduler, the control socket (the service API of src/work/service), metrics
rec/     corpus reader, replayers (section 4)
```

Layering is one way: `proto` <- `net` <- `client` <- `act` <- logic <- `host`; `data` and `world` are used by all above `proto`. A module never reaches into another's internals.

## 3. Shared state

**One world per world.** `Worlds` maps (server address, dimension key) to `Arc<World>`; a dimension's height and min y come from its dimension type in the
server's registry. A column is held while at least one bot tracks it (reference count per bot). Sections are copy-on-write (`Arc<Section>` in the
palette + packed-bits format prismarine and mirror.rs use), so a search reads a consistent section without a lock held across the search.

**Read/write conflicts between bots.** Every bot's connection receives the same history of a column, each at its own position in its own stream. Applying
every bot's updates would replay old states over newer ones (A applies t2, t3; B's t2 arrives later and reverts the cell). Rule: **each column has one
primary tracker; only the primary's chunk data and block updates write it**; the other trackers' copies of the same packets are dropped (counted). When
the primary unloads the column or leaves the dimension, the next tracker becomes primary and its next full chunk or updates write. **Landed with one
correction** (docs/proposed/bot-rust/world.md): a non-primary's copies are kept for 5 s in a per-bot handover log (only sections that differ from the
store) and replayed when that bot becomes primary; dropping them outright lost updates for good when the server had stopped sending the chunk to the old
primary. Planners read through `snapshot_for(bot)` (only the columns that bot tracks, exactly what its JS bot sees) until L4/L5 parity passes; the whole
`snapshot()` is the later option. A bot's own actions
(dig, place) are not predicted into the shared store; the server's packets are the truth (as in mineflayer). Block entities, light and biomes follow the same rule.

**Caches.** Kept only when they are reused and their validity is checkable: a plan cache keyed by (start, goal, rule set) and stamped with the versions of the
sections it read (a section's version changes on every write), the per-state table (one per registry, built once), dig times per (state, tool). Leftovers
that nobody reads again are not kept (example: `plan.last`'s maps of a finished search, 22 MB in the iron farm's heap at exit).

**The rules the planners asked JS for** (canDig, own temp, doomed, occupied, fixture, mine box, protected cells, lava regions) become Rust state the planners
read directly: the build ledger, the temp-block registry, the fixtures and sites, the bots' feet cells.

## 4. Parity: the corpus

Recorded once from the JS bot on a real Fabric 1.21.1 server (the T26 test worlds; the nine tests of `scripts/ci/plan.txt` on their fixed seeds, plus the
iron farm), kept in `/mnt/data/forgeaip-play/corpus/<run>/`, reused by every Rust build. One file per bot connection, one sequential event stream in the
order the Node process handled it:

- `in` a play/config/login packet: state, id, the decompressed bytes, and minecraft-protocol's decoded object;
- `out` a packet the bot wrote: the object and the bytes;
- `tick` one physics tick: the controls and look the bot ticked with, and the state after it (position, velocity, onGround, flags, health, food,
  held slot, inventory hash, open window);
- `cmd` / `res` a command given to the bot (service / action layer) with its arguments and its result;
- `rand` / `now` values of Math.random and the clock where the ported code needs them.

Levels, each a test of its own: **L1 codec** (Rust decode of every `in` equals the object; Rust encode of every `out` equals the bytes); **L2 client state**
(feed every `in` and every `tick`'s inputs in order; the state after every tick equals the recorded one, field by field); **L3 module** (each ported module
against its JS original on generated and recorded inputs, exactly, as CORE-RUST-v1); **L4 command** (each recorded command on the recorded world from the
recorded start: the same result and the same packets until the first divergence, which is reported with its context); **L5 verdict** (the T26 tests and the
simulated CI with `BOT_RUNTIME=rust`). L1, L2, L4 run in seconds from the files; JS is not rerun.

## 5. Stages

1. **Foundation** (parallel): corpus recorder + first corpus (JS); `proto` + `net` (connects to a test world, stays online, L1 on the corpus); `data`
   tables + Registry; `world` store (shared, primary tracker, CoW sections, aipcore World). Crate skeleton and conventions first (this doc).
2. **Client**: `client` + `act` (physics loop, dig, place, use, windows): L2 on the corpus; a Rust bot walks, digs and places on a test world.
3. **Logic**: skills, stack, nav, build (crew, drive, job), experts, work (bot, jobs, builder, service logic), rl (env, observation, DPOD runner): L3 per module, L4 on the corpus.
4. **Host**: N bots, control socket, `src/work/service` proxy, `BOT_RUNTIME=rust` for the T26 harness and the consoles; the simulator linked in-process
   for tests (no packet front end); L5; the targets of section 0 measured.
5. **Switch**: Rust default on Fabric 1.21.1 for the consoles and the tests; the Node runtime stays as the reference and for other versions.

## 6. Rules carried over (LESSONS, past tasks)

- Success is what the server sends back, never the bot's prediction (SKILLS-v1). Atomic instructions check preconditions only; remedies live in the router (COMMAND-STACK-v1).
- Waits count game ticks, not wall milliseconds (L16).
- Survival without cheats in bot builds (no creative flight, items, air placement).
- Test containers and jobs are named and killed by name; long jobs wait on their PIDs, logs in files, no interim reports.
- Build caches go to temporary target dirs under `/mnt/data/forgeaip-play/tmp` and are deleted (`KEEP_TARGET=1` keeps one).
- Rates are stated with the world they were measured on; simulator results are smoke tests unless the doc of the test says otherwise.

## 7. JS defects found by the port (kept bit-for-bit for parity; each fixed in BOTH runtimes as one deliberate change, after the switch unless noted)

| Defect (JS today, Fabric 1.21.1) | Found by | Plan |
| :-- | :-- | :-- |
| minecraft-data's 1.21.1 recipe-type list has the removed `crafting_special_banneraddpattern`: minecraft-protocol fails on every `declare_recipes`, the JS bot never has the server's recipes | proto (stage 1) | Rust decodes it (scripts/bot/proto_patches.js); the JS keeps dropping it until the switch |
| the native cursor correction never applies: `set_slot` window -1 arrives as 255 (unsigned byte), windows.js compares with -1 | inv (stage 2) | **fixed now in both** (owner's standard: a wrong cursor corrupts the next click); L2 keeps the old behaviour for recordings made before the fix |
| the physics never sees the server's attribute values: it looks up `minecraft:generic.movement_speed`, the server sends `generic.movement_speed` | client (stage 2) | after the switch, with a live A/B of movement |
| `bot.game.difficulty` undefined and `hardcore` always false on 1.21.1; `bot.oxygenLevel` follows any entity's air; `bot.vehicle` not cleared when the vehicle is destroyed | client (stage 2) | after the switch; the readers in src/ checked first |

## 8. Decisions taken during the port (orchestrator; technical, within the owner's instructions)

- Replays feed a recorded cancel or reflex preempt to a command as an input (`cancel_at`), like the inbound stream: it comes from outside the command.
- The JS "no physics tick for 3 s -> disconnected" timer moves to the host (it sees every bot's clock), not into the runner.
- A multi-bot L4 divergence that depends on another bot's state the corpus does not record (ironfarm Bd7g command 2072: the avoid-floor rule from other bots' temporary blocks) is accepted as explained; the recorder records the temps registry and the other work-layer rules in a later FORMAT so such runs become exact.
- Bots handle packets within 10 ms of arrival (one worker thread drives up to 50 bots; resized when the planners run on it); no epoll (it needs unsafe).
- Test scripts that read the world through the bot object (`blockAt`, `blockUpdate`, scans in move_a, move_b, mine_b, place_c, build_t): grading reads go to the server over RCON (the T26 standard: graded from the server); the remaining reads (choosing targets) use `await svc.blockAt`, answered by the host's world store. Each changed test must keep its verdict with `BOT_RUNTIME=js` on the same seed before it counts for the Rust runtime.
- The consoles get one Rust host per world (a sibling container sharing a socket directory): settings, sites, temps and state.json are per world, and a console can switch back to JS on the same data.
- Until nav, experts and the work bots are ported, `BOT_RUNTIME=rust` uses the action layer's plain `move_to` for the operator's move and the router's travel (only under that switch; not a default anywhere).
- Every corpus test (the rec::follow driver, act/inv/bot/skills L2/L4) skips recordings whose FORMAT is newer than its own reader (`rec::corpus::FORMAT`): agents record new formats into the shared corpus before their branch merges.
- RL: new training runs on the Rust environment on Fabric 1.21.1 (`aipbot rl env|skills`, the DPOD file API byte-identical; the learner reads the vocabulary sizes from `hello`); the JS Forge 1.20.1 environment stays only to evaluate old checkpoints. The JS defects the env keeps for parity (rl.md section 4: crosshair from the head top, block_dig without sequence, ...) are fixed in both runtimes after the switch, as one change with a re-recorded corpus.
- One RCON client: the host moves to `rl::rcon` (multi-packet replies) when the host and the harness are wired for L5.
- nav L4 accepted at 593/596 go + 20/20 sweep for stage 3b; the three open walks (move_a MvW7, MvN7, ironfarm Bd9c cmd 1605) were traced by the work-bot port to ONE cause (the earlier guess about the fight reflex was wrong; MvW7's fights follow from the different route): the JS sliced search yields to the event loop every 700 expansions and packets arriving between slices change the world the later slices read. Decision: aipcore's `Search` becomes Send (Arc table) with a fresh world view per slice, so the Rust host sees the world between slices as the JS does; FORMAT 6 records the slice boundaries (`timer` kind `turn`); move_a and the iron farm are re-recorded after that change and the three walks must then be exact.
- Replays keep Date.now and sleeps on the recorded clock (t0 + t); the walker's wall-clock reads move to ticks in both runtimes after the switch (L16). The night rule's difficulty stays process-wide until the host owns servers, then per server.
- The tags A/B under BOT_RUNTIME=rust: remote.js's `envFactory` returns an env whose scripts run in the host (a `run_script` protocol method); the test scripts stay unchanged.
- The simulated CI's RCON stays a loopback port inside the test container (serve answers it); no RCON method in the host protocol.
- Test wall time (target: 3x): the JS harness's wall-clock waits move onto the game clock (L16), so a simulated test is paced by the CPU, not by what the harness can follow; tests are not rewritten as host scenarios. Until then, CPU per game second is reported next to wall time.
- Test reads: mine_b's `unloaded` count gates its verdict from the service's view of that bot's chunks (as it did from the bot's), and the large temp scans (up to ~850 k cells) stay service reads, not RCON (docs/proposed/bot-rust/test-reads.md). `bot.spawnPoint` is mirrored through the host.
- L5 (verdict parity JS vs Rust) is judged at the T26 scale on a quiet host (`scripts/t26/suite.sh <test> 3`, three new random-seed worlds, the owner's rate scale), before and after the switch; a dozen repeats on a loaded host cannot show equality of flaky movement tests.
- Work scripts reach the host through a one-line hook at the top of src/work/bot/script.js `runScript` (`env.runRemote` when the env has one; a no-op under BOT_RUNTIME=js), so the test scripts stay unchanged.
- The host gets RCON (through `rl::rcon`) when the worker loop and the jobs are ported (lift, rejoin, the upkeep's discard behave as in the JS service, which has RCON). Order of the remaining work-bot port: the reflex watcher first (jobs on survival worlds depend on it), then worker.js, then the rest.
- Recordings made by an unmerged branch go to `/mnt/data/forgeaip-play/corpus-pending/<branch-label>/` (same layout, README lines), tested with `CORPUS=... scripts/bot/test.sh`; the orchestrator moves them into `/mnt/data/forgeaip-play/corpus` when the branch merges. The shared corpus holds only runs whose recorder and readers are on main (same FORMAT number from a branch was not enough: 2026-12-02, main's act_l2 failed on a branch's FORMAT 6 move_a run). Main is pushed only after scripts/bot/test.sh and npm test have passed on the merged tree.
- Result of the section-8 decision on the three walks (2026-12-02, sliced-search branch): aipcore's sliced searches are Send and park between slices (`park` / `resume(world, rules)`, Arc table); the Rust walker and walk read the world afresh per slice; the recorder also marks the walk planner's slices; on 7 new recordings (corpus-pending/per-slice: move_a x5, ironfarm x2) nav L4 is 769 / 770 exact (the one left: a walk-planner race in a run recorded before those markers), the negative control (`SLICES=whole`) 762 / 770; the three FORMAT 5 walks stay unreplayable (no boundaries recorded). The live host still runs `Slices::Whole` until its Brain sets `Slices::Live` (nav-experts.md section 5).
- The three FORMAT 5 walks are closed as unreplayable with cause proven; on new recordings with slice markers (corpus-pending/per-slice until the fight-reflex look difference is fixed) nav L4 is 769/770. The live host plans one slice per driver pass (`Slices::Live`) once checked on the simulated CI.
- Harness clock (docs/proposed/bot-rust/harness-clock.md): on real servers a wait keeps its wall floor (the SPEED-v1 factors were validated that way); shrinking it to game time is decided per test after an A/B on three new seeds at that test's speed. The simulated host answers RCON and socket requests between ticks (a request costs its round trip, not a tick) once the plan's tests run on the Rust host, with place_c's verdict measured before and after.
- A death during a reflex (no instruction running): the Rust walker/journey end exactly as the JS does in the same situation — taken from the JS code (src/nav/go.js and the journey's death handling) and the corpus, not judged by outcome; fixed in nav if it differs (open; L5 checks it).
- The host's RCON (host/service/rcon_link.rs: fixed command shapes only, password from the environment, every server move still gated by the `teleport` setting) is allowed in the consoles' sibling host container.
- One worker loop: the crew, pit and builder jobs implement worker.rs's `Ledger`/`Job` traits and the brain pulses its `Heart`. water.js, exit.js, enddump.js go with the pit port.
- Builder (docs/proposed/bot-rust/builder.md): the four builder rules in `BotEnv` (protect the structure's cells from walks, no scaffold-drop collection, dig-through per walk, stepOff and the reach set) are added by the builder port after the crew ledger merges; the station replay stays the builder's L4 until the unit runner exists, then a unit-level L4 joins it; the simulator's Syncmatica server side and loopback TCP game port are built right after the build job runs in the host, so place_c's A/B runs the same day.
- Pit jobs (docs/proposed/bot-rust/pit-jobs.md): after `crew.rs` merges, the pit port adds `impl PitLedger for crew::Ledger`, the host's createPit, FORMAT 7 unit recording, a new mine_b run, L4 and the mine_b A/B (sim + one real world) as one follow-up. The scripted-env L3 (767/767 units exact) is the behaviour's acceptance until then; L4 and the A/B are required before the switch. The kept JS quirks (pit-jobs.md section 3) are fixed in both runtimes after the switch, the shallow-copy failure detail first.
- Correction of the "one worker loop" line: as in the JS, a construct job runs one drive loop per bot (build crews), and only its pit phase and the pit jobs are worker jobs on worker.rs's loop; the `Ledger` trait carries the region `meta` and takes `batch` as f64 (Infinity passes through).
- build_t reads the job through `job_detail` / `wrap_job` and grades through RCON or `svc.blocks` (its verdict re-checked with BOT_RUNTIME=js on the same seed first), then the build_t and iron-farm A/Bs run. Construct jobs are rebuilt after a host restart from the stored .litematic and placement, as the JS does.
- Builder end to end (builder.md): place_c's real-world progress (Rust 3-14 % above the better of two JS runs) gets more runs (JS and Rust on new worlds of the seed) in the L5 stage before it is called equal; the 11 unit-L4 differences are traced before the switch; build jobs are saved and rebuilt after a host restart (separate small change); the simulator's low place_c progress (~120 of 1288 cells in both runtimes vs 600-700 on a real world) goes to the simulator-parity work (TASK-20261130-085), not this port.
- Pit end to end (pit-jobs.md sections 4-6): the router gives the event loop a turn at each reach-search slice boundary as the JS does (430e1a2f); units that differ only in measured wall-clock fields (planMs, cellMs) count as exact (packets and child commands equal; the replay cannot reproduce clock readings); corpus-pending/pits2 and builder/builder2 move into the shared corpus with the FORMAT 8 reader. The 3 rows units (JS jumps after a refused blind mine of a plant cell, Rust waits a tick) are traced before the switch.
- build_t on the simulator (JS 9/9, Rust 0/6; both get refused comparator/wire clicks, the JS recovers between slower retries): retry pacing is runtime behaviour, so the Rust must retry with the JS's timing; traced and fixed by the integration step, not deferred to a simulator check. The iron-farm A/B is rerun with the pit branch's real pit phase (the crews agent's run used interim glue: Rust pit at 0.6-0.7 of the JS's units per game minute; memory 261-282 vs 562-621 MB, container CPU 193-196 vs 311-329 s).
- Integration of the pit and crews parts (2026-12-02): construct.rs keeps the crews' structure with the pit part's `HostPitWork` per drive (the
  interim construct_pit.rs is gone); one dispatch order for job methods (build job, then pit job, then construct job); the host's `hello` names
  its data dir once (`dataDir`). The 8-bot iron farm's pit phase is now as fast as the JS's (840 s vs 840 / 850 s) and its work within the JS's
  spread (build-crews.md section 10).
- build_t's simulator verdict (JS 9/9, Rust 0/6) was not the retry pace: the simulator placed comparators, repeaters and wire only on a clicked
  top face. Fixed in tools/sim (SIM-SERVER-v1 section 4); after it JS 10/10, Rust 10/10 on the simulator. The JS's Date.now on front.js adds
  the CPU time inside a step (up to 50 ms), the Rust host's stands still in a pass: documented (sim.md section 3), not changed.
- Replays do not compare what a connection would have written after the client's own quit (`end` reason `disconnect.quitting`, after the last
  recorded outbound packet): minecraft-protocol drops those writes before the recorder's hook. act L2, bot L2 and the L4 forks report them as
  `after-quit` (an L4 fork is checked at the file's end). It cleared the four place_c recordings of the builder branch that failed main's
  act L2 / bot L2 / bot L4. A FORMAT that records the moment of `end()` would make the rule exact; not done.
- corpus-pending/pits2 and corpus-pending/crews2 moved into the shared corpus (2026-12-02, README lines appended) after scripts/bot/test.sh
  passed on the shared corpus with them (a hard-linked union) and on each directory alone, but for bot L2's negative control 3 on pits2's three
  files (the 3rd click left out is not visible later in that file: a control that does not bite there, not a replay difference). Pit L4 on them:
  257 / 260 units packet-exact, as on the branch.
- Integration (2026-12-02): the replays' "after-quit" rule (packets after the last recorded packet of a connection the harness quit are counted, not compared) stays until a recording FORMAT marks the quit moment; the simulated host answers RCON between ticks (iron-farm wall time is the harness's ~311 000 RCON checks), with place_c measured before and after; the two remaining build_t differences (real world: a barrel under leaves parked "no stance reaches it", Rust 8/9 vs JS 10/10; simulator: a walk ending at x 27.71 inside the redstone block's cell, 7/10 Rust runs retry it) are judged at the T26 scale before the switch, the redstone-block walk first, with a JS recording on the simulator once the recorder captures JS bots there.

## 9. Result (2026-12-03): the switch

The owner (2026-12-03): "No fix work is needed for the known issue. Migrating to Rust is fine to count as complete if tests run quickly and possible,
and the behavior is nearly the same or only differs in ways that are good, meaning a bug has disappeared." The known differences (section 8, 9.6)
were not chased further; this section is the switch and its evidence.

### 9.1 What runs in Rust, and what decides

`rust/aipbot` (std only; aipcore and tools/sim linked in) is the whole bot: protocol 767 and the connection (proto, net), the 1.21.1 tables and the
registry (data), one world store per world shared by the host's bots (world), the client state (client), the body and the physics loop (act), the
action layer, router, walkers, experts, station builder, build crews, pit jobs, work bot and the RL environment (skills, stack, nav, experts, build,
work, rl), the host with the work service over a unix socket and the simulated server in-process (host), the corpus readers (rec). The JS bots stay
the reference: the parity oracle, the corpus recorder (scripts/bot/corpus/*), and the way back.

| Where | What decides | Default |
| :-- | :-- | :-- |
| any process | `src/work/service/runtime.json` `"rust": ["fabric 1.21.1"]`, read by `runtime.js` (JS) and `scripts/bot/runtime.sh` (shell); `BOT_RUNTIME=rust` or `js` wins; other values (the LLM path's `skills` / `legacy`) are js | rust on Fabric 1.21.1; js on Forge 1.20.1 and 26.x |
| T26 harness | `scripts/t26/run.sh` decides, makes the binary current (`scripts/bot/ensure.sh`), passes `BOT_RUNTIME` explicitly; remote.js starts the host next to the test | rust |
| simulated CI | `scripts/sim/ci.sh` (`CI_ENV="BOT_RUNTIME=js"` for the JS side): `aipbot sim serve` in the test's container; `runtime=` in run.env, history.js names it | rust |
| live CI | `scripts/ci/regress.sh` -> run.sh (its clone keeps `rust/aipbot/bin` between runs; ensure.sh rebuilds when stale) | rust |
| consoles | `scripts/t26/{creative,survival}.sh up / restart-console` (`tw_bot_runtime` in profile.sh), `scripts/t26/console.sh deploy / test N` | rust (host container) |
| recorders | corpus/run.sh, pit_record.sh, fallthrough_live.sh, builder_sim.sh js, sim/parity.sh pass `BOT_RUNTIME=js` | js |

**The binary** (`rust/aipbot/bin/aipbot`, gitignored): `scripts/bot/stamp.sh` hashes every file the release build reads (the Cargo files and src/ of
aipbot and aipcore, tools/sim's src/ and data/); `build.sh` writes the stamp next to the binary; `ensure.sh` rebuilds only when the stamp differs
(one build per checkout at a time, flock; about 4 minutes), `ensure.sh --check` only reports.

**The consoles: one host container per world** (section 8's decision). `docker/tw/creative.yaml` / `survival.yaml` service `aipbot-<world>`
(container `fabric121-aipbot-<world>`, compose profile `rust`): the node image running the mounted checkout's binary,
`aipbot serve --socket /work/aipbot.sock --data /work --server <world>:25565 --rcon <world>:25575 --max-bots 24`, the RCON password only in its
environment (`AIPBOT_RCON_PASSWORD`), no port, 2 GB / 2 CPUs. It shares the console's data directory (`/work`: state.json in the JS service's shape,
jobs/, the socket, mode 0600), so the console's uploads (litematic, blueprints) are the host's files and `BOT_RUNTIME=js` runs on the same data. The
console gets `BOT_RUNTIME`, `AIPBOT_SOCKET=/work/aipbot.sock` and `AIPBOT_SHARED=1`: remote.js then waits for the socket at start, attaches to a host
that already runs its roster (restore answers conflict), retries a lost connection every 2 s and restores again (a restarted host container), fails
calls fast while disconnected, and saves instead of stopping the host when the console stops. A host gives a newly connected client every bot's
view at its next pass (before: only bots that changed afterwards). A test console (`console.sh test N`) gets `fabric121-aipbot-test-N` on a fresh
`/mnt/data/forgeaip-play/aipbot/testN` (mode 700, removed at test-down). `/api/metrics` names the runtime and the host's own RSS and CPU.

**How to switch back** (the data stays): `BOT_RUNTIME=js scripts/t26/creative.sh restart-console` (removes the host container; likewise survival.sh,
`console.sh test N`), `scripts/t26/run.sh N test.js BOT_RUNTIME=js`, `scripts/sim/ci.sh CI_ENV="BOT_RUNTIME=js"`, `BOT_RUNTIME=js scripts/ci/regress.sh`.
For good: remove "fabric 1.21.1" from runtime.json "rust".

**Not served by the Rust host yet** (501 under rust, by design of the port, bot-rust/service.md section 6): the structure library (`createBuild` from a
stored structure, the structures page), Litematica downloads through Syncmatica on the console side (`createBuildFromPlacement`, `syncPlacements`,
`litematicPreview`), routines and stored scripts, the inventory / map / players / surface / ender-storage pages, kit / resume / leave-pit buttons, bot
ranges for jobs, `trades`, `trade`, `break_bedrock`, `bridge`, `come`, `expert_*`. Served: the roster and views, every action-layer and work command
the tests use, pit jobs, construct jobs (litematic upload), build jobs (`build_from`; the Place page's floors, walls and rooms since this switch),
settings, sites, temps, notes. A console that needs a missing page runs `BOT_RUNTIME=js` (question 1 in 9.6).

**Test console** (test world 4, Fabric 1.21.1, seed -9097216946899406364, the console and host of this branch, through the production hub on
127.0.0.1:3020): bots join (3 online in 8 s), list and views (position, health, food), move_to (the server's position 0.2 blocks off), mine (the
server's cell air), stop (the running move_to ends `cancelled`), a pit job (3 x 3 x 3, two bots: 27/27 cells air, 29 s), a build job from the Place
page (`build_from`, a 3 x 3 cobblestone floor: 9/9 by the server, 7 s), remove: **16/16**. A console restart keeps the host's bots (attached); a host
container restart: the console reconnects in 2 s and restores the roster. Security: loopback 200 and tailnet (100.77.246.23:3034) 200; forged
CF-Connecting-IP, X-Forwarded-For, Forwarded, Cf-Access-Jwt-Assertion, X-Forwarded-Host refused 403 on both; POST without X-Work 403, a foreign
Origin 403, a bad bot name 400, an unknown command 400, a foreign Host 421; the socket 0600 and its directory 0700 (coder); no published port on the
host or console container; inside the host container's namespace the only TCP listener is docker's DNS 127.0.0.11; the RCON password is not in the
host's arguments; `ss -ltn` with and without the world, its console and host: the only difference is the world's own game port 100.77.246.23:25624.

### 9.2 Parity evidence by level (part docs and corpus as cited; numbers as measured there)

| Level | Evidence |
| :-- | :-- |
| L1 codec | 2 770 fixtures over all 226 packets of 767 equal (proto-net §5); the corpus: 23 files, 1 651 304 packets equal, 0 different (8 474 `-0` writes of FORMAT 1 counted) |
| L2 client state | client_l2: 546 179 ticks, 2 184 716 fields, 0 mismatches; inv L2: 623 567 ticks, 6 396 clicks, 0 mismatches; bot L2 (the whole bot): 53 files, 773 803 ticks, 474 944 packets equal, the only exceptions the 3 known JS fall-throughs (act §3.2, bot §4) |
| L3 module | data (175 280 dig times, 266 840 table words), act (5 836 packets byte-equal), inv (30 513 clicks), skills (360 plans, 360 router decisions), nav (600 plans), experts (pit choose 69/69), rl (28 514 candidates, 0 differences; a live episode 125/125), work bot 36 748/36 748 + 20 278/20 278, builder 9 476/9 476, build crews (job 3 875 ops, crew.js 45 893 steps), the pit's scripted env 767/767 units: all exact |
| L4 command | skills 14 766/14 767 (the one: ironfarm Bd7g, accepted); nav 769/770 on the per-slice recordings (negative control 762/770); work moves 300/300, journey 4/4, reflex windows 28/28; builder station 192/192, units 74/85 exact (79/85 the same result); crew claims 139/139; pit 257/260 packet-exact |
| L5 verdict | the simulated CI (9.3); the T26 suites (9.5); earlier A/Bs: service_e2e 9/9 = 9/9, tags 2/2 = 2/2 (real), container_b 61/61 both, mine_b PASS both (real), build_t 10/10 = 10/10 (simulator) and 8/9 vs 10/10 (real, p = 0.47), place_c's real progress at or above the better of two JS runs |

### 9.3 Tests run quickly: the simulated CI, JS vs Rust on one commit

Step 1 of the switch (section 8; bot-rust/harness-clock.md section 5): `aipbot sim serve` answers the harness's RCON commands inside its pacing wait,
and a grant of game time ends the wait at once, so a request costs its round trip, not a paced tick. **place_c on the simulator** (plan seed, 2 runs a
side, e34d800c): verdict unchanged (FAIL timeout, the simulator's known limit for this test), progress 121-124 -> 121-122 of 1 288 cells by minute 15,
WRONG 1 157 -> 1 156 / 1 157; wall 42 -> 18 s, the run's game time 1 457 -> 1 051 s (the judge's ~8 800 RCON commands no longer cost a tick each).

`scripts/sim/ci.sh` (the plan's nine tests on their fixed seeds' cached worlds, one CPU and 2 GB per test container, JOBS 3, SIM_SPEED 20), commit
c01a5924, 2026-12-03 01:32-01:39 JST, the host at load 9-11 of 12 CPUs (a 50-bot run on test world 4 at the same time). Seconds of wall per test
container (verdict):

| Test | JS 1 | JS 2 | Rust 1 | Rust 2 | Rust 3 | factor (medians) |
| :-- | --: | --: | --: | --: | --: | --: |
| move_a | 64 (4/4) | 62 (4/4) | 20 (4/4) | 20 (4/4) | 19 (4/4) | 3.1x |
| move_b | 25 (0/1) | 24 (0/1) | 38 (1/1) | 8 (1/1) | 8 (1/1) | 3.1x |
| mine_b | 26 (1/1) | 25 (1/1) | 7 (1/1) | 6 (1/1) | 6 (1/1) | 4.2x |
| tags | 7 (2/2) | 7 (2/2) | 5 (2/2) | 4 (2/2) | 4 (2/2) | 1.8x |
| place_a | 9 (4/4) | 9 (3/4) | 6 (4/4) | 4 (4/4) | 4 (4/4) | 2.2x |
| place_b | 13 (1/1) | 13 (1/1) | 4 (1/1) | 4 (1/1) | 4 (1/1) | 3.2x |
| place_c | 92 (0/1) | 97 (0/1) | 23 (0/1) | 21 (0/1) | 20 (0/1) | 4.5x |
| build_t | 17 (1/1) | 18 (1/1) | 5 (1/1) | 5 (1/1) | 5 (1/1) | 3.5x |
| container_b | 18 (1/1) | 16 (1/1) | 5 (1/1) | 5 (1/1) | 5 (1/1) | 3.4x |
| **whole CI** | **127** | **131** | **43** | **33** | **32** | **3.9x** (129 vs 33) |
| tests passed | 7/9 | 6/9 | 8/9 | 8/9 | 8/9 | |

After the view-distance fix (9.5) the Rust CI once more on 0072b436: 8/9 (the same verdicts), 33 s. The small tests are bound by the container's start (about 3 s of node and the host); the Rust CI is bound by its slowest tests (move_a, place_c,
about 20 s). Verdicts: Rust 8/9 in every run (and in the first run on 1b250e1e, 33 s); place_c fails on both runtimes (the simulator builds ~120 of
1 288 cells for this test, bot-rust/builder.md section 5); the JS's move_b 0/1 is the JS front end's known outcome on this seed (harness-clock.md
section 3: 1/8 and 3/8 before), place_a 3/4 the known BrE0 flake. Logs: /mnt/data/forgeaip-play/t26/out/simci-1203-01*-sw-*, the history in
/mnt/data/forgeaip-play/t26/out/simci-switch/.

**The 8-bot iron farm on the simulator** (iron-farm-34 with the real pit phase, seed -4836043745211547969, SITE_BOX=14,76,8, LIMIT_MIN 20 + WRAP_MIN 2,
one CPU and 2 GB per container, JS and Rust side by side, two pairs; logs /mnt/data/forgeaip-play/t26/out/switch087/if-*):

| | JS 1 | JS 2 | Rust 1 | Rust 2 | Rust before step 1 (build-crews §10) |
| :-- | --: | --: | --: | --: | --: |
| wall s (setup, two judges of 138 240 cells, the build) | 286 | 275 | **97** | **100** | 836 / 861 |
| container CPU s | 280 | 269 | **92** | **95** | 219 / 240 |
| container peak MB | 602 | 691 | **382** | **363** | 317 / 315 |
| the bot process's RSS, MB | (most of the container) | | 195 | 199 | 219 / 231 |
| pit phase, round 1 (2 448 units), game s | 882 | 870 | 839 | 779 | 840 / 840 |
| wrong cells at the end | 8 977 | 8 879 | 8 801 | 8 704 | 8 800 / 8 859 |
| the harness's RCON commands | | | 310 919 | 311 007 | ~311 000 |

The iron farm is now 2.8x faster in wall time and takes 2.9x less CPU than the JS; its work is inside the JS's spread or slightly ahead (pit time,
wrong cells).

### 9.4 Targets (section 0), measured

| Target | Result | Where / how |
| :-- | :-- | :-- |
| Existing tests stay consistent | **met, with two open differences**: the simulated CI Rust 8/9 in every run (the JS 7/9 and 6/9: its misses are known JS front-end outcomes); at the T26 standard (9.5), after two fixes the first pass found, the Rust equals the JS on the same seeds in move_a (12/12 = 12/12) and place_a (12/12 = 12/12), and passes tags 6/6 + 6/6, place_b 3/3 + 3/3, container_b 3/3, build_t 3/3 + 2/3 (the miss: the same on the JS); open: mine_b (a dirty bottom layer by water, 5/7 Rust runs pass, the JS 3/3 on the same seeds) and move_b (deep caves, 3/6; the JS 3/3 on shallower caves, 2/6 in its CI history); place_c fails in both | simulator on the plan seeds; real test worlds 1-3, Fabric 1.21.1 |
| Memory per bot at most half | **met**: 8 bots on a real test world, the same script, one runtime after the other (after the view-distance fix, 9.5): the Rust host idle **41 MB (5.1 MB / bot)**, walking 46 MB peak (5.7 MB / bot), 0.012 / 0.036 core; the JS harness process (bots, service and the test) idle **276 MB (34.5 MB / bot)**, walking 323 MB peak (40.4 MB / bot), 0.064 / 0.273 core: about 1/7 of the memory and of the CPU (the Rust figure is the host process alone; the JS figure includes the test's own code, which shares the process with the bots; before the fix, with view 12: Rust 47 / 54 MB, JS 262 / 301 MB). The 8-bot iron farm (simulator): the host 195 / 199 MB against 602 / 691 MB JS containers (the JS's own record: 631 MB at 260 s) | test world 4, Fabric 1.21.1, x1, `scripts/t26/swarm.js BOTS=8 IDLE_MIN=3 WALK_MIN=3` (258 / 251 walks ok after the fix); 9.3 |
| Tests 3x faster or more | **met**: the simulated CI 3.9x (129 -> 33 s; 7 of 9 tests 3x or more, tags 1.8x and place_a 2.2x are mostly the container's start); the iron farm 2.8x wall, 2.9x CPU | 9.3 |
| 50 bots on this server | **met**: 50 bots in one host on a real test world: walking 10 min, 203 MB peak (4.1 MB / bot), 0.29 core, the server's tick 11.2 ms mean (the worst 30 s mean 24.1 ms: 20 TPS held); idle 124 MB (2.5 MB / bot), 0.06 core; one pit job of all 50 bots, 24 x 24 x 3: 1 699 of 1 728 cells dug in 8.1 min (62 / 64 units), 137 MB, 0.1 core, tick 6.6 ms mean | test world 4, Fabric 1.21.1, seed -1501374572409008891, x1, MAX_PLAYERS 60; 5 040 walks ok, 57 ended `stuck` (1.1 %), all 50 online throughout, joined in 12-17 s |
| Same input, same result without rerunning JS | **met** by the corpus levels L1, L2, L4 (9.2), run by `scripts/bot/test.sh` in minutes | /mnt/data/forgeaip-play/corpus |

### 9.5 Verdicts at the T26 standard (Rust default) against the JS history

`scripts/t26/suite.sh <test> 3` (three NEW random-seed worlds, test worlds 1-3 in parallel, Fabric 1.21.1, the profile's speed per test, the plan's
arguments of `scripts/ci/plan.txt`, REPLAY=0, no test consoles), 2026-12-03 02:08-05:00 JST, the host at load 7-11 of 12 CPUs (not quiet: other
long jobs of the VPS ran; nothing else of this project). Then the JS on the same three seeds where the Rust missed (`SEEDS=...`, an equal-box
comparison as far as a seed fixes the world; move_b's cave depends on the join point, so its boxes differ), and the Rust again on those seeds
after the two fixes the first pass found. The owner's scale: 100 % success, 90 % WIP, 80 % or below failure; each test's required rate.

| Test (plan args) | Rust, first pass (view 12) | JS, the same seeds | Rust after the fixes, the same seeds | JS CI history (test world 9, fixed seed, 6-7 runs of 11-28) |
| :-- | :-- | :-- | :-- | :-- |
| move_a (DIST 500) | 5/12 (7 `unreachable` at 144-155 s) | **12/12** | **12/12** (153-216 s a walk; JS 164-215 s) | 14/24 trials, 0/6 runs |
| move_b | 1/3 | 3/3 (other, shallower caves: the join point moves) | 2/3 (w3: a cave 127 deep, "the same step failed four times: walk") | 2/6 |
| mine_b (DEPTH 8) | 2/3 | **3/3** | 2/3: the same seed fails again (w1, 2990772076139838949: one dirty bottom layer y 57 in a box with 18 water cells; the JS cleans it); a third Rust run on that seed: **pass** | 6/6 |
| tags | **6/6** | | **6/6** (new seeds, the fixed binary) | 13/14 |
| place_a | 8/12 (w3: all four bridges stopped at cell 19 at the same moment, `not_confirmed`) | 12/12 | **12/12** | 26/28 |
| place_b | **3/3** | | **3/3** (new seeds, the fixed binary) | 6/6 |
| place_c | 0/3 (cells right at minute 14: 678, 686, 469 of 1 288) | | | 0/7 (as always at LIMIT 15) |
| build_t (sorter cell) | **3/3** | | 2/3 (new seeds; w2 -6840899392829171019: a site by water, 15 cells wrong at the time limit; **the JS on that seed: the same, 16 wrong**) | 3/6 |
| container_b | 0/3 (16/61: the harness clock's wall guard on a frozen world) | | **3/3** after the clock fix (new seeds) | 6/6 |

**The two defects the first pass found** (both fixed in this branch, both "a bug has disappeared" for the switch):
1. **The served bots' view distance** (Rust only): the host's bots asked for mineflayer's default 12 chunks (the server's 10: 441 columns per bot),
   the JS work service's bots for 4. On new worlds four walkers ended `unreachable` 7 times at 144-155 s (on land and in water alike; the likely mechanism: the
   walkers outran the terrain the server generated and sent for a view of 10), and four bridges at x4 lost their placement confirmations at
   the same moment (place_a w3: a loaded server, likely the same cause). `host::service::work_link` now asks for 4; on the same seeds move_a 12/12 and place_a 12/12.
   (The 50-bot and 8-bot measurements of 9.4 were taken with view 12 before the fix, then again with 4: both are in 9.4: the 8-bot figures fell (47 -> 41 MB idle); the 50-bot ones vary between the two runs and seeds (124 / 230 MB idle, 203 / 247 MB walking), all far under the JS's 33-40 MB per bot.)
2. **The harness clock on a frozen world** (both runtimes; harness-clock.md): container_b freezes the server (`tick freeze`), and every
   game-time wait ran into its 10x + 30 s guard (87 waits of 40 s). A wait now ends at its wall time once the world age has stood still for 5 s.

**Verdict.** After the fixes the Rust runtime matches the JS on the same seeds in move_a, place_a and (with the JS CI's history) tags, place_b,
build_t, container_b; place_c fails in both (the plan's LIMIT 15). Two differences stay open: **mine_b** on seed 2990772076139838949 leaves one
dirty bottom layer in a box with water, twice (the JS 1/1 there): a pit-with-water difference (the pit L4 covers dry boxes only, pit-jobs.md
section 6), not deterministic: on that seed the Rust passed 1 of 3 runs, the JS 1 of 1; over all Rust runs 5/7; **move_b** 3/6 over both Rust passes against the JS's 3/3 here (shallower caves) and 2/6 in the CI history: deep
caves are hard for both runtimes; three worlds cannot separate them. Logs: /mnt/data/forgeaip-play/t26/out/sw-*-1203-*, swjs-*, swrs-*.

### 9.6 Known differences (accepted by the owner, 2026-12-03), JS defects found, open

**Known differences between the runtimes** (section 8; not chased further): ironfarm Bd7g cmd 2072 (another bot's temps, not recorded); the three
FORMAT 5 walks (unreplayable, cause proven: the JS's sliced search sees packets between slices; the Rust host now parks between slices the same way);
packets handled up to 10 ms after arrival (one worker pass); after-quit packets counted, not compared; pit units that differ only in wall-clock
fields; Date.now stands still inside a Rust pass (front.js adds up to 50 ms of CPU time); the night rule's difficulty process-wide; the 3 s "no
physics tick" timer in the host; build_t's redstone-block walk on the simulator (7 / 10 Rust runs retry it) and the barrel under leaves on a real
world (Rust 8/9 vs JS 10/10, p = 0.47); the builder's 11 untraced unit-L4 differences; the pit's 3 rows units (Rust waits a tick where the JS jumps);
place_c's real progress (Rust at or above the better JS run); the simulated host answers RCON between ticks (a RCON-heavy judge takes less game time;
place_c's verdict and progress unchanged, 9.3).

**JS defects the port found** (section 7 and the part docs; kept bit for bit for parity unless noted, to be fixed in both runtimes after the switch,
each as one change with a re-recorded corpus): the 1.21.1 recipe list breaking `declare_recipes` (Rust decodes it); the cursor `set_slot` window 255
(fixed in both); the attribute key miss (`minecraft:generic.movement_speed`); `difficulty` / `hardcore` / `oxygenLevel` / a stale `vehicle`; aipcore's
`Mirror` cache aliasing columns (0,0) and (-1,-1), the cause of the place_a x4 "solid 0" flake (fixed, 822a4d49); place_a's bridge reported complete
with 1-2 cells missing (open); the sliced searches racing with packets; `blockAtCursor` from the head top and blind at yaw / pitch 0, `block_dig`
without a sequence (rl §4); the pit's shallow-copy failure detail, dead TREE_PASSES, NaN `bridged` (pit §3); the work bot's never-matching
`/destination full/`, take_many's "pack full" for any failure, a swallowed cancel while centring (work-bot §5); the builder's `partition` cut at 0
and duplicate `later` (builder §3); the build job's resurvey overriding `_finish` (build-crews §3); wall-clock deadlines in nav / skills (L16); inv's
made-up craft result in slot 0 and `Item.equal` ignoring components (inv §4); minecraft-protocol's 32-bit `varlong` (Rust reads 64 bits).

**Open after the switch**: mine_b's dirty bottom layer in a box with water (9.5: not deterministic; the pit L4 covers dry boxes only) and move_b in deep caves (9.5), both to be judged on more worlds; the console pages the host does not serve (9.1); build jobs and pit jobs are not rebuilt after a host restart (construct
jobs are); the drive's driving parts have no L4; `zlib::inflate` without an output limit (proto-net §7; the game server is on the compose network or
loopback); while a console is disconnected from its host (a host restart, seconds) its mirror shows the host's last state.

**Questions for the owner** (each with the recommended answer):

1. The standing consoles on rust lose the pages listed in 9.1 until they are ported. Switch them now? Recommended: yes for the survival world (its
   bots work pits and builds; the missing pages are operator helpers), and keep the creative console on `BOT_RUNTIME=js` while the structure library
   and the Syncmatica download are used there; one command either way, the data stays.
2. mine_b (one dirty bottom layer by water in 2 of 3 Rust runs on one seed) and move_b (deep caves) are not shown equal at three worlds. Accept
   the switch with them open, or hold the switch for those two tests? Recommended: accept (the owner's bar "nearly the same"; the JS's own CI
   history has move_b 2/6), and run `scripts/t26/suite.sh mine_b 3` with a water box (POND or a lake seed) on both runtimes as the next check.
3. Fix the JS defects the port found now in both runtimes, or one at a time when a test shows one? Recommended: one at a time (the cursor fix is in),
   the bridge "complete with gaps" first.

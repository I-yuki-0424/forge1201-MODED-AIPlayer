# BOT-RUST-v1: the whole bot in Rust (protocol client, world, client state, action layer, planners, jobs), one process for many bots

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
| 50 bots on this server | 50 bots in one host on the simulator and on a test world, CPU and RSS recorded |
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

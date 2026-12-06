# SIM-SERVER-v1: the Rust server as a production test backend (TASK-20261130-085)

> **Status 2026-12-06:** this page is the 2026-11-30 design and its 2026-12-03 handover. Since then the server became the Fabric engine port (`FABRIC-ENGINE-v1.md`): hoppers, mobs, fire, items in water and everything else section 7 calls "not modelled" exist and are checked against the real server (`fabric-engine/dt.md`, 359 of 361 scenarios identical in strict mode); the simulated CI is repeatable (`efficiency/unit-SIMDET.md`: the same commit gives the same `[det]` fingerprint) and stands at 8 of 10. Still open from this page: a real Fabric client has never joined it, build parity is unmeasured, the harness is JavaScript. See `REMAINING-WORK-20261206.md`.

The owner (2026-11-30): three-hour runs on real test worlds to chase the temporary-block residue make no progress; bring the Rust simulator to the
level where its results are trusted without a real server, where it can replace the live CI layer (CI-v1 section 2), and where every
deterministic part, apart from the established noise factors, matches the real server on at least 99 % of commands. Performance as measured
(SIM-PARITY-v1: 16-25x game speed on one core) is good enough; this task removes what stops the backend from being used and measures accuracy.

## 1. Starting point (2026-11-30)

- `forgeaip-sim serve` (Rust, `tools/sim/src/serve.rs`) owns the world: digging, drops, supports, falling blocks, placement states, and
  `setblock` / `fill` / `clone` / `execute if|unless block(s)`.
- `scripts/sim/front.js` hands every mineflayer bot a fake protocol client and keeps players, inventories and the rest of RCON in JavaScript.
- Re-play of place_b pb-r1 on today's bot code: 893 of 930 commands with the recorded outcome (96.0 %), 4.5 min on one core.

What the T26 tests and the CI plan need that it lacks (inventory of the harnesses and the bot code, 2026-11-30):

| Feature | Used by | Server behaviour needed |
| :-- | :-- | :-- |
| Containers and windows | supply (`src/build/supply.js`), work moves, `gui.js`, `set_contents` (`src/native/inventory`) | `open_window` for chest, double chest, barrel, shulker box, hopper; `window_items` / `set_slot`; a state-id-checked `window_click` (all modes the bots use, the resync click); `close_window`; block-entity `Items` |
| Items with components | kits, shulker boxes, `loot replace ... mine <shulker>` | enchantments, unbreakable, damage, `container` contents; a shulker box keeps its contents when broken |
| Item entities | the build's hand-over pool (`toss`), rubble, a dead bot's pack | spawn, pickup (delay, range), despawn, `collect` |
| Use item | buckets (`pour`, water clutch), flint and steel | fill/empty buckets, fluids over time, portals |
| Right-click on blocks | `src/build/rules.js` (repeater delay, comparator mode, trapdoor, door, gate, lever, note block, daylight detector), beds | property toggles, spawn point set |
| Health | fall damage, death, respawn (keep_inventory false) | damage, `death`, `client_command` respawn at the spawn point |
| Time | `lib.js budget()` (game minutes) | `update_time` on the game clock |
| Redstone and pistons | the iron farm's machinery while it is built (`src/build/machine.js`, `pistons.js`) | power, pistons that push and pull |
| RCON | harnesses and judges | `item replace block|entity`, `loot replace block`, `data get|merge block`, `data get entity`, `spawnpoint`, `kill`, `clear` with tags and counts, `execute ... if predicate`, `list`, `difficulty`, `forceload`, `locate` |

The build test is limited by the harness's own CPU, not by the server (SPEED-v1 section 6: the crew's A* is 60 % of the busy time,
block reads 23 %): a faster server does not shorten it unless that CPU comes down too.

## 2. Design

- **The server is Rust.** `forgeaip-sim serve` owns every piece of game state: world, block entities, players (position, health, inventory,
  cursor, open window), item entities, the game clock. `front.js` is a packet adapter: it turns mineflayer's packets into requests and the
  answers into packets, and steps the shared clock.
- **One rule per game rule, from vanilla.** Every rule names the vanilla class it follows; no fitted rates.
- **Deterministic.** Given the region files, the seed and the bots' inputs, a run is reproducible; random parts (drops, item entity spread)
  use a seeded generator. Wall-clock budgets inside the bot code are a known source of run-to-run differences and are reported, not hidden.
- **Worlds from the real generator.** A fixed seed's pristine region files are cached once from a real server
  (`/mnt/data/forgeaip-play/sim/worlds/<seed>/`); every simulated run starts from them.

## 3. Acceptance

| Measure | Target |
| :-- | :-- |
| Command parity (re-play of real recordings, teacher forcing, pairs with the same start): outcome, cell, blocks, inventory, excluding world clocks and random drops | >= 99 % on every CI test and build_t |
| Test verdicts, real against simulated, same seed | the same verdict on every CI test; the same failure class where they fail |
| CI | `scripts/sim/ci.sh` runs `scripts/ci/plan.txt` on the simulator and writes the same history format |

## 4. World rules wired into serve (2026-11-30)

- Fluids over time and item entities (`fluid.rs`), redstone and pistons (`redstone.rs`) run in `serve`; every changed cell goes to the clients on
  the tick it changes (moving_piston, piston_head, flowing water). Item entities: spawn_entity + entity_metadata, entity_teleport / entity_velocity
  every 20 ticks of their life (ServerEntity, updateInterval 20), collect + entity_destroy on pickup; tossing (Q, THROW, outside the window), death
  (Inventory.dropAll), the give command's rest, redstone drops and dispensers spawn them (`serve/entities.rs`).
- Broken containers: simple-autopickup 1.4.20 (ServerPlayerGameModeMixin + ServerLevelMixin / ItemSpawnHook) gives every thrower-less item entity
  spawned inside the player's destroyBlock to the breaker, so a broken chest's Items go into the pack like its drops; the rest spawns at the cell.
- Buckets, flint and steel (portals from an empty obsidian frame), lever / button / repeater / comparator clicks through `redstone.rs`, comparator
  readings of block-entity Items, droppers and dispensers, crafting results (2x2 and table; recipes `s` / `i` of data-1.21.1.json), furnaces,
  hunger (FoodData) and eating (`serve/craft.rs`, `serve/food.rs`, `serve/place.rs`).
- Syncmatica's server side lives in the front end (`scripts/sim/front/syncmatica.js`); place_c shares and downloads on the simulator.
- Not modelled: hoppers moving items, mobs, fire spread, item entities pushed by water.
- Fixed 2026-12-02 (TASK-20261201-087 integration): a repeater / comparator (DiodeBlock) and redstone wire were placed only when the top face of
  the block below was clicked; vanilla places them against any face when the block below holds them (canSurvive), a side click putting them in
  front of the clicked face. build_t's sorter cell clicks its comparator onto a barrel's side (sneaking): the simulator answered air every time,
  in both runtimes (a SIM_TRACE of the Rust host: `block_place` on 28,89,28 face east, sneak sent before, in reach, the cell stayed air), the
  build parked the cells and the verdict depended on whether a later stance clicked the stone's top instead (JS mostly did, the Rust host's
  bots never did on that seed). After the fix: build_t on the simulator JS 10/10, Rust 10/10 (before: JS 9/9, Rust 0/6).

## 5. Measured (2026-11-30 / 12-01, Fabric 1.21.1)

**Command parity.** Real runs recorded on test worlds 8 and 9 (`scripts/sim/record.js`, new worlds of the CI plan's seeds), every command re-played by
the real bot code on the Rust server from its recorded state (`scripts/sim/parity.sh RUN`), pairs whose surroundings were the same at the start.
"all" = outcome, cell, blocks and inventory; world clocks and random drops (leaf decay saplings and sticks) are counted apart.

| Recording | Paired | Outcome | All | Ticks | What is left |
| :-- | --: | --: | --: | --: | :-- |
| r085-move_b | 370 | 100 % | **100 %** | 100 % | |
| r085-mine_b (DEPTH=8) | 1,408 | 99.9 % | **99.9 %** | 99.9 % | 2 crafts (recipe book) |
| ci085-move_a (500 blocks, Normal) | 244 | 99.2 % | 98.8 % | 92.1 % | hunger: the server's exhaustion is not visible to the client, so a re-play cannot restore it; walk ticks |
| r085-place_b | 295 | 100 % | 96.3 % (99.0 % without `slot_timing`) | 100 % | 8 `slot_timing` pairs: on the server the hand slot arrives in the next tick, and whether that is before or after the command ends is a client-timing race (ServerReplay timestamps: 1-32 ms); the simulator sends packets in vanilla order, the pack differences cancel out over the pair |
| r085-tags | 10 | 100 % | 90 % | 100 % | one walk picked up a drop on the server |
| r085-place_c2 (3 bots) | 1,502 | 88.9 % | 88.0 % | 99.7 % | 201 take/withdraw: on the server another bot's body stood in front of the chest (`entity_in_the_way`); the re-play has the other bots only at their recorded command ends, not mid-walk |
| r085-build_t | 2 | | | | the builder's own moves (`src/build/move.js`) are not recorded: build runs are compared by verdict |

The noise floor of the real server against itself is 99.0 % (SIM-PARITY-v1 section 3): the three single-bot runs reach it; multi-bot runs are bounded
by what an open-loop re-play can reproduce of the other bots.

**Simulated CI** (`scripts/sim/ci.sh`, run `1201-0034-1e82651e-full`): all nine tests of the plan in **under 10 wall minutes** (three at a time on one core
each), against about 60-100 minutes of one test world for the live suite. Verdicts: mine_b, tags, place_a, place_b, container_b, move_a PASS; place_c FAIL
(timeout, as on the server); build_t one wrong cell (flaky on the server too: r085-build_t failed with one wrong chest); move_b FAIL. Runs are
reproducible: move_b failed twice more with the same 275 game seconds.

**Verdict differences and their cause.**
- **Spawn offset.** A player joins at a random cell within `spawnRadius` of the world spawn (vanilla PlayerList / ServerPlayer.adjustSpawnLocation): the
  real move_b started in the cave at (-47, -47, -67), the simulated one at (-11, -46, -23); move_b's verdict depends on the cave. Same on the real server
  from run to run.
- **Mobs** are not modelled: move_a and move_b on Normal lose bots to mobs on the server (CI-v1: 3/4, deaths), not in the simulator (4/4).

**Speed.** Full iron farm (8 bots, `SITE_BOX=14,76,8`, LIMIT_MIN=60): 80.6 game minutes in 34.8 wall minutes (2.3x), about 3,500 of 9,350 blocks;
the harness's CPU is the limit (95-127 % of a core, bot event-loop lag median 7.2 s max per minute). The simulated server is not the bottleneck of a build;
the crew's planner is (SPEED-v1 section 6: 60 % of the busy CPU).

**Test-world finding.** A freshly created test world (`up.sh --new`) times out the first bot login (about 37 s, the bot idle, server 'Timed out'); the bot
reconnects, and tests that read the bot's position at once crash ('reading x of null'). A throwaway login first (`run.sh N login_probe.js`) avoids it.

## 6. How to use

```bash
scripts/sim/regions.sh 9 <seed> [R]          # once per seed: the pristine region files from the real generator (needs a test world slot)
scripts/sim/ci.sh [TESTS="..."] [JOBS=3]     # the CI plan on the Rust server; history in /mnt/data/forgeaip-play/t26/out/simci
scripts/sim/parity.sh <recorded run>         # a real recording re-played on the Rust server, compared command by command
# record a real run: scripts/t26/run.sh N <test>.js NODE_ARGS=--require=./scripts/sim/record.js SIMREC_DIR=/out/simrec/<run>
# diagnose a divergence: SIM_FLUIDS=0 / SIM_REDSTONE=0 switch a world rule off
```

## 7. Next: owner 2026-12-03 (handover)

The owner, after the CI-build runs: the Rust server "doesn't have the performance needed for testing in its current state", and it is fixed **first**, before the builder
([CONSTRUCT-FAULTS-v1](CONSTRUCT-FAULTS-v1.md)). The standing condition: fully compatible with a Fabric server, Litematica handled as instructed. Which shortfall matters most was not said.

Where it stands (main 01abc8ba):

- Serves only the bots, in the test container (in-memory transport, loopback TCP for a test's own mineflayer client); login and configuration replay a captured session. A real Fabric client has never been tried.
- Worlds come from a Java server (`scripts/sim/regions.sh`), flat ground included: there is no generator.
- Not modelled: hoppers moving items, mobs, fire spread, item entities pushed by water.
- Build parity has never been measured (the builder's own moves are not recorded). `place_c` builds about 120 cells against 600-700 real.
- `build_ci` (flat, 8 bots, 15 game minutes) takes 93-104 s and shows the real world's faults. At about equal game time (simulator minute 14, real minute 15), bot-seconds walking 3 569 / 3 925, supply trips
  1 104 / 1 051, waiting 876 / 1 037, placing 210 / 277, holding more than two temporaries 1 221 / 574. One run each.
- The test harness that drives it is still JS (`scripts/t26/`, `scripts/bot/sim_run.sh`).

# SIM-SERVER-v1: the Rust server as a production test backend (TASK-20261130-085)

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

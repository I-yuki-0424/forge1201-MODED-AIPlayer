# CORE-RUST-v1: the bot's core in Rust, in-process as WebAssembly (path calculators and routers first, then physics, inventory, state)

`TASK-20261201-086` (owner 2026-12-01, schedule `sch_vaQzvmARMTaHJe4q`). The Rust simulator server (SIM-SERVER-v1) is fast; the bot is now the bottleneck: the build
harness spends 60 % of its busy CPU in the crew's A* (`src/build/move.js` `plan`) and 23 % in block reads (SPEED-v1 section 7). This document fixes the shape of the port
before any module is written, so that no module has to be rewritten when the next one lands.

## 1. Decisions

| Question | Decision | Why |
| :-- | :-- | :-- |
| Where Rust runs | **in the bot's Node process, as WebAssembly** (`rust/aipcore` -> `src/core/aipcore.wasm`, loaded by `src/core/index.js`) | NATIVE-v1 rejected a native addon or a sidecar for a per-tick part: a build per platform, an IPC hop per tick. A wasm module has neither: one file for Linux and the owner's Windows PC, a call costs nanoseconds, the consoles mount the checkout read-only and need no build step |
| Dependencies | **std only** (like `tools/sim`) | no supply chain, no network at build time, `cargo audit` has nothing to check |
| What stays in JS | the protocol client (mineflayer), the async control loops that await game actions (`stack/router.run`, `route.route`, the jobs), the console | they are I/O, not CPU; the computation inside them moves |
| The oracle | **the JS implementation stays** as the reference and the fallback | every Rust module has a parity test against its JS original on generated cases: identical outputs (same path, same costs, same bits), not "close" |
| Switch | `CORE_RUST=1/0` for all parts, `CORE_RUST_<PART>=1/0` per part (`crew walk nav route stack physics menu dig`); default per `<platform> <version>` in `ACCEPTED` (`src/core/index.js`) | the same pattern as NATIVE-v1: one place decides, default on only where a live comparison found it not worse |
| A bug in Rust | `panic = abort` traps; the JS wrapper catches the RuntimeError, counts it (`core.stats.traps`) and runs the JS version for that call | a planner bug must cost one slow plan, not a bot |
| The built file | `src/core/aipcore.wasm` is in git with `src/core/aipcore.stamp` (sha256 of the sources); `tests/test_core_wasm_pure.js` fails when the wasm is older than its sources | consoles run from the checkout without a toolchain |
| Build caches | `scripts/core/build.sh` and `scripts/core/test.sh` use temporary target dirs and delete them (`KEEP_TARGET=1` keeps one) | owner 2026-12-01: build caches fill the SSD |

## 2. The crate (`rust/aipcore`)

```
lib.rs     module list, ABI version
flags.rs   per-state flag bits and number columns (one range per module), mirrored in src/core/flags.js (the test checks they agree)
fx.rs      fast hash maps for integer keys, cell(x, y, z) -> u64
table.rs   Table: flags, numbers, collision boxes per state id of one registry (built in JS from the same prismarine Blocks: src/core/table.js)
world.rs   trait World { state(x, y, z) -> Option<u32> }, trait Rules { rule(kind, x, y, z) -> f64 }, Cached (one read per cell per search), Grid (tests)
abi.rs     wasm only: alloc/dealloc, the out buffer, error text, Slots (handles), HostWorld (import host_state; a mirror id reads mirror.rs), HostRules (import host_rule), now_ms, table_load
crew.rs    src/build/move.js plan0 + View           walk.rs  src/skills/planner.js           nav.rs  src/nav/plan.js
route.rs   src/experts/route (candidates, features, policy)                                  stack.rs  src/stack/router.js (standCells, isClosed)
physics.rs src/native/physics                         menu.rs  src/native/inventory/menu.js  dig.rs  src/native/dig.js
mirror.rs  the world mirror (section 5)
```

Layering is one way: modules use `world`, `table`, `flags`, `fx`; `abi` only wraps. A module never depends on another module's internals, so they are written in parallel.

## 3. Conventions every module follows

1. **Names are data from JS.** A rule that tests a block's name (`AVOID_IN`, `NO_STAND`, `PLACEABLE`, world.js's kinds) is evaluated in JS once per state id by a
   contributor (`require('./core/table').contribute((block, set, num) => ...)`) using the JS module's own regex or set, exported for it. Rust reads the bit. A name rule never
   exists twice.
2. **Rules of the caller are callbacks, memoised in Rust.** Facts only the caller knows (the build job's ledger: `canDig`, `ownTemp`, `doomed`, `occupied`, a goal predicate)
   are rule kinds numbered by the module; JS passes the closures as a context (`core.rules({1: fn, 2: fn})`), Rust calls `host_rule(ctx, kind, x, y, z)` at most once per
   (kind, cell) per search unless the JS rule can change within one search.
3. **Ties break exactly as in JS.** A search ports the JS heap's sift code literally (not `std::collections::BinaryHeap`), keeps the same neighbour order and the same float
   operations in the same order, so the parity test can demand identical results.
4. **Same contract to the callers.** The JS function keeps its signature and result shape (including side outputs such as `plan.last`); the switch is inside it:
   `if (core.enabled('crew', bot)) try { return rust(...) } catch (e) { /* trap: count, fall through */ }`.
5. **Exports** live in the module's own file (`#[cfg(target_arch = "wasm32")] mod wasm`), named `<module>_<verb>`; inputs as number arrays, outputs through the out
   buffer as f64s, long-lived state as handles. `abi.rs` is not edited by modules.
6. **Event loop.** A search that can run long keeps the JS behaviour of yielding: either it is fast enough to finish within one slice, or it is a handle resumed per slice.
   **Note (2026-12-02, TASK-087, sliced searches):** the sliced searches (`nav::Search`, `walk::Plan` / `Reach`, `crew::Search`) hold the table as an `Arc` and are
   `Send`; `park()` takes the world and the rules out after a slice (a `Parked` = `Search<Gone, Gone>`, no borrow, cannot run) and `resume(world, rules)` hands
   the next slice the world as it is then, so a native caller (the Rust bot, rust/aipbot) can await between slices as the JS does. The caches are unchanged:
   nav re-reads every cell and re-asks every rule per slice (its tile epoch and memos are per slice; the pack's dig cost per state for the search), walk keeps
   the kinds and avoid answers it read for the search's life, crew keeps what move.js's View keeps (cells, diggable, deadly, lava) and its rule memo per slice.
   On wasm nothing changes (HostWorld / HostRules read the bot's world live in every slice); `Rc<Table>` became `Arc<Table>` in abi's table slots
   (one wasm rebuild, the same exports and results). Details: docs/proposed/bot-rust/nav-experts.md, "Sliced searches".
7. **Tests.** Rust unit tests on `Grid` worlds (`scripts/core/test.sh`); a JS parity test per module (`tests/test_core_<module>_pure.js`, in `tests/suite.txt`) that runs the JS
   and the Rust version on generated worlds and compares outputs exactly; the module's existing JS tests also pass with `CORE_RUST=1`.

## 4. Order of work

Stage 1 (parallel): `crew`, `walk`, `nav` (path calculators), `route`, `stack` (routers), `physics`, `menu`, `dig` (auxiliary), `mirror` (state). Each lands with its parity test,
switched off. Stage 2: the whole suite with `CORE_RUST=1`; the simulated CI (`scripts/sim/ci.sh`) with CORE_RUST=1 against =0; the build harness's plan time (`PLANS`,
`job.stats.plans`) on the same seed. Stage 3: `ACCEPTED` for Fabric 1.21.1 per part that is not worse, the consoles redeployed.

## 5. The world mirror (state)

Stage 1 reads cells through `host_state` (one import call into the bot's prismarine chunk store per cell, cached per search). The mirror keeps the loaded chunk sections in
Rust in the format prismarine already holds them (palette + packed bit array: a copy, no decode), updated on chunk load / unload and block changes, and implements
`World` directly; the planners do not change when it replaces `host_state`.

**Landed (switched off, `CORE_RUST_MIRROR`).** `rust/aipcore/src/mirror.rs` + `src/core/mirror.js`, test `tests/test_core_mirror_pure.js`.

- **Format.** Per column `minY` and its sections; per section exactly prismarine-chunk's container: `Single {value}`, `Indirect {palette, bits}`,
  `Direct {bits}`, where `bits` are BitArrayNoSpan's Uint32 words copied as they are (two words per long, low first, values never straddle a long).
  Block updates run a literal port of `PaletteContainer.set` (single -> indirect at 4 bits, `neededBits` growth up to 8, then direct at the column's
  `maxBitsPerBlock`), so layout and memory follow JS (a terrain column: 22 kB in Rust, 20 kB of arrays in JS). Reads follow `getBlockStateId`:
  0 above/below the sections or in a missing section, `None` for an unloaded column.
- **Sync (JS).** `attach(bot)` pushes `bot.world.async.columns`, then listens (prepended, so it runs before any other listener) to the bot's
  `chunkColumnLoad` (whole column again: also covers `update_light` creating an empty column and `map_chunk` reloading it), `chunkColumnUnload`
  (also every column on a dimension change) and `blockUpdate` (the cell's state read back from `bot.world`, applied in Rust). These are the only
  paths by which mineflayer changes a column (`blocks.js`: `setColumn`, `unloadColumn`, `setBlockStateId`). `end` detaches and frees it.
- **World ids.** A mirror's id is its handle | `mirror::BIT` (1 << 31). `abi::HostWorld` forwards such an id to the mirror, so every module that
  takes a world id reads the mirror without a change; `mirror::with_world(wid, |w: &mut dyn World| ...)` does the same without the per-cell handle
  lookup (a search should use it). `core.worldOf(bot)` returns the mirror's id when `core.enabled('mirror', bot)`, else the host world as before;
  `core.mirrorOf(bot)` (the mirror or 0) and `core.hostWorldOf(bot)` name each explicitly.
- **Fallback.** A section format the mirror does not know (pre-1.18 chunks), an error or a trap in a load/update detaches the mirror and counts it
  (`mirror.stats.failures`, traps also in `core.stats.traps`); `worldOf` then gives the host world, and ids already handed out still answer:
  a missing or busy (borrowed) mirror falls through to `host_state`, which `core.hosts` maps to the bot's chunk store.
- **Measured** (node 20 on the VPS, 9 terrain-like 1.21.1 columns, 442k cells per pass): host_state 4.8 M reads/s, mirror through `with_world`
  72.8 M/s (x15), mirror id through `HostWorld` 53.9 M/s; a plain JS `fastblock.stateId` loop 7.5 M/s. A column load costs 0.03 ms (terrain) to
  0.14 ms (random columns with direct sections) on top of `setColumn`. Parity: 96.5 M cells compared after 89 loads, 36 unloads and 25 800 block
  updates (palettes grown to direct included), no difference.

## 6. Results

**Live check and rollout (2026-12-01).** All nine parts landed with exact parity (one test file each, `tests/test_core_*_pure.js`; `npm test` 117 files green with
`CORE_RUST=0`, `=1` and the Fabric default; 67 Rust unit tests). Simulated CI (`scripts/sim/ci.sh`, new `CI_ENV`), the same commit's 9 tests with `CORE_RUST=0` and `=1`:
the same verdicts (6/9: move_b 0/1, place_a 3/4, place_c 0/1 fail either way, as before this work), `CORE_REPORT=1` shows Rust ran (move_a 119 827 core calls, place_c
28 450, build_t 9 810; 0 traps); wall time per test move_a 139 -> 58 s, place_c 223 -> 86 s. **The 8-bot iron farm** (iron-farm-34, seed -4836043745211547969,
`SITE_BOX=14,76,8`, LIMIT_MIN 20 + 2 wrap-up, one CPU per harness, both runs side by side, `out/iron086-{off,on}`): the same work per game minute (place work
7 294 / 7 299, wrong cells at the end 8 924 / 8 894), **wall time 972 s -> 270 s (3.6x)**, bot event-loop lag at minute 19 p99 4 196 -> 457 ms, max 9 680 -> 2 250 ms.
`ACCEPTED` = crew, walk, nav, route, stack, physics, mirror on `fabric 1.21.1`; menu and dig stay JS by default (exact, but 2-6x slower than JS per call: the
slot objects live in JS and every call marshals them; worth it only once the inventory state lives in Rust). Forge 1.20.1 and 26.x: not compared, JS.
**Real server (T26, Fabric 1.21.1, Rust default on).** place_a on three new random worlds (place_a-login086-1201-1822, after the harness's new-world login fix
26c124be): 11/12 = 92 %, WIP; the one failure (w3 BrW3 stuck at a bridge edge, 12/30) did not come back on its seed: Rust on 4/4 twice, Rust off 4/4 (pa086w3-*).


- **physics** (`rust/aipcore/src/physics.rs` + `physics/{mth,shapes,view}.rs`; JS side `src/native/physics/core.js`, switch in `src/native/physics/index.js`, `CORE_RUST_PHYSICS`).
Block facts: `describe()` of blocks.js per state into bits 48-55 (`PH_CLIMBABLE PH_FENCE_LIKE PH_BLOCKS_MOTION PH_ICE PH_FLUID PH_LAVA PH_FALLING PH_SPEED_WATER`),
`N_PHYS0` = friction | speed factor << 10 | jump factor << 20 in thousandths (n / 1000 is the JS literal's double), `N_PHYS1` = kind | fluid amount << 4 | drag,
open, facing, scaffolding bits. The state crosses as 63 f64s plus the speed modifiers (`State::read`, `core.js` `packInto`); cells come from `core.worldOf(bot)`
when `Physics` was given the bot (install does), else from the tick's prismarine world. Parity (`tests/test_core_physics_pure.js`): every field of every tick
equal (`Object.is`) on the 19 golden traces (911 ticks) and on 24 000 random ticks over special blocks, fluids, edges and step-ups with the 1.20.1, 1.21.1 and
1.21.5 feature sets; the sine table equal in all 65 536 entries; `test_native_physics_pure.js` passes with `CORE_RUST=1` (2 611 Rust ticks, 0 fallbacks).
Time per tick (node 20, the same world served as shared Blocks to JS and as state ids to Rust): JS 79 us, Rust 14 us (x5.9); on flat ground Rust 6.5 us,
of which about 3 us is the crossing (pack, 46 `host_state` calls, unpack): the world mirror (section 5) removes the host calls.
- **nav** (2026-12-01): `rust/aipcore/src/nav.rs`, switch inside `src/nav/plan.js` `searchSteps` (details: docs/implemented/NAV-v1.md). Exactly the JS result on 1400 generated searches (1.3 million expansions); the same searches take
  JS 75 s, Rust 11 s (6.9x, the Rust figure including the world reads through the JS chunk store).
- **crew** (`rust/aipcore/src/crew.rs`, switch inside `src/build/move.js` `plan0`, JS original `planJs`). Flag bits `CREW_*` (16-24) and `N_CREW0` (partialTop's block test) from
move.js's own regexes and its `standsOn` / `partialOn` (contributor `crewFlags`); the job's rules are host rule kinds 1-18 (`crew.rs` `rule`): canDig through the view's own
`digC` (kept for the view's life, as in JS), the goal asked at every pop (as in JS), every other rule kept for one slice (no other JS runs inside a slice, so the ledger, the
bot's position and its pack cannot change in it), digTicks per state id with the bot's tools, the lava regions through move.js `lavaRegion` and the bot's 5 s cache. The search
is a handle resumed per slice (`crew_begin` / `crew_run` / `crew_stop` / `crew_drop`): it yields at the same node counts as JS, the caller keeps budgetMs, setImmediate and
the pause accounting. `plan.last`'s Maps are rebuilt on first use (`LazyMap`): a failed 40 000-node walk's `best` is read only when the search ran out of cells.
`tests/test_core_crew_pure.js`: 1 500 generated searches (2 000 and 200 also run) on 1.21.1 worlds with every rule random or absent, overlays, boxes, flood, the time budget
on the search's own clock: path and `plan.last` identical in every one. Speed on the same 30 long searches (fake chunk store, node 20): JS 13-15 k nodes/s, Rust 81-82 k
nodes/s (5.6-6.3x; the rest of the Rust time is the host's cell reads and rules). Known difference: a View searched twice reads the world again in Rust (JS keeps the cells
it read for the view's life; only `surface` searches one view twice, and only a change of the world between the two searches tells them apart).
Foundation change it needed: `fx.rs` `finish` rotates the hash (cell keys with x in the top bits all fell into one probe chain per (y, z): 2.2x on the whole search).

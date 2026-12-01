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
abi.rs     wasm only: alloc/dealloc, the out buffer, error text, Slots (handles), HostWorld (import host_state), HostRules (import host_rule), now_ms, table_load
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

## 6. Results

(filled in as modules land)

**crew** (`rust/aipcore/src/crew.rs`, switch inside `src/build/move.js` `plan0`, JS original `planJs`). Flag bits `CREW_*` (16-24) and `N_CREW0` (partialTop's block test) from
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

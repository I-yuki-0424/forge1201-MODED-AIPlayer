# BOT-RUST work data: the work/build data model in Rust (blueprints, the shared registries, the crew planner's facts, the world as data, Syncmatica)

`TASK-20261201-087` stage 3, part "work/build data" (docs/implemented/BOT-RUST-v1.md section 3): the state the planners and jobs read, ported with exact
parity from src/work and src/build, without the behaviour that drives bots (later stage-3 parts port that on top of it). The JS stays the oracle:
every module is compared with its original on generated and real inputs (section 5).

## 1. Files and per-file decisions

| JS | Rust | Decision |
| :-- | :-- | :-- |
| src/work/jobs/blueprint.js | `work/jobs/blueprint.rs` | ported whole (read/write of structure `.nbt`, rotate, mirror, replace, remove, crop, fill, merge, compact, applyOps, stats, layer, cells, fromCells). `write` emits gzip with stored deflate blocks (valid for Java and Node, not byte-equal to zlib's compressor; round trips both ways are tested) |
| src/work/jobs/litematic.js | `work/jobs/litematic.rs` | ported whole (parse, toBlueprint, place with mirror then rotation, read, isLitematic, materials, itemCount) |
| src/work/jobs/orient.js | `work/jobs/orient.rs` | ported whole (family, model, recipes, staticProps, useProps, derivedCell, itemOf, lookOf) |
| src/work/jobs/layout.js | `work/jobs/layout.rs` | ported whole (the cells carry no `block` each: it is `Layout::block`) |
| src/build/state.js, rules.js, vanilla.js, pistons.js | `build/{state,rules,vanilla,pistons}.rs` | pure: ported whole |
| src/build/target.js | `build/target.rs` | pure: ported whole; recipes interned (25 distinct in the iron farm); `cycles` / `supportsOf` / machines computed once in `OnceLock`s, so a `Target` is shared read-only by the crew (`Arc<Target>`) |
| src/native/inventory/contents.js | `build/contents.rs` | the data side only: `fromBlockEntity`, `blueprintContainers`, `CONTAINER`. `planClicks`, `compare`, `signalOf`, `contentsForSignal` are the inventory's (menu rules) |
| src/build/machine.js | `build/machine.rs` | `machines`, `powered`, `waits` (its 5 s cache per machine behind a `Mutex`), `isSource`, `PART`, `SOURCE`; `attach` (counting piston fires from block updates) is behaviour |
| src/build/temps.js | `build/ledger.rs` | `TempLedger` whole (intend, observe, check, removed, fail, release, orphan, keep, due, loose, sample, status, classify, table) |
| src/build/drive.js | `build/facts.rs` | the closures of `rules(job, bot)` (canDig with holdsFluid, isTemp, othersTemp, othersMove, ownTemp, ownPillar, mayDig, buildBlock, doomed, occupied, noTemp, columnBusy, tempCost), `underCrew`, `onRouteOfOther`, `crewAt` (as the bot's view of the crew), `ownBlockItem`, `touchesShape`, `planned`, `UNBREAKABLE`, `CONTAINER`. The writers (`onTemp`, `onUntemp`, `onDug`, `onRoute`, `onPillar`, `onTempFail`, `temp()`) and everything else of drive.js are behaviour |
| src/build/move.js | `build/facts.rs` `MoverFacts` | `noPillar` / `noBridge` (the Mover's memory of failed pillars and bridges). The search itself is aipcore's crew (already native); `View`, `Mover` are behaviour |
| src/build/job.js | `build/facts.rs` `JobFacts`, `full` | the job fields the rules read (tasks' kinds, claims, stations, columns, routes, depot, sites, anchorAt, ledger, target) and `FULL`. Claims, survey stages, ordering are behaviour |
| src/build/world.js | `build/facts.rs` `seen_of`, `eye_of`, `box_dist` | `seen` is a Registry lookup of the world store's state id |
| src/build/fastblock.js | none | replaced by `data::Registry` + the world store (no Block objects) |
| src/build/survey.js, place.js, supply.js, pool.js, items.js, pauses.js, fallguard.js, recover.js | none | planning or driving (survey reads the world into tasks, place searches clicks, supply/pool/items move items, pauses times bots, fallguard steers, recover reads loot rules): the later parts |
| src/work/world/*.js (all 7) | `work/world/{dimensions,enderstorage,mca,maps,snbt}.rs` | ported whole. column.js lives in `mca.rs`; mapworker.js has no counterpart (`MapStore::region` is a plain call under one lock, the caller runs it off its bot threads) |
| src/work/bot/temps.js | `work/temps.rs` | `Temps` whole (add, get, has, remove, list, counts, toJSON, load, sample, claim, mayClean, the `view(bot)` operations), `holdsNothingBack`, and `clean_candidates` (cleanTemps' list in its order). `cleanTemps`, `toTerrain`, `uncover` break blocks through the action layer: behaviour |
| src/work/bot/tempblocks.js | `work/tempblocks.rs` | whole; the module state (`TEMP_BLOCK`, `setExtra`) is a `TempBlocks` value per host |
| src/work/bot/sites.js | `work/sites.rs` | whole |
| src/work/bot/janitor.js | `work/values.rs` | the data side only (`VALUES`, `valueOf`, `TOOL`, `FOOD`); `plan`, `restock`, `maintain` are the janitor's |
| src/skills/fixtures.js | `work/fixtures.rs` | all of it is data: `BOX`, `BED`, `CONTAINER_TOP`, `coversContainer` (given the name below), `dimOf`, `isBox`, `isBed`, and `bot.__placed` as the shared `Placed` set (`isOwn`, `markPlaced`, `unmark`). What the skills do with it (mine refusing a fixture, place refusing a cell over a container) stays in skills |
| src/work/service/library.js | `work/fixtures.rs` `is_fixture`, `work/shared.rs` `WorkShared::is_fixture` | `isFixture` only; `listSites`, `addSite`'s air check, `_blockName`, scripts and routines are the service's |
| src/transport/syncmatica.js | `net/syncmatica.rs` (+ `pub mod syncmatica;` in net/mod.rs) | the codec and the packet-driven client as a `net::Channel`; the JS timers (60 s download timeout, 6 s "the server had the file" wait) are the caller's: `expire_download`, `upload_idle` |
| (helpers) | `work/js.rs`, `work/pat.rs`, `work/nbtfile.rs`, `work/ordmap.rs` | JS semantics the results depend on: `Number()`, `String(number)`, V8's `Math.hypot`, `localeCompare` for the names sorted, object key order, Map order; the regexes as functions; NBT files as prismarine-nbt reads them |

## 2. API in short

```rust
let bp = litematic::read(&bytes, keep_air)?;                                   // or parse + place(&parsed, &Placement{pos, rotation, mirror, ..}, keep_air)
let t = Arc::new(Target::new(&bp, origin)?);                                   // shared by the crew; t.at / t.recipe_at / t.cycles() / t.supports_of(i)
let recipes = orient::recipes("oak_stairs", &props, &|d| solid(d));           // the clicks that place a state
let job: Job = Arc::new(RwLock::new(JobFacts::new(t.clone(), TempLedger::new(clock))));
// a search, one slice: the job's read lock, the bot's own facts, the world snapshot
let g = shared::read(&job);
let mut rules = CrewRules::new(&g, BotFacts { name, pos, crew: &crew, items: &pack, mine: &mine, now }, &mover, &reg, snapshot, planner_rules);
aipcore::crew::View::new(table, world, rules, CrewRules::<_, _>::mask(planner_kinds), overlay);
// the service: Temps, Sites, Placed, TempBlocks behind WorkShared's RwLocks
let ws = WorkShared::new(Temps::new(clock), Sites::new(&stored), TempBlocks::from_env(std::env::var("TEMP_BLOCK").ok().as_deref()));
```

## 3. Shared state: scope, ownership, locking

| Scope | State | Lock | Written by | Read by |
| :-- | :-- | :-- | :-- | :-- |
| world (server, dimension) | blocks, block entities | `world::World` (copy-on-write sections, world.md) | the primary tracker's packets | every planner (snapshot) |
| service (one per host and server) | `Temps` (keyed by dimension), `Sites`, `Placed`, `TempBlocks` | one `RwLock` each (`work::shared::WorkShared`) | a bot's place / mine (through its commands), the console | cleanups, upkeep, `isFixture` |
| job (one crew) | `JobFacts`: `Arc<Target>`, `TempLedger`, tasks' kinds, claims, stations, columns, routes, depot, sites, anchor | `RwLock` (`work::shared::Job`) | claims, reports, the ledger's block updates (any crew member's view) | the crew planner (`CrewRules`), claims |
| bot | position, the crew as it sees them, its pack, its `mine` cells, `MoverFacts` | none: its own thread | its client and mover | its own searches |

Discipline: a search holds the job's read lock for one slice only (the planner yields every few thousand nodes as the JS search yielded to the
event loop; aipcore's View memoizes rule answers per slice, which is what JS's single thread guaranteed: nothing else ran inside a slice),
and releases it between slices, so a writer waits at most one slice. Writes are single short calls (one ledger call, one claim). No lock is
held across two locks except `isFixture` (placed, then sites, read locks) and job before service if both are ever needed, never the reverse.
The `Target` is immutable after construction except its `OnceLock` caches and the machine gates' 5 s `Mutex` caches. A poisoned lock is read
through (`shared::read` / `write`): every writer changes one entry at a time, the data stays consistent.

### The host_rule closures each query replaces

| Rule kind (aipcore `crew::rule`) | JS closure (move.js `planRust` fns) | Rust |
| :-- | :-- | :-- |
| 1 `CAN_DIG` | fns[canDig] -> drive.js `rules().canDig(x, y, z, view.raw(..), view)` with `view.digC` | `CrewRules::can_dig` (cached for the life of the rules value, as `view.digC`) |
| 2 `OWN_TEMP` | `rules().ownTemp` | `own_temp` |
| 3 `OCCUPIED` | `rules().occupied` (crewAt within four cells) | `occupied` |
| 4 `OTHERS_MOVE` | `rules().othersMove` | `others_move` |
| 5 `COLUMN_BUSY` | `rules().columnBusy(x, z)` | `column_busy` |
| 6 `BUILD_BLOCK` | `!!rules().buildBlock` (ownBlockItem + the pack) | `build_block` |
| 7 `TEMP_COST` | `rules().tempCost(x, y, z, view)` (touchesShape of the view, then of the blueprint) | `temp_cost` |
| 8 `NO_PILLAR` | Mover `rules.noPillar` (badPillar) | `no_pillar` |
| 9 `NO_TEMP` | `rules().noTemp` (depot lids, over chests, over the anchor) | `no_temp` |
| 10 `DOOMED` | `rules().doomed` (untemp tasks, claimed clears near the claimer's stance) | `doomed` |
| 11 `OTHERS_TEMP` | `rules().othersTemp` | `others_temp` |
| 15..18 `NO_BRIDGE` | Mover `rules.noBridge(x, y, z, x+dx, z+dz)` (badBridge) | `no_bridge` |
| 12 goal, 13 digTicks, 14 lavaRegion | the planner's own | passed through to the planner's `Rules` (`CrewRules::planner`) |
| (not via host_rule) | `isTemp`, `ownPillar`, `mayDig`, `temp`-related readers in drive.js | `is_temp`, `own_pillar`, `may_dig` |

## 4. What is kept per entry

The ledger and the registry intern their strings (bot names, items, purposes, step ids, dimensions): an entry holds shared `Arc<str>`, the
registry's keys hold a dimension index, so a lookup allocates nothing. Ledger entry 232 bytes, registry entry 128 bytes (measured with
`size_of`). The Target keeps one `u16` palette index and one `u32` recipe index per cell of the box and the distinct recipes once.

## 5. Parity (L3) and tests

Fixtures: `scripts/bot/work_fixtures.js` (node 20 in docker, node_modules of the main checkout read-only; `--only patterns|states|blueprints|registries|world|syncmatica`;
`-v /mnt/data/forgeaip-play/sim/worlds:/sw:ro` to refresh the real region chunks), written to `rust/aipbot/tests/fixtures/work_*.json.gz` (2.1 MB in all) plus
the five litematics (`tests/fixtures/litematic/`: tests/fixtures/*.litematic and /mnt/data/forgeaip-play/t26/out/bp-076/*.litematic) and two region files
(`tests/fixtures/mca/region/`: ten full and two unfinished real 1.21.1 chunks copied as stored, and a synthetic region with every error branch).
Long outputs compare through FNV-1a digests of canonical lines that both sides write the same way; a difference names the block, state, layer or step.

| Test | Compared (JS == Rust) | Result 2026-12-02 |
| :-- | :-- | :-- |
| `work_l3` patterns | 35 regexes and 11 name functions over 2 579 names (every 1.21.1 block and item, with and without `minecraft:`, edge strings); `localeCompare` order | 0 differences |
| `work_l3` states | per state (26 684): the recipe with four neighbour patterns, decidedProps, normalise, itemOf, matches/dynamicPair against six states, itemCount, derivedCell, staticProps, useProps; per block (1 060): `model` over 576 contexts x 2 solid patterns, `recipes` with five solid patterns for every state; `predict` for 1 480 items x 6 faces x 24 looks x 4 heights x sneak x 3 neighbour patterns; orderedByNearest | 0 differences |
| `work_l3` blueprints | 5 real litematics: meta, regions (palette, every packed index), toBlueprint with and without air, materials, 24 placements each (4 rotations x 3 mirrors x keepAir: palette, every block by layer, order, block entities as NBT, origin); the Target of the 60 keepAir placements (palette, every cell, every recipe, items, portals, contents, pistons and their other phase, cycles, every support list, machines); 22 blueprint operations and errors; parseState; stats; layer; cells; rotate/mirror props of every 7th state; a structure file JS wrote read back, ours read back | 0 differences |
| `work_l3` layout, dimensions | 400 generated layouts (cells, description, boxes, error messages), canon, 102 profiles, 300 designated ranges with their errors and warnings, convert | 0 differences |
| `work_registries` ledger | 40 random sequences of 400 operations (intend, observe, check, removed, fail, release with and without `stay`, orphan, keep, sample, status with reset, classify, table, queries, clock steps) on a small region: every result | 0 differences |
| `work_registries` temps | 30 sequences of 300 operations (add with bad rows, remove, get, counts, toJSON, sample, claim, view lists and key ops, mayClean of every entry, cleanTemps' order through its kindAt calls, load) with changing alive/others; 200 holdsNothingBack cases | 0 differences |
| `work_registries` tempblocks | three `TEMP_BLOCK` modes: isTemp without/with the 1.21.1 registry/with values, 60 order/choose/reserve cases each, setExtra and its errors, freeHeld | 0 differences |
| `work_registries` sites | 30 stored lists (migration) and 3 630 operations (add strict/loose with every field and error, remove, find, pick, findAll, sources, placeFor, storesFor, classSite, through, setReach, withdrawable); classify and valueOf of every name | 0 differences |
| `work_registries` ender | colours, keys, summarize, readStore of two files (the newer wins) | 0 differences |
| `work_registries` facts | 12 scenarios on the iron farm's target (CLOCKWISE_90): generated worlds (target states and extras, unloaded chunks), ledger, tasks, claims, stations, routes, columns, depot, sites, anchor; 4 bots each with their crew view, pack, mine cells, bad pillars and bridges: 87 380 rule answers and closure results through drive.js `rules()` + a real move.js `View`, exactly as planRust hands them to the planner | 0 differences |
| `work_world` | readRegion of both region files at 7 slice heights (names, every column's index and height, chunks, skipped), 400 topAt with two accept rules, 25 SNBT texts, 7 replies, the map index | 0 differences |
| `work_syncmatica` | 25 scripted sessions, 1 981 steps (handshake, lists, metadata, modify, remove, messages, unknown and broken payloads, downloads with acks and hash checks, cancels, shares with uploads): every payload sent, every event, every outcome, the list after each step | 0 differences |
| `work_unit` | the JS unit cases L3 does not reach by construction (test_litematic_pure.js packing over long boundaries, corrupt files, negative sizes, placement, the job-file round trip; test_build_temps_pure.js; test_work_temps/tempblocks/ender/dimensions) | pass |
| net::syncmatica unit | the golden packets of a real Syncmatica 0.3.20 server, decoded and re-encoded byte for byte; a full session | pass |

Negative controls (each made the named test fail, then reverted): a recipe cursor 0.99 -> 0.98 and an axis rotation (21 402 / 72 / 16
differences), LATE_MS 5000 -> 4000 (ledger), ORPHAN_CLEAR 3 -> 2 (temps), HAND podzol for grass_block (tempblocks), doomed's 5 -> 4 (facts),
junk -> any (sites), entryAt's minimum of 4 bits -> 5 and SNBT depth 40 -> 50 (world), the hash's version nibble (syncmatica).

## 6. Deliberate differences (malformed input only) and JS behaviour kept

Kept bit for bit (JS's behaviour, even where odd): a `localeCompare` (ICU root) order for names; `Number('')` = 0 for property values; `String(-0)` = "0";
a link loop refused after the site was stored (it stays); Node's hex decoding of a UUID text (a missing owner writes no bytes); a rejected download
staying listed (later chunks still acked); the last write of a duplicate compound key winning in its first place; region chunks drawn before a
corrupt column stay drawn.

Refused here where JS would carry on (only reachable with hand-made files): a litematic or structure file whose positions, sizes or palette
indexes are not integers (JS produces fractional cells); a `BlockStates` that is no long array (JS reads it as zeros); non-numeric `candles` /
`pickles` / `layers` sort as count 0 in the material list (JS's comparator is no order then); `TEMP_BLOCK` names are matched literally (JS builds
a regex of them); learned dimension limits beyond +-1e9; block or property names that are members of `Object.prototype` ("constructor") are plain
names here. `isLitematic` inflates a file over 1 MiB whole (JS: the first MiB with a sync flush; a litematic names `Regions` near its start).
A truncated gzip is an error (Node's sync flush may return a prefix).

## 7. Measurements (2026-12-02, rust:1-bookworm on the VPS, `--release`; JS: node 20 `--expose-gc`, heap + array buffers retained after gc)

`scripts/bot/test.sh --release --test work_bench -- --ignored --nocapture --test-threads 1`; `node --expose-gc scripts/bot/work_fixtures.js --mem`.

| The 8-bot iron farm's build state (iron-farm-34, keepAir, 138 240 cells) | JS | Rust |
| :-- | --: | --: |
| Target (cells, palette, recipes, portals, contents, pistons, cycles, supports, machines): retained | 8 686 kB | 1 929 kB (structural estimate; RSS +14 MB is the transient peak of the keepAir blueprint) |
| build / cycles + machines | 435 / 213 ms | 66-107 / 33-54 ms (shared host) |
| ledger with 240 alive + 5 000 ended entries | 2 027 kB | 1 433 kB estimate |
| the service's registry, 4 000 entries | 1 567 kB | 750 kB estimate (RSS +4.1 MB for ledger and registry together, allocator included) |
| crew planner rule answers | one wasm -> JS call each (36.6 M in the iron farm's profile, 14-28 % of its CPU) | 13-22 M answers/s natively on one thread, no boundary |

There is one Target and one ledger per job in both runtimes; the per-bot part of this state is a few borrowed references in Rust
(`BotFacts`) against one closure object per rule per bot in JS.

## 8. Open

- `.gitignore`'s `build/` hides `rust/aipbot/src/build/`: the files were added with `git add -f`; new files there need `-f` too (or a `!rust/aipbot/src/build/` line).
- The Ender Storage file mtime is compared to the millisecond only through the order it gives (newer wins), not as a value.
- `MapStore::region`'s second read sleeps 400 ms under the store's lock (JS serialised calls through a promise queue the same way).
- The registries are not yet wired into a running host (stage 4): `WorkShared` is the shape; the JSON for state.json (temps `toJSON`/`load`, sites list, placed keys) is the service port's.

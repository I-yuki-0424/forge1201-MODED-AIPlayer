# BOT-RUST data: the vanilla 1.21.1 tables and the Registry (`rust/aipbot/src/data`)

`TASK-20261201-087` stage 1, part `data`: the generated tables of Minecraft 1.21.1, the `Registry` built from them and from what a server sends, prismarine-block's dig time, and the per-state table of aipcore built natively from the Registry (parity-tested against prismarine and the JS table build).

## What landed

| Piece | Where | Parity test (JS truth) |
| :-- | :-- | :-- |
| Generator (Node, reads `node_modules/minecraft-data`, `dataPaths.json` picks the folder per file) | `scripts/bot/gen_data.js` -> `rust/aipbot/src/data/gen/*.bin` + `STAMP` | deterministic (two runs, same sha256) |
| `Registry`: blocks, states, properties, shapes, items, entities, enchantments, foods, effects, biomes, attributes, materials, recipes; server data merge | `data/registry.rs`, `defs.rs`, `dynamic.rs` | `tests/data_registry.rs`: 4232 table entries and all 26 684 block states (47 264 boxes) against prismarine-registry / `Block.fromStateId(s, 0)`, floats bit-equal |
| `dig_time` = prismarine-block `Block.digTime` | `data/dig.rs` | `tests/data_dig.rs`: 175 280 values (1060 blocks x 16 tools x creative / water / ground x enchantments x effects), 0 mismatches |
| `table_rows(&Registry)` = src/core/table.js `rows` with all seven contributors | `data/table.rs`, `data/rules.rs` | `tests/data_table.rs`: 26 684 states, 266 840 flag and number words, 47 264 boxes, 0 mismatches |
| aipcore dig through the native table | `DigIndex::tool` + `aipcore::dig::destroy` | `tests/data_dig.rs`: 133 632 results of `destroyJs` (src/native/dig.js), 0 mismatches |
| Fixtures | `rust/aipbot/tests/fixtures/*.gz` (751 KB in all), written by `scripts/bot/data_fixtures.js` | negative controls: a wrong name rule (`composter`) and a wrong fatigue factor each fail the tests |

Regenerate (no Node on the VPS; node_modules from the main checkout):

```bash
docker run --rm --network none -v "$PWD":/w -v /home/coder/projects/forge1201-MODED-AIPlayer/node_modules:/w/node_modules:ro -w /w node:20-slim node scripts/bot/gen_data.js
docker run --rm --network none -v "$PWD":/w -v /home/coder/projects/forge1201-MODED-AIPlayer/node_modules:/w/node_modules:ro -w /w node:20-slim node scripts/bot/data_fixtures.js
scripts/bot/test.sh        # fmt, clippy -D warnings, cargo test (all of it, the dig grid takes ~25 s)
```

## Layout and sizes

`gen/*.bin` is little-endian with a per-file string table (u32 magic, u32 string count, u16-length strings, then the body; a string in the body is a u16 index). Embedded with `include_bytes!`; the Registry parses it at start (**4.7 to 5.4 ms** for `Registry::vanilla()`, 1060 blocks, 26 684 states, 1333 items, 130 entities).

| File | Bytes | Holds |
| :-- | --: | :-- |
| `blocks.bin` | 178 108 | pool of the 26 distinct shape doubles, 320 shapes (boxes as u8 pool indices; de-duplicated by content, the 4811 ids of minecraft-data collapse to 320), blocks with properties / harvest tools / drops, one u16 shape id per state |
| `items.bin` | 69 632 | items (name, display name, stack size, durability, enchant categories, repair items) |
| `entities.bin` | 13 800 | entities (id, internal id, size, type, category, metadata keys) |
| `recipes.bin` | 55 577 | 782 result keys, 1470 recipes (shaped as rows x cols with -1 for an empty cell, shapeless as lists) |
| `misc.bin` | 15 905 | enchantments, foods, effects, biomes, attributes, materials (tool multipliers per block material) |
| total | 333 022 | no generated struct literals, so compile time is not affected: a clean `cargo build --release --lib` of aipbot with aipcore takes 4.1 s, `libaipbot.rlib` 2.7 MB |

Sources (`dataPaths.json` of minecraft-data 3.119.0): blocks, items, enchantments, foods, recipes, materials, attributes from `pc/1.21.1`; collision shapes, entities, biomes, effects from `pc/1.20.5` (that is what the JS bot runs on today, so that is the oracle; minecraft-data has no separate 1.21.1 entity file; whether its ids equal the 1.21.1 server's is unverified, see open issues).

Naming: `minecraft:` is dropped everywhere (`stone`), other namespaces are kept (`create:brass_casing`); lookups accept either form for the `minecraft` namespace. Effects keep minecraft-data's capitalised names (`Haste`, `MiningFatigue`) as prismarine's `effectsByName` does.

## The Registry API (`aipbot::data`)

```rust
let mut reg = Registry::vanilla();                       // or Registry::empty(version) for a game with nothing vanilla
reg.block_id("oak_stairs") / block(id) / block_by_name(n) / block_of_state(s) / state_name(s)
reg.state_properties(s)                                  // [(name, PropValue::Bool|Str)] in declaration order
reg.state_property(s, "facing") / state_split(s)         // block id + index inside the block
reg.state_from_properties(block, &[("facing","north")])  // unlisted properties take their first value (prismarine's fromProperties); BlockDef::default_state is the default
reg.shapes(s) -> Option<&[Box6]>                         // None = shape unknown (prismarine `shapes` undefined), Some(&[]) = no collision
reg.can_harvest(block, held) / tool_multiplier(material, item)
reg.item_id / item / entity_id / entity / enchantment_by_name / effect_by_name / food(item) / attribute_by_resource / recipes_for(item) / material(name)
reg.state_count() / block_count() / item_count() / entity_count() / shape_count()
```

Property order: the Registry keeps the declaration order; prismarine's `getProperties()` object has the reverse key order (it fills from the last property to the first). The test compares by name and checks the reversal.

The server's data (configuration phase), fed by the net/proto side as plain structs, documented in `data/dynamic.rs`:

```rust
reg.apply_registry_data(&RegistryData { registry: "minecraft:dimension_type".into(),
    entries: vec![("minecraft:overworld".into(), Some(nbt_bytes)), ...] });   // one per registry_data packet; entry id = position
reg.apply_tags(&[TagSet { registry: "minecraft:block".into(), tags: vec![("minecraft:mineable/pickaxe".into(), vec![ids])] }]);
reg.dimension_type(idx) / dimension_type_by_name(n) -> DimensionType { min_y, height, logical_height, has_skylight, ... }
reg.biome_name(idx)        // the server's worldgen/biome numbering once sent, else minecraft-data's table
reg.dynamic("enchantment") // any dynamic registry: names by index and back, raw NBT bytes per entry
reg.tags().contains("block", "mineable/pickaxe", id)
```

Entry NBT is the network form (type byte 10, no root name; 1.20.2+); `nbt_find(bytes, &["min_y"])` reads one scalar by key path without a codec and refuses malformed or truncated input. A `DimensionType` needs `min_y` and `height`; the world store reads the height from it.

Items, blocks and entities that are not vanilla (or that a server numbers differently) are appended through the same API, nothing above it knows a vanilla id:

```rust
let shape = reg.add_shape(&[[0.0, 0.0, 0.0, 1.0, 0.5, 1.0]]);
reg.add_block(BlockDef { id, name: "create:casing".into(), min_state, max_state, props, .. }, BlockShapes::Same(shape))?;   // refuses a taken id, name or state, a wrong state count, an unknown shape
reg.add_item(ItemDef { .. })?; reg.add_entity(EntityDef { .. })?;
```

## How mods extend it (no mod code now)

Forge's registry sync (FML3, later) becomes one more source that produces `BlockDef` / `ItemDef` / `EntityDef` plus shapes and calls `add_*`: block ids, states and properties come from the sync packet, collision boxes from a table like `modpack/forgeaip-create.registry.json` (what `tools/registry-dump` writes today) through `add_shape`. A registry for a modded server is built from `Registry::vanilla()` then extended (or `Registry::empty` when the server renumbers everything); one Registry per server, shared between its bots in an `Arc`. `table_rows(&reg)` then covers the mod blocks with the same name rules, which fall back to the same defaults JS gives an unknown block (partial, no special bits). Block entities, item components and loot are not in the tables yet (nothing in the JS bot reads them from minecraft-data).

## `table_rows`: the JS table build, natively

`table_rows(&Registry) -> TableRows { ints, nums, boxes, dig }` has exactly the buffers `aipcore::table::Table::load` takes (`rows.table()`), plus the dig indices. It replaces `src/core/table.js` `rows` (8.6 % of move_a's CPU, built per bot registry in JS). 16 ms for 26 684 states in the test build; shapes are shared per shape id (702 boxes instead of 47 264). The contributors are ported as functions of the Registry (`data/table.rs`, name rules in `data/rules.rs`, each marked with its JS origin):

| Contributor | JS | Bits / columns |
| :-- | :-- | :-- |
| common | src/core/flags.js `common` | AIR, EMPTY_BOX, BLOCK_BOX, WATER, LAVA, FIRE, FULL_CUBE; N_HARDNESS, N_LEVEL |
| walk | src/skills/world.js `coreBits`, `kindOf` | W_*; N_WALK0 (vine) |
| route | src/core/kinds.js | R_PASS, R_SOLID, R_WATER, R_INTERACTIVE |
| nav | src/nav/rust.js | NAV_K0-2, NAV_NOSKY, NAV_FALLING |
| crew | src/build/move.js `crewFlags` (`standsOn`, `partialOn`) | CREW_*; N_CREW0 |
| physics | src/native/physics/core.js + blocks.js `describe` | PH_*; N_PHYS0, N_PHYS1 |
| dig | src/core/dig.js | DIG_MAT / DIG_HAR indices by first appearance in state order (`DigIndex`) |

The regexes became suffix and set tests (`(^|_)(chest|...)$`, `.*_fence`, `[a-z_]+_concrete_powder`, `/leaves|water|cobweb/`); `data/rules.rs` has unit tests of the edge cases and the table test covers every state of 1.21.1. A new contributor in JS must be ported with its fixture regenerated (`data_fixtures.js` registers the contributors it lists: add the new one there too).

**Dig, two variants.** `data::dig_time` is prismarine-block's `digTime` (doubles, milliseconds; what `src/build/move.js digTicksOf` calls). The game-accurate f32 variant with the 1.21 attributes (src/native/dig.js `destroy`) is `aipcore::dig::destroy`; `DigIndex::tool(&reg, held)` produces the `speed` row and `harvest` mask for its `Params` (src/core/dig.js `tool`). The two are different computations on purpose (for example fatigue levels and rounding), both are tested against their JS originals; aipcore was not edited.

## Open issues

- Entity, item and block numeric ids are minecraft-data's; they are verified against a real 1.21.1 server only through the first corpus replay (L1/L2): a spawn or a window packet with an id that does not decode to the expected name would show there.
- The dynamic `enchantment` registry (1.21) is stored by names and raw NBT only; the enchantment properties (max level, slots) are not parsed because nothing in the JS bot reads them. `enchantments()` is minecraft-data's legacy list, which `dig_time` uses by name, as prismarine does.
- Only the `minecraft:` namespace is normalised; a mod namespace is part of the stored name.
- Extending a Registry needs `&mut`: do it before wrapping it in an `Arc` (the world store and the bots only read).

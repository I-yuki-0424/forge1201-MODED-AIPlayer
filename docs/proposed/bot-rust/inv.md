# BOT-RUST client::inv: the inventory and windows of one bot, as mineflayer and the native windows client keep them on Fabric 1.21.1

`TASK-20261201-087`, stage 2 (docs/proposed/BOT-RUST-v1.md section 2, `client/`). `rust/aipbot/src/client/inv/` holds what the JS bot holds about its
inventory today and predicts the clicks it sends, exactly: mineflayer 4.39's window objects (what our code reads and the corpus records) and the native
windows client under them (src/native/inventory, `NATIVE_INVENTORY` on for fabric 1.21.1), fed by the same packets in the same handler order.

## 1. What it is

| File | Port of | What |
| :-- | :-- | :-- |
| `inv/mod.rs` | mineflayer `lib/plugins/inventory.js` (packet handlers, `closeWindow`, `copyInventory`), `src/native/inventory/mineflayer.js` (`clickWindow`, `modelled`, the windowClose hook) | `Inventory`: both views, `packet()`, `click`, `select`, `close`, the body's Q / F |
| `inv/native.rs` | `src/native/inventory/windows.js` + `menu.js` `layout` + `src/core/menu.js` (marshalling) | `Windows` (state ids per window, the player menu, the open menu, pending prediction, stats), `Menu`, `diff`; clicks run in `aipcore::menu` (not written twice) |
| `inv/window.rs` | prismarine-windows 2.10 `Window` and its 1.21.1 type table | `Window` (`bot.inventory`, `bot.currentWindow`), `findItemRange`, `firstEmptySlotRange`, `emptySlotCount`, `items`, `count` |
| `inv/item.rs` | `items.js`, prismarine-item 1.18 `fromNotch` / `toNotch` / `equal`, `menu.js` name facts | `Item` (id, count, name, the wire as received, canonical components), `ItemTable` (names and stack sizes from `data::Registry`), `facts_of` |
| `inv/ops.rs` | mineflayer's `transfer`, `putSelectedItemRange`, `putAway`, `moveSlotItem`, window `deposit` / `withdraw` (as mineflayer.js replaces them), simple_inventory.js `equip`, `unequip`, `toss`, `tossStack`, `setQuickBarSlot` | strategies that run to the end and return their packets in order |
| `inv/contents.rs` | `contents.js` `signalOf`, `contentsForSignal`, `planClicks`, `compare` | container contents as a goal (the set_contents instruction's planning) |

## 2. API (for `client`, `act` and the logic)

```rust
let mut inv = Inventory::new(&registry);                    // or with_table(Arc<ItemTable>) shared by the host's bots
if let Some(reply) = inv.packet(&play_c_packet) { send(reply) }   // every play packet; replies: the held_item_slot echo mineflayer writes
inv.click(slot, button, mode) -> Result<Click { packet: WindowClick, outcome { changed, carried, drops }, wait_result }, InvError>
inv.select(slot) -> Option<HeldItemSlot>                     // bot.setQuickBarSlot: None when already selected
inv.close() -> CloseWindow                                   // bot.closeWindow(currentWindow || inventory): copies the player slots, native follows
inv.close_gone(id) / inv.close_native()                       // closeWindow of a window the server already closed / the native client's own close
inv.sync() -> WindowClick                                    // state id -1 no-op: the server answers with the full window
inv.drop_held(stack) / inv.swap_hands()                      // the body's Q / F prediction (src/skills/body.js); act sends block_dig 3|4 / 6
inv.transfer(Transfer{..}, &mut out) / put_away / move_slot_item / withdraw / deposit / equip / equip_type / unequip / toss / toss_stack / select_into
inv.held(), inv.quick_bar, inv.window(), inv.rows(), inv.inventory, inv.current, inv.native (state ids, menus, stats)
contents::{signal_of, contents_for_signal, plan_clicks, compare}
```

`InvError::Unmodelled` is the case where JS falls back to mineflayer's own `clickWindow` (a window not loaded yet, an unmodelled screen such as an
anvil, or the window mineflayer still shows after a respawn): not ported, never met in the corpus (section 3). `InvError::Failed` carries mineflayer's message.
A crafting-grid click (`wait_result`) is where mineflayer.js waits up to 1 s for the server's result slot; the caller owns that wait (`bot.craft` is not ported).

## 3. Parity

**L2, the corpus** (`tests/inv_l2.rs`, `scripts/bot/inv_l2.sh`, all FORMAT 2 runs): every inbound play packet the inventory reads goes through
`Inventory::packet`; every recorded `window_click`, `held_item_slot`, `close_window` is reconstructed from its packet (window, slot, button, mode) and the
predicted packet must be byte-equal to the recorded one (state id, changed slots with their items and components, carried stack); at every tick
`quickBarSlot`, `held`, the open window and the inventory hash (FNV-1a of the rows' JSON, i.e. all of `bot.inventory` on every tick) must be equal, and the
rows where the recorder wrote them.

| Run | Files | Ticks | Clicks (syncs) | held_item_slot | close_window | Mismatches |
| :-- | --: | --: | --: | --: | --: | --: |
| move_a | 4 | 40 047 | 0 | 8 | 0 | 0 |
| mine_b | 1 | 10 289 | 33 | 148 | 1 | 0 |
| build_t | 2 | 6 434 | 136 (3) | 21 | 22 | 0 |
| move_b | 1 | 8 295 | 0 | 74 | 0 | 0 |
| ironfarm (8 bots) | 8 | 299 850 | 2 505 | 1 548 | 367 | 0 |
| place_b | 1 | 7 294 | 11 | 34 | 0 | 0 |
| tags | 1 | 1 355 | 34 | 1 | 5 | 0 |
| place_a (5 runs) | 20 | 108 177 | 0 | 41 | 0 | 0 |
| place_c | 4 | 59 128 | 1 928 | 1 787 | 55 | 0 |
| container_b | 1 | 5 310 | 1 550 (62) | 1 | 96 | 0 |
| **all** | **43** | **546 179** | **6 197 + 65 syncs** | **3 663** | **546** | **0** |

The test reads every file of FORMAT 2 and later: the FORMAT 3 run that appeared while this landed (corpus-1201-2229-tags, recorder of commit 9b38a11c)
also replays with 0 mismatches (1 289 ticks, 52 clicks, 5 closes). No click was unmodelled; no Q / F block_dig is in the corpus (the body's drop and swap prediction is covered by L3 only through the ops, see open
issues). 10 s for all 43 files (release, 8 threads). Negative controls, each caught on container_b: a dropped set_slot (86 mismatches), a dropped
open_window (63), a click not applied to the state (13), a wrong hotbar slot (5 261).

**L3, generated** (`tests/inv_l3.rs`, fixture `tests/fixtures/inv-1.21.1.jsonl.gz` from `scripts/bot/inv_fixtures.js`, node 20 with the repo's node_modules):

| Test | Oracle | Result |
| :-- | :-- | :-- |
| name facts | menu.js `isFuel`, `SMELTABLE`, `isShulker`, `equipmentOf` (factsOf bits) on all 1 333 item names + 19 edge names | all equal |
| menu clicks | menu.js `clickJs` (the JS rules) on 1 500 random menus of all 16 layouts with real names and components, 12 click sequences each (every mode, drags, out-of-range slots) | slots, carried, off hand, drag state, drops and windows.js's changed slots equal after each of 30 513 clicks |
| strategies | mineflayer 4.39's real inventory + simple_inventory plugins on a fake bot, src/native/inventory/mineflayer.js installed, state set by real 1.21.1 packets (minecraft-protocol bytes) | 3 000 ops (clickWindow, deposit, withdraw, transfer, putAway, moveSlotItem, equip, unequip, toss, tossStack, setQuickBarSlot), 532 of them errors: all 17 331 packets byte-equal, errors equal (messages except assertion / TypeError text), rows, hotbar, window and cursor after each op equal |
| contents | contents.js `planClicks` + `compare` on 600 random containers and goals (with `exact` half the time); `signalOf` on 400 contents; `contentsForSignal` over 5 sizes x 3 stack sizes x strengths -1..16 | 600 plans: all 12 106 planned clicks, end states, `missing`, `noRoom` and `compare` equal; 670 signals and contents equal |

All five L3 tests run in 2 s. Regenerate: `docker run --rm --network none -v "$PWD":/w -v <main checkout>/node_modules:/w/node_modules:ro -w /w node:20-slim node scripts/bot/inv_fixtures.js` (2.5 min: some
strategies click the crafting grid, where mineflayer.js waits 1 s for the server). Run: `scripts/bot/test.sh --test inv_l3`, `scripts/bot/inv_l2.sh` (`INV_L2_RUNS=tags,container_b` for a subset).

Negative controls (temporary edits, reverted): `lava_bucket` dropped from the fuel list, `moved <= count` changed to `<` in transfer, a wrong count in
a changed-slot item: each fails its test.

## 4. Findings about the JS (kept as they are: the Rust copies them)

- **The native carried-stack correction never runs on 1.21.1.** windows.js handles the server's cursor correction as `set_slot` window -1, slot -1, but
  minecraft-data types 1.21.1's window id as `ContainerID` = u8, so it arrives as window **255** and lands nowhere (it only sets a state id for window 255);
  NATIVE-v1.md section 4 says "(a) is handled natively on every version", which is not true on 1.21.1. The corpus has one such packet (ironfarm Bd8a). The
  Rust does the same (exact parity); the fix in JS is `id === -1 || id === 255`, then both sides change together.
- mineflayer copies a container window's player slots into `bot.inventory` only on the bot's own `closeWindow`; a server close copies nothing, and a click
  in an open container writes the prediction into `bot.currentWindow`, not `bot.inventory`. Our code that reads `bot.inventory` during an open container sees
  the state from before it opened. Kept.
- `heldItem` with `quickBarSlot` null reads slot 36 (`36 + null`). Kept.
- `Item.equal` (used by copyInventory) ignores components, and the body's Q mutates the stack object in place. Kept (the second only matters for objects
  shared with a closed window; noted, not modelled).

## 5. Open

- mineflayer's own `clickWindow` (the fallback for unmodelled windows) and `bot.craft` / `recipesFor` (used by src/skills/commands/gui.js, src/rl) are not
  ported; `InvError::Unmodelled` marks the first. The corpus never needed the fallback.
- No Q / F (block_dig 3, 4, 6) in the corpus: `drop_held` / `swap_hands` are ports of src/skills/body.js without a recorded check.
- `contents.js` `fromBlockEntity` / `blueprintContainers` (blueprint NBT) belong with the build port.
- Item ids are minecraft-data's; the corpus shows them right for every stack it carries (names in rows equal on every tick).

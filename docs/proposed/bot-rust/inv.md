# BOT-RUST client::inv: the inventory and windows of one bot, as mineflayer and the native windows client keep them on Fabric 1.21.1

`TASK-20261201-087`, stage 2 (docs/implemented/BOT-RUST-v1.md section 2, `client/`). `rust/aipbot/src/client/inv/` holds what the JS bot holds about its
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
| `inv/craft.rs` | mineflayer `lib/plugins/craft.js` (`craft`, `recipesFor`, `recipesAll`), prismarine-recipe 1.3 (`Recipe.find`, delta, `requiresTable`) | `CraftRecipe` (from `data::Registry`'s recipes), `Craft`: `bot.craft(recipe, 1, table)` as a step machine with its waits and its unannounced window writes |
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
inv.recipes_for(item, min_count, table) / inv.recipes_all(item, table)      // in prismarine-recipe's order
let mut c = Craft::new(&recipe, table)?;                    // Craft::at_open_table when the table's screen is already open
c.poll(&mut inv, now_ms, &mut out) -> Step::{Waiting(Wait), Done(Result)}   // call at start, after each batch of server packets, as time passes
//   Wait::Slot0 { deadline }: the clicked window's slot 0 update or 1 s; Wait::Open: activate the table (act), then its windowOpen; Wait::Items: the sync's answer
```

`InvError::Unmodelled` is the case where JS falls back to mineflayer's own `clickWindow` (a window not loaded yet, an unmodelled screen such as an
anvil, or the window mineflayer still shows after a respawn): not ported, never met in the corpus (section 3). `InvError::Failed` carries mineflayer's message.
A crafting-grid click (`wait_result`) is where mineflayer.js waits up to 1 s for the server's result slot; `Craft` owns that wait for crafts.

**When a craft resumes.** JS resumes an `await` in a microtask: after the handlers of every packet of the same socket read, before the next timer, tick
or write. `Craft::poll` resumes as soon as its wait is met, so the caller calls it once per batch of packets (the host: after draining a connection's queue),
not after every packet. Resuming after the first packet of a batch is wrong in the corpus: Pit7 line 17101 (two set_slot of slot 0 in one read, JS clicked
after the second) and Pit9 line 17876 (a set_slot and four window_items in one read; JS put the cursor away after the last).

**The unannounced writes** (craft.js `grabResult` / `updateOutShape`): before taking the result, mineflayer puts `new Item(result)` into slot 0 of its
window, and after the result click it empties the grid slots, both without a packet. When the server's slot-0 update came before that write (Pit9:
window_items stateId 27 emptied slot 0, then the craft wrote stick x4 into it), the made-up result stays in `bot.inventory` slot 0 until the next update:
that is the `(0, "stick", 4)` of Pit9 line 17874 (tick 2892).

## 3. Parity

**L2, the corpus** (`tests/inv_l2.rs`, `scripts/bot/inv_l2.sh`, all runs of FORMAT 2 and later): every inbound play packet the inventory reads goes through
`Inventory::packet`; every recorded `window_click`, `held_item_slot`, `close_window` is reconstructed from its packet (window, slot, button, mode) and the
predicted packet must be byte-equal to the recorded one (state id, changed slots with their items and components, carried stack); at every tick
`quickBarSlot`, `held`, the open window and the inventory hash (FNV-1a of the rows' JSON, i.e. all of `bot.inventory` on every tick) must be equal, and the
rows where the recorder wrote them. A `craft` command of src/skills/commands/gui.js (`cmd` layer run) is replayed as gui.js runs it: the recipe chosen at
its start with `recipes_for` (2x2 first, else the table), one `Craft` per batch started at the batch's first click, polled at the end of each run of inbound
packets (the next event that is not an `in`: the corpus has no read boundaries, so this is the inference of "after the batch", see section 5) and at its
1 s deadline on the recorded clock; its packets must be the recorded ones in order.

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

The test reads every file of FORMAT 2 and later. On 2026-12-01 23:00: **53 files (43 FORMAT 2, 10 FORMAT 3 of runs 2229-2254), 623 567 ticks, 6 396 clicks,
3 981 held_item_slot, 575 close_window, 4 craft commands (61 craft packets, mine_b 2032 and 2243), 0 mismatches**. No click was unmodelled; no Q / F block_dig is in the corpus (the body's drop and swap prediction is covered by L3 only through the ops, see open
issues). 10 s for all 43 files (release, 8 threads). Negative controls, each caught on container_b: a dropped set_slot (86 mismatches), a dropped
open_window (63), a click not applied to the state (13), a wrong hotbar slot (5 261).

**L3, generated** (`tests/inv_l3.rs`, fixture `tests/fixtures/inv-1.21.1.jsonl.gz` from `scripts/bot/inv_fixtures.js`, node 20 with the repo's node_modules):

| Test | Oracle | Result |
| :-- | :-- | :-- |
| name facts | menu.js `isFuel`, `SMELTABLE`, `isShulker`, `equipmentOf` (factsOf bits) on all 1 333 item names + 19 edge names | all equal |
| menu clicks | menu.js `clickJs` (the JS rules) on 1 500 random menus of all 16 layouts with real names and components, 12 click sequences each (every mode, drags, out-of-range slots) | slots, carried, off hand, drag state, drops and windows.js's changed slots equal after each of 30 513 clicks |
| strategies | mineflayer 4.39's real inventory + simple_inventory plugins on a fake bot, src/native/inventory/mineflayer.js installed, state set by real 1.21.1 packets (minecraft-protocol bytes) | 3 000 ops (clickWindow, deposit, withdraw, transfer, putAway, moveSlotItem, equip, unequip, toss, tossStack, setQuickBarSlot), 559 of them errors, some after a cursor (window 255) or inventory (window 254) update: all 15 216 packets byte-equal, errors equal (messages except assertion / TypeError text), rows, hotbar, window and cursor after each op equal |
| crafts | mineflayer's craft plugin + recipesFor / recipesAll on the same fake bot, a scripted server answering each click in one macrotask (set_slot of slot 0, window_items, both, or nothing: then the 1 s timer), a table opened on `activateBlock` | 400 recipe lists (recipesFor with and without a table, recipesAll) equal; 400 crafts (2x2 and table, 205 ending in `missing ingredient`, 60 leaving the made-up result in slot 0): all 1 878 packets byte-equal in order, 24 timeouts at the same click, errors and end state equal |
| contents | contents.js `planClicks` + `compare` on 600 random containers and goals (with `exact` half the time); `signalOf` on 400 contents; `contentsForSignal` over 5 sizes x 3 stack sizes x strengths -1..16 | 600 plans: all 12 106 planned clicks, end states, `missing`, `noRoom` and `compare` equal; 670 signals and contents equal |

All six L3 tests run in 3 s. Regenerate: `docker run --rm --network none -v "$PWD":/w -v <main checkout>/node_modules:/w/node_modules:ro -w /w node:20-slim node scripts/bot/inv_fixtures.js` (2.5 min: some
strategies click the crafting grid, where mineflayer.js waits 1 s for the server). Run: `scripts/bot/test.sh --test inv_l3`, `scripts/bot/inv_l2.sh` (`INV_L2_RUNS=tags,container_b` for a subset).

Negative controls (temporary edits, reverted): `lava_bucket` dropped from the fuel list, `moved <= count` changed to `<` in transfer, a wrong count in
a changed-slot item: each fails its test.

## 4. Findings about the JS

- **Fixed (owner decision 2026-12-01): the native carried-stack correction never ran from 1.20.5 on.** windows.js handled the server's cursor correction
  as `set_slot` window -1, slot -1 (and the player-inventory update as window -2), but minecraft-data types the window id as `ContainerID` = u8 from
  1.20.5 (i8 before), so they arrived as windows **255** and **254** and landed nowhere. windows.js `onSlot` now reads 255 as -1 and 254 as -2 (vanilla
  numbers its menus 1..100, so neither is a real window), and the Rust `Windows::on_slot` the same; NATIVE-v1.md section 4 corrected. No other place in
  src/ compares a window id to -1 / -2 (mineflayer's own handlers ignore both, as before). Recordings made before the fix are replayed with the old reading
  through an **explicit allow-list** (`PRE_FIX_UNSIGNED` in tests/inv_l2.rs: every such event of the corpus at the time of the fix, ironfarm Bd8a line
  324 050 (window 255) and place_c Fm7a line 49 697 (window 254); `Windows::legacy_unsigned` for that one packet), chosen over a commit-age test because the
  test container has no git history and a list names exactly what is exempt; any later 255 / 254 is read the new way. (Both listed events change nothing
  the recorder sees: replayed either way they give 0 mismatches.) L3 feeds 356 window-255 and 176 window-254 packets before the strategies; with the old
  reading forced on, the strategies test fails.
- mineflayer's craft writes a made-up result into slot 0 and empties the grid without telling the server (section 2). Kept.
- mineflayer copies a container window's player slots into `bot.inventory` only on the bot's own `closeWindow`; a server close copies nothing, and a click
  in an open container writes the prediction into `bot.currentWindow`, not `bot.inventory`. Our code that reads `bot.inventory` during an open container sees
  the state from before it opened. Kept.
- `heldItem` with `quickBarSlot` null reads slot 36 (`36 + null`). Kept.
- `Item.equal` (used by copyInventory) ignores components, and the body's Q mutates the stack object in place. Kept (the second only matters for objects
  shared with a closed window; noted, not modelled).

## 5. Open

- mineflayer's own `clickWindow` (the fallback for unmodelled windows) is not ported (owner 2026-12-01: not until needed); `InvError::Unmodelled` marks it.
  The corpus never needed it.
- **Read boundaries: recorded since FORMAT 4** (corpus.md section 2.2, 2026-12-02): every `in` carries `m`, the synchronous run that emitted it; L2
  resumes a craft right after the run's last packet (`run_ends` in tests/inv_l2.rs and rust/aipbot/src/rec/follow.rs). FORMAT 2 and 3 files keep
  the inference (the next event that is not an `in`). Both crafts of the FORMAT 4 mine_b run (33 packets) are exact with the recorded boundaries.
- No table craft is in the corpus yet (L3 covers it).
- No Q / F (block_dig 3, 4, 6) in the corpus: `drop_held` / `swap_hands` are ports of src/skills/body.js without a recorded check.
- `contents.js` `fromBlockEntity` / `blueprintContainers` (blueprint NBT) belong with the build port.
- Item ids are minecraft-data's; the corpus shows them right for every stack it carries (names in rows equal on every tick).

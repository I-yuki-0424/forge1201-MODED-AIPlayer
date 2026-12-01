//! mineflayer's window objects (prismarine-windows 2.10 `Window`, the 1.14+ table): what `bot.inventory` and `bot.currentWindow` hold. The JS
//! bot's code reads these (~90 places), and the parity corpus records `bot.inventory.slots`, so they are kept as mineflayer keeps them, quirks
//! included (a container window's player slots are not copied into `bot.inventory` until the bot closes it; a server close copies nothing).

use super::item::{Item, ItemTable};

/// One window type of prismarine-windows (`village&pillageInventoryWindows`, 1.20.3+ with `crafter_3x3`): key, inventory range (end
/// inclusive, as the table writes it), slot count, crafting result slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WinType {
    pub key: &'static str,
    pub inv_start: usize,
    pub inv_end_incl: usize,
    pub slots: usize,
    pub craft: i32,
}

const fn w(
    key: &'static str,
    inv_start: usize,
    inv_end_incl: usize,
    slots: usize,
    craft: i32,
) -> WinType {
    WinType {
        key,
        inv_start,
        inv_end_incl,
        slots,
        craft,
    }
}

/// The player's inventory (protocol type -1).
pub const INVENTORY: WinType = w("minecraft:inventory", 9, 44, 46, 0);

/// By protocol menu type id (open_window's `inventoryType`), 0..=24 on 1.21.1.
pub const TYPES: [WinType; 25] = [
    w("minecraft:generic_9x1", 9, 9 + 35, 9 + 36, -1),
    w("minecraft:generic_9x2", 18, 18 + 35, 18 + 36, -1),
    w("minecraft:generic_9x3", 27, 27 + 35, 27 + 36, -1),
    w("minecraft:generic_9x4", 36, 36 + 35, 36 + 36, -1),
    w("minecraft:generic_9x5", 45, 45 + 35, 45 + 36, -1),
    w("minecraft:generic_9x6", 54, 54 + 35, 54 + 36, -1),
    w("minecraft:generic_3x3", 9, 9 + 35, 9 + 36, -1),
    w("minecraft:crafter_3x3", 10, 45, 46, -1),
    w("minecraft:anvil", 3, 38, 39, 2),
    w("minecraft:beacon", 1, 36, 37, -1),
    w("minecraft:blast_furnace", 3, 38, 39, 2),
    w("minecraft:brewing_stand", 5, 40, 41, -1),
    w("minecraft:crafting", 10, 45, 46, 0),
    w("minecraft:enchantment", 2, 37, 38, -1),
    w("minecraft:furnace", 3, 38, 39, 2),
    w("minecraft:grindstone", 3, 38, 39, 2),
    w("minecraft:hopper", 5, 40, 41, -1),
    w("minecraft:lectern", 1, 36, 37, -1),
    w("minecraft:loom", 4, 39, 40, 3),
    w("minecraft:merchant", 3, 38, 39, 2),
    w("minecraft:shulker_box", 27, 62, 63, -1),
    w("minecraft:smithing", 3, 38, 39, 2),
    w("minecraft:smoker", 3, 38, 39, 2),
    w("minecraft:cartography", 3, 38, 39, 2),
    w("minecraft:stonecutter", 2, 37, 38, 1),
];

/// `createWindow(id, type)` with a numeric type: None for a type the table does not have (mineflayer then has no window).
pub fn win_type(protocol_type: i32) -> Option<WinType> {
    if protocol_type == -1 {
        return Some(INVENTORY);
    }
    usize::try_from(protocol_type)
        .ok()
        .and_then(|i| TYPES.get(i).copied())
}

/// A prismarine-windows `Window`.
#[derive(Clone, Debug, PartialEq)]
pub struct Window {
    pub id: i32,
    pub kind: WinType,
    pub slots: Vec<Option<Item>>,
    pub inventory_start: usize,
    /// exclusive
    pub inventory_end: usize,
    pub hotbar_start: usize,
    pub crafting_result_slot: i32,
    /// the stack on the cursor (`selectedItem`)
    pub selected: Option<Item>,
    /// which window object this is (JS compares objects): 0 for `bot.inventory`, then one per window mineflayer creates
    pub serial: u64,
    /// how often `updateSlot(0, ..)` ran (the `updateSlot:0` event the craft path waits for)
    pub slot0_updates: u64,
}

impl Window {
    pub fn new(id: i32, kind: WinType) -> Window {
        Window {
            id,
            kind,
            slots: vec![None; kind.slots],
            inventory_start: kind.inv_start,
            inventory_end: kind.inv_end_incl + 1,
            hotbar_start: kind.inv_end_incl + 1 - 9,
            crafting_result_slot: kind.craft,
            selected: None,
            serial: 0,
            slot0_updates: 0,
        }
    }
    pub fn key(&self) -> &'static str {
        self.kind.key
    }
    /// `updateSlot(slot, item)`: a JS array assignment, so an index past the end grows the array (with nulls); a negative one sets no element.
    pub fn update_slot(&mut self, slot: i64, item: Option<Item>) {
        let Ok(i) = usize::try_from(slot) else { return };
        if i >= self.slots.len() {
            if i > 1 << 16 {
                return;
            }
            self.slots.resize(i + 1, None);
        }
        self.slots[i] = item;
        if i == 0 {
            self.slot0_updates += 1;
        }
    }
    pub fn slot(&self, i: i64) -> Option<&Item> {
        usize::try_from(i)
            .ok()
            .and_then(|i| self.slots.get(i))
            .and_then(|s| s.as_ref())
    }
    /// `findItemRange(start, end, itemType, metadata, notFull, nbt)` with metadata and nbt null (the only form our code and mineflayer's
    /// strategies call on 1.21.1, where every item has metadata 0 and nbt null): the first slot holding the type (not full when asked).
    pub fn find_item_range(
        &self,
        start: i64,
        end: i64,
        item_type: i32,
        not_full: bool,
        t: &ItemTable,
        without_craft_result: bool,
    ) -> Option<usize> {
        let mut i = start.max(0);
        while i < end {
            if let Some(it) = self.slot(i) {
                if it.id == item_type
                    && (!not_full || i64::from(it.count) < t.stack_size(it.id))
                    && !(i == i64::from(self.crafting_result_slot) && without_craft_result)
                {
                    return Some(i as usize);
                }
            }
            i += 1;
        }
        None
    }
    /// `firstEmptySlotRange(start, end)`: the first slot that is null (an index past the array is undefined, not null).
    pub fn first_empty_slot_range(&self, start: i64, end: i64) -> Option<usize> {
        let mut i = start.max(0);
        while i < end {
            if let Some(None) = usize::try_from(i).ok().and_then(|u| self.slots.get(u)) {
                return Some(i as usize);
            }
            i += 1;
        }
        None
    }
    /// `emptySlotCount()`: nulls in the inventory range.
    pub fn empty_slot_count(&self) -> usize {
        (self.inventory_start..self.inventory_end)
            .filter(|&i| matches!(self.slots.get(i), Some(None)))
            .count()
    }
    /// `items()`: the stacks of the inventory range.
    pub fn items(&self) -> Vec<(usize, &Item)> {
        (self.inventory_start..self.inventory_end)
            .filter_map(|i| self.slots.get(i).and_then(|s| s.as_ref()).map(|s| (i, s)))
            .collect()
    }
    /// `containerItems()`: the stacks before the inventory range.
    pub fn container_items(&self) -> Vec<(usize, &Item)> {
        (0..self.inventory_start)
            .filter_map(|i| self.slots.get(i).and_then(|s| s.as_ref()).map(|s| (i, s)))
            .collect()
    }
    /// `count(itemType)` over the inventory range.
    pub fn count(&self, item_type: i32) -> i64 {
        self.items()
            .iter()
            .filter(|(_, s)| s.id == item_type)
            .map(|(_, s)| i64::from(s.count))
            .sum()
    }
}

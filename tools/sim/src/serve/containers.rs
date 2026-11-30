//! Containers: the menus that show a block entity's Items and the player's inventory, and a click on them with the vanilla rules
//! (AbstractContainerMenu.doClick, moveItemStackTo, each menu's quickMoveStack). A click works on a `Menu`, a copy of the slots it shows
//! (the server copies the items in, clicks, and writes them back), so the rules are a pure function of the slots and are tested as such.
use super::items::{Item, Slot};
use super::players::Open;
use super::Server;
use crate::data::Data;
use crate::json::J;
use crate::sim::Sim;

/// The menu types the bots meet (MenuType), with the number of slots their container part has.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind { Inventory, Chest(u8), Shulker, Hopper, Dispenser, Furnace(u8), Crafting }
impl Kind {
    /// Slots before the player's 36 (the inventory menu: result, grid, armour).
    pub fn size(self) -> usize { match self { Kind::Inventory => 9, Kind::Chest(r) => r as usize * 9, Kind::Shulker => 27, Kind::Hopper => 5, Kind::Dispenser => 9, Kind::Furnace(_) => 3, Kind::Crafting => 10 } }
    /// The menu type's registry name (BuiltInRegistries.MENU): the front end turns it into the protocol id.
    pub fn menu(self) -> &'static str {
        match self { Kind::Chest(6) => "generic_9x6", Kind::Chest(_) => "generic_9x3", Kind::Shulker => "shulker_box", Kind::Hopper => "hopper", Kind::Dispenser => "generic_3x3",
            Kind::Furnace(1) => "blast_furnace", Kind::Furnace(2) => "smoker", Kind::Furnace(_) => "furnace", Kind::Crafting => "crafting", Kind::Inventory => "inventory" }
    }
    pub fn title(self) -> &'static str {
        match self { Kind::Chest(6) => "Large Chest", Kind::Chest(_) => "Chest", Kind::Shulker => "Shulker Box", Kind::Hopper => "Item Hopper", Kind::Dispenser => "Dispenser",
            Kind::Furnace(1) => "Blast Furnace", Kind::Furnace(2) => "Smoker", Kind::Furnace(_) => "Furnace", Kind::Crafting => "Crafting", Kind::Inventory => "" }
    }
}
/// The block entity a block keeps Items in: its menu and its number of slots. Barrels and trapped chests show the 9x3 chest menu.
pub fn container_of(block: &str) -> Option<(Kind, usize)> {
    Some(match block {
        "chest" | "trapped_chest" | "barrel" => (Kind::Chest(3), 27),
        b if is_shulker(b) => (Kind::Shulker, 27),
        "hopper" => (Kind::Hopper, 5),
        "dispenser" | "dropper" => (Kind::Dispenser, 9),
        "furnace" => (Kind::Furnace(0), 3), "blast_furnace" => (Kind::Furnace(1), 3), "smoker" => (Kind::Furnace(2), 3),
        _ => return None,
    })
}
pub fn is_shulker(n: &str) -> bool { n == "shulker_box" || n.ends_with("_shulker_box") }

/// The armour slot of the inventory menu an item goes to (Equipable / ArmorItem: 5 head ... 8 feet).
pub fn armor_slot(item: &str) -> Option<usize> {
    if item.ends_with("_helmet") || matches!(item, "carved_pumpkin" | "turtle_helmet") || item.ends_with("_head") || item.ends_with("_skull") { Some(5) }
    else if item.ends_with("_chestplate") || item == "elytra" { Some(6) } else if item.ends_with("_leggings") { Some(7) } else if item.ends_with("_boots") { Some(8) } else { None }
}

/// A menu's slots as the click sees them: the container part (Kind::size), then the player's 27 main slots and 9 hotbar slots (the inventory
/// menu: its own 46-slot layout, the offhand at 45). `offhand` is the player's offhand when the menu does not show it (Inventory index 40).
pub struct Menu<'a> {
    pub kind: Kind, pub items: Vec<Slot>, pub carried: Slot, pub offhand: Slot, pub selected: usize, pub creative: bool,
    /// Items the click throws out of the window (player.drop): the caller spawns them.
    pub drops: Vec<Item>,
    /// The drag in progress (quickcraftStatus, quickcraftType, quickcraftSlots).
    pub qc: (u8, u8, Vec<usize>),
    pub d: &'a Data,
}
pub const PICKUP: i32 = 0; pub const QUICK_MOVE: i32 = 1; pub const SWAP: i32 = 2; pub const CLONE: i32 = 3; pub const THROW: i32 = 4; pub const QUICK_CRAFT: i32 = 5; pub const PICKUP_ALL: i32 = 6;

impl<'a> Menu<'a> {
    pub fn inv0(&self) -> usize { self.kind.size() }
    fn len(&self) -> usize { self.items.len() }
    /// Slot.mayPlace per menu.
    fn may_place(&self, i: usize, it: &Item) -> bool {
        let n = self.kind.size();
        match self.kind {
            Kind::Inventory => match i { 0 => false, 5..=8 => armor_slot(&it.id) == Some(i), _ => true },
            Kind::Shulker if i < n => !is_shulker(&it.id),                            // ShulkerBoxSlot: no shulker box in a shulker box
            Kind::Furnace(_) => match i { 2 => false, 1 => Sim::fuel_value(&it.id) > 0.0 || it.id == "bucket", _ => true },
            Kind::Crafting => i != 0,
            _ => true,
        }
    }
    fn may_pickup(&self, _i: usize) -> bool { true }
    /// Slot.getMaxStackSize(stack): the armour slots hold one, the rest the stack's own size (Container max 99 is above every item's).
    fn max_of(&self, i: usize, it: &Item) -> u32 { if self.kind == Kind::Inventory && (5..=8).contains(&i) { 1 } else { it.max(self.d) } }
    fn set(&mut self, i: usize, s: Slot) { self.items[i] = s.filter(|x| x.n > 0); }
    /// Inventory index (0-8 hotbar, 9-35 main) -> index in this menu.
    fn inv_index(&self, k: usize) -> usize { if k < 9 { self.inv0() + 27 + k } else { self.inv0() + k - 9 } }

    /// Slot.safeInsert(stack, increment): returns what is left of `st`.
    fn safe_insert(&mut self, i: usize, mut st: Item, inc: u32) -> Slot {
        if !self.may_place(i, &st) { return Some(st); }
        let have = self.items[i].clone();
        let room = self.max_of(i, &st).saturating_sub(have.as_ref().map_or(0, |h| h.n));
        let k = inc.min(st.n).min(room);
        match have {
            None => { let put = st.split(k); self.set(i, Some(put)); }
            Some(mut h) if h.same(&st) => { st.n -= k; h.n += k; self.set(i, Some(h)); }
            _ => {}
        }
        if st.n == 0 { None } else { Some(st) }
    }
    /// Slot.tryRemove(count, decrement): up to min(count, decrement) off the slot.
    fn try_remove(&mut self, i: usize, count: u32, dec: u32) -> Slot {
        if !self.may_pickup(i) { return None; }
        let mut h = self.items[i].clone()?;
        let got = h.split(count.min(dec));
        self.set(i, Some(h));
        if got.n == 0 { None } else { Some(got) }
    }
    /// AbstractContainerMenu.moveItemStackTo: onto stacks of the same item first, then the first empty slot that takes it.
    fn move_to(&mut self, st: &mut Item, start: usize, end: usize, rev: bool) -> bool {
        let mut moved = false;
        let order: Vec<usize> = if rev { (start..end).rev().collect() } else { (start..end).collect() };
        if st.max(self.d) > 1 {
            for &i in &order {
                if st.n == 0 { break; }
                if let Some(mut h) = self.items[i].clone() {
                    if h.same(st) {
                        let k = self.max_of(i, &h);
                        if h.n + st.n <= k { h.n += st.n; st.n = 0; self.set(i, Some(h)); moved = true; }
                        else if h.n < k { st.n -= k - h.n; h.n = k; self.set(i, Some(h)); moved = true; }
                    }
                }
            }
        }
        if st.n > 0 {
            for &i in &order {
                if self.items[i].is_none() && self.may_place(i, st) {
                    let k = self.max_of(i, st);
                    let put = st.split(st.n.min(k));
                    self.set(i, Some(put)); moved = true; break;
                }
            }
        }
        moved
    }
    /// quickMoveStack of each menu (ChestMenu, ShulkerBoxMenu, HopperMenu, DispenserMenu, InventoryMenu, AbstractFurnaceMenu, CraftingMenu).
    fn quick_move_stack(&mut self, i: usize) -> Slot {
        let Some(orig) = self.items.get(i).cloned().flatten() else { return None };
        let mut st = orig.clone();
        let (n, all) = (self.kind.size(), self.len());
        let ok = match self.kind {
            Kind::Chest(_) | Kind::Shulker | Kind::Hopper | Kind::Dispenser => if i < n { self.move_to(&mut st, n, all, true) } else { self.move_to(&mut st, 0, n, false) },
            Kind::Inventory => {
                let arm = armor_slot(&st.id);
                if i == 0 { self.move_to(&mut st, 9, 45, true) }
                else if i < 9 { self.move_to(&mut st, 9, 45, false) }
                else if arm.map_or(false, |a| self.items[a].is_none()) { let a = arm.unwrap_or(5); self.move_to(&mut st, a, a + 1, false) }
                else if st.id == "shield" && self.items[45].is_none() { self.move_to(&mut st, 45, 46, false) }
                else if i < 36 { self.move_to(&mut st, 36, 45, false) }
                else if i < 45 { self.move_to(&mut st, 9, 36, false) }
                else { self.move_to(&mut st, 9, 45, false) }
            }
            Kind::Furnace(_) => {
                if i == 2 { self.move_to(&mut st, 3, 39, true) }
                else if i > 2 {
                    if Sim::smelt_result(&st.id).is_some() { self.move_to(&mut st, 0, 1, false) }
                    else if Sim::fuel_value(&st.id) > 0.0 { self.move_to(&mut st, 1, 2, false) }
                    else if i < 30 { self.move_to(&mut st, 30, 39, false) } else { self.move_to(&mut st, 3, 30, false) }
                } else { self.move_to(&mut st, 3, 39, false) }
            }
            Kind::Crafting => {
                if i == 0 { self.move_to(&mut st, 10, 46, true) }
                else if i >= 10 { self.move_to(&mut st, 1, 10, false) || if i < 37 { self.move_to(&mut st, 37, 46, false) } else { self.move_to(&mut st, 10, 37, false) } }
                else { self.move_to(&mut st, 10, 46, false) }
            }
        };
        if !ok { return None; }
        let left = st.n;
        self.set(i, if left == 0 { None } else { Some(st) });
        // InventoryMenu, AbstractFurnaceMenu, CraftingMenu: nothing moved is no move
        if !matches!(self.kind, Kind::Chest(_) | Kind::Shulker | Kind::Hopper | Kind::Dispenser) && left == orig.n { return None; }
        Some(orig)
    }
    /// canItemQuickReplace(slot, stack, stackSizeMatters=true).
    fn quick_replace(&self, i: usize, st: &Item) -> bool { match &self.items[i] { None => true, Some(h) => h.same(st) && h.n <= st.max(self.d) } }
    fn reset_qc(&mut self) { self.qc = (0, 0, vec![]); }

    /// The crafting grid of the menu: first slot and width (InventoryMenu 2x2 at 1, CraftingMenu 3x3 at 1; the result is slot 0).
    fn grid(&self) -> Option<(usize, usize)> { match self.kind { Kind::Inventory => Some((1, 2)), Kind::Crafting => Some((1, 3)), _ => None } }
    /// CraftingMenu.slotChangedCraftingGrid: the result slot shows what the grid makes.
    fn recompute(&mut self) {
        if let Some((g, w)) = self.grid() { let r = super::craft::craft(self.d, &self.items[g..g + w * w], w); self.items[0] = r; }
    }
    /// ResultSlot.onTake -> CraftingRecipe.getRemainingItems: one of each ingredient used, a remainder (a bucket) stays in its cell, or goes
    /// into the pack when the cell still holds more.
    fn take_craft(&mut self) {
        let Some((g, w)) = self.grid() else { return };
        for i in g..g + w * w {
            let Some(mut it) = self.items[i].take() else { continue };
            let rem = super::craft::remainder(&it.id).map(|r| Item::new(r, 1));
            it.n -= 1;
            if it.n > 0 { self.items[i] = Some(it); if let Some(r) = rem { if let Some(x) = self.inv_add(r) { self.drops.push(x); } } } else { self.items[i] = rem; }
        }
    }
    /// A click on the result slot: PICKUP takes the result onto the cursor (or onto a carried stack of the same item that has room), QUICK_MOVE
    /// crafts into the inventory as long as the result stays the same item (CraftingMenu.quickMoveStack, the doClick loop), THROW throws one.
    fn result_click(&mut self, mode: i32) {
        let inv = if self.kind == Kind::Inventory { (9, 45) } else { (10, 46) };
        match mode {
            PICKUP => {
                let Some(r) = self.items[0].clone() else { return };
                match self.carried.clone() {
                    None => self.carried = Some(r),
                    Some(c) if c.same(&r) && c.n + r.n <= c.max(self.d) => self.carried = Some(c.with(c.n + r.n)),
                    _ => return,
                }
                self.take_craft();
            }
            QUICK_MOVE => for _ in 0..64 {
                let Some(r) = self.items[0].clone() else { break };
                let mut st = r.clone();
                if !self.move_to(&mut st, inv.0, inv.1, true) { break; }
                self.take_craft();
                self.recompute();
                if st.n > 0 || self.items[0].as_ref().map_or(true, |x| x.id != r.id) { break; }
            },
            THROW if self.carried.is_none() => { if let Some(r) = self.items[0].clone() { self.drops.push(r.with(1)); self.take_craft(); } }
            _ => {}
        }
    }
    /// AbstractContainerMenu.doClick: one click on `slot` (-999 outside the window) with `button` in `mode`; a crafting grid's result follows.
    pub fn click(&mut self, slot: i32, button: i32, mode: i32) {
        if slot == 0 && self.grid().is_some() && matches!(mode, PICKUP | QUICK_MOVE | THROW) && self.qc.0 == 0 { self.result_click(mode); }
        else { self.click_slots(slot, button, mode); }
        self.recompute();
    }
    fn click_slots(&mut self, slot: i32, button: i32, mode: i32) {
        let all = self.len() as i32;
        if mode == QUICK_CRAFT {
            let before = self.qc.0;
            let status = (button & 3) as u8;
            self.qc.0 = status;
            if (before != 1 || status != 2) && before != status { self.reset_qc(); }
            else if self.carried.is_none() { self.reset_qc(); }
            else if status == 0 {
                let ty = ((button >> 2) & 3) as u8;
                if ty == 0 || ty == 1 || (ty == 2 && self.creative) { self.qc = (1, ty, vec![]); } else { self.reset_qc(); }
            } else if status == 1 {
                if slot < 0 || slot >= all { return; }
                let i = slot as usize;
                let c = self.carried.clone().unwrap_or_else(|| Item::new("air", 0));
                if self.quick_replace(i, &c) && self.may_place(i, &c) && (self.qc.1 == 2 || c.n as usize > self.qc.2.len()) && !self.qc.2.contains(&i) { self.qc.2.push(i); }
            } else if status == 2 {
                let slots = self.qc.2.clone(); let ty = self.qc.1;
                if slots.len() == 1 { self.reset_qc(); return self.click(slots[0] as i32, ty as i32, PICKUP); }
                if let Some(proto) = self.carried.clone() {
                    let mut left = proto.n;
                    for &i in &slots {
                        let cur = self.carried.clone().unwrap_or_else(|| proto.with(0));
                        if self.quick_replace(i, &cur) && self.may_place(i, &cur) && (ty == 2 || cur.n as usize >= slots.len()) {
                            let have = self.items[i].as_ref().map_or(0, |h| h.n);
                            let k = proto.max(self.d).min(self.max_of(i, &proto));
                            let each = match ty { 0 => proto.n / slots.len() as u32, 1 => 1, _ => proto.max(self.d) };   // getQuickCraftPlaceCount
                            let l = (each + have).min(k);
                            left = left.saturating_sub(l.saturating_sub(have));
                            self.set(i, Some(proto.with(l)));
                        }
                    }
                    self.carried = if left > 0 { Some(proto.with(left)) } else { None };
                }
                self.reset_qc();
            } else { self.reset_qc(); }
            return;
        }
        if self.qc.0 != 0 { self.reset_qc(); return; }
        match mode {
            PICKUP | QUICK_MOVE if button == 0 || button == 1 => {
                if slot == -999 {
                    if let Some(mut c) = self.carried.take() { if button == 0 { self.drops.push(c); } else { self.drops.push(c.split(1)); if c.n > 0 { self.carried = Some(c); } } }
                } else if mode == QUICK_MOVE {
                    if slot < 0 || slot >= all { return; }
                    let i = slot as usize;
                    if !self.may_pickup(i) { return; }
                    let mut moved = self.quick_move_stack(i);
                    while let Some(m) = moved { if self.items[i].as_ref().map_or(false, |h| h.id == m.id) { moved = self.quick_move_stack(i); } else { break; } }
                } else {
                    if slot < 0 || slot >= all { return; }
                    let i = slot as usize;
                    let here = self.items[i].clone();
                    match (here, self.carried.clone()) {
                        (None, Some(c)) => { let inc = if button == 0 { c.n } else { 1 }; self.carried = self.safe_insert(i, c, inc); }
                        (None, None) => {}
                        (Some(h), None) => { let k = if button == 0 { h.n } else { (h.n + 1) / 2 }; self.carried = self.try_remove(i, k, u32::MAX); }
                        (Some(h), Some(c)) => {
                            if self.may_place(i, &c) {
                                if h.same(&c) { let inc = if button == 0 { c.n } else { 1 }; self.carried = self.safe_insert(i, c, inc); }
                                else if c.n <= self.max_of(i, &c) { self.carried = Some(h); self.set(i, Some(c)); }
                            } else if h.same(&c) {
                                let room = c.max(self.d).saturating_sub(c.n);
                                if let Some(got) = self.try_remove(i, h.n, room) { self.carried = Some(c.with(c.n + got.n)); }
                            }
                        }
                    }
                }
            }
            SWAP if (0..9).contains(&button) || button == 40 => {
                if slot < 0 || slot >= all { return; }
                let i = slot as usize;
                // the inventory slot the button names: a hotbar slot or the offhand (Inventory index 40)
                let tgt = if button == 40 { if self.kind == Kind::Inventory { Some(45) } else { None } } else { Some(self.inv_index(button as usize)) };
                let other = match tgt { Some(t) => self.items[t].clone(), None => self.offhand.clone() };
                let here = self.items[i].clone();
                let put_other = |m: &mut Menu, v: Slot| match tgt { Some(t) => m.set(t, v), None => m.offhand = v };
                match (other, here) {
                    (None, None) => {}
                    (None, Some(h)) => if self.may_pickup(i) { put_other(self, Some(h)); self.set(i, None); },
                    (Some(mut o), None) => if self.may_place(i, &o) {
                        let k = self.max_of(i, &o);
                        if o.n > k { let part = o.split(k); self.set(i, Some(part)); put_other(self, Some(o)); } else { put_other(self, None); self.set(i, Some(o)); }
                    },
                    (Some(mut o), Some(h)) => if self.may_pickup(i) && self.may_place(i, &o) {
                        let k = self.max_of(i, &o);
                        if o.n > k { let part = o.split(k); self.set(i, Some(part)); put_other(self, Some(o)); if let Some(rest) = self.inv_add(h) { self.drops.push(rest); } }
                        else { put_other(self, Some(h)); self.set(i, Some(o)); }
                    },
                }
            }
            CLONE => {
                if self.creative && self.carried.is_none() && slot >= 0 && slot < all { if let Some(h) = self.items[slot as usize].clone() { let m = h.max(self.d); self.carried = Some(h.with(m)); } }
            }
            THROW => {
                if self.carried.is_none() && slot >= 0 && slot < all {
                    let i = slot as usize;
                    let k = if button == 0 { 1 } else { self.items[i].as_ref().map_or(0, |h| h.n) };
                    if let Some(t) = self.try_remove(i, k, u32::MAX) { self.drops.push(t); }
                }
            }
            PICKUP_ALL if slot >= 0 && slot < all => {
                let i = slot as usize;
                let Some(mut c) = self.carried.clone() else { return };
                if self.items[i].is_some() && self.may_pickup(i) { return; }
                let max = c.max(self.d);
                let order: Vec<usize> = if button == 0 { (0..self.len()).collect() } else { (0..self.len()).rev().collect() };
                for pass in 0..2 {
                    for &k in &order {
                        if c.n >= max { break; }
                        let Some(h) = self.items[k].clone() else { continue };
                        // canTakeItemForPickAll: never out of a result slot
                        let result = matches!(self.kind, Kind::Inventory | Kind::Crafting) && k == 0 || matches!(self.kind, Kind::Furnace(_)) && k == 2;
                        if !result && self.quick_replace(k, &c) && h.same(&c) && (pass != 0 || h.n != h.max(self.d)) {
                            if let Some(got) = self.try_remove(k, h.n, max - c.n) { c.n += got.n; }
                        }
                    }
                }
                self.carried = Some(c);
            }
            _ => {}
        }
    }
    /// Inventory.add over the player's slots of this menu: onto a stack of the same item with room (the selected slot, then the offhand, then
    /// hotbar and main in Inventory order), else the first empty slot (hotbar first). Returns what did not fit.
    pub fn inv_add(&mut self, mut it: Item) -> Slot {
        let order: Vec<usize> = std::iter::once(self.selected).chain(0..36).collect();
        let max = it.max(self.d);
        loop {
            if it.n == 0 { return None; }
            let room = order.iter().map(|&k| self.inv_index(k)).find(|&i| self.items[i].as_ref().map_or(false, |h| h.same(&it) && h.n < max));
            let at = room.or_else(|| (0..36).map(|k| self.inv_index(k)).find(|&i| self.items[i].is_none()));
            let Some(i) = at else { return Some(it) };
            let have = self.items[i].as_ref().map_or(0, |h| h.n);
            let k = (max - have).min(it.n);
            let put = it.with(have + k); it.n -= k;
            self.set(i, Some(put));
        }
    }
}

// ---- the server's side: open, close, click, and the client's copy of the slots (AbstractContainerMenu remoteSlots / broadcastChanges) ----
impl Server {
    /// The slots and the carried stack of the player's current menu (ServerPlayer.containerMenu).
    pub fn menu_items(&self, pi: usize) -> (Vec<Slot>, Slot) {
        let p = &self.players[pi];
        match &p.open {
            None => (p.inv.clone(), p.carried.clone()),
            Some(o) => {
                let mut v: Vec<Slot> = if o.kind == Kind::Crafting { o.grid.clone() } else { o.cells.iter().flat_map(|c| self.bes.get(c).cloned().unwrap_or_else(|| vec![None; o.kind.size() / o.cells.len().max(1)])).collect() };
                v.extend(p.inv[9..45].iter().cloned());
                (v, o.carried.clone())
            }
        }
    }
    fn put_menu_items(&mut self, pi: usize, items: Vec<Slot>, carried: Slot) {
        let p = &mut self.players[pi];
        match &mut p.open {
            None => { p.inv = items; p.carried = carried; }
            Some(o) => {
                let n = o.kind.size();
                p.inv[9..45].clone_from_slice(&items[n..n + 36]);
                o.carried = carried;
                if o.kind == Kind::Crafting { o.grid = items[..n].to_vec(); return; }
                let per = n / o.cells.len().max(1);
                let cells = o.cells.clone();
                for (k, c) in cells.iter().enumerate() { if let Some(v) = self.be(*c) { if v.len() == per { v.clone_from_slice(&items[k * per..(k + 1) * per]); } } }
            }
        }
    }
    /// broadcastChanges: a set_slot for every slot the client's copy differs in, each with the next state id; the carried stack as slot -1 of
    /// window -1 (ServerPlayer's synchronizer.sendCarriedChange).
    pub fn sync(&mut self, pi: usize) {
        let (items, carried) = self.menu_items(pi);
        let p = &mut self.players[pi];
        let (id, state, remote, rc) = match &mut p.open { Some(o) => (o.id as i32, &mut o.state, &mut o.remote, &mut o.rcarried), None => (0, &mut p.inv_state, &mut p.inv_remote, &mut p.inv_rcarried) };
        if remote.len() != items.len() { *remote = vec![None; items.len()]; }
        let mut pk = vec![];
        for (i, it) in items.iter().enumerate() {
            if remote[i] != *it { *state += 1; remote[i] = it.clone(); pk.push(J::o(vec![("windowId", J::n(id)), ("stateId", J::n(*state)), ("slot", J::n(i as f64)), ("item", slot_json(it))])); }
        }
        if *rc != carried { *state += 1; *rc = carried.clone(); pk.push(J::o(vec![("windowId", J::n(-1)), ("stateId", J::n(*state)), ("slot", J::n(-1)), ("item", slot_json(&carried))])); }
        for p in pk { self.send(pi, "set_slot", p); }
    }
    /// broadcastFullState / sendAllDataToRemote: window_items with the next state id.
    pub fn full_state(&mut self, pi: usize) {
        let (items, carried) = self.menu_items(pi);
        let p = &mut self.players[pi];
        let (id, state, remote, rc) = match &mut p.open { Some(o) => (o.id as i32, &mut o.state, &mut o.remote, &mut o.rcarried), None => (0, &mut p.inv_state, &mut p.inv_remote, &mut p.inv_rcarried) };
        *state += 1; *remote = items.clone(); *rc = carried.clone();
        let pk = J::o(vec![("windowId", J::n(id)), ("stateId", J::n(*state)), ("items", J::Arr(items.iter().map(slot_json).collect())), ("carriedItem", slot_json(&carried))]);
        self.send(pi, "window_items", pk);
    }
    /// ServerPlayer.openMenu: the open one closed first, the next window id (containerCounter % 100 + 1), open_window, then all the slots.
    pub fn open_menu(&mut self, pi: usize, kind: Kind, cells: Vec<[i32; 3]>) {
        if self.players[pi].open.is_some() { self.close_menu(pi, true); }
        for c in &cells { self.be(*c); }
        let p = &mut self.players[pi];
        p.counter = p.counter % 100 + 1;
        let id = p.counter;
        p.open = Some(Open { id, kind, cells, grid: vec![None; if kind == Kind::Crafting { 10 } else { 0 }], state: 0, remote: vec![], rcarried: None, carried: None, qc: (0, 0, vec![]) });
        self.send(pi, "open_window", J::o(vec![("windowId", J::n(id)), ("inventoryType", J::st(kind.menu())), ("windowTitle", J::st(kind.title()))]));
        self.full_state(pi);
        if let (Kind::Furnace(_), Some(c)) = (kind, self.players[pi].open.as_ref().and_then(|o| o.cells.first().copied())) { self.furnace_data(pi, c, id); }
    }
    /// ServerPlayer.closeContainer (with the packet) / doCloseContainer: AbstractContainerMenu.removed puts the carried stack back into the
    /// inventory (placeItemBackInInventory), CraftingMenu returns its grid; then the inventory menu again.
    pub fn close_menu(&mut self, pi: usize, packet: bool) {
        let Some(o) = self.players[pi].open.take() else { return };
        if packet { self.send(pi, "close_window", J::o(vec![("windowId", J::n(o.id))])); }
        let d = self.d.clone();
        // the grid without its result slot goes back (CraftingMenu.removed -> clearContainer)
        for it in o.carried.into_iter().chain(o.grid.into_iter().skip(1).flatten()) { if let Some(left) = self.players[pi].add(it, &d) { self.throw(pi, left); } }
    }
    /// AbstractContainerMenu.stillValid each tick (Container.stillValidBlockEntity): the block still there, the player within reach + 4.
    pub fn check_menu(&mut self, pi: usize) {
        let Some(o) = &self.players[pi].open else { return };
        if o.cells.is_empty() { return; }
        let ok = o.cells.iter().all(|c| container_of(&self.name_at(*c)).is_some() && self.players[pi].can_reach(*c, 4.0));
        if !ok { self.close_menu(pi, true); }
    }
    /// handleContainerClick: the click with the server's rules, then the client's prediction taken as its copy (setRemoteSlotNoCopy,
    /// setRemoteCarried), then the differences sent, or every slot when the state id was stale (broadcastFullState).
    pub fn click(&mut self, pi: usize, q: &J) {
        let cur = self.players[pi].open.as_ref().map_or(0, |o| o.id as i64);
        if q.get("win").i() != cur || self.players[pi].gm == 3 { return; }
        let (items, carried) = self.menu_items(pi);
        let slot = q.get("slot").i() as i32;
        if !(slot == -1 || slot == -999 || (0..items.len() as i32).contains(&slot)) { return; }
        let state = self.players[pi].open.as_ref().map_or(self.players[pi].inv_state, |o| o.state);
        let stale = q.get("state").i() as i32 != state;
        let d = self.d.clone();
        let p = &mut self.players[pi];
        let kind = p.open.as_ref().map_or(Kind::Inventory, |o| o.kind);
        let qc = match &mut p.open { Some(o) => std::mem::take(&mut o.qc), None => std::mem::take(&mut p.inv_qc) };
        let before = items.clone();
        let mut m = Menu { kind, items, carried, offhand: if kind == Kind::Inventory { None } else { p.inv[45].clone() }, selected: p.held, creative: p.creative(), drops: vec![], qc, d: &d };
        m.click(slot, q.get("button").i() as i32, q.get("mode").i() as i32);
        // CraftingMenu.slotChangedCraftingGrid sends the result slot whenever the grid changed, whether or not the result did (the client waits for it)
        let grid = match kind { Kind::Inventory => Some(1..5), Kind::Crafting => Some(1..10), _ => None };
        let regrid = grid.map_or(false, |g| m.items[g.clone()] != before[g]);
        let Menu { items, carried, offhand, drops, qc, .. } = m;
        match &mut p.open { Some(o) => o.qc = qc, None => p.inv_qc = qc }
        if kind != Kind::Inventory { p.inv[45] = offhand; }
        self.put_menu_items(pi, items, carried);
        for it in drops { self.throw(pi, it); }
        let p = &mut self.players[pi];
        let (remote, rc) = match &mut p.open { Some(o) => (&mut o.remote, &mut o.rcarried), None => (&mut p.inv_remote, &mut p.inv_rcarried) };
        for c in q.get("changed").arr() { let k = c.at(0).i(); if k >= 0 && (k as usize) < remote.len() { remote[k as usize] = Item::from_json(c.at(1)); } }
        *rc = Item::from_json(q.get("carried"));
        if regrid {
            let (items, _) = self.menu_items(pi);
            let p = &mut self.players[pi];
            let (id, state, remote) = match &mut p.open { Some(o) => (o.id as i32, &mut o.state, &mut o.remote), None => (0, &mut p.inv_state, &mut p.inv_remote) };
            *state += 1; let st = *state;
            if let Some(r) = remote.get_mut(0) { *r = items[0].clone(); }
            self.send(pi, "set_slot", J::o(vec![("windowId", J::n(id)), ("stateId", J::n(st)), ("slot", J::n(0)), ("item", slot_json(&items[0]))]));
        }
        if stale { self.full_state(pi); } else { self.sync(pi); }
    }
}
pub fn slot_json(s: &Slot) -> J { s.as_ref().map_or(J::Null, |i| i.json()) }

#[cfg(test)]
mod tests {
    use super::*;
    fn d() -> Data { Data::from_file(concat!(env!("CARGO_MANIFEST_DIR"), "/data/data-1.21.1.json")).unwrap() }
    fn chest<'a>(d: &'a Data, kind: Kind) -> Menu<'a> { Menu { kind, items: vec![None; kind.size() + 36], carried: None, offhand: None, selected: 0, creative: false, drops: vec![], qc: (0, 0, vec![]), d } }
    fn it(n: &str, k: u32) -> Slot { Some(Item::new(n, k)) }
    /// PICKUP: a left click takes the stack, a right click half (rounded up); putting back with a right click places one; a different item swaps.
    #[test]
    fn pickup_left_right_and_swap() {
        let d = d();
        let mut m = chest(&d, Kind::Chest(3));
        m.items[0] = it("torch", 33);
        m.click(0, 1, PICKUP);
        assert_eq!((m.items[0].as_ref().map(|x| x.n), m.carried.as_ref().map(|x| x.n)), (Some(16), Some(17)));
        m.click(5, 1, PICKUP);
        assert_eq!(m.items[5].as_ref().map(|x| x.n), Some(1));
        m.items[6] = it("dirt", 4);
        m.click(6, 0, PICKUP);
        assert_eq!((m.items[6].as_ref().map(|x| x.id.as_str()), m.carried.as_ref().map(|x| x.id.as_str())), (Some("torch"), Some("dirt")));
        m.click(-999, 0, PICKUP);
        assert!(m.carried.is_none() && m.drops.len() == 1);
    }
    /// QUICK_MOVE from a chest goes to the player's slots from the end (hotbar first, last slot first); from the player into the chest from slot 0;
    /// onto partial stacks before empty slots; a shulker box refuses another shulker box.
    #[test]
    fn quick_move_order() {
        let d = d();
        let mut m = chest(&d, Kind::Chest(3));
        m.items[3] = it("cobblestone", 64);
        m.click(3, 0, QUICK_MOVE);
        assert_eq!(m.items[62].as_ref().map(|x| x.n), Some(64));
        m.items[27] = it("cobblestone", 60);
        m.items[4] = it("cobblestone", 10);
        m.click(4, 0, QUICK_MOVE);
        assert_eq!(m.items[62].as_ref().map(|x| x.n), Some(64));
        assert_eq!(m.items[27].as_ref().map(|x| x.n), Some(64));
        assert_eq!(m.items[61].as_ref().map(|x| x.n), Some(6));
        m.click(27, 0, QUICK_MOVE);
        assert_eq!(m.items[0].as_ref().map(|x| x.n), Some(64));
        let mut s = chest(&d, Kind::Shulker);
        s.items[30] = it("red_shulker_box", 1);
        s.click(30, 0, QUICK_MOVE);
        assert!(s.items[30].is_some() && s.items[..27].iter().all(|x| x.is_none()));
        // the inventory: main -> hotbar, armour to its slot
        let mut inv = chest(&d, Kind::Inventory);
        inv.items[10] = it("iron_helmet", 1);
        inv.click(10, 0, QUICK_MOVE);
        assert!(inv.items[5].is_some());
        inv.items[11] = it("dirt", 5);
        inv.click(11, 0, QUICK_MOVE);
        assert!(inv.items[36].is_some());
    }
    /// SWAP with a hotbar key and the offhand; THROW; PICKUP_ALL collects the same item, partial stacks first.
    #[test]
    fn swap_throw_pickup_all() {
        let d = d();
        let mut m = chest(&d, Kind::Chest(3));
        m.items[0] = it("torch", 10);
        m.click(0, 2, SWAP);
        assert_eq!(m.items[27 + 27 + 2].as_ref().map(|x| x.n), Some(10));
        m.click(0, 40, SWAP);
        assert!(m.items[0].is_none() && m.offhand.is_none());
        m.click(56, 0, THROW);
        assert_eq!((m.items[56].as_ref().map(|x| x.n), m.drops.len()), (Some(9), 1));
        m.items[1] = it("dirt", 64); m.items[2] = it("dirt", 3); m.items[30] = it("dirt", 5);
        m.carried = it("dirt", 1);
        m.click(5, 0, PICKUP_ALL);
        // the first pass skips full stacks, the second takes from them up to a full carried stack
        assert_eq!(m.carried.as_ref().map(|x| x.n), Some(64));
        assert_eq!(m.items[1].as_ref().map(|x| x.n), Some(9));
        assert!(m.items[2].is_none() && m.items[30].is_none());
    }
    /// QUICK_CRAFT: a left drag splits evenly, a right drag puts one per slot; the resync click (status 2 without a drag) changes nothing.
    #[test]
    fn drag_and_resync_click() {
        let d = d();
        let mut m = chest(&d, Kind::Chest(3));
        m.carried = it("stone", 10);
        m.click(-999, 0, QUICK_CRAFT); m.click(0, 1, QUICK_CRAFT); m.click(1, 1, QUICK_CRAFT); m.click(2, 1, QUICK_CRAFT); m.click(-999, 2, QUICK_CRAFT);
        assert_eq!((m.items[0].as_ref().map(|x| x.n), m.carried.as_ref().map(|x| x.n)), (Some(3), Some(1)));
        m.carried = it("stone", 5);
        m.click(-999, 4, QUICK_CRAFT); m.click(3, 5, QUICK_CRAFT); m.click(4, 5, QUICK_CRAFT); m.click(-999, 6, QUICK_CRAFT);
        assert_eq!((m.items[3].as_ref().map(|x| x.n), m.carried.as_ref().map(|x| x.n)), (Some(1), Some(3)));
        let before = m.items.clone();
        m.click(-999, 2, QUICK_CRAFT);
        assert_eq!(m.items, before);
    }
}

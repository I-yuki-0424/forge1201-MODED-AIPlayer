//! Containers: the menus that show a block entity's Items and the player's inventory, and a click on them with the vanilla rules
//! (AbstractContainerMenu.doClick, moveItemStackTo, each menu's quickMoveStack). A click works on a `Menu`, a copy of the slots it shows
//! (the server copies the items in, clicks, and writes them back), so the rules are a pure function of the slots and are tested as such.
//! The merchant menu (MerchantMenu, MerchantContainer, MerchantResultSlot, handleSelectTrade) works on the villager itself, taken out of the
//! level for the click (`Trade`); its offers and the villager's side of a trade are in mob/villager/trades.rs.
use super::items::{Item, Slot};
use super::mob::villager::trades;
use super::mob::Mob;
use super::players::Open;
use super::Server;
use crate::data::Data;
use crate::json::J;
use crate::sim::Sim;

/// The menu types the bots meet (MenuType), with the number of slots their container part has.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind { Inventory, Chest(u8), Shulker, Hopper, Dispenser, Furnace(u8), Crafting, Merchant, Brewing,
    /// HorseInventoryMenu (mob/horse/menu.rs): the saddle slot (isSaddleable when opened), the body slot (the mob kind's isBodyArmorItem), 3 x
    /// cols chest slots.
    Horse { cols: u8, saddle: bool, mob: super::mob::Kind } }
impl Kind {
    /// Slots before the player's 36 (the inventory menu: result, grid, armour).
    pub fn size(self) -> usize { match self { Kind::Inventory => 9, Kind::Chest(r) => r as usize * 9, Kind::Shulker => 27, Kind::Hopper => 5, Kind::Dispenser => 9, Kind::Furnace(_) => 3, Kind::Crafting => 10, Kind::Merchant => 3, Kind::Brewing => 5, Kind::Horse { cols, .. } => 2 + 3 * cols as usize } }
    /// The menu type's registry name (BuiltInRegistries.MENU): the front end turns it into the protocol id.
    pub fn menu(self) -> &'static str {
        match self { Kind::Chest(6) => "generic_9x6", Kind::Chest(_) => "generic_9x3", Kind::Shulker => "shulker_box", Kind::Hopper => "hopper", Kind::Dispenser => "generic_3x3",
            Kind::Furnace(1) => "blast_furnace", Kind::Furnace(2) => "smoker", Kind::Furnace(_) => "furnace", Kind::Crafting => "crafting", Kind::Brewing => "brewing_stand", Kind::Inventory => "inventory", Kind::Merchant => "merchant", Kind::Horse { .. } => "horse" }
    }
    pub fn title(self) -> &'static str {
        match self { Kind::Chest(6) => "Large Chest", Kind::Chest(_) => "Chest", Kind::Shulker => "Shulker Box", Kind::Hopper => "Item Hopper", Kind::Dispenser => "Dispenser",
            Kind::Furnace(1) => "Blast Furnace", Kind::Furnace(2) => "Smoker", Kind::Furnace(_) => "Furnace", Kind::Crafting => "Crafting", Kind::Brewing => "Brewing Stand", Kind::Inventory | Kind::Merchant | Kind::Horse { .. } => "" }
    }
    /// The default name of the block entity's container (getDefaultName): a barrel is "Barrel" and a dropper "Dropper", though they show the chest
    /// and the 3x3 menus; a trapped chest is "Chest" (container.chest).
    pub fn title_of(self, block: &str) -> &'static str { match block { "barrel" => "Barrel", "dropper" => "Dropper", _ => self.title() } }
}
/// The block entity a block keeps Items in: its menu and its number of slots. Barrels and trapped chests show the 9x3 chest menu.
pub fn container_of(block: &str) -> Option<(Kind, usize)> {
    Some(match block {
        "chest" | "trapped_chest" | "barrel" => (Kind::Chest(3), 27),
        b if is_shulker(b) => (Kind::Shulker, 27),
        "hopper" => (Kind::Hopper, 5),
        "dispenser" | "dropper" => (Kind::Dispenser, 9),
        "crafter" => (Kind::Dispenser, 9),                                           // CrafterBlockEntity (unit DT2: crafter.rs; its menu is open)
        "brewing_stand" => (Kind::Brewing, 5),                                       // BrewingStandBlockEntity (unit DT9: dt9.rs)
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
    /// The merchant menu's villager and MerchantContainer state (Kind::Merchant only).
    pub trade: Option<Box<Trade>>,
}
/// MerchantContainer's state kept with the open menu: the villager's entity id, selectionHint, activeOffer (an index into the villager's
/// offers) and futureXp.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct MState { pub villager: i32, pub hint: i32, pub active: Option<usize>, pub future_xp: i32 }
/// The merchant side of a click: the villager (out of the level while the menu works on it) and the container state.
pub struct Trade { pub m: Box<Mob>, pub st: MState }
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
            Kind::Merchant => i != 2,                                                   // MerchantResultSlot.mayPlace
            // HorseInventoryMenu: a saddle into an empty saddle slot of a saddleable horse; the kind's body armour into the ArmorSlot
            Kind::Horse { saddle, mob, .. } => match i { 0 => saddle && it.id == "saddle" && self.items[0].is_none(), 1 => super::mob::horse::body_item_ok(mob, &it.id), _ => true },
            _ => true,
        }
    }
    /// Slot.mayPickup: armour with the curse of binding stays on a survival player (ArmorSlot: `!(binding curse && !player.isCreative())`).
    fn may_pickup(&self, i: usize) -> bool {
        !(self.kind == Kind::Inventory && (5..=8).contains(&i) && !self.creative && self.items[i].as_ref().map_or(false, |a| a.level("binding_curse") > 0))
    }
    /// Slot.getMaxStackSize(stack): the armour slots hold one, so does the furnace fuel slot for a bucket (FurnaceFuelSlot), the rest the stack's own
    /// size (Container max 99 is above every item's).
    fn max_of(&self, i: usize, it: &Item) -> u32 {
        if (self.kind == Kind::Inventory && (5..=8).contains(&i)) || (matches!(self.kind, Kind::Furnace(_)) && i == 1 && it.id == "bucket") || (matches!(self.kind, Kind::Horse { .. }) && i == 1) { 1 } else { it.max(self.d) }
    }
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
            Kind::Chest(_) | Kind::Shulker | Kind::Hopper | Kind::Dispenser | Kind::Brewing => if i < n { self.move_to(&mut st, n, all, true) } else { self.move_to(&mut st, 0, n, false) },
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
            Kind::Furnace(ft) => {
                if i == 2 { self.move_to(&mut st, 3, 39, true) }
                else if i > 2 {
                    // AbstractFurnaceMenu.canSmelt: a recipe of the menu's own type (smelting, blasting or smoking)
                    if super::craft::cooking(ft, &st.id).is_some() { self.move_to(&mut st, 0, 1, false) }
                    else if Sim::fuel_value(&st.id) > 0.0 { self.move_to(&mut st, 1, 2, false) }
                    else if i < 30 { self.move_to(&mut st, 30, 39, false) } else { self.move_to(&mut st, 3, 30, false) }
                } else { self.move_to(&mut st, 3, 39, false) }
            }
            // MerchantMenu.quickMoveStack (the result slot is merchant_quick_move_result): payment -> the player's slots, main <-> hotbar
            Kind::Merchant => if i < 3 { self.move_to(&mut st, 3, 39, false) } else if i < 30 { self.move_to(&mut st, 30, 39, false) } else { self.move_to(&mut st, 3, 30, false) },
            // HorseInventoryMenu.quickMoveStack: j = the horse container's size + 1; the fallback between main and hotbar returns EMPTY
            Kind::Horse { .. } => {
                let j = n;
                if i < j { self.move_to(&mut st, j, all, true) }
                else if self.may_place(1, &st) && self.items[1].is_none() { self.move_to(&mut st, 1, 2, false) }
                else if self.may_place(0, &st) { self.move_to(&mut st, 0, 1, false) }
                else if self.move_to(&mut st, 2, j, false) { true }
                else {
                    let (l, e) = (j + 27, j + 36);
                    let ok = if i >= l && i < e { self.move_to(&mut st, j, l, false) } else if i >= j && i < l { self.move_to(&mut st, l, e, false) } else { self.move_to(&mut st, l, l, false) };
                    if ok { let left = st.n; self.set(i, if left == 0 { None } else { Some(st) }); }
                    return None;
                }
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
    /// A click on the result slot (ResultSlot: mayPlace false, and ResultContainer.removeItem takes the whole result whatever the count asked):
    /// PICKUP takes the result onto the cursor (or onto a carried stack of the same item that has room; with a smaller room Slot.tryRemove refuses),
    /// QUICK_MOVE crafts into the inventory as long as the result stays the same item (CraftingMenu / InventoryMenu.quickMoveStack in the doClick
    /// loop; what does not fit is thrown, `player.drop(stack, false)`), THROW (either button) throws the whole result for one craft (safeTake).
    /// Every take runs ResultSlot.onTake once (`take_craft`).
    fn result_click(&mut self, mode: i32) {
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
            QUICK_MOVE => {
                // the doClick loop: quickMoveStack again while the slot holds the same item (isSameItem) as the stack just moved
                let mut moved = self.quick_move_result();
                for _ in 0..4096 {
                    match moved { Some(m) if self.items[0].as_ref().map_or(false, |x| x.id == m.id) => moved = self.quick_move_result(), _ => break }
                }
            }
            THROW if self.carried.is_none() => { if let Some(r) = self.items[0].clone() { self.drops.push(r); self.take_craft(); } }
            _ => {}
        }
    }
    /// CraftingMenu / InventoryMenu.quickMoveStack(slot 0): the result into the player's slots from the end; nothing moved is no move; the rest is
    /// thrown after onTake. Returns the stack as it was (empty = None).
    fn quick_move_result(&mut self) -> Slot {
        let inv = if self.kind == Kind::Inventory { (9, 45) } else { (10, 46) };
        let r = self.items[0].clone()?;
        let mut st = r.clone();
        if !self.move_to(&mut st, inv.0, inv.1, true) || st.n == r.n { return None; }
        self.items[0] = if st.n == 0 { None } else { Some(st.clone()) };
        self.take_craft();
        self.recompute();
        if st.n > 0 { self.drops.push(st); }
        Some(r)
    }
    /// AbstractContainerMenu.doClick: one click on `slot` (-999 outside the window) with `button` in `mode`; a crafting grid's result follows.
    pub fn click(&mut self, slot: i32, button: i32, mode: i32) {
        if slot == 0 && self.grid().is_some() && matches!(mode, PICKUP | QUICK_MOVE | THROW) && self.qc.0 == 0 { self.result_click(mode); }
        else if slot == 2 && self.kind == Kind::Merchant && matches!(mode, PICKUP | QUICK_MOVE | THROW | SWAP) && self.qc.0 == 0 { self.merchant_result_click(mode, button); }
        else if self.kind == Kind::Merchant {
            // a payment slot set or taken from (Slot.set / setChanged, MerchantContainer.removeItem): updateSellItem
            let pay = (self.items[0].clone(), self.items[1].clone());
            self.click_slots(slot, button, mode);
            if (self.items[0].clone(), self.items[1].clone()) != pay { self.update_sell(); }
        }
        else { self.click_slots(slot, button, mode); }
        self.recompute();
    }

    // ---- the merchant menu (MerchantMenu, MerchantContainer, MerchantResultSlot) ----
    /// MerchantContainer.updateSellItem: the first payment slot (or the second when the first is empty) and the other one against the offers
    /// (getRecipeFor with the selection hint, then the two swapped when none or one out of stock was found): the result is the offer's
    /// assemble(), futureXp its xp, activeOffer the offer (or the out-of-stock one found first); then notifyTradeUpdated. Both payment
    /// slots empty: no result, no notification.
    pub fn update_sell(&mut self) {
        let d = self.d;
        let (x, y) = if self.items[0].is_none() { (self.items[1].clone(), None) } else { (self.items[0].clone(), self.items[1].clone()) };
        let Some(t) = self.trade.as_mut() else { return };
        t.st.active = None;
        if x.is_none() { self.items[2] = None; t.st.future_xp = 0; return; }
        let offers = trades::get_offers(&mut t.m).map(|o| o.clone()).unwrap_or_default();
        if !offers.is_empty() {
            let mut k = trades::recipe_for(&offers, &x, &y, t.st.hint, d);
            if k.map_or(true, |k| offers[k].out_of_stock()) { t.st.active = k; k = trades::recipe_for(&offers, &y, &x, t.st.hint, d); }
            match k.filter(|&k| !offers[k].out_of_stock()) {
                Some(k) => { t.st.active = Some(k); self.items[2] = Some(offers[k].result.clone()); t.st.future_xp = offers[k].xp; }
                None => { self.items[2] = None; t.st.future_xp = 0; }
            }
        }
        trades::notify_trade_updated(&mut t.m);
    }
    /// Slot.tryRemove on the result slot (MerchantResultSlot.remove -> MerchantContainer.removeItem(2): the whole stack whatever was asked),
    /// then setByPlayer(EMPTY): Slot.setChanged -> updateSellItem, which puts the next result in while the payment is still there.
    fn merchant_take(&mut self) -> Slot {
        let r = self.items[2].take()?;
        self.update_sell();
        Some(r)
    }
    /// MerchantResultSlot.onTake: the active offer takes its costs from the payment slots (in order, else swapped); a trade notifies the
    /// villager (trades::notify_trade) and puts the payment back (setItem: updateSellItem each); overrideXp does nothing on a villager.
    fn merchant_on_take(&mut self) {
        let d = self.d;
        let Some(t) = self.trade.as_mut() else { return };
        let Some(k) = t.st.active else { return };
        let Some(o) = trades::get_offers(&mut t.m).and_then(|o| o.get(k)).cloned() else { return };
        let (mut x, mut y) = (self.items[0].clone(), self.items[1].clone());
        if o.take(&mut x, &mut y, d) || o.take(&mut y, &mut x, d) {
            trades::notify_trade(&mut t.m, k);
            self.items[0] = x; self.update_sell();
            self.items[1] = y; self.update_sell();
        }
    }
    /// A click on the merchant result slot (AbstractContainerMenu.doClick with MerchantResultSlot: mayPlace false, the whole stack taken):
    /// PICKUP onto an empty cursor (either button) or onto the same stack with room for all of it, then onTake; QUICK_MOVE repeats
    /// MerchantMenu.quickMoveStack(2) while the slot holds the same item; THROW (cursor empty, either button) safeTake then the drop; SWAP into
    /// an empty hotbar slot or offhand, then onTake.
    fn merchant_result_click(&mut self, mode: i32, button: i32) {
        match mode {
            PICKUP if button == 0 || button == 1 => {
                let Some(r) = self.items[2].clone() else { return };
                match self.carried.clone() {
                    None => if let Some(t) = self.merchant_take() { self.carried = Some(t); self.merchant_on_take(); },
                    Some(c) if c.same(&r) && c.max(self.d).saturating_sub(c.n) >= r.n => if let Some(t) = self.merchant_take() { self.carried = Some(c.with(c.n + t.n)); self.merchant_on_take(); },
                    _ => {}
                }
            }
            QUICK_MOVE => {
                let mut moved = self.merchant_quick_move_result();
                for _ in 0..4096 {
                    match moved { Some(m) if self.items[2].as_ref().map_or(false, |x| x.id == m.id) => moved = self.merchant_quick_move_result(), _ => break }
                }
            }
            THROW if self.carried.is_none() => if let Some(t) = self.merchant_take() { self.merchant_on_take(); self.drops.push(t); },
            SWAP if (0..9).contains(&button) || button == 40 => {
                let tgt = if button == 40 { None } else { Some(self.inv_index(button as usize)) };
                let other = match tgt { Some(i) => self.items[i].is_some(), None => self.offhand.is_some() };
                if other { return; }
                let Some(r) = self.items[2].take() else { return };
                match tgt { Some(i) => self.items[i] = Some(r), None => self.offhand = Some(r) }
                self.update_sell();
                self.merchant_on_take();
            }
            _ => {}
        }
    }
    /// MerchantMenu.quickMoveStack(2): the result into the player's slots from the end; the slot's own stack shrinks, then setByPlayer(EMPTY)
    /// or setChanged, an updateSellItem either way (a part that did not fit is replaced by a whole new result: it is lost, as in vanilla);
    /// onTake. Returns the stack as it was (None: nothing moved).
    fn merchant_quick_move_result(&mut self) -> Slot {
        let orig = self.items[2].clone()?;
        let mut st = orig.clone();
        if !self.move_to(&mut st, 3, 39, true) { return None; }
        self.items[2] = if st.n == 0 { None } else { Some(st.clone()) };
        self.update_sell();
        if st.n == orig.n { return None; }
        self.merchant_on_take();
        Some(orig)
    }
    /// MerchantMenu.setSelectionHint + tryMoveItems(i) (handleSelectTrade): the hint set (updateSellItem); for an offer that exists, the
    /// payment slots emptied into the player's slots from the end (moveItemStackTo; one that cannot move at all stops it), then with both
    /// empty moveFromInventoryToPaymentSlot for costA and costB.
    pub fn select_trade(&mut self, i: i32) {
        if let Some(t) = self.trade.as_mut() { t.st.hint = i; }
        self.update_sell();
        let n = self.trade.as_mut().and_then(|t| trades::get_offers(&mut t.m).map(|o| o.len())).unwrap_or(0);
        if i < 0 || i as usize >= n { return; }
        for k in 0..2 {
            if let Some(mut st) = self.items[k].clone() {
                if !self.move_to(&mut st, 3, 39, true) { return; }
                self.items[k] = if st.n == 0 { None } else { Some(st) };
                self.update_sell();
            }
        }
        if self.items[0].is_none() && self.items[1].is_none() {
            let Some(o) = self.trade.as_mut().and_then(|t| trades::get_offers(&mut t.m).and_then(|o| o.get(i as usize).cloned())) else { return };
            self.move_to_payment(0, &o.a);
            if let Some(b) = &o.b { self.move_to_payment(1, b); }
        }
    }
    /// MerchantMenu.moveFromInventoryToPaymentSlot: the player's slots 3..39 in order, each stack the cost takes (ItemCost.test) and that is
    /// the same item and components as the payment slot (or it is empty) tops the slot up to its max stack size (setItem: updateSellItem).
    fn move_to_payment(&mut self, slot: usize, cost: &trades::Cost) {
        for j in 3..39 {
            let Some(mut st) = self.items[j].clone() else { continue };
            if !cost.test(&Some(st.clone())) { continue; }
            let cur = self.items[slot].clone();
            if cur.as_ref().map_or(true, |c| st.same(c)) {
                let k = st.max(self.d);
                let have = cur.as_ref().map_or(0, |c| c.n);
                let l = k.saturating_sub(have).min(st.n);
                let put = st.with(have + l);
                st.n -= l;
                self.items[j] = if st.n == 0 { None } else { Some(st) };
                self.items[slot] = Some(put.clone()).filter(|x| x.n > 0);
                self.update_sell();
                if put.n >= k { break; }
            }
        }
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
                    // a crafting result goes to the empty hotbar slot and ResultSlot.onTake follows (slot.onSwapCraft, setByPlayer(EMPTY), onTake)
                    (None, Some(h)) => if self.may_pickup(i) { put_other(self, Some(h)); self.set(i, None); if i == 0 && self.grid().is_some() { self.take_craft(); } },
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
            // MerchantMenu.canTakeItemForPickAll is false for every slot: a double click gathers nothing
            PICKUP_ALL if self.kind == Kind::Merchant => {}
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
                        // canTakeItemForPickAll: InventoryMenu and CraftingMenu never take out of their result slot (a furnace's output can be taken)
                        let result = matches!(self.kind, Kind::Inventory | Kind::Crafting) && k == 0;
                        if !result && self.may_pickup(k) && self.quick_replace(k, &c) && h.same(&c) && (pass != 0 || h.n != h.max(self.d)) {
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
                let mut v: Vec<Slot> = if matches!(o.kind, Kind::Crafting | Kind::Merchant) { o.grid.clone() } else if let (Kind::Horse { .. }, Some(c)) = (o.kind, o.cells.first()) { self.horse_menu_slots(*c, o.kind.size()) } else { o.cells.iter().flat_map(|c| self.bes.get(c).cloned().unwrap_or_else(|| vec![None; o.kind.size() / o.cells.len().max(1)])).collect() };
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
                if matches!(o.kind, Kind::Crafting | Kind::Merchant) { o.grid = items[..n].to_vec(); return; }
                if let (Kind::Horse { .. }, Some(c)) = (o.kind, o.cells.first().copied()) { return self.horse_menu_put(c, items[..n].to_vec()); }
                let per = n / o.cells.len().max(1);
                let cells = o.cells.clone();
                for (k, c) in cells.iter().enumerate() { if let Some(v) = self.be(*c) { if v.len() == per { v.clone_from_slice(&items[k * per..(k + 1) * per]); } } }
            }
        }
    }
    /// broadcastChanges: a set_slot for every slot the client's copy differs in, each with the next state id; the carried stack as slot -1 of
    /// window -1 (ServerPlayer's synchronizer.sendCarriedChange).
    pub fn sync(&mut self, pi: usize) { self.sync_menu(pi, false) }
    /// The same for the inventory menu whatever menu is open (handleSetCreativeModeSlot calls `inventoryMenu.broadcastChanges()`).
    pub fn sync_inventory(&mut self, pi: usize) { self.sync_menu(pi, true) }
    fn sync_menu(&mut self, pi: usize, inventory: bool) {
        // unit E3: the player's own inventory (no menu open, or asked for) compared in place, an item copied only when it changed
        if inventory || self.players[pi].open.is_none() {
            let p = &mut self.players[pi];
            let (state, remote, rc) = (&mut p.inv_state, &mut p.inv_remote, &mut p.inv_rcarried);
            if remote.len() != p.inv.len() { *remote = vec![None; p.inv.len()]; }
            let mut pk = vec![];
            for (i, it) in p.inv.iter().enumerate() {
                if remote[i] != *it { *state += 1; remote[i] = it.clone(); pk.push(J::o(vec![("windowId", J::n(0)), ("stateId", J::n(*state)), ("slot", J::n(i as f64)), ("item", slot_json(it))])); }
            }
            if *rc != p.carried { *state += 1; *rc = p.carried.clone(); pk.push(J::o(vec![("windowId", J::n(-1)), ("stateId", J::n(*state)), ("slot", J::n(-1)), ("item", slot_json(&p.carried))])); }
            for p in pk { self.send(pi, "set_slot", p); }
            return;
        }
        let (items, carried) = if inventory { (self.players[pi].inv.clone(), self.players[pi].carried.clone()) } else { self.menu_items(pi) };
        let p = &mut self.players[pi];
        let (id, state, remote, rc) = match &mut p.open { Some(o) if !inventory => (o.id as i32, &mut o.state, &mut o.remote, &mut o.rcarried), _ => (0, &mut p.inv_state, &mut p.inv_remote, &mut p.inv_rcarried) };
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
    pub fn open_menu(&mut self, pi: usize, kind: Kind, cells: Vec<[i32; 3]>) { self.open_menu_as(pi, kind, cells, None, None) }
    /// openMenu with a title of its own (the menu provider's display name) and, for a MerchantMenu, the villager.
    pub fn open_menu_as(&mut self, pi: usize, kind: Kind, cells: Vec<[i32; 3]>, title: Option<String>, merchant: Option<i32>) {
        if self.players[pi].open.is_some() { self.close_menu(pi, true); }
        for c in &cells { self.be(*c); }
        let p = &mut self.players[pi];
        p.counter = p.counter % 100 + 1;
        let id = p.counter;
        let grid = match kind { Kind::Crafting => 10, Kind::Merchant => 3, _ => 0 };
        p.open = Some(Open { id, kind, cells: cells.clone(), grid: vec![None; grid], state: 0, remote: vec![], rcarried: None, carried: None, qc: (0, 0, vec![]),
            merchant: merchant.map(|v| MState { villager: v, ..MState::default() }) });
        // ChestMenu / BarrelBlockEntity.startOpen: the openers counter of each chest half or barrel (not for spectators)
        // ContainerOpenersCounter.incrementOpeners: GameEvent.CONTAINER_OPEN by the player when the count leaves 0 (mob/boss/vibration.rs)
        if self.players[pi].gm != 3 { for c in &cells {
            let was = self.s.rs.openers.get(c).copied().unwrap_or(0);
            crate::redstone::openers(&mut self.s, *c, true);
            if was == 0 && self.s.rs.openers.get(c).copied().unwrap_or(0) == 1 { let eid = self.players[pi].eid; self.game_event_by(super::mob::boss::vibration::Ge::ContainerOpen, super::mob::boss::vibration::center(*c), Some(eid)); }
            // ShulkerBoxBlockEntity.startOpen (mob/u15.rs)
            self.shulker_open_close(pi, *c, true);
        } }
        let title = title.unwrap_or_else(|| cells.first().map_or(kind.title(), |c| kind.title_of(&self.name_at(*c))).to_string());
        // ServerPlayer.openHorseInventory: ClientboundHorseScreenOpenPacket (the columns and the horse's entity id) instead of open_window
        if let (Kind::Horse { cols, .. }, Some(c)) = (kind, cells.first()) { self.send(pi, "open_horse_window", J::o(vec![("windowId", J::n(id)), ("nbSlots", J::n(cols)), ("entityId", J::n(c[0]))])); }
        else { self.send(pi, "open_window", J::o(vec![("windowId", J::n(id)), ("inventoryType", J::st(kind.menu())), ("windowTitle", J::st(&title))])); }
        self.full_state(pi);
        if let (Kind::Furnace(_), Some(c)) = (kind, self.players[pi].open.as_ref().and_then(|o| o.cells.first().copied())) { self.furnace_data(pi, c, id); }
    }
    /// ServerPlayer.closeContainer (with the packet) / doCloseContainer: AbstractContainerMenu.removed puts the carried stack back into the
    /// inventory (placeItemBackInInventory), CraftingMenu returns its grid; then `inventoryMenu.transferState(containerMenu)`: the inventory
    /// menu takes over the client's copy of the player's slots, so the next broadcast sends only what changed since (not every slot the
    /// container menu had moved).
    pub fn close_menu(&mut self, pi: usize, packet: bool) {
        let Some(o) = self.players[pi].open.take() else { return };
        if packet { self.send(pi, "close_window", J::o(vec![("windowId", J::n(o.id))])); }
        let d = self.d.clone();
        // the player's 36 slots after the container part: main 9-35, then hotbar 36-44 of the inventory menu
        let n = o.kind.size();
        if o.remote.len() == n + 36 {
            let p = &mut self.players[pi];
            for k in 0..27 { p.inv_remote[9 + k] = o.remote[n + k].clone(); }
            for k in 0..9 { p.inv_remote[36 + k] = o.remote[n + 27 + k].clone(); }
        }
        if let Some(ms) = o.merchant {
            // MerchantMenu.removed: the carried stack back (super.removed), trader.setTradingPlayer(null), then the two payment slots
            // (placeItemBackInInventory; a dead player drops them)
            if let Some(it) = o.carried { if let Some(left) = self.players[pi].add(it, &d) { self.throw(pi, left); } }
            if let Some(m) = self.ents.get_mut(ms.villager) { trades::set_trading_none(m); }
            for it in o.grid.into_iter().take(2).flatten() {
                if self.players[pi].dead { self.throw(pi, it); } else if let Some(left) = self.players[pi].add(it, &d) { self.throw(pi, left); }
            }
            return;
        }
        // the grid without its result slot goes back (CraftingMenu.removed -> clearContainer)
        for it in o.carried.into_iter().chain(o.grid.into_iter().skip(1).flatten()) { if let Some(left) = self.players[pi].add(it, &d) { self.throw(pi, left); } }
        self.mech_ender_closed(pi, &o.cells);   // PlayerEnderChestContainer.stopOpen (unit h-sound)
        // ChestMenu.removed -> stopOpen: the openers counter (a container already broken is not counted)
        // decrementOpeners: GameEvent.CONTAINER_CLOSE when the count reaches 0 (mob/boss/vibration.rs)
        if self.players[pi].gm != 3 { for c in &o.cells {
            let was = self.s.rs.openers.get(c).copied().unwrap_or(0);
            crate::redstone::openers(&mut self.s, *c, false);
            if was == 1 && self.s.rs.openers.get(c).copied().unwrap_or(0) == 0 { let eid = self.players[pi].eid; self.game_event_by(super::mob::boss::vibration::Ge::ContainerClose, super::mob::boss::vibration::center(*c), Some(eid)); }
            // ShulkerBoxBlockEntity.stopOpen (mob/u15.rs)
            self.shulker_open_close(pi, *c, false);
        } }
    }
    /// handleContainerClose -> ServerPlayer.doCloseContainer: closes whatever menu is current, without a window id check. With only the inventory
    /// menu open, InventoryMenu.removed returns the carried stack and the 2x2 grid to the pack (the result slot is cleared).
    pub fn close_current(&mut self, pi: usize) {
        if self.players[pi].open.is_some() { return self.close_menu(pi, false); }
        let d = self.d.clone();
        let p = &mut self.players[pi];
        p.inv[0] = None;
        let back: Vec<Item> = p.carried.take().into_iter().chain((1..5).filter_map(|i| p.inv[i].take())).collect();
        for it in back { if let Some(left) = self.players[pi].add(it, &d) { self.throw(pi, left); } }
    }
    /// The menu's `stillValid`: a block container is still there and within reach + 4.0 (Container.stillValidBlockEntity), a crafting table the
    /// same (CraftingMenu: the block is a crafting table, canInteractWithBlock(pos, 4.0)); the inventory menu is always valid.
    fn menu_valid(&self, pi: usize) -> bool {
        let Some(o) = &self.players[pi].open else { return true };
        // MerchantMenu.stillValid: the trader's trading player is this player
        if let Some(ms) = o.merchant { return self.ents.get(ms.villager).and_then(|m| m.vil.as_ref()).map_or(false, |v| v.trading == Some(self.players[pi].eid)); }
        if o.cells.is_empty() { return true; }
        if let Some(v) = self.vehicle_menu_valid(pi, &o.cells) { return v; }
        // PlayerEnderChestContainer.stillValid (mob/mech.rs)
        if let Some(v) = self.mech_ender_menu_valid(pi, &o.cells) { return v; }
        if let Kind::Horse { cols, .. } = o.kind { return self.horse_menu_valid(pi, o.cells[0], cols); }
        let p = &self.players[pi];
        if o.kind == Kind::Crafting { return o.cells.iter().all(|c| self.name_at(*c) == "crafting_table" && p.can_reach(*c, 4.0)); }
        o.cells.iter().all(|c| container_of(&self.name_at(*c)).is_some() && p.can_reach(*c, 4.0))
    }
    /// AbstractContainerMenu.stillValid each tick (ServerPlayer.tick): the menu closes (with the packet) when it is no longer valid.
    pub fn check_menu(&mut self, pi: usize) { if !self.menu_valid(pi) { self.close_menu(pi, true); } }
    /// The villager of a merchant menu out of the level for a click (its entity slot is empty meanwhile).
    fn take_trader(&mut self, st: MState) -> Option<Box<Trade>> {
        let i = self.ents.ix.get(&st.villager).copied()?;
        let m = self.ents.mobs.get_mut(i)?.take()?;
        Some(Box::new(Trade { m, st }))
    }
    /// The villager back into the level and MerchantContainer's state back into the open menu.
    fn put_trader(&mut self, pi: usize, t: Option<Box<Trade>>) {
        let Some(t) = t else { return };
        let Trade { m, st } = *t;
        if let Some(o) = self.players[pi].open.as_mut() { o.merchant = Some(st); }
        if let Some(i) = self.ents.ix.get(&m.id).copied() { if let Some(s) = self.ents.mobs.get_mut(i) { *s = Some(m); } }
    }
    /// ServerGamePacketListenerImpl.handleSelectTrade: with a merchant menu that is still valid, setSelectionHint and tryMoveItems; the
    /// slots reach the client with the tick's broadcastChanges.
    pub fn select_trade(&mut self, pi: usize, i: i32) {
        let Some(ms) = self.players[pi].open.as_ref().and_then(|o| o.merchant) else { return };
        if !self.menu_valid(pi) { return; }
        let (items, carried) = self.menu_items(pi);
        let d = self.d.clone();
        let p = &self.players[pi];
        let (offhand, selected, creative) = (p.inv[45].clone(), p.held, p.creative());
        let trade = self.take_trader(ms);
        let mut m = Menu { kind: Kind::Merchant, items, carried, offhand, selected, creative, drops: vec![], qc: (0, 0, vec![]), d: &d, trade };
        m.select_trade(i);
        let trade = m.trade.take();
        let Menu { items, carried, offhand, drops, .. } = m;
        self.put_trader(pi, trade);
        self.players[pi].inv[45] = offhand;
        self.put_menu_items(pi, items, carried);
        for it in drops { self.throw(pi, it); }
    }
    /// handleSetCreativeModeSlot: in creative a slot 1..45 of the inventory menu is set (a stack above its max size is refused) and the inventory
    /// menu broadcasts at once; a negative slot drops the stack (at most 10 drops per 200 ticks: dropSpamTickCount += 20 below 200, falling by 1 a tick).
    pub fn creative_slot(&mut self, pi: usize, slot: i32, item: Slot) {
        if !self.players[pi].creative() { return; }
        let ok = item.as_ref().map_or(true, |i| i.n <= i.max(&self.d));
        if (1..=45).contains(&slot) && ok {
            self.players[pi].inv[slot as usize] = item;
            if (1..5).contains(&slot) { let r = super::craft::craft(&self.d, &self.players[pi].inv[1..5], 2); self.players[pi].inv[0] = r; }
            self.sync_inventory(pi);
        } else if slot < 0 && ok {
            let now = self.now;
            let (v, at) = self.players[pi].drop_spam;
            let cur = (v as i64 - (now - at)).max(0);
            if cur < 200 { self.players[pi].drop_spam = ((cur + 20) as i32, now); if let Some(it) = item { self.throw(pi, it); } }
        }
    }
    /// handleContainerClick: the click with the server's rules, then the client's prediction taken as its copy (setRemoteSlotNoCopy,
    /// setRemoteCarried), then the differences sent, or every slot when the state id was stale (broadcastFullState).
    pub fn click(&mut self, pi: usize, q: &J) {
        let cur = self.players[pi].open.as_ref().map_or(0, |o| o.id as i64);
        if q.get("win").i() != cur { return; }
        // a spectator gets every slot again (sendAllDataToRemote); a menu that is no longer valid ignores the click
        if self.players[pi].gm == 3 { return self.full_state(pi); }
        if !self.menu_valid(pi) { return; }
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
        let ms = p.open.as_ref().and_then(|o| o.merchant);
        let (offhand, selected, creative) = (if kind == Kind::Inventory { None } else { p.inv[45].clone() }, p.held, p.creative());
        let trade = ms.and_then(|st| self.take_trader(st));
        let mut m = Menu { kind, items, carried, offhand, selected, creative, drops: vec![], qc, d: &d, trade };
        m.click(slot, q.get("button").i() as i32, q.get("mode").i() as i32);
        let trade = m.trade.take();
        self.put_trader(pi, trade);
        let p = &mut self.players[pi];
        // CraftingMenu.slotChangedCraftingGrid sends the result slot whenever the grid changed, whether or not the result did (the client waits for it)
        let grid = match kind { Kind::Inventory => Some(1..5), Kind::Crafting => Some(1..10), _ => None };
        let regrid = grid.map_or(false, |g| m.items[g.clone()] != before[g]);
        let Menu { items, carried, offhand, drops, qc, .. } = m;
        match &mut p.open { Some(o) => o.qc = qc, None => p.inv_qc = qc }
        if kind != Kind::Inventory { p.inv[45] = offhand; }
        // FurnaceResultSlot.onTake -> checkTakeAchievements: a player took from the result slot (save_keys.rs)
        let took = matches!(kind, Kind::Furnace(_)) && before.get(2).map_or(0, |s| s.as_ref().map_or(0, |x| x.n)) > items.get(2).map_or(0, |s| s.as_ref().map_or(0, |x| x.n));
        self.put_menu_items(pi, items, carried);
        if took { if let Some(c) = self.players[pi].open.as_ref().and_then(|o| o.cells.first().copied()) { self.furnace_taken(pi, c); } }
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
    fn chest<'a>(d: &'a Data, kind: Kind) -> Menu<'a> { Menu { kind, items: vec![None; kind.size() + 36], carried: None, offhand: None, selected: 0, creative: false, drops: vec![], qc: (0, 0, vec![]), d, trade: None } }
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
    /// The inventory menu's 46 slots (result 0, grid 1-4, armour 5-8, main 9-35, hotbar 36-44, offhand 45).
    fn inv<'a>(d: &'a Data) -> Menu<'a> { Menu { kind: Kind::Inventory, items: vec![None; 46], carried: None, offhand: None, selected: 0, creative: false, drops: vec![], qc: (0, 0, vec![]), d, trade: None } }
    fn log(n: u32) -> Slot { it("oak_log", n) }
    /// ResultSlot.onTake runs once for every way the result leaves the slot: a SWAP into an empty hotbar slot used to keep every ingredient (a dupe).
    #[test]
    fn result_swap_takes_the_ingredients() {
        let d = d();
        let mut m = inv(&d);
        m.items[1] = log(2);
        m.recompute();
        assert_eq!(m.items[0].as_ref().map(|x| (x.id.as_str(), x.n)), Some(("oak_planks", 4)));
        m.click(0, 0, SWAP);
        assert_eq!(m.items[36].as_ref().map(|x| (x.id.as_str(), x.n)), Some(("oak_planks", 4)));
        assert_eq!(m.items[1].as_ref().map(|x| x.n), Some(1), "one log used");
        assert!(m.items[0].is_some(), "the result shows what the rest makes");
        // a hotbar slot that is not empty: the result slot refuses (mayPlace false), nothing moves
        m.click(0, 0, SWAP);
        assert_eq!(m.items[1].as_ref().map(|x| x.n), Some(1));
        assert_eq!(m.items[36].as_ref().map(|x| x.n), Some(4));
    }
    /// THROW on the result slot (Q or ctrl+Q) throws the whole result for one craft: ResultContainer.removeItem ignores the count.
    #[test]
    fn result_throw_is_the_whole_result_once() {
        let d = d();
        let mut m = inv(&d);
        m.items[1] = log(3);
        m.recompute();
        m.click(0, 0, THROW);
        assert_eq!(m.drops.iter().map(|x| (x.id.as_str(), x.n)).collect::<Vec<_>>(), vec![("oak_planks", 4)]);
        assert_eq!(m.items[1].as_ref().map(|x| x.n), Some(2));
        m.click(0, 1, THROW);
        assert_eq!(m.drops.len(), 2);
        assert_eq!(m.items[1].as_ref().map(|x| x.n), Some(1));
    }
    /// Shift-clicking the result crafts while the result stays the same item; what the pack cannot take is thrown after onTake
    /// (`player.drop(stack, false)`) and the loop then ends.
    #[test]
    fn result_quick_move_throws_the_rest() {
        let d = d();
        let mut m = inv(&d);
        for i in 9..45 { m.items[i] = it("dirt", 64); }
        m.items[36] = it("oak_planks", 62);
        m.items[1] = log(3);
        m.recompute();
        m.click(0, 0, QUICK_MOVE);
        assert_eq!(m.items[36].as_ref().map(|x| x.n), Some(64));
        assert_eq!(m.drops.iter().map(|x| x.n).sum::<u32>(), 2, "{:?}", m.drops);
        assert_eq!(m.items[1].as_ref().map(|x| x.n), Some(2), "one craft was taken");
        // with room for all of it the loop crafts every log
        let mut m = inv(&d);
        m.items[1] = log(5);
        m.recompute();
        m.click(0, 0, QUICK_MOVE);
        assert!(m.items[1].is_none() && m.drops.is_empty());
        assert_eq!(m.items[9..45].iter().flatten().map(|x| x.n).sum::<u32>(), 20);
    }
    /// A double click collects from a furnace's output slot (only the result slots of the inventory and crafting menus are excluded); a bucket in
    /// the fuel slot stacks to one; armour with the curse of binding cannot be taken off in survival (but can in creative).
    #[test]
    fn furnace_output_fuel_bucket_and_binding_curse() {
        let d = d();
        let mut f = chest(&d, Kind::Furnace(0));
        f.items[2] = it("iron_ingot", 3);
        f.carried = it("iron_ingot", 1);
        f.click(5, 0, PICKUP_ALL);
        assert_eq!(f.carried.as_ref().map(|x| x.n), Some(4));
        assert!(f.items[2].is_none());
        let mut f = chest(&d, Kind::Furnace(0));
        f.carried = it("bucket", 3);
        f.click(1, 0, PICKUP);
        assert_eq!((f.items[1].as_ref().map(|x| x.n), f.carried.as_ref().map(|x| x.n)), (Some(1), Some(2)));
        let mut m = inv(&d);
        let mut helm = Item::new("iron_helmet", 1);
        helm.c.ench.push(("binding_curse".into(), 1));
        m.items[5] = Some(helm);
        m.click(5, 0, QUICK_MOVE);
        assert!(m.items[5].is_some());
        m.click(5, 0, PICKUP);
        assert!(m.carried.is_none() && m.items[5].is_some());
        m.creative = true;
        m.click(5, 0, PICKUP);
        assert!(m.carried.is_some() && m.items[5].is_none());
    }
    /// AbstractFurnaceMenu.canSmelt asks the menu's own recipe type: a blast furnace takes ores but not sand or food, a smoker food but not ores.
    #[test]
    fn furnace_quick_move_follows_the_recipe_type() {
        let d = d();
        let at = |kind: Kind, item: &str| { let mut m = chest(&d, kind); m.items[3] = it(item, 4); m.click(3, 0, QUICK_MOVE); m };
        assert!(at(Kind::Furnace(1), "coal_ore").items[0].is_some());
        assert!(at(Kind::Furnace(1), "sand").items[0].is_none());
        assert!(at(Kind::Furnace(1), "beef").items[0].is_none());
        assert!(at(Kind::Furnace(2), "beef").items[0].is_some());
        assert!(at(Kind::Furnace(2), "kelp").items[0].is_some());
        assert!(at(Kind::Furnace(2), "iron_ore").items[0].is_none());
        assert!(at(Kind::Furnace(0), "sand").items[0].is_some());
        assert!(at(Kind::Furnace(0), "oak_log").items[0].is_some());
    }

    use super::super::tests::{cmd, q, world};
    fn packets(a: &J, name: &str) -> Vec<J> { a.get("out").arr().iter().filter(|p| p.at(1).s() == name).map(|p| p.at(2).clone()).collect() }
    /// CraftingMenu.stillValid: the crafting menu closes when the table is broken or the player walks beyond 4.5 + 4 blocks; a click on a menu that
    /// is no longer valid is ignored.
    #[test]
    fn crafting_menu_closes_with_its_table() {
        let mut s = world();
        cmd(&mut s, "setblock 1 64 0 minecraft:crafting_table");
        let a = q(&mut s, r#"{"op":"use_on","p":"A","hand":0,"x":1,"y":64,"z":0,"face":1,"cx":0.5,"cy":1,"cz":0.5,"seq":1}"#);
        assert_eq!(packets(&a, "open_window")[0].get("inventoryType").s(), "crafting");
        assert_eq!(packets(&a, "open_window")[0].get("windowTitle").s(), "Crafting");
        q(&mut s, r#"{"op":"tick"}"#);
        assert!(s.players[0].open.is_some());
        cmd(&mut s, "setblock 1 64 0 minecraft:air");
        let a = q(&mut s, r#"{"op":"tick"}"#);
        assert_eq!(packets(&a, "close_window").len(), 1);
        assert!(s.players[0].open.is_none());
        // walked away: 10 blocks from the table
        cmd(&mut s, "setblock 1 64 0 minecraft:crafting_table");
        q(&mut s, r#"{"op":"use_on","p":"A","hand":0,"x":1,"y":64,"z":0,"face":1,"cx":0.5,"cy":1,"cz":0.5,"seq":2}"#);
        s.players[0].pos = [20.5, 64.0, 0.5];
        let a = q(&mut s, r#"{"op":"tick"}"#);
        assert_eq!(packets(&a, "close_window").len(), 1);
    }
    /// Window titles: a barrel is "Barrel", a dropper "Dropper", a trapped chest "Chest".
    #[test]
    fn window_titles_follow_the_block() {
        let mut s = world();
        for (b, t) in [("barrel", "Barrel"), ("dropper", "Dropper"), ("trapped_chest", "Chest"), ("dispenser", "Dispenser"), ("hopper", "Item Hopper")] {
            cmd(&mut s, &format!("setblock 1 64 0 minecraft:{}", b));
            let a = q(&mut s, r#"{"op":"use_on","p":"A","hand":0,"x":1,"y":64,"z":0,"face":1,"cx":0.5,"cy":1,"cz":0.5,"seq":1}"#);
            assert_eq!(packets(&a, "open_window")[0].get("windowTitle").s(), t, "{}", b);
            let win = s.players[0].open.as_ref().unwrap().id;
            q(&mut s, &format!(r#"{{"op":"close","p":"A","win":{}}}"#, win));
        }
    }
    /// ServerPlayer.doCloseContainer -> inventoryMenu.transferState: after a chest menu closes the next broadcast sends only what changed since,
    /// not every pack slot the chest menu had changed.
    #[test]
    fn closing_a_menu_keeps_the_clients_copy() {
        let mut s = world();
        cmd(&mut s, "setblock 1 64 0 minecraft:chest");
        cmd(&mut s, "item replace block 1 64 0 container.0 with minecraft:torch 16");
        q(&mut s, r#"{"op":"use_on","p":"A","hand":0,"x":1,"y":64,"z":0,"face":1,"cx":0.5,"cy":1,"cz":0.5,"seq":1}"#);
        let (id, st) = { let o = s.players[0].open.as_ref().unwrap(); (o.id, o.state) };
        q(&mut s, &format!(r#"{{"op":"click","p":"A","win":{},"state":{},"slot":0,"button":0,"mode":1,"changed":[],"carried":null}}"#, id, st));
        q(&mut s, &format!(r#"{{"op":"close","p":"A","win":{}}}"#, id));
        let a = q(&mut s, r#"{"op":"tick"}"#);
        assert!(packets(&a, "set_slot").is_empty(), "{:?}", packets(&a, "set_slot"));
    }
    /// handleSetCreativeModeSlot: slots 1..45 in creative only, an oversize stack refused, the inventory broadcast at once; a negative slot drops, at
    /// most 10 times within 200 ticks (dropSpamTickCount). handleContainerClose closes the inventory menu too: the carried stack and the grid come back.
    #[test]
    fn creative_slot_and_closing_the_inventory_menu() {
        let mut s = world();
        s.creative_slot(0, 36, Some(Item::new("dirt", 5)));
        assert!(s.players[0].inv[36].is_none(), "survival: refused");
        cmd(&mut s, "gamemode creative A");
        s.creative_slot(0, 36, Some(Item::new("dirt", 65)));
        assert!(s.players[0].inv[36].is_none(), "above the max stack size: refused");
        s.creative_slot(0, 36, Some(Item::new("dirt", 64)));
        assert_eq!(s.players[0].inv[36].as_ref().map(|x| x.n), Some(64));
        assert!(s.out.iter().any(|p| p.at(1).s() == "set_slot" && p.at(2).get("slot").i() == 36), "broadcast at once");
        s.out.clear();
        assert_eq!(packets(&q(&mut s, r#"{"op":"tick"}"#), "set_slot").len(), 0, "already sent");
        s.creative_slot(0, 1, Some(Item::new("oak_log", 1)));
        assert_eq!(s.players[0].inv[0].as_ref().map(|x| x.id.as_str()), Some("oak_planks"));
        for _ in 0..12 { s.creative_slot(0, -1, Some(Item::new("stone", 1))); }
        assert_eq!(s.players[0].drop_spam.0, 200);
        s.players[0].carried = Some(Item::new("stone", 3));
        s.close_current(0);
        assert!(s.players[0].carried.is_none() && s.players[0].inv[1].is_none());
        assert!(s.players[0].inv.iter().flatten().any(|x| x.id == "oak_log"));
    }
}

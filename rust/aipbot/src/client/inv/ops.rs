//! mineflayer 4.39's inventory strategies (lib/plugins/inventory.js and simple_inventory.js, MIT) on the native click, as
//! src/native/inventory/mineflayer.js replaces them: transfer, putSelectedItemRange, putAway, moveSlotItem, a window's deposit / withdraw,
//! equip, unequip, toss, tossStack. In JS every step awaits a click that resolves without waiting for the server (except clicks in a crafting
//! grid), so a whole strategy runs before the next packet is handled: here it runs to the end and returns the packets in order.
//! Errors carry mineflayer's messages. `metadata` and `nbt` are always null on 1.21.1 (every item has metadata 0 and nbt null), so they are
//! not parameters.

use super::{InvError, Inventory, Window};
use crate::proto::v767::play_s::Packet;

/// Which window object a strategy holds (JS passes the object; on 1.21.1 our code passes `bot.currentWindow || bot.inventory`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Win {
    /// `bot.currentWindow || bot.inventory` at each step
    Active,
    /// `bot.inventory`
    Inventory,
}

/// `transfer(options)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Transfer {
    pub window: Win,
    pub item_type: i32,
    /// None = 1 (mineflayer's default)
    pub count: Option<i64>,
    pub source_start: i64,
    /// None = `source_start + 1`
    pub source_end: Option<i64>,
    /// -999 = drop
    pub dest_start: i64,
    /// None = `dest_start + 1`
    pub dest_end: Option<i64>,
}

fn fail(m: impl Into<String>) -> InvError {
    InvError::Failed(m.into())
}

impl Inventory {
    fn win(&self, w: Win) -> &Window {
        match w {
            Win::Active => self.active(),
            Win::Inventory => &self.inventory,
        }
    }
    /// `bot.clickWindow` as a step of a strategy: the packet goes to `out`.
    pub fn click_into(
        &mut self,
        slot: i64,
        button: i8,
        mode: i32,
        out: &mut Vec<Packet>,
    ) -> Result<(), InvError> {
        let c = self.click(slot as i16, button, mode)?;
        out.push(Packet::WindowClick(c.packet));
        Ok(())
    }
    /// `bot.setQuickBarSlot` as a step.
    pub fn select_into(&mut self, slot: i64, out: &mut Vec<Packet>) -> Result<(), InvError> {
        if !(0..9).contains(&slot) {
            return Err(fail("AssertionError: slot out of 0..9"));
        }
        if let Some(p) = self.select(slot) {
            out.push(Packet::HeldItemSlot(p));
        }
        Ok(())
    }

    /// `putSelectedItemRange(start, end, window, slot)`.
    pub fn put_selected_item_range(
        &mut self,
        start: i64,
        end: i64,
        window: Win,
        slot: Option<i64>,
        out: &mut Vec<Packet>,
    ) -> Result<(), InvError> {
        for _ in 0..64 {
            let Some(sel) = self.win(window).selected.clone() else {
                return Ok(());
            };
            let w = self.win(window);
            let item = w.find_item_range(start, end, sel.id, true, &self.items, false);
            match item {
                Some(i) => {
                    let it = w.slots[i]
                        .as_ref()
                        .map(|x| (i64::from(x.count), self.items.stack_size(x.id)));
                    if it.is_some_and(|(c, s)| s != c) {
                        self.click_into(i as i64, 0, 0, out)?;
                        continue;
                    }
                    self.put_selected_empty(start, end, window, slot, out)?;
                }
                None => self.put_selected_empty(start, end, window, slot, out)?,
            }
        }
        Ok(())
    }
    fn put_selected_empty(
        &mut self,
        start: i64,
        end: i64,
        window: Win,
        slot: Option<i64>,
        out: &mut Vec<Packet>,
    ) -> Result<(), InvError> {
        match self.win(window).first_empty_slot_range(start, end) {
            None => {
                if let Some(s) = slot {
                    self.click_into(s, 0, 0, out)?;
                }
                if self.win(window).selected.is_some() {
                    self.click_into(-999, 0, 0, out)?;
                }
            }
            Some(e) => self.click_into(e as i64, 0, 0, out)?,
        }
        Ok(())
    }

    /// `transfer(options)`.
    pub fn transfer(&mut self, o: Transfer, out: &mut Vec<Packet>) -> Result<(), InvError> {
        let mut count = o.count.unwrap_or(1);
        let source_end = o.source_end.unwrap_or(o.source_start + 1);
        let dest_end = o.dest_end.unwrap_or(o.dest_start + 1);
        let mut first_source: Option<i64> = None;
        for _ in 0..4096 {
            if count == 0 {
                return self.put_selected_item_range(
                    o.source_start,
                    source_end,
                    o.window,
                    first_source,
                    out,
                );
            }
            let sel_ok = self
                .win(o.window)
                .selected
                .as_ref()
                .is_some_and(|s| s.id == o.item_type);
            if !sel_ok {
                let src = self.win(o.window).find_item_range(
                    o.source_start,
                    source_end,
                    o.item_type,
                    false,
                    &self.items,
                    false,
                );
                let Some(src) = src else {
                    let n = self.items.name(o.item_type);
                    let n = if &*n == "unknown" {
                        o.item_type.to_string()
                    } else {
                        n.to_string()
                    };
                    return Err(fail(format!(
                        "Can't find {n} in slots [{} - {source_end}], (item id: {})",
                        o.source_start, o.item_type
                    )));
                };
                if first_source.is_none() {
                    first_source = Some(src as i64);
                }
                self.click_into(src as i64, 0, 0, out)?;
            }
            let Some(sel) = self.win(o.window).selected.clone() else {
                return Err(fail(
                    "TypeError: Cannot read properties of null (reading 'type')",
                ));
            };
            let (dest_slot, have) = if o.dest_start == -999 {
                (-999, 0)
            } else {
                let w = self.win(o.window);
                let di =
                    w.find_item_range(o.dest_start, dest_end, sel.id, true, &self.items, false);
                match di {
                    Some(i) => (
                        i as i64,
                        w.slots[i].as_ref().map_or(0, |x| i64::from(x.count)),
                    ),
                    None => match w.first_empty_slot_range(o.dest_start, dest_end) {
                        Some(e) => (e as i64, 0),
                        None => return Err(fail("destination full")),
                    },
                }
            };
            let moved = (self.items.stack_size(sel.id) - have).min(i64::from(sel.count));
            if moved <= count {
                self.click_into(dest_slot, 0, 0, out)?;
                count -= moved;
            } else {
                self.click_into(dest_slot, 1, 0, out)?;
                count -= 1;
            }
        }
        Err(fail("transfer did not finish"))
    }

    /// `putAway(slot)`.
    pub fn put_away(&mut self, slot: i64, out: &mut Vec<Packet>) -> Result<(), InvError> {
        let w = self.active();
        let (start, end) = (w.inventory_start as i64, w.inventory_end as i64);
        let item = w.slot(slot).cloned();
        let result_slot = slot == i64::from(w.crafting_result_slot)
            || (w.key() == "minecraft:merchant" && slot == 2);
        let room = item.as_ref().is_some_and(|it| {
            w.find_item_range(start, end, it.id, true, &self.items, false)
                .is_some()
                || w.first_empty_slot_range(start, end).is_some()
        });
        if room && !result_slot {
            self.click_into(slot, 0, 1, out)
        } else {
            self.click_into(slot, 0, 0, out)?;
            self.put_selected_item_range(start, end, Win::Active, None, out)
        }
    }

    /// `moveSlotItem(source, dest)`.
    pub fn move_slot_item(
        &mut self,
        source: i64,
        dest: i64,
        out: &mut Vec<Packet>,
    ) -> Result<(), InvError> {
        self.click_into(source, 0, 0, out)?;
        self.click_into(dest, 0, 0, out)?;
        if self.active().selected.is_some() {
            self.click_into(source, 0, 0, out)?;
        }
        Ok(())
    }

    /// The open window's `withdraw(itemType, null, count)`.
    pub fn withdraw(
        &mut self,
        item_type: i32,
        count: Option<i64>,
        out: &mut Vec<Packet>,
    ) -> Result<(), InvError> {
        if self.inventory.empty_slot_count() == 0 {
            return Err(fail("Unable to withdraw, Bot inventory is full."));
        }
        let w = self.active();
        let t = Transfer {
            window: Win::Active,
            item_type,
            count,
            source_start: 0,
            source_end: Some(w.inventory_start as i64),
            dest_start: w.inventory_start as i64,
            dest_end: Some(w.inventory_end as i64),
        };
        self.transfer(t, out)
    }

    /// The open window's `deposit(itemType, null, count)`.
    pub fn deposit(
        &mut self,
        item_type: i32,
        count: Option<i64>,
        out: &mut Vec<Packet>,
    ) -> Result<(), InvError> {
        let w = self.active();
        let t = Transfer {
            window: Win::Active,
            item_type,
            count,
            source_start: w.inventory_start as i64,
            source_end: Some(w.inventory_end as i64),
            dest_start: 0,
            dest_end: Some(w.inventory_start as i64),
        };
        self.transfer(t, out)
    }

    /// `bot.tossStack(item)` of the stack in `slot` of the active window: pick it up, drop it outside, close the window (or the inventory).
    pub fn toss_stack(&mut self, slot: i64, out: &mut Vec<Packet>) -> Result<(), InvError> {
        if self.active().slot(slot).is_none() {
            return Err(fail("AssertionError: tossStack of no item"));
        }
        self.click_into(slot, 0, 0, out)?;
        self.click_into(-999, 0, 0, out)?;
        out.push(Packet::CloseWindow(self.close()));
        Ok(())
    }

    /// `bot.toss(itemType, null, count)`.
    pub fn toss(
        &mut self,
        item_type: i32,
        count: Option<i64>,
        out: &mut Vec<Packet>,
    ) -> Result<(), InvError> {
        let w = self.active();
        let t = Transfer {
            window: Win::Active,
            item_type,
            count,
            source_start: w.inventory_start as i64,
            source_end: Some(w.inventory_end as i64),
            dest_start: -999,
            dest_end: None,
        };
        self.transfer(t, out)
    }

    /// simple_inventory.js `getDestSlot`: hand = 36 + quickBarSlot (JS: 36 + null = 36), head 5, torso 6, legs 7, feet 8, off-hand 45.
    pub fn dest_slot(&self, destination: &str) -> Result<i64, InvError> {
        Ok(match destination {
            "hand" => 36 + i64::from(self.quick_bar.unwrap_or(0)),
            "head" => 5,
            "torso" => 6,
            "legs" => 7,
            "feet" => 8,
            "off-hand" => 45,
            d => return Err(fail(format!("AssertionError: invalid destination: {d}"))),
        })
    }

    /// `bot.equip(item, destination)` of the stack in `source` (the item's `slot`, a `bot.inventory` index).
    pub fn equip(
        &mut self,
        source: i64,
        destination: &str,
        out: &mut Vec<Packet>,
    ) -> Result<(), InvError> {
        if self.inventory.slot(source).is_none() {
            return Err(fail(
                "Invalid item object in equip (item is null or typeof item is not object)",
            ));
        }
        let mut dest = self.dest_slot(destination)?;
        if source == dest {
            return Ok(());
        }
        if destination != "hand" {
            return self.move_slot_item(source, dest, out);
        }
        let hot = |s: i64| (36..45).contains(&s);
        if hot(dest) && hot(source) {
            return self.select_into(source - 36, out);
        }
        dest = match self.inventory.first_empty_slot_range(36, 45) {
            Some(d) => d as i64,
            None => {
                let d = 36 + i64::from(self.next_quick_bar);
                self.next_quick_bar = (self.next_quick_bar + 1) % 9;
                d
            }
        };
        self.select_into(dest - 36, out)?;
        self.move_slot_item(source, dest, out)
    }

    /// `bot.equip(itemType, destination)`: the first stack of that type in the inventory range of `bot.inventory`.
    pub fn equip_type(
        &mut self,
        item_type: i32,
        destination: &str,
        out: &mut Vec<Packet>,
    ) -> Result<(), InvError> {
        let src = self.inventory.find_item_range(
            self.inventory.inventory_start as i64,
            self.inventory.inventory_end as i64,
            item_type,
            false,
            &self.items,
            false,
        );
        match src {
            Some(s) => self.equip(s as i64, destination, out),
            None => Err(fail(
                "Invalid item object in equip (item is null or typeof item is not object)",
            )),
        }
    }

    /// `bot.unequip(destination)`.
    pub fn unequip(&mut self, destination: &str, out: &mut Vec<Packet>) -> Result<(), InvError> {
        if destination != "hand" {
            if self.current.is_some() {
                return Err(fail("AssertionError: currentWindow is not null"));
            }
            let d = self.dest_slot(destination)?;
            return self.put_away(d, out);
        }
        for i in 0..9 {
            if self.inventory.slots.get(36 + i).is_none_or(|s| s.is_none()) {
                return self.select_into(i as i64, out);
            }
        }
        // firstEmptyInventorySlot(): the hotbar first (full here), then the inventory range; `if (!slot)` also takes 0 as none
        let slot = self
            .inventory
            .first_empty_slot_range(36, 45)
            .or_else(|| self.inventory.first_empty_slot_range(9, 45));
        let Some(slot) = slot.filter(|&s| s != 0) else {
            let Some(_) = self.held() else {
                return Err(fail("AssertionError: tossStack of no item"));
            };
            let h = 36 + i64::from(self.quick_bar.unwrap_or(0));
            return self.toss_stack(h, out);
        };
        let equip_slot = 36 + i64::from(self.quick_bar.unwrap_or(0));
        self.click_into(equip_slot, 0, 0, out)?;
        self.click_into(slot as i64, 0, 0, out)?;
        if self.inventory.selected.is_some() {
            self.click_into(-999, 0, 0, out)?;
        }
        Ok(())
    }
}

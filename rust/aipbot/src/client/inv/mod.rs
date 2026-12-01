//! `client::inv`: the bot's inventory and windows (docs/proposed/bot-rust/inv.md), as the JS bot on Fabric 1.21.1 keeps them today: mineflayer
//! 4.39's window objects (`bot.inventory`, `bot.currentWindow`, `bot.quickBarSlot`, `bot.heldItem`: what the bot's code reads and the corpus
//! records) and the native windows client under them (src/native/inventory, NATIVE_INVENTORY on for fabric 1.21.1: the server's state per
//! window, state ids, clicks predicted with aipcore::menu and sent with the slots they change). Both views are fed by the same packets in the
//! order the JS handlers run (mineflayer's plugin first, the native client after it), and a click writes its prediction into both, as
//! src/native/inventory/mineflayer.js does.
//!
//! Entry points: [`Inventory::packet`] for every play packet from the server (returns what mineflayer answers: the held-slot echo),
//! [`Inventory::click`], [`Inventory::select`], [`Inventory::close`], the body's Q / F keys, and the strategies in [`ops`]
//! (transfer, deposit, withdraw, putAway, moveSlotItem, equip, unequip, toss, tossStack).

pub mod contents;
pub mod craft;
pub mod item;
pub mod native;
pub mod ops;
pub mod window;

use crate::data::Registry;
use crate::proto::v767::play_c;
use crate::proto::v767::play_s;
use crate::proto::v767::types::Slot;
pub use item::{Item, ItemTable};
use native::{Outcome, Windows};
use std::sync::Arc;
pub use window::Window;

/// Why an action did nothing (mineflayer throws, or the JS path is one this port does not take).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InvError {
    /// the window the click goes to is not modelled by the native client (not loaded yet, a screen like an anvil, or a window mineflayer
    /// still shows after a respawn): mineflayer's own clickWindow would run, which this port does not have
    Unmodelled { window: i32 },
    /// an assertion or a thrown error of mineflayer's strategies, with its message
    Failed(String),
}

/// The result of one click: the packet to send and the prediction.
#[derive(Clone, Debug, PartialEq)]
pub struct Click {
    pub packet: play_s::WindowClick,
    pub outcome: Outcome,
    /// a click in a crafting grid or on its result: mineflayer.js waits (up to 1 s) for the server's update of slot 0 before the next step
    pub wait_result: bool,
}

/// A window the server closed or that a newer one replaced, kept so a late `bot.closeWindow(win)` on it (our code holds the object) can be
/// reproduced: mineflayer copies that window's player slots into `bot.inventory`.
const KEEP_GONE: usize = 8;

/// Both views of one bot's inventory and windows.
#[derive(Clone, Debug)]
pub struct Inventory {
    pub items: Arc<ItemTable>,
    /// `bot.inventory`
    pub inventory: Window,
    /// `bot.currentWindow`
    pub current: Option<Window>,
    /// `bot.quickBarSlot` (null until the server's held_item_slot)
    pub quick_bar: Option<u8>,
    /// mineflayer's `stateId` (the last of any window_items / set_slot): only its own clickWindow uses it
    pub mf_state_id: i32,
    /// mineflayer's buffered `windowItems` (a window_items for a window not open yet): (window id, items)
    window_items: Option<(i32, Vec<Slot>)>,
    /// mineflayer's `lastClosedWindow`
    last_closed: Option<Window>,
    gone: Vec<Window>,
    /// simple_inventory.js `nextQuickBarSlot` (equip's LRU)
    pub next_quick_bar: u8,
    /// mineflayer's events the craft path waits for: `windowOpen` emissions, `setWindowItems:<id>` emissions per window id
    pub window_opens: u64,
    pub set_window_items: std::collections::HashMap<i32, u64>,
    /// `bot.once('setWindowItems:<id>')` listeners of prepareWindow (a window opened before its contents came)
    open_listeners: Vec<i32>,
    serials: u64,
    /// the native client
    pub native: Windows,
    /// furnace / brewing / enchanting progress (craft_progress_bar): (window id, property) -> value, cleared when the window goes
    pub properties: Vec<(i32, i16, i16)>,
}

impl Inventory {
    pub fn new(reg: &Registry) -> Inventory {
        Self::with_table(Arc::new(ItemTable::new(reg)))
    }
    pub fn with_table(items: Arc<ItemTable>) -> Inventory {
        Inventory {
            items,
            inventory: Window::new(0, window::INVENTORY),
            current: None,
            quick_bar: None,
            mf_state_id: -1,
            window_items: None,
            last_closed: None,
            gone: Vec::new(),
            next_quick_bar: 0,
            window_opens: 0,
            set_window_items: std::collections::HashMap::new(),
            open_listeners: Vec::new(),
            serials: 0,
            native: Windows::new(),
            properties: Vec::new(),
        }
    }

    // ---- views -------------------------------------------------------------------------------------------------------------------------
    /// `bot.heldItem` = `bot.inventory.slots[36 + bot.quickBarSlot]` (JS: 36 + null is 36).
    pub fn held(&self) -> Option<&Item> {
        self.inventory
            .slot(36 + i64::from(self.quick_bar.unwrap_or(0)))
    }
    /// The open window as the corpus records it: (id, type key).
    pub fn window(&self) -> Option<(i32, &'static str)> {
        self.current.as_ref().map(|w| (w.id, w.key()))
    }
    /// `bot.currentWindow || bot.inventory`
    pub fn active(&self) -> &Window {
        self.current.as_ref().unwrap_or(&self.inventory)
    }
    fn active_mut(&mut self) -> &mut Window {
        self.current.as_mut().unwrap_or(&mut self.inventory)
    }
    /// The corpus' inventory rows: (slot, name, count) of every non-null slot of `bot.inventory`.
    pub fn rows(&self) -> Vec<(i64, &str, i64)> {
        self.inventory
            .slots
            .iter()
            .enumerate()
            .filter_map(|(i, s)| s.as_ref().map(|s| (i as i64, &*s.name, i64::from(s.count))))
            .collect()
    }
    fn item_of(&self, s: &Slot) -> Option<Item> {
        Item::from_wire(s, &self.items)
    }
    /// The native client's stack of a wire slot (count above 0).
    fn native_of(&self, s: &Slot) -> Option<Item> {
        self.item_of(s).filter(|x| x.count > 0)
    }

    // ---- server packets ----------------------------------------------------------------------------------------------------------------
    /// One play packet from the server, in the JS handlers' order. Returns the packet mineflayer writes in answer, if any.
    pub fn packet(&mut self, p: &play_c::Packet) -> Option<play_s::Packet> {
        use play_c::Packet as P;
        match p {
            P::Login(_) => {
                self.window_items = None;
                self.last_closed = None;
                if let Some(w) = self.current.take() {
                    self.window_gone(w);
                    self.native_window_close();
                }
                None
            }
            P::Respawn(_) => {
                self.window_items = None;
                self.last_closed = None;
                self.native.on_respawn();
                None
            }
            P::OpenWindow(o) => {
                self.open_window(o.window_id, o.inventory_type);
                None
            }
            P::CloseWindow(_) => {
                if let Some(w) = self.current.take() {
                    self.window_gone(w);
                }
                self.native_window_close(); // bot.emit('windowClose') -> mineflayer.js: the native client follows
                self.native.on_close(); // the native client's own close_window listener
                None
            }
            P::WindowItems(w) => {
                self.window_items_packet(w);
                None
            }
            P::SetSlot(s) => {
                self.set_slot(s);
                None
            }
            P::HeldItemSlot(h) => self.select(h.slot as i64).map(play_s::Packet::HeldItemSlot),
            P::CraftProgressBar(c) => {
                let id = i32::from(c.window_id);
                match self
                    .properties
                    .iter_mut()
                    .find(|x| x.0 == id && x.1 == c.property)
                {
                    Some(x) => x.2 = c.value,
                    None => self.properties.push((id, c.property, c.value)),
                }
                None
            }
            _ => None,
        }
    }

    fn window_gone(&mut self, w: Window) {
        self.properties.retain(|p| p.0 != w.id);
        self.gone.push(w);
        if self.gone.len() > KEEP_GONE {
            self.gone.remove(0);
        }
    }
    /// mineflayer.js `bot.on('windowClose', () => { if (nw.cur) nw.onClose(); })`
    fn native_window_close(&mut self) {
        if self.native.cur.is_some() {
            self.native.on_close();
        }
    }

    fn open_window(&mut self, id: i32, ty: i32) {
        // mineflayer
        self.last_closed = None;
        if let Some(w) = self.current.take() {
            self.window_gone(w);
        }
        self.serials += 1;
        let serial = self.serials;
        self.current = window::win_type(ty).map(|k| Window {
            serial,
            ..Window::new(id, k)
        });
        if let Some(cur) = &mut self.current {
            // prepareWindow: the buffered contents now, or wait for them
            if let Some((_, items)) = self.window_items.take_if(|(wid, _)| *wid == cur.id) {
                for (i, s) in items.iter().enumerate() {
                    let it = Item::from_wire(s, &self.items);
                    cur.update_slot(i as i64, it);
                }
                self.window_opens += 1;
            } else {
                self.open_listeners.push(cur.id);
            }
        }
        // native
        self.native.on_open(id, ty);
    }

    fn window_items_packet(&mut self, w: &play_c::WindowItems) {
        let id = i32::from(w.window_id);
        self.mf_state_id = w.state_id;
        // mineflayer
        let matches = if id == 0 {
            true
        } else {
            self.current.as_ref().is_some_and(|c| c.id == id)
        };
        if !matches {
            self.window_items = Some((id, w.items.clone()));
            if let Some(lc) = &self.last_closed {
                if lc.id == id && w.items.len() == lc.slots.len() {
                    let off = lc.inventory_start - self.inventory.inventory_start;
                    for i in lc.inventory_start..lc.inventory_end.min(w.items.len()) {
                        let it = Item::from_wire(&w.items[i], &self.items);
                        self.inventory.update_slot((i - off) as i64, it);
                    }
                }
            }
        } else {
            let items = self.items.clone();
            let win = if id == 0 {
                &mut self.inventory
            } else {
                match self.current.as_mut() {
                    Some(c) => c,
                    None => return,
                }
            };
            for (i, s) in w.items.iter().enumerate() {
                win.update_slot(i as i64, Item::from_wire(s, &items));
            }
            win.selected = Item::from_wire(&w.carried_item, &items);
            *self.set_window_items.entry(id).or_insert(0) += 1;
            let before = self.open_listeners.len();
            self.open_listeners.retain(|&l| l != id);
            self.window_opens += (before - self.open_listeners.len()) as u64;
        }
        // native
        let st: Vec<Option<Item>> = w.items.iter().map(|s| self.native_of(s)).collect();
        let carried = self.native_of(&w.carried_item);
        self.native.on_items(id, w.state_id, &st, carried);
    }

    fn set_slot(&mut self, s: &play_c::SetSlot) {
        let id = i32::from(s.window_id);
        self.mf_state_id = s.state_id;
        // mineflayer
        let it = self.item_of(&s.item);
        let matches = if id == 0 {
            true
        } else {
            self.current.as_ref().is_some_and(|c| c.id == id)
        };
        if !matches {
            if let Some(lc) = &self.last_closed {
                let slot = i64::from(s.slot);
                if lc.id == id
                    && slot >= lc.inventory_start as i64
                    && slot < lc.inventory_end as i64
                {
                    let inv_slot =
                        slot - (lc.inventory_start as i64 - self.inventory.inventory_start as i64);
                    self.inventory.update_slot(inv_slot, it);
                }
            }
        } else if id == 0 {
            self.inventory.update_slot(i64::from(s.slot), it);
        } else if let Some(c) = self.current.as_mut() {
            c.update_slot(i64::from(s.slot), it);
        }
        // native
        let st = self.native_of(&s.item);
        // the carried stack (window 255 = -1, slot -1): mineflayer.js gives it to the bot's window as its cursor (see Windows::on_slot)
        if self
            .native
            .on_slot(id, s.state_id, i32::from(s.slot), st.clone())
        {
            self.on_native_carried(st);
        }
    }

    /// mineflayer.js `nw.on('carried')`: the bot's window gets the corrected cursor when it is the modelled one.
    fn on_native_carried(&mut self, st: Option<Item>) {
        let win_id = self.active().id;
        if self.modelled(win_id) {
            self.active_mut().selected = st;
        }
    }

    /// mineflayer.js `modelled(win)`.
    pub fn modelled(&self, win_id: i32) -> bool {
        if win_id == 0 {
            self.native.cur.is_none()
        } else {
            self.native
                .cur
                .as_ref()
                .is_some_and(|c| c.id == win_id && c.menu.is_some() && c.loaded)
        }
    }

    // ---- actions -----------------------------------------------------------------------------------------------------------------------
    /// `bot.setQuickBarSlot(slot)`: None when it is already selected (nothing is sent); an error for a slot outside 0..9 (mineflayer asserts).
    pub fn select(&mut self, slot: i64) -> Option<play_s::HeldItemSlot> {
        if !(0..9).contains(&slot) {
            return None;
        }
        let s = slot as u8;
        if self.quick_bar == Some(s) {
            return None;
        }
        self.quick_bar = Some(s);
        Some(play_s::HeldItemSlot { slot_id: s as i16 })
    }

    /// `bot.clickWindow(slot, button, mode)` with the native client (mineflayer.js): predict, write the prediction into the bot's window and
    /// cursor, return the packet.
    pub fn click(&mut self, slot: i16, button: i8, mode: i32) -> Result<Click, InvError> {
        let win_id = self.active().id;
        if !self.modelled(win_id) {
            return Err(InvError::Unmodelled { window: win_id });
        }
        let items = self.items.clone();
        let (packet, outcome) = self
            .native
            .click(slot, button, mode, &items)
            .ok_or(InvError::Unmodelled { window: win_id })?;
        let (menu_slots, carried) = match self.native.menu() {
            Some(m) => (
                outcome
                    .changed
                    .iter()
                    .map(|&i| (i, m.slots[i].clone()))
                    .collect::<Vec<_>>(),
                m.carried.clone(),
            ),
            None => (Vec::new(), None),
        };
        let win = self.active_mut();
        for (i, s) in menu_slots {
            win.update_slot(i as i64, s);
        }
        win.selected = carried;
        let key = win.key();
        let s = i64::from(slot);
        let wait_result = (key == "minecraft:inventory" && (0..=4).contains(&s))
            || (key.contains("crafting") && (0..=9).contains(&s));
        Ok(Click {
            packet,
            outcome,
            wait_result,
        })
    }

    /// The native client's `sync()` packet (the server answers with the full window).
    pub fn sync(&mut self) -> play_s::WindowClick {
        self.native.sync_packet()
    }

    /// `bot.closeWindow(window)` of the open window (or of `bot.inventory` when none is open): copies the window's player slots into
    /// `bot.inventory`, forgets the window, the native client follows. Returns the close_window packet.
    pub fn close(&mut self) -> play_s::CloseWindow {
        match self.current.take() {
            Some(w) => self.close_window_object(w, true),
            None => {
                let inv = self.inventory.clone();
                self.close_window_object(inv, false)
            }
        }
    }

    /// `bot.closeWindow(win)` for a window the server already closed or a newer one replaced (the caller still holds it): by id, the most
    /// recent such window. None when there is none.
    pub fn close_gone(&mut self, id: i32) -> Option<play_s::CloseWindow> {
        let k = self.gone.iter().rposition(|w| w.id == id)?;
        let w = self.gone[k].clone();
        Some(self.close_window_object(w, false))
    }

    /// A window that left `current` (closed by the server or replaced), by its object serial.
    pub fn gone_window(&self, serial: u64) -> Option<&Window> {
        self.gone.iter().rev().find(|w| w.serial == serial)
    }
    pub fn gone_window_mut(&mut self, serial: u64) -> Option<&mut Window> {
        self.gone.iter_mut().rev().find(|w| w.serial == serial)
    }
    pub fn gone_by_serial(&self, serial: u64) -> Option<i32> {
        self.gone_window(serial).map(|w| w.id)
    }

    /// The native client's own `close()` (src/skills/commands/container.js when mineflayer has no window): the packet and the native state only.
    pub fn close_native(&mut self) -> Option<play_s::CloseWindow> {
        let id = self.native.cur.as_ref()?.id;
        self.native.on_close();
        Some(play_s::CloseWindow {
            window_id: id as u8,
        })
    }

    fn close_window_object(&mut self, w: Window, was_current: bool) -> play_s::CloseWindow {
        let pkt = play_s::CloseWindow {
            window_id: w.id as u8,
        };
        // copyInventory: the window's player range into bot.inventory where Item.equal(.., true) (type and count) differs
        let off = w.inventory_start as i64 - self.inventory.inventory_start as i64;
        for i in w.inventory_start..w.inventory_end {
            let item = w.slots.get(i).cloned().flatten();
            let slot = i as i64 - off;
            if !item::prismarine_equal(self.inventory.slot(slot), item.as_ref(), true) {
                self.inventory.update_slot(slot, item);
            }
        }
        if was_current {
            self.properties.retain(|p| p.0 != w.id);
        } else if w.id != 0 {
            // a window from `gone` closed late: currentWindow is set to null by mineflayer whatever it was
            if let Some(c) = self.current.take() {
                self.window_gone(c);
            }
        }
        if w.id == 0 {
            // closeWindow(bot.inventory): currentWindow = null as well
            if let Some(c) = self.current.take() {
                self.window_gone(c);
            }
        }
        self.last_closed = Some(w);
        self.native_window_close();
        pkt
    }

    /// The body's Q key (src/skills/body.js `_dropHeld`): the server sends no slot update for it, so the bot's copy of the hotbar slot is updated
    /// here (mineflayer's view only, as the JS body does). The caller sends block_dig status 3 (stack) or 4 (one).
    pub fn drop_held(&mut self, stack: bool) {
        let slot = self.inventory.hotbar_start as i64 + i64::from(self.quick_bar.unwrap_or(0));
        let Some(it) = self.inventory.slot(slot).cloned() else {
            return;
        };
        if stack || it.count <= 1 {
            self.inventory.update_slot(slot, None);
        } else {
            self.inventory
                .update_slot(slot, Some(it.with_count(it.count - 1)));
        }
    }
    /// The body's F key (`_swapHands`): main hand and off hand swapped in `bot.inventory`. The caller sends block_dig status 6.
    pub fn swap_hands(&mut self) {
        let main = self.inventory.hotbar_start as i64 + i64::from(self.quick_bar.unwrap_or(0));
        let a = self.inventory.slot(main).cloned();
        let b = self.inventory.slot(45).cloned();
        self.inventory.update_slot(main, b);
        self.inventory.update_slot(45, a);
    }
}

/// The Session's inventory hook (docs/proposed/bot-rust/client.md section 2): every packet [`crate::client::hooks::route`] gives the
/// inventory, in arrival order; the held_item_slot echo mineflayer writes goes into `out` at that place.
impl crate::client::InvHook for Inventory {
    fn packet(
        &mut self,
        p: &play_c::Packet,
        _v: &crate::client::hooks::View<'_>,
        out: &mut Vec<play_s::Packet>,
    ) {
        if let Some(r) = Inventory::packet(self, p) {
            out.push(r);
        }
    }
}

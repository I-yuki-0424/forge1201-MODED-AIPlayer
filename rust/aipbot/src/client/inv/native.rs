//! The native windows client (src/native/inventory/windows.js + the Menu of menu.js): the player's inventory and the open container as the
//! SERVER last said, the carried stack, a state id per window, and clicks predicted with the game's rules (aipcore::menu, the tested port of
//! menu.js) and sent with the slots they change. The marshalling into aipcore (one template per stack, in slot order, then carried, then off
//! hand) is src/core/menu.js's, so the stack a slot ends with is the same stack object (same wire) JS ends with.

use super::item::{
    empty, facts_of, same_item_same_components, same_stack, wire_of, Item, ItemTable,
};
use crate::proto::v767::play_s::{WindowClick, WindowClickChangedSlots};
use aipcore::menu::{Lay, Menu as Core, St, Tmpl};
use std::collections::HashMap;

/// windows.js `MENUS` (BuiltInRegistries.MENU order, with crafter_3x3: data version 3698+).
pub const MENUS: [&str; 25] = [
    "generic_9x1",
    "generic_9x2",
    "generic_9x3",
    "generic_9x4",
    "generic_9x5",
    "generic_9x6",
    "generic_3x3",
    "crafter_3x3",
    "anvil",
    "beacon",
    "blast_furnace",
    "brewing_stand",
    "crafting",
    "enchantment",
    "furnace",
    "grindstone",
    "hopper",
    "lectern",
    "loom",
    "merchant",
    "shulker_box",
    "smithing",
    "smoker",
    "cartography_table",
    "stonecutter",
];

/// menu.js `layout(type)` without a size: (layout type name, aipcore layout, container slots `n`, first player slot, slot count). None = a
/// screen this layer does not model (anvil, beacon, merchant ...; JS's `new Menu` throws and the window keeps `menu: null`).
pub fn layout(t: &str) -> Option<(&'static str, Lay, usize, usize, usize)> {
    let t = t.strip_prefix("minecraft:").unwrap_or(t);
    Some(match t {
        "inventory" | "player" => ("player", Lay::Player, 5, 9, 46),
        "crafting" | "crafting_table" => ("crafting", Lay::Crafting, 10, 10, 46),
        "furnace" => ("furnace", Lay::Furnace, 3, 3, 39),
        "smoker" => ("smoker", Lay::Furnace, 3, 3, 39),
        "blast_furnace" => ("blast_furnace", Lay::Furnace, 3, 3, 39),
        "shulker_box" => ("shulker_box", Lay::Shulker, 27, 27, 63),
        "hopper" => ("hopper", Lay::Plain, 5, 5, 41),
        "generic_3x3" | "dispenser" | "dropper" | "crafter_3x3" => {
            ("generic_3x3", Lay::Plain, 9, 9, 45)
        }
        _ => {
            let k = t.strip_prefix("generic_9x")?;
            let r = match k {
                "1" => 1,
                "2" => 2,
                "3" => 3,
                "4" => 4,
                "5" => 5,
                "6" => 6,
                _ => return None,
            };
            (
                [
                    "generic_9x1",
                    "generic_9x2",
                    "generic_9x3",
                    "generic_9x4",
                    "generic_9x5",
                    "generic_9x6",
                ][r - 1],
                Lay::Plain,
                9 * r,
                9 * r,
                9 * r + 36,
            )
        }
    })
}

/// A menu (menu.js `Menu`): the slots of a layout, the carried stack, the off hand outside the player menu, the drag in progress.
#[derive(Clone, Debug, PartialEq)]
pub struct Menu {
    pub ty: &'static str,
    pub lay: Lay,
    pub n: usize,
    pub inv_start: usize,
    pub slots: Vec<Option<Item>>,
    pub carried: Option<Item>,
    pub offhand: Option<Item>,
    pub qc_status: i64,
    pub qc_type: i64,
    pub qc_slots: Vec<i64>,
}

/// What one click did (windows.js `click`'s return): the changed slots, the carried stack after it, what left through -999 / THROW.
#[derive(Clone, Debug, PartialEq)]
pub struct Outcome {
    pub changed: Vec<usize>,
    pub carried: Option<Item>,
    pub drops: Vec<Item>,
}

impl Menu {
    pub fn new(t: &str) -> Option<Menu> {
        let (ty, lay, n, inv_start, size) = layout(t)?;
        Some(Menu {
            ty,
            lay,
            n,
            inv_start,
            slots: vec![None; size],
            carried: None,
            offhand: None,
            qc_status: 0,
            qc_type: 0,
            qc_slots: Vec::new(),
        })
    }
    pub fn size(&self) -> usize {
        self.slots.len()
    }

    /// `Menu.click` (doClick, through the Rust core as src/core/menu.js marshals it). Returns the drops.
    pub fn click(&mut self, slot: i64, button: i64, mode: i64, t: &ItemTable) -> Vec<Item> {
        // templates: one per non-null stack, slots first, then carried, then off hand (src/core/menu.js `tpl`)
        let mut objs: Vec<Item> = Vec::new();
        let mut tm: Vec<Tmpl> = Vec::new();
        let mut names: HashMap<std::sync::Arc<str>, i32> = HashMap::new();
        let mut ids: HashMap<(std::sync::Arc<str>, std::sync::Arc<str>), i32> = HashMap::new();
        let mut tpl = |s: &Option<Item>, objs: &mut Vec<Item>, tm: &mut Vec<Tmpl>| -> Option<St> {
            let s = s.as_ref()?;
            let nl = names.len() as i32;
            let nid = *names.entry(s.name.clone()).or_insert(nl);
            let id = if s.comp.is_empty() {
                nid
            } else {
                let k = ids.len() as i32;
                *ids.entry((s.name.clone(), s.comp.clone()))
                    .or_insert(1_000_000 + k)
            };
            tm.push(Tmpl {
                id,
                name: nid,
                max: t.max_stack(&s.name),
                facts: facts_of(&s.name),
            });
            objs.push(s.clone());
            Some(St {
                t: (objs.len() - 1) as u32,
                n: i64::from(s.count),
            })
        };
        let st_slots: Vec<Option<St>> = self
            .slots
            .iter()
            .map(|s| tpl(s, &mut objs, &mut tm))
            .collect();
        let st_carried = tpl(&self.carried, &mut objs, &mut tm);
        let st_off = tpl(&self.offhand, &mut objs, &mut tm);
        let Ok(mut m) = Core::new(self.lay, self.n, tm) else {
            return Vec::new();
        };
        if m.size() != self.slots.len() {
            return Vec::new();
        }
        m.slots = st_slots.clone();
        m.carried = st_carried;
        m.offhand = st_off;
        m.qc_status = self.qc_status;
        m.qc_type = self.qc_type;
        m.qc_slots = std::mem::take(&mut self.qc_slots);
        m.click(slot, button, mode);
        let mk = |s: Option<St>| -> Option<Item> {
            let s = s?;
            let o = objs.get(s.t as usize)?;
            let c = i32::try_from(s.n).unwrap_or(i32::MAX);
            if c <= 0 {
                None
            } else {
                Some(o.with_count(c))
            }
        };
        for (i, (a, b)) in m.slots.iter().zip(&st_slots).enumerate() {
            if a != b {
                self.slots[i] = mk(*a);
            }
        }
        if m.carried != st_carried {
            self.carried = mk(m.carried);
        }
        if m.offhand != st_off {
            self.offhand = mk(m.offhand);
        }
        self.qc_status = m.qc_status;
        self.qc_type = m.qc_type;
        self.qc_slots = m.qc_slots;
        m.drops.iter().filter_map(|d| mk(Some(*d))).collect()
    }
}

/// menu.js `diff`: the slots whose stacks differ (item, components, count).
pub fn diff(a: &[Option<Item>], b: &[Option<Item>]) -> Vec<usize> {
    (0..a.len().max(b.len()))
        .filter(|&i| {
            !same_stack(
                a.get(i).and_then(|x| x.as_ref()),
                b.get(i).and_then(|x| x.as_ref()),
            )
        })
        .collect()
}

/// The open screen as windows.js holds it.
#[derive(Clone, Debug, PartialEq)]
pub struct Cur {
    pub id: i32,
    /// windows.js `menuName`
    pub ty: String,
    pub menu: Option<Menu>,
    pub loaded: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub clicks: u64,
    pub corrections: u64,
    pub syncs: u64,
    pub full_states: u64,
}

/// windows.js `Windows`.
#[derive(Clone, Debug)]
pub struct Windows {
    pub inv: Menu,
    pub cur: Option<Cur>,
    pub ids: HashMap<i32, i32>,
    /// the last click's prediction: (window id, changed slots)
    pub pending: Option<(i32, Vec<usize>)>,
    pub stats: Stats,
    /// windows.js before TASK-20261201-087: window ids 255 / 254 not read as -1 / -2 (see `on_slot`)
    pub legacy_unsigned: bool,
}

impl Default for Windows {
    fn default() -> Self {
        Self::new()
    }
}

impl Windows {
    pub fn new() -> Windows {
        let mut ids = HashMap::new();
        ids.insert(0, 0);
        Windows {
            inv: Menu {
                ty: "player",
                lay: Lay::Player,
                n: 5,
                inv_start: 9,
                slots: vec![None; 46],
                carried: None,
                offhand: None,
                qc_status: 0,
                qc_type: 0,
                qc_slots: Vec::new(),
            },
            cur: None,
            ids,
            pending: None,
            stats: Stats::default(),
            legacy_unsigned: false,
        }
    }
    pub fn menu(&self) -> Option<&Menu> {
        match &self.cur {
            Some(c) => c.menu.as_ref(),
            None => Some(&self.inv),
        }
    }
    fn menu_mut(&mut self) -> Option<&mut Menu> {
        match &mut self.cur {
            Some(c) => c.menu.as_mut(),
            None => Some(&mut self.inv),
        }
    }
    pub fn window_id(&self) -> i32 {
        self.cur.as_ref().map_or(0, |c| c.id)
    }
    pub fn state_id(&self) -> i32 {
        self.ids.get(&self.window_id()).copied().unwrap_or(0)
    }

    // ---- server packets ----------------------------------------------------------------------------------------------------------------
    pub fn on_open(&mut self, id: i32, inventory_type: i32) {
        self.ids.insert(id, 0);
        let name = usize::try_from(inventory_type)
            .ok()
            .and_then(|i| MENUS.get(i))
            .map_or_else(|| format!("#{inventory_type}"), |s| s.to_string());
        let mut menu = Menu::new(&name);
        if let Some(m) = &mut menu {
            copy_inv_into(&self.inv, m);
        }
        self.cur = Some(Cur {
            id,
            ty: name,
            menu,
            loaded: false,
        });
    }
    pub fn on_close(&mut self) {
        self.cur = None;
        self.pending = None;
    }
    pub fn on_respawn(&mut self) {
        self.cur = None;
        self.pending = None;
    }
    pub fn on_items(
        &mut self,
        id: i32,
        state_id: i32,
        items: &[Option<Item>],
        carried: Option<Item>,
    ) {
        let to_cur = id != 0;
        {
            let m = if id == 0 {
                &mut self.inv
            } else {
                match &mut self.cur {
                    Some(c) if c.id == id => match c.menu.as_mut() {
                        Some(m) => m,
                        None => return,
                    },
                    _ => return,
                }
            };
            let k = items.len().min(m.slots.len());
            m.slots[..k].clone_from_slice(&items[..k]);
            m.carried = carried;
        }
        self.ids.insert(id, state_id);
        if to_cur {
            if let Some(c) = &mut self.cur {
                if let Some(m) = &c.menu {
                    copy_inv_from(m, &mut self.inv);
                }
                c.loaded = true;
            }
        } else if let Some(Cur { menu: Some(m), .. }) = &mut self.cur {
            copy_inv_into(&self.inv, m);
        }
        self.pending = None;
        self.stats.full_states += 1;
    }
    /// set_slot. `id` is the protocol's ContainerID, an unsigned byte from 1.20.5: the game's -1 (the carried stack) arrives as 255 and -2 (the
    /// player's inventory) as 254, and are read as -1 / -2 (windows.js since TASK-20261201-087). With `legacy_unsigned` they stay 255 / 254 and land
    /// nowhere, as windows.js did before the fix (for replaying recordings made then).
    pub fn on_slot(&mut self, id: i32, state_id: i32, slot: i32, st: Option<Item>) -> bool {
        let id = match id {
            255 if !self.legacy_unsigned => -1,
            254 if !self.legacy_unsigned => -2,
            x => x,
        };
        if id >= 0 {
            self.ids.insert(id, state_id);
        } else if id == -1 {
            let w = self.window_id();
            self.ids.insert(w, state_id);
        }
        if id == -1 && slot == -1 {
            return self.on_carried(st);
        }
        if id == -2 {
            self.on_player_slot(from_inventory_index(slot), st);
            return false;
        }
        let pending = self.pending.as_ref().map(|p| p.0);
        let is_inv = id == 0;
        let corr;
        {
            let m = if is_inv {
                &mut self.inv
            } else {
                match &mut self.cur {
                    Some(c) if c.id == id => match c.menu.as_mut() {
                        Some(m) => m,
                        None => return false,
                    },
                    _ => return false,
                }
            };
            let Ok(i) = usize::try_from(slot) else {
                return false;
            };
            if i >= m.slots.len() {
                return false;
            }
            corr = pending == Some(id) && !same_stack(m.slots[i].as_ref(), st.as_ref());
            m.slots[i] = st;
        }
        if corr {
            self.stats.corrections += 1;
        }
        if is_inv {
            if let Some(Cur { menu: Some(m), .. }) = &mut self.cur {
                copy_inv_into(&self.inv, m);
            }
        } else if let Some(Cur { menu: Some(m), .. }) = &self.cur {
            copy_inv_from(m, &mut self.inv);
        }
        false
    }
    /// The carried stack from the server. Returns true when it was applied (windows.js emits `carried`: the bot's window gets it as its cursor).
    pub fn on_carried(&mut self, st: Option<Item>) -> bool {
        let pend = self.pending.is_some();
        // windows.js `menu()` is `cur.menu` when a screen is open, which may be null (an unmodelled screen): JS then throws inside the handler
        let Some(m) = self.menu_mut() else {
            return false;
        };
        let corr = pend && !same_stack(m.carried.as_ref(), st.as_ref());
        m.carried = st;
        if corr {
            self.stats.corrections += 1;
        }
        true
    }
    pub fn on_player_slot(&mut self, i: i32, st: Option<Item>) {
        let Ok(i) = usize::try_from(i) else { return };
        if i >= self.inv.slots.len() {
            return;
        }
        self.inv.slots[i] = st;
        if let Some(Cur { menu: Some(m), .. }) = &mut self.cur {
            copy_inv_into(&self.inv, m);
        }
    }

    // ---- clicks ------------------------------------------------------------------------------------------------------------------------
    /// windows.js `click`: predict, build the packet with the changed slots and the carried stack, keep the prediction pending.
    /// None when the open screen is not a modelled menu (JS throws).
    pub fn click(
        &mut self,
        slot: i16,
        button: i8,
        mode: i32,
        t: &ItemTable,
    ) -> Option<(WindowClick, Outcome)> {
        let window_id = self.window_id();
        let state_id = self.state_id();
        let m = self.menu_mut()?;
        let before = m.slots.clone();
        let drops = m.click(i64::from(slot), i64::from(button), i64::from(mode), t);
        let changed = diff(&before, &m.slots);
        let pkt = WindowClick {
            window_id: window_id as u8,
            state_id,
            slot,
            mouse_button: button,
            mode,
            changed_slots: changed
                .iter()
                .map(|&i| WindowClickChangedSlots {
                    location: i as i16,
                    item: wire_of(m.slots[i].as_ref()),
                })
                .collect(),
            cursor_item: wire_of(m.carried.as_ref()),
        };
        let carried = m.carried.clone();
        if let Some(Cur { menu: Some(cm), .. }) = &self.cur {
            copy_inv_from(cm, &mut self.inv);
        } else if self.cur.is_none() {
            // the player menu itself: nothing to copy (no open menu)
        }
        self.pending = Some((window_id, changed.clone()));
        self.stats.clicks += 1;
        Some((
            pkt,
            Outcome {
                changed,
                carried,
                drops,
            },
        ))
    }
    /// windows.js `sync`: a no-op drag end with state id -1 (the server answers with the window's full contents).
    pub fn sync_packet(&mut self) -> WindowClick {
        self.stats.syncs += 1;
        WindowClick {
            window_id: self.window_id() as u8,
            state_id: -1,
            slot: -999,
            mouse_button: 2,
            mode: 5,
            changed_slots: Vec::new(),
            cursor_item: wire_of(self.menu().and_then(|m| m.carried.as_ref())),
        }
    }
}

/// windows.js `copyInvFrom`: the open menu's 36 player slots into the player menu (9..45).
pub fn copy_inv_from(m: &Menu, inv: &mut Menu) {
    for k in 0..36 {
        inv.slots[9 + k] = m
            .slots
            .get(m.inv_start + k)
            .cloned()
            .flatten()
            .filter(|s| !empty(Some(s)));
    }
}
/// windows.js `copyInvInto`.
pub fn copy_inv_into(inv: &Menu, m: &mut Menu) {
    for k in 0..36 {
        if let Some(d) = m.slots.get_mut(m.inv_start + k) {
            *d = inv.slots[9 + k].clone().filter(|s| !empty(Some(s)));
        }
    }
}

/// set_slot window -2 / set_player_inventory index -> player menu slot.
pub fn from_inventory_index(i: i32) -> i32 {
    match i {
        0..=8 => i + 36,
        9..=35 => i,
        36..=39 => 44 - i,
        40 => 45,
        _ => -1,
    }
}

/// items.js `sameItemSameComponents` re-exported for the ops.
pub fn same(a: Option<&Item>, b: Option<&Item>) -> bool {
    same_item_same_components(a, b)
}

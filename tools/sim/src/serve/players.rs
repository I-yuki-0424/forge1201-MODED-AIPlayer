//! Players: position and look as the client reports them (ServerGamePacketListenerImpl.handleMovePlayer takes the client's word here: no
//! movement checks), health and food, the inventory menu's 46 slots (0 craft result, 1-4 grid, 5-8 armour head..feet, 9-35 main, 36-44 hotbar,
//! 45 offhand), the carried stack, the selected hotbar slot, the open menu with its state id and the client's copy of it (the remote slots of
//! AbstractContainerMenu), the respawn point and the game mode.
use super::containers::{Kind, Menu};
use super::items::{Item, Slot};
use crate::data::Data;

/// A menu the player has open (ServerPlayer.containerMenu when it is not the inventory menu).
pub struct Open { pub id: u8, pub kind: Kind, pub cells: Vec<[i32; 3]>, pub grid: Vec<Slot>, pub state: i32, pub remote: Vec<Slot>, pub rcarried: Slot, pub carried: Slot, pub qc: (u8, u8, Vec<usize>) }

pub struct Player {
    pub name: String, pub eid: i32,
    pub pos: [f64; 3], pub yaw: f64, pub pitch: f64, pub ground: bool, pub sneak: bool,
    /// Entity.fallDistance, from the client's moves (Entity.checkFallDamage).
    pub fall: f64,
    pub hp: f64, pub food: i32, pub sat: f64, pub dead: bool, pub sent_health: (f64, i32, f64),
    /// FoodData.exhaustionLevel and tickTimer; sprinting (ServerboundPlayerCommandPacket); the item being used: slot and ticks left.
    pub exh: f64, pub food_timer: i32, pub sprint: bool, pub using: Option<(usize, i64)>,
    /// Tracking (tracking.rs): the players' entity ids this client has spawned; what was last sent of this player (position as the clients
    /// have it, yaw, pitch, head yaw as angle bytes) and its ServerEntity tick count.
    pub tracking: std::collections::HashSet<i32>, pub sent: Option<([f64; 3], f64, f64, f64)>, pub track_ticks: i64,
    pub inv: Vec<Slot>, pub carried: Slot, pub held: usize,
    /// The inventory menu's state id and the client's copy of its slots.
    pub inv_state: i32, pub inv_remote: Vec<Slot>, pub inv_rcarried: Slot, pub inv_qc: (u8, u8, Vec<usize>),
    pub open: Option<Open>, pub counter: u8,
    /// ServerPlayer.respawnPosition: cell, angle, forced (set by the spawnpoint command: no bed needed).
    pub spawn: Option<([i32; 3], f64, bool)>,
    pub gm: u8,
    /// awaitingPositionFromClient: moves are ignored until the client confirms this teleport.
    pub tp_wait: Option<i32>, pub next_tp: i32,
    /// ServerPlayerGameMode: the block being dug and the tick it started; a delayed destroy (stopped before 70 %) and its start.
    pub dig: Option<([i32; 3], i64)>, pub delayed: Option<([i32; 3], i64)>,
    /// ServerGamePacketListenerImpl.ackBlockChangesUpTo: the highest block-change sequence handled since the last connection tick (-1: none).
    pub ack: i64,
}

pub const EYE: f64 = 1.62; pub const EYE_SNEAK: f64 = 1.27;

impl Player {
    pub fn new(name: &str, eid: i32) -> Player {
        Player { name: name.into(), eid, pos: [0.5, 100.0, 0.5], yaw: 0.0, pitch: 0.0, ground: false, sneak: false, fall: 0.0, hp: 20.0, food: 20, sat: 5.0, dead: false, sent_health: (-1.0, -1, -1.0), exh: 0.0, food_timer: 0, sprint: false, using: None, tracking: Default::default(), sent: None, track_ticks: 0,
            inv: vec![None; 46], carried: None, held: 0, inv_state: 0, inv_remote: vec![None; 46], inv_rcarried: None, inv_qc: (0, 0, vec![]), open: None, counter: 0, spawn: None, gm: 0,
            tp_wait: None, next_tp: 1, dig: None, delayed: None, ack: -1 }
    }
    pub fn eye(&self) -> [f64; 3] { [self.pos[0], self.pos[1] + if self.sneak { EYE_SNEAK } else { EYE }, self.pos[2]] }
    pub fn held_item(&self) -> &Slot { &self.inv[36 + self.held.min(8)] }
    pub fn creative(&self) -> bool { self.gm == 1 }
    /// Player.canInteractWithBlock(pos, extra): the eye within the interaction range (4.5) + extra of the block's box.
    pub fn can_reach(&self, c: [i32; 3], extra: f64) -> bool {
        let e = self.eye();
        let d: f64 = (0..3).map(|k| { let lo = c[k] as f64; let v = if e[k] < lo { lo - e[k] } else if e[k] > lo + 1.0 { e[k] - lo - 1.0 } else { 0.0 }; v * v }).sum();
        d < (4.5 + extra) * (4.5 + extra)
    }
    /// The player's box (0.6 x 1.8, 1.5 when sneaking) overlaps the box `b` of cell `c` (AABB.intersects: strict).
    pub fn overlaps(&self, c: [i32; 3], b: &[f64; 6]) -> bool {
        let h = if self.sneak { 1.5 } else { 1.8 };
        let me = [self.pos[0] - 0.3, self.pos[1], self.pos[2] - 0.3, self.pos[0] + 0.3, self.pos[1] + h, self.pos[2] + 0.3];
        let o = [c[0] as f64 + b[0], c[1] as f64 + b[1], c[2] as f64 + b[2], c[0] as f64 + b[3], c[1] as f64 + b[4], c[2] as f64 + b[5]];
        (0..3).all(|k| me[k] < o[k + 3] && me[k + 3] > o[k])
    }
    /// The inventory menu as a click sees it.
    pub fn inv_menu<'a>(&mut self, d: &'a Data) -> Menu<'a> {
        Menu { kind: Kind::Inventory, items: std::mem::take(&mut self.inv), carried: self.carried.take(), offhand: None, selected: self.held, creative: self.creative(), drops: vec![], qc: std::mem::take(&mut self.inv_qc), d }
    }
    pub fn put_inv_menu(&mut self, m: Menu) -> Vec<Item> { self.inv = m.items; self.carried = m.carried; self.inv_qc = m.qc; m.drops }
    /// Inventory.add (give, pickups): returns what did not fit.
    pub fn add(&mut self, it: Item, d: &Data) -> Slot {
        let mut m = self.inv_menu(d);
        let left = m.inv_add(it);
        self.put_inv_menu(m);
        left
    }
    /// Inventory.clearOrCountMatchingItems over the 46 slots and the carried stacks: count (max 0) or remove up to `max` (-1: all).
    pub fn clear(&mut self, pred: &dyn Fn(&Item) -> bool, max: i64) -> u32 {
        let mut n = 0u32;
        let mut take = |s: &mut Slot| {
            if let Some(it) = s { if pred(it) {
                let k = if max < 0 { it.n } else if max == 0 { n += it.n; return } else { (it.n as i64).min(max - n as i64).max(0) as u32 };
                it.n -= k; n += k; if it.n == 0 { *s = None; }
            } }
        };
        for s in self.inv.iter_mut().skip(1) { take(s); }                       // slot 0: the 2x2 grid's result, no item
        take(&mut self.carried);
        if let Some(o) = self.open.as_mut() { take(&mut o.carried); }
        n
    }
    /// The player's slot of a command's slot name (SlotArgument): container.N (Inventory index), hotbar.N, inventory.N, armor.*, weapon.*.
    pub fn slot_of(&self, name: &str) -> Option<usize> {
        let (k, i) = name.split_once('.').unwrap_or((name, ""));
        let n: Option<usize> = i.parse().ok();
        match k {
            "container" => n.and_then(|n| if n < 9 { Some(36 + n) } else if n < 36 { Some(n) } else { None }),
            "hotbar" => n.filter(|&n| n < 9).map(|n| 36 + n),
            "inventory" => n.filter(|&n| n < 27).map(|n| 9 + n),
            "armor" => match i { "head" => Some(5), "chest" => Some(6), "legs" => Some(7), "feet" => Some(8), _ => None },
            "weapon" => match i { "" | "mainhand" => Some(36 + self.held), "offhand" => Some(45), _ => None },
            _ => None,
        }
    }
    /// The Inventory index of a slot of the 46 (the `Slot` of `data get entity ... Inventory`: 100-103 armour feet..head, -106 offhand).
    pub fn nbt_slot(i: usize) -> i32 { match i { 36..=44 => i as i32 - 36, 9..=35 => i as i32, 5..=8 => 108 - i as i32, 45 => -106, _ => -1 } }
}

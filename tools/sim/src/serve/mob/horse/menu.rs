//! HorseInventoryMenu (unit U14): ServerPlayer.openHorseInventory (ClientboundHorseScreenOpenPacket with the columns and the entity id),
//! the menu's slots (0 the saddle of the horse's SimpleContainer, 1 the BODY ArmorSlot, then 3 x columns chest slots, then the player's
//! 36), stillValid (the container unchanged, the horse alive, player.canInteractWithEntity(horse, 4.0)), and the writes back to the
//! horse (AbstractHorse.containerChanged: syncSaddleToClients; setBodyArmorItem: the armour attribute). The rules of a click are
//! containers.rs's (Kind::Horse: mayPlace, the ArmorSlot's stack size 1, quickMoveStack).
//! The menu addresses the horse by a cell no block can have (`hcell`); a copy of its slots is kept there for the moment the menu opens
//! while the horse is out of the level for its own interaction.
use super::super::super::containers::Kind;
use super::super::super::items::Slot;
use super::super::{Mob, Server};
use super::{columns, hb, saddleable, set_body_armor, sync_saddle};

/// The menu's address for horse `id`.
pub fn hcell(id: i32) -> [i32; 3] { [id, -(1 << 28), 0x4853] }
/// The menu's container part: saddle, body, chest slots.
pub fn slots_of(m: &Mob) -> Vec<Slot> {
    let h = hb(m);
    let mut v = vec![h.inv.first().cloned().flatten(), h.body.clone()];
    v.extend(h.inv.iter().skip(1).cloned());
    v
}
/// The menu's container part written back into the horse.
pub fn apply(m: &mut Mob, items: &[Slot]) {
    let Some(h) = m.hb.as_mut() else { return };
    let n = h.inv.len();
    if n > 0 { h.inv[0] = items.first().cloned().flatten(); }
    for k in 1..n { h.inv[k] = items.get(k + 1).cloned().flatten(); }
    let body = items.get(1).cloned().flatten();
    let changed = h.body != body;
    h.body = body;
    sync_saddle(m);
    if changed { set_body_armor(m); m.dirty.own = true; }
}

impl Server {
    /// ServerPlayer.openHorseInventory: the open menu closed, the next window id, the horse screen packet, the slots.
    pub fn open_horse_inventory(&mut self, pi: usize, m: &mut Mob) {
        let kind = Kind::Horse { cols: columns(m) as u8, saddle: saddleable(m), mob: m.kind };
        self.bes.insert(hcell(m.id), slots_of(m));
        self.open_menu_as(pi, kind, vec![hcell(m.id)], Some(String::new()), None);
    }
    /// The container part of an open horse menu (the horse in the level, else the copy made when it opened).
    pub fn horse_menu_slots(&self, c: [i32; 3], n: usize) -> Vec<Slot> {
        let mut v = match self.ents.get(c[0]).filter(|m| m.hb.is_some()) { Some(m) => slots_of(m), None => self.bes.get(&c).cloned().unwrap_or_default() };
        v.resize(n, None);
        v
    }
    /// A click's result written back into the horse.
    pub fn horse_menu_put(&mut self, c: [i32; 3], items: Vec<Slot>) {
        if let Some(m) = self.ents.get_mut(c[0]) { apply(m, &items); }
        self.bes.insert(c, items);
    }
    /// HorseInventoryMenu.stillValid: the horse there and alive with the same container (hasInventoryChanged: a chest added or removed
    /// makes a new one), the player's eyes within the entity interaction range (3, creative 5) + 4 of its box.
    pub fn horse_menu_valid(&self, pi: usize, c: [i32; 3], cols: u8) -> bool {
        let Some(m) = self.ents.get(c[0]) else { return false };
        if m.hb.is_none() || !m.alive() || columns(m) as u8 != cols { return false; }
        let p = &self.players[pi];
        let (e, b) = (p.eye(), m.bb());
        let r = if p.creative() { 5.0 } else { 3.0 } + 4.0;
        let d: f64 = (0..3).map(|k| (b[k] - e[k]).max(e[k] - b[k + 3]).max(0.0).powi(2)).sum();
        d < r * r
    }
}

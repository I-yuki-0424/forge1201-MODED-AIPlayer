//! Bells (unit U9) as vanilla 1.21.1 runs them on the server:
//!   BellBlock.attemptToRing from a redstone rising edge (components.rs queues the cell in `rt.bells`) -> BellBlockEntity.onHit: shaking,
//!     ticks 0, updateEntities (the living entities within 48 of the cell, refreshed when 60 game ticks passed since the last ring), every
//!     alive one within 32 of the cell's centre hears it (the brain's HEARD_BELL_TIME = the game time: villagers' ReactToBell -> HIDE).
//!   BellBlockEntity.serverTick: ticks while shaking (50 stops it), from tick 5 with no resonation yet a raider of that list alive within 48
//!     starts the resonation; 40 resonation ticks later makeRaidersGlow (GLOWING for 60 ticks on each such raider).
//! Not modelled: ringing by a player's click or a projectile (BellBlock.onHit's face test), the ring's sound and the resonation particles;
//! the bell ticks after the entity phase rather than at its block entity's place.
use super::brain::{Mem, MemVal};
use super::Server;
use std::collections::HashMap;

pub type P = [i32; 3];

/// BellBlockEntity's server state.
#[derive(Clone, Debug, Default)]
pub struct Bell { pub shaking: bool, pub ticks: i32, pub resonating: bool, pub resonation: i32, pub last_ring: i64, pub nearby: Option<Vec<i32>> }
/// The level's bells.
pub type Store = HashMap<P, Bell>;

fn center_close(p: P, q: [f64; 3], d: f64) -> bool { super::dist2([p[0] as f64 + 0.5, p[1] as f64 + 0.5, p[2] as f64 + 0.5], q) < d * d }

impl Server {
    /// The bells rung this step (components.rs: the attemptToRing of a rising redstone edge).
    pub fn bells_rung(&mut self) { for p in std::mem::take(&mut self.s.rt.bells) { self.bell_on_hit(p); } }
    /// BellBlockEntity.onHit.
    pub fn bell_on_hit(&mut self, p: P) {
        let now = self.game_time();
        let mut b = self.ents.bells.remove(&p).unwrap_or_default();
        b.ticks = 0;
        b.shaking = true;
        // updateEntities
        if now > b.last_ring + 60 || b.nearby.is_none() {
            b.last_ring = now;
            let q = [p[0] as f64 - 48.0, p[1] as f64 - 48.0, p[2] as f64 - 48.0, p[0] as f64 + 49.0, p[1] as f64 + 49.0, p[2] as f64 + 49.0];
            b.nearby = Some(self.entities_in(q, None).into_iter().map(|l| l.id).collect());
        }
        for id in b.nearby.clone().unwrap_or_default() {
            let Some(l) = self.liv(id) else { continue };
            if !l.alive || !center_close(p, l.pos, 32.0) { continue; }
            if let Some(m) = self.ents.get_mut(id) { if let Some(br) = m.brain.as_mut() { br.put(Mem::HeardBellTime, MemVal::Long(now)); } }
        }
        self.ents.bells.insert(p, b);
    }
    /// BellBlockEntity.serverTick of every bell that was rung.
    pub fn tick_bells(&mut self) {
        let cells: Vec<P> = self.ents.bells.keys().copied().collect();
        for p in cells {
            if self.name_at(p) != "bell" { self.ents.bells.remove(&p); continue; }
            let Some(mut b) = self.ents.bells.remove(&p) else { continue };
            if b.shaking { b.ticks += 1; }
            if b.ticks >= 50 { b.shaking = false; b.ticks = 0; }
            if b.ticks >= 5 && b.resonation == 0 && self.bell_raiders(p, &b).next().is_some() { b.resonating = true; }
            if b.resonating {
                if b.resonation < 40 { b.resonation += 1; }
                else {
                    // makeRaidersGlow
                    let list: Vec<i32> = self.bell_raiders(p, &b).collect();
                    for id in list { self.liv_effect(id, crate::serve::effect::Inst::new(crate::serve::effect::Eff::Glowing, 60, 0)); }
                    b.resonating = false;
                }
            }
            self.ents.bells.insert(p, b);
        }
    }
    /// BellBlockEntity.isRaiderWithinRange over the bell's entity list: alive raiders within 48 of the cell's centre.
    fn bell_raiders<'a>(&'a self, p: P, b: &'a Bell) -> impl Iterator<Item = i32> + 'a {
        b.nearby.iter().flatten().copied().filter(move |id| self.ents.get(*id).map_or(false, |m| m.alive() && super::illager::raider(m.kind) && center_close(p, m.pos, 48.0)))
    }
}

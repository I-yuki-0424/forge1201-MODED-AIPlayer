//! The enchantments unit U9 left out (unit U14, docs/proposed/fabric-engine/unit-U14.md), as vanilla 1.21.1's data-driven effects:
//!   thorns:        post_attack on the victim's armour (EquipmentSlot order FEET, LEGS, CHEST, HEAD): random_chance 0.15 x level (the
//!                  loot context's random: the level's), then damage_entity between 1 and 5 (Mth.randomBetween with the attacker's random)
//!                  of type thorns caused by the victim, and damage_item 2 on the piece. Run after a mob's melee hit (Mob.doHurtTarget) and
//!                  a player's attack (Player.attack).
//!   respiration:   the oxygen_bonus attribute (+1 per level): LivingEntity.decreaseAirSupply keeps the air when nextDouble() >= 1 / (d + 1).
//!   depth strider: water_movement_efficiency (+1/3 per level, halved off the ground): LivingEntity.travel in water moves the slow-down
//!                  towards 0.54600006 and the 0.02 acceleration towards the speed.
//!   punch:         the arrow's knockback (+1 per level): AbstractArrow.doKnockback pushes a mob hit by d x 0.6 x (1 - knockback resistance)
//!                  along the arrow's horizontal motion and 0.1 up.
//! Not modelled: punch on players (Entity.push of a player), the weapon kept with the arrow (the owner's bow at the hit is read),
//! infinity and channeling (no player bows or thrown player tridents here), frost walker and soul speed (players' movement is the
//! client's; their location_changed effects are not run), a player attacker's own random (the level's stands in).
use super::{Mob, Server, Src};
use crate::serve::items::Item;

fn lvl(it: Option<&Item>, name: &str) -> i32 { it.map_or(0, |i| i.level(name)) }
/// The thorns damage between 1 and 5 (Mth.randomBetween).
pub fn thorns_damage(r: f32) -> f32 { r * (5.0 - 1.0) + 1.0 }
/// Respiration's oxygen_bonus on a helmet.
pub fn oxygen_bonus(helmet: Option<&Item>) -> f64 { lvl(helmet, "respiration") as f64 }
/// LivingEntity.decreaseAirSupply with the oxygen bonus `d`: one draw only when d > 0.
pub fn decrease_air(air: i32, d: f64, r: &mut crate::jrand::JRandom) -> i32 { if d > 0.0 && r.next_double() >= 1.0 / (d + 1.0) { air } else { air - 1 } }
/// Depth strider's water_movement_efficiency on boots (0.33333334 per level).
pub fn water_efficiency(boots: Option<&Item>) -> f32 { lvl(boots, "depth_strider") as f32 * 0.33333334 }
/// LivingEntity.travel in water: the slow-down f and acceleration g with the efficiency h (halved off the ground).
pub fn water_travel(f: f32, g: f32, mut h: f32, ground: bool, speed: f32) -> (f32, f32) {
    if !ground { h *= 0.5; }
    if h > 0.0 { (f + (0.54600006 - f) * h, g + (speed - g) * h) } else { (f, g) }
}

impl Server {
    /// The victim's armour with thorns in EquipmentSlot order: (slot index in the inventory or the mob's equipment, level).
    fn thorns_pieces(&self, victim: i32) -> Vec<(usize, i32)> {
        if let Some(p) = self.players.iter().find(|p| p.eid == victim) { return [8, 7, 6, 5].iter().map(|&s| (s, lvl(p.inv[s].as_ref(), "thorns"))).filter(|x| x.1 > 0).collect(); }
        self.ents.get(victim).map_or(vec![], |m| (2..6).map(|s| (s, lvl(m.equip[s].as_ref(), "thorns"))).filter(|x| x.1 > 0).collect())
    }
    /// damage_item 2 on the thorns piece (a player's piece breaks at its max damage; not in creative).
    fn thorns_wear(&mut self, victim: i32, slot: usize) {
        if let Some(pi) = self.players.iter().position(|p| p.eid == victim) {
            if self.players[pi].creative() { return; }
            let max = self.players[pi].inv[slot].as_ref().map_or(0, |i| self.d.max_damage(&i.id));
            if let Some(it) = self.players[pi].inv[slot].as_mut() { if max > 0 && !it.c.unbreakable { it.c.damage += 2; if it.c.damage >= max { self.players[pi].inv[slot] = None; } } }
            return;
        }
        let max = self.ents.get(victim).and_then(|m| m.equip[slot].as_ref()).map_or(0, |i| self.d.max_damage(&i.id));
        if let Some(m) = self.ents.get_mut(victim) { if let Some(it) = m.equip[slot].as_mut() { if max > 0 && !it.c.unbreakable { it.c.damage += 2; if it.c.damage >= max { m.equip[slot] = None; m.dirty.equip = true; } } } }
    }
    fn thorns_src(&self, victim: i32) -> Src { Src { ty: "thorns", attacker: Some(victim), direct: Some(victim), pos: self.liv(victim).map(|l| l.pos), direct_vel: None } }
    /// Thorns on `victim` after mob `m` hurt it in melee.
    pub fn thorns_vs_mob(&mut self, victim: i32, m: &mut Mob) {
        for (slot, l) in self.thorns_pieces(victim) {
            if !(self.s.rt.random.next_float() < 0.15 * l as f32) { continue; }
            let f = thorns_damage(m.rng.next_float());
            let src = self.thorns_src(victim);
            self.mob_hurt(m, f, src);
            self.thorns_wear(victim, slot);
        }
    }
    /// Thorns on mob `victim` after player `pi` hurt it (Player.attack's doPostAttackEffects).
    pub fn thorns_vs_player(&mut self, victim: i32, pi: usize) {
        for (slot, l) in self.thorns_pieces(victim) {
            if !(self.s.rt.random.next_float() < 0.15 * l as f32) { continue; }
            let f = thorns_damage(self.s.rt.random.next_float());
            let src = self.thorns_src(victim);
            self.player_hurt(pi, f, src);
            self.thorns_wear(victim, slot);
        }
    }
    /// AbstractArrow.doKnockback with punch from the owner's bow, for a mob hit.
    pub fn arrow_punch(&mut self, owner: Option<i32>, vel: [f64; 3], target: i32) {
        let bow = owner.and_then(|o| self.ents.get(o)).and_then(|m| if m.equip[0].as_ref().map_or(false, |i| i.id == "bow") { m.equip[0].clone() } else { m.equip[1].clone() });
        let d = lvl(bow.as_ref(), "punch") as f64;
        if d <= 0.0 { return; }
        let Some(o) = self.ents.get_mut(target) else { return };
        let e = (1.0 - o.a.kb_res.value()).max(0.0);
        let l = (vel[0] * vel[0] + vel[2] * vel[2]).sqrt();
        let n = if l < 1.0E-4 { [0.0, 0.0] } else { [vel[0] / l, vel[2] / l] };
        let v = [n[0] * d * 0.6 * e, n[1] * d * 0.6 * e];
        if v[0] * v[0] + v[1] * v[1] > 0.0 { o.vel = [o.vel[0] + v[0], o.vel[1] + 0.1, o.vel[2] + v[1]]; o.impulse = true; }
    }
}

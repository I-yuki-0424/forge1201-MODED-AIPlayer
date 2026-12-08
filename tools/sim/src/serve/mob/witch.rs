//! The witch of vanilla 1.21.1 (unit U1): Witch.aiStep (drinking: usingTime, the potion's effects when it ends, the -0.25 speed while
//! drinking; choosing a potion: water breathing under water, fire resistance when burning or hurt by fire within 40 ticks, healing when
//! hurt, swiftness after a target over 11 away; the 7.5E-4 particle event 15), Witch.performRangedAttack (harming by default, slowness at
//! 8 or more, poison against a target with 8 or more health, weakness within 3 one time in four; a ThrownPotion shot at 0.75 with spread
//! 8 at the target's eyes - 1.1 and its motion ahead), Witch.getDamageAfterMagicAbsorb (its own magic nothing, WITCH_RESISTANT_TO x 0.15).
//! The raid side (NearestHealableRaiderTargetGoal, healing raiders, Raider.applyRaidBuffs) is the illager unit's.
use super::super::effect::Eff;
use super::attr::Op;
use super::potion;
use super::{Liv, Mob, Server, Src};

impl Server {
    /// Witch.aiStep before LivingEntity.aiStep.
    pub fn witch_ai_step(&mut self, m: &mut Mob) {
        if !m.alive() { return; }
        // healRaidersGoal.decrementCooldown / attackPlayersGoal.setCanAttack: in Raider.aiStep's hook (mob/illager/mod.rs ill_ai_step_pre)
        let drinking = m.und.as_ref().map_or(false, |u| u.drinking);
        if drinking {
            let t = m.und.as_ref().map_or(0, |u| u.using_time);
            if let Some(u) = m.und.as_mut() { u.using_time -= 1; }
            if t <= 0 {
                if let Some(u) = m.und.as_mut() { u.drinking = false; }
                m.dirty.own = true;
                let it = m.equip[0].take(); m.dirty.equip = true;
                if let Some(it) = it.filter(|i| i.id == "potion") {
                    if let Some(p) = potion::of_item(&it) { for i in p.insts() { self.mob_add_effect(m, i); } }
                }
                // GameEvent.DRINK (mech.rs)
                self.mech_witch_drink(m);
                m.a.speed.remove("drinking");
            }
        } else {
            let fire_hurt = m.last_damage.filter(|_| self.game_time() - m.last_damage_stamp <= 40).map_or(false, |t| Src::env(t).is_fire());
            let mut pick: Option<&'static str> = None;
            if m.rng.next_float() < 0.15 && m.eye_water && !m.fx.has(Eff::WaterBreathing) { pick = Some("water_breathing"); }
            else if m.rng.next_float() < 0.15 && (m.on_fire() || fire_hurt) && !m.fx.has(Eff::FireResistance) { pick = Some("fire_resistance"); }
            else if m.rng.next_float() < 0.05 && m.hp < m.max_hp() { pick = Some("healing"); }
            else if m.rng.next_float() < 0.5 && m.target.is_some() && !m.fx.has(Eff::Speed) && m.target.and_then(|t| self.liv(t)).map_or(false, |t| super::dist2(t.pos, m.pos) > 121.0) { pick = Some("swiftness"); }
            if let Some(p) = pick {
                m.equip[0] = Some(potion::stack("potion", p)); m.dirty.equip = true;
                if let Some(u) = m.und.as_mut() { u.using_time = 32; u.drinking = true; }
                m.dirty.own = true;
                // the drinking sound's pitch
                let _ = m.rng.next_float();
                m.a.speed.remove("drinking");
                m.a.speed.set("drinking", Op::Add, -0.25);
            }
        }
        if m.rng.next_float() < 7.5E-4 { self.ents.ev.push(super::track::Ev::Status(m.id, 15)); }
    }
    /// Witch.performRangedAttack.
    pub fn witch_throw(&mut self, m: &mut Mob, t: &Liv, _f: f32) {
        if m.und.as_ref().map_or(false, |u| u.drinking) { return; }
        let tv = self.ents.get(t.id).map_or([0.0; 3], |o| o.vel);
        let d = t.pos[0] + tv[0] - m.pos[0];
        let e = t.eye_y() - 1.1f32 as f64 - m.pos[1];
        let g = t.pos[2] + tv[2] - m.pos[2];
        let h = (d * d + g * g).sqrt();
        let mut p = "harming";
        // a Raider target gets healing (4 health or less) or regeneration, and the witch drops its target (mob/illager/)
        if t.kind.map_or(false, super::illager::raider) { p = if self.liv_hp(t.id) <= 4.0 { "healing" } else { "regeneration" }; m.target = None; }
        else if h >= 8.0 && !self.liv_has(t.id, Eff::Slowness) { p = "slowness"; }
        else if self.liv_hp(t.id) >= 8.0 && !self.liv_has(t.id, Eff::Poison) { p = "poison"; }
        else if h <= 3.0 && !self.liv_has(t.id, Eff::Weakness) && m.rng.next_float() < 0.25 { p = "weakness"; }
        if super::deaths::trace() { eprintln!("[sim] witch throw t{} {} h {:.2}", self.now, p, h); }
        let mut tp = self.new_thrown(Some(m.id), [m.pos[0], m.eye_y() - 0.1f32 as f64, m.pos[2]], p, false);
        tp.pitch -= -20.0;
        let (v, y, x) = super::thrown::shoot(&mut tp.rng, [d, e + h * 0.2, g], 0.75, 8.0);
        tp.vel = v; tp.yaw = y; tp.pitch = x;
        // the throw sound's pitch
        let _ = m.rng.next_float();
        self.add_thrown(tp);
    }
}
/// Witch.getDamageAfterMagicAbsorb after LivingEntity's: its own damage nothing, DamageTypeTags.WITCH_RESISTANT_TO (magic,
/// indirect_magic, sonic_boom, thorns) x 0.15.
pub fn magic_absorb(m: &Mob, src: &Src, mut f: f32) -> f32 {
    if src.attacker == Some(m.id) { f = 0.0; }
    if matches!(src.ty, "magic" | "indirect_magic" | "sonic_boom" | "thorns") { f *= 0.15; }
    f
}

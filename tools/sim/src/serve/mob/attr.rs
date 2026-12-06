//! AttributeInstance: a base value and modifiers by id; getValue = base + ADD_VALUE, plus base x each ADD_MULTIPLIED_BASE, times
//! (1 + each ADD_MULTIPLIED_TOTAL), sanitised to the attribute's range (RangedAttribute.sanitizeValue).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Op { Add, MulBase, MulTotal }
/// `made`: AttributeMap.getInstance has created this instance (lazily, on first access; AttributeMap.save writes only those).
#[derive(Clone, Debug)]
pub struct Attr { pub base: f64, pub mods: Vec<(&'static str, Op, f64)>, pub lo: f64, pub hi: f64, pub made: bool }
impl Attr {
    pub fn new(base: f64, lo: f64, hi: f64) -> Attr { Attr { base, mods: vec![], lo, hi, made: false } }
    /// AttributeInstance.calculateValue.
    pub fn value(&self) -> f64 {
        let mut d = self.base;
        for m in &self.mods { if m.1 == Op::Add { d += m.2; } }
        let mut e = d;
        for m in &self.mods { if m.1 == Op::MulBase { e += d * m.2; } }
        for m in &self.mods { if m.1 == Op::MulTotal { e *= 1.0 + m.2; } }
        if e.is_nan() { self.lo } else { e.clamp(self.lo, self.hi) }
    }
    pub fn has(&self, id: &str) -> bool { self.mods.iter().any(|m| m.0 == id) }
    pub fn get(&self, id: &str) -> Option<f64> { self.mods.iter().find(|m| m.0 == id).map(|m| m.2) }
    /// getAttribute(..).removeModifier: the instance is created by the lookup (unit DT10).
    pub fn remove(&mut self, id: &str) { self.made = true; self.mods.retain(|m| m.0 != id); }
    /// addOrReplacePermanentModifier / addTransientModifier (one modifier per id).
    pub fn set(&mut self, id: &'static str, op: Op, v: f64) { self.made = true; self.remove(id); self.mods.push((id, op, v)); }
    /// LivingEntity.getAttribute: AttributeMap.getInstance creates the instance on first access.
    pub fn touch(&mut self) { self.made = true; }
}

/// The attributes a mob reads (LivingEntity.createLivingAttributes + Mob.createMobAttributes + the type's own), with their ranges.
#[derive(Clone, Debug)]
pub struct Attrs {
    pub max_health: Attr, pub speed: Attr, pub follow: Attr, pub damage: Attr, pub armor: Attr, pub toughness: Attr, pub kb_res: Attr,
    pub attack_kb: Attr, pub step: Attr, pub gravity: Attr, pub jump: Attr, pub safe_fall: Attr, pub fall_mult: Attr, pub reinforce: Attr,
    pub explosion_kb_res: Attr,
    /// generic.attack_speed, generic.luck, generic.max_absorption, generic.flying_speed (what the effects and the flying mobs touch).
    pub attack_speed: Attr, pub luck: Attr, pub max_absorption: Attr, pub fly: Attr,
    /// generic.oxygen_bonus (LivingEntity.decreaseAirSupply's getAttribute creates it; unit DT10).
    pub oxygen: Attr,
}
impl Attrs {
    /// Player.createAttributes (attack damage 1, movement speed 0.1F; the rest of the player-only attributes are not modelled here).
    pub fn player() -> Attrs { let mut a = Attrs::living(); a.damage.base = 1.0; a.speed.base = 0.1f32 as f64; a }
    pub fn living() -> Attrs {
        Attrs {
            max_health: Attr::new(20.0, 1.0, 1024.0), speed: Attr::new(0.7, 0.0, 1024.0), follow: Attr::new(32.0, 0.0, 2048.0),
            damage: Attr::new(2.0, 0.0, 2048.0), armor: Attr::new(0.0, 0.0, 30.0), toughness: Attr::new(0.0, 0.0, 20.0), kb_res: Attr::new(0.0, 0.0, 1.0),
            attack_kb: Attr::new(0.0, 0.0, 5.0), step: Attr::new(0.6, 0.0, 10.0), gravity: Attr::new(0.08, -1.0, 1.0), jump: Attr::new(0.42f32 as f64, 0.0, 32.0),
            safe_fall: Attr::new(3.0, -1024.0, 1024.0), fall_mult: Attr::new(1.0, 0.0, 100.0), reinforce: Attr::new(0.0, 0.0, 1.0), explosion_kb_res: Attr::new(0.0, 0.0, 1.0),
            attack_speed: Attr::new(4.0, 0.0, 1024.0), luck: Attr::new(0.0, -1024.0, 1024.0), max_absorption: Attr::new(0.0, 0.0, 2048.0), fly: Attr::new(0.4, 0.0, 1024.0),
            oxygen: Attr::new(0.0, 0.0, 1024.0),
        }
    }
}

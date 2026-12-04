//! Potions as vanilla 1.21.1 defines them (unit U1): the Potions registry in registry order (each potion's MobEffectInstances: effect,
//! duration, amplifier), PotionContents read from a stack's minecraft:potion_contents component (the potion id; custom effects are not
//! carried by the stacks here), PotionContents.getColor (the effects' colours mixed by amplifier + 1, -13083194 when there is none),
//! MobEffectInstance.mapDuration, and the instant effects of a splash or a cloud: HealOrHarmMobEffect.applyInstantenousEffect with the
//! distance factor and the plain MobEffect.applyInstantenousEffect (saturation).
use super::super::effect::{Eff, Inst};
use super::super::items::Item;
use super::{Mob, Server, Src};

/// One registered potion: its id and effects (effect, duration, amplifier).
pub struct Potion { pub name: &'static str, pub effects: &'static [(Eff, i32, i32)] }
const fn p(name: &'static str, effects: &'static [(Eff, i32, i32)]) -> Potion { Potion { name, effects } }
use Eff::*;
/// Potions in registry order (BuiltInRegistries.POTION).
pub const POTIONS: &[Potion] = &[
    p("water", &[]), p("mundane", &[]), p("thick", &[]), p("awkward", &[]),
    p("night_vision", &[(NightVision, 3600, 0)]), p("long_night_vision", &[(NightVision, 9600, 0)]),
    p("invisibility", &[(Invisibility, 3600, 0)]), p("long_invisibility", &[(Invisibility, 9600, 0)]),
    p("leaping", &[(JumpBoost, 3600, 0)]), p("long_leaping", &[(JumpBoost, 9600, 0)]), p("strong_leaping", &[(JumpBoost, 1800, 1)]),
    p("fire_resistance", &[(FireResistance, 3600, 0)]), p("long_fire_resistance", &[(FireResistance, 9600, 0)]),
    p("swiftness", &[(Speed, 3600, 0)]), p("long_swiftness", &[(Speed, 9600, 0)]), p("strong_swiftness", &[(Speed, 1800, 1)]),
    p("slowness", &[(Slowness, 1800, 0)]), p("long_slowness", &[(Slowness, 4800, 0)]), p("strong_slowness", &[(Slowness, 400, 3)]),
    p("turtle_master", &[(Slowness, 400, 3), (Resistance, 400, 2)]), p("long_turtle_master", &[(Slowness, 800, 3), (Resistance, 800, 2)]),
    p("strong_turtle_master", &[(Slowness, 400, 5), (Resistance, 400, 3)]),
    p("water_breathing", &[(WaterBreathing, 3600, 0)]), p("long_water_breathing", &[(WaterBreathing, 9600, 0)]),
    p("healing", &[(InstantHealth, 1, 0)]), p("strong_healing", &[(InstantHealth, 1, 1)]),
    p("harming", &[(InstantDamage, 1, 0)]), p("strong_harming", &[(InstantDamage, 1, 1)]),
    p("poison", &[(Poison, 900, 0)]), p("long_poison", &[(Poison, 1800, 0)]), p("strong_poison", &[(Poison, 432, 1)]),
    p("regeneration", &[(Regeneration, 900, 0)]), p("long_regeneration", &[(Regeneration, 1800, 0)]), p("strong_regeneration", &[(Regeneration, 450, 1)]),
    p("strength", &[(Strength, 3600, 0)]), p("long_strength", &[(Strength, 9600, 0)]), p("strong_strength", &[(Strength, 1800, 1)]),
    p("weakness", &[(Weakness, 1800, 0)]), p("long_weakness", &[(Weakness, 4800, 0)]),
    p("luck", &[(Luck, 6000, 0)]), p("slow_falling", &[(SlowFalling, 1800, 0)]), p("long_slow_falling", &[(SlowFalling, 4800, 0)]),
    p("wind_charged", &[(WindCharged, 3600, 0)]), p("weaving", &[(Weaving, 3600, 0)]), p("oozing", &[(Oozing, 3600, 0)]), p("infested", &[(Infested, 3600, 0)]),
];
impl Potion {
    pub fn by_name(n: &str) -> Option<&'static Potion> { let n = n.trim_start_matches("minecraft:"); POTIONS.iter().find(|p| p.name == n) }
    /// The registry id (network id of the potion holder).
    pub fn id(&self) -> usize { POTIONS.iter().position(|p| p.name == self.name).unwrap_or(0) }
    /// Potion.hasInstantEffects.
    pub fn has_instant(&self) -> bool { self.effects.iter().any(|e| e.0.instantaneous()) }
    /// The effects as fresh instances (MobEffectInstance copies: not ambient, visible, with icon).
    pub fn insts(&self) -> Vec<Inst> { self.effects.iter().map(|&(e, d, a)| Inst::new(e, d, a)).collect() }
}
/// PotionContents of a stack: the potion named in its potion_contents component (`{potion:"minecraft:x"}` as SNBT).
pub fn of_item(it: &Item) -> Option<&'static Potion> {
    let v = &it.c.extra.iter().find(|e| e.0 == "potion_contents")?.1;
    let i = v.find("potion")?;
    let rest = &v[i + 6..];
    let a = rest.find('"')?;
    let b = rest[a + 1..].find('"')?;
    Potion::by_name(&rest[a + 1..a + 1 + b])
}
/// PotionContents.createItemStack(item, potion).
pub fn stack(item: &str, potion: &str) -> Item {
    let mut it = Item::new(item, 1);
    it.c.extra.push(("potion_contents".into(), format!("{{potion:\"minecraft:{}\"}}", potion)));
    it
}
/// PotionContents.getColor(Iterable): the mean of the visible effects' colours weighted by amplifier + 1 (opaque), or -13083194.
pub fn color(effects: &[Inst]) -> i32 {
    let (mut r, mut g, mut b, mut n) = (0i32, 0i32, 0i32, 0i32);
    for e in effects {
        if !e.visible { continue; }
        let c = e.eff.def().color; let k = e.amp + 1;
        r += k * ((c >> 16) & 0xFF); g += k * ((c >> 8) & 0xFF); b += k * (c & 0xFF); n += k;
    }
    if n == 0 { -13083194 } else { (0xFF << 24) | ((r / n) << 16) | ((g / n) << 8) | (b / n) }
}
/// MobEffectInstance.mapDuration: an infinite duration stays infinite.
pub fn map_duration(d: i32, f: impl Fn(i32) -> i32) -> i32 { if d == -1 { -1 } else { f(d) } }

/// LivingEntity.isAffectedByPotions (ArmorStand: not here) and isSensitiveToWater (blazes, endermen, striders, snow golems: the cave and
/// nether units' kinds).
pub fn sensitive_to_water(k: super::Kind) -> bool { matches!(k, super::Kind::Blaze | super::Kind::Enderman | super::Kind::Strider | super::Kind::SnowGolem) }

impl Server {
    /// HealOrHarmMobEffect.applyInstantenousEffect(direct, owner, target, amplifier, d) on a mob: heal int(d x (4 << amp) + 0.5), or hurt
    /// int(d x (6 << amp) + 0.5) as magic (no direct entity) or indirect_magic; the undead invert. Saturation does nothing to a mob.
    pub fn mob_instant(&mut self, m: &mut Mob, e: Eff, amp: i32, d: f64, direct: Option<i32>, owner: Option<i32>) {
        if !matches!(e, InstantHealth | InstantDamage) { return; }
        if (e == InstantDamage) == m.kind.undead() {
            let j = (d * (4i32.wrapping_shl(amp as u32)) as f64 + 0.5) as i32;
            if m.hp > 0.0 { let h = m.hp + j as f32; m.set_hp(h); }
        } else {
            let j = (d * (6i32.wrapping_shl(amp as u32)) as f64 + 0.5) as i32;
            let src = match direct { None => Src::env("magic"), Some(x) => Src { ty: "indirect_magic", attacker: owner, direct: Some(x), pos: None, direct_vel: None } };
            self.mob_hurt(m, j as f32, src);
        }
    }
    /// The same on a player (never undead); saturation feeds (SaturationMobEffect.applyEffectTick).
    pub fn player_instant(&mut self, pi: usize, e: Eff, amp: i32, d: f64, direct: Option<i32>, owner: Option<i32>) {
        match e {
            InstantHealth => { let j = (d * (4i32.wrapping_shl(amp as u32)) as f64 + 0.5) as i32; self.players[pi].heal(j as f32); }
            InstantDamage => {
                let j = (d * (6i32.wrapping_shl(amp as u32)) as f64 + 0.5) as i32;
                let src = match direct { None => Src::env("magic"), Some(x) => Src { ty: "indirect_magic", attacker: owner, direct: Some(x), pos: None, direct_vel: None } };
                self.player_hurt(pi, j as f32, src);
            }
            Saturation => { let p = &mut self.players[pi]; let n = amp + 1; p.food = (n + p.food).clamp(0, 20); p.sat = ((n as f32 * 1.0 * 2.0) as f64 + p.sat).clamp(0.0, p.food as f64); }
            _ => {}
        }
    }
    /// LivingEntity.addEffect / an instant effect on any living entity by id (`Liv`): the mob in the list or a player.
    pub fn liv_effect(&mut self, id: i32, inst: Inst) -> bool {
        if let Some(pi) = self.players.iter().position(|p| p.eid == id) { return self.player_add_effect(pi, inst); }
        let Some(&i) = self.ents.ix.get(&id) else { return false };
        let Some(mut o) = self.ents.mobs[i].take() else { return false };
        let r = self.mob_add_effect(&mut o, inst);
        self.ents.mobs[i] = Some(o);
        r
    }
    pub fn liv_instant(&mut self, id: i32, e: Eff, amp: i32, d: f64, direct: Option<i32>, owner: Option<i32>) {
        if let Some(pi) = self.players.iter().position(|p| p.eid == id) { self.player_instant(pi, e, amp, d, direct, owner); return; }
        let Some(&i) = self.ents.ix.get(&id) else { return };
        let Some(mut o) = self.ents.mobs[i].take() else { return };
        self.mob_instant(&mut o, e, amp, d, direct, owner);
        self.ents.mobs[i] = Some(o);
    }
    /// LivingEntity.hasEffect for any living entity by id.
    pub fn liv_has(&self, id: i32, e: Eff) -> bool {
        if let Some(p) = self.players.iter().find(|p| p.eid == id) { return p.fx.has(e); }
        self.ents.get(id).map_or(false, |m| m.fx.has(e))
    }
    /// LivingEntity.getHealth for any living entity by id.
    pub fn liv_hp(&self, id: i32) -> f32 {
        if let Some(p) = self.players.iter().find(|p| p.eid == id) { return p.hp as f32; }
        self.ents.get(id).map_or(0.0, |m| m.hp)
    }
    /// LivingEntity.canBeAffected for any living entity by id (players: everything).
    pub fn liv_can_be_affected(&self, id: i32, e: Eff) -> bool { super::super::effect::can_be_affected(self.ents.get(id).map(|m| m.kind), e) }
}

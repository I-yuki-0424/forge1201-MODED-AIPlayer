//! Mob effects as vanilla 1.21.1 runs them (net/minecraft/world/effect): the 39 MobEffects in registry order (their network ids) with their
//! category, colour and attribute modifier (MobEffect.addAttributeModifier: amount x (amplifier + 1)); MobEffectInstance (duration with -1
//! infinite, amplifier 0-255, ambient, visible, showIcon, the hidden weaker-but-longer instance of update(), tick's countdown); and
//! LivingEntity's side for mobs and players: addEffect with canBeAffected, removeEffect, removeAllEffects, tickEffects (applyEffectTick when
//! shouldApplyEffectTickThisTick, the 600-tick refresh, the hidden instance taking over, the invisibility / glowing / particle state when
//! dirty and the particle roll on the mob's own random), onEffectAdded / Updated / Removed (attribute modifiers, refreshDirtyAttributes'
//! health and absorption clamp, ServerPlayer's update_mob_effect / remove_mob_effect to the player), absorption, resistance
//! (getDamageAfterMagicAbsorb) and the per-tick effects: poison, wither, regeneration, hunger, saturation, instant health / damage (undead
//! inverted), absorption.
//!
//! LivingEntity.activeEffects is a HashMap keyed by identity-hashed holders, so vanilla's iteration order is not reproducible; here the active
//! effects are kept and ticked in registry order.
use super::mob::attr::{Attr, Attrs, Op};
use super::mob::{Kind, Mob, Src};
use super::Server;
use crate::json::J;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
pub enum Eff {
    Speed, Slowness, Haste, MiningFatigue, Strength, InstantHealth, InstantDamage, JumpBoost, Nausea, Regeneration, Resistance, FireResistance,
    WaterBreathing, Invisibility, Blindness, NightVision, Hunger, Weakness, Poison, Wither, HealthBoost, Absorption, Saturation, Glowing, Levitation,
    Luck, Unluck, SlowFalling, ConduitPower, DolphinsGrace, BadOmen, HeroOfTheVillage, Darkness, TrialOmen, RaidOmen, WindCharged, Weaving, Oozing,
    Infested,
}
/// MobEffectCategory.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Category { Beneficial, Harmful, Neutral }
/// The attributes an effect modifies.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum At { Speed, AttackSpeed, Damage, SafeFall, MaxHealth, MaxAbsorption, Luck }
/// A MobEffect: its id, display name, category, colour, attribute modifier (attribute, modifier id, amount per level, operation), blend
/// duration, and whether its particle is the coloured entity_effect (the others carry their own particle type).
pub struct Def { pub name: &'static str, pub display: &'static str, pub cat: Category, pub color: i32, pub modifier: Option<(At, &'static str, f64, Op)>, pub blend: i32, pub colored: bool }
const fn d(name: &'static str, display: &'static str, cat: Category, color: i32) -> Def { Def { name, display, cat, color, modifier: None, blend: 0, colored: true } }
const fn dm(name: &'static str, display: &'static str, cat: Category, color: i32, m: (At, &'static str, f64, Op)) -> Def { Def { name, display, cat, color, modifier: Some(m), blend: 0, colored: true } }
const fn dp(name: &'static str, display: &'static str, cat: Category, color: i32) -> Def { Def { name, display, cat, color, modifier: None, blend: 0, colored: false } }
use Category::{Beneficial as B, Harmful as H, Neutral as N};
/// MobEffects in registry order (the float literals of the Java are kept as floats widened to double).
pub const DEFS: [Def; 39] = [
    dm("speed", "Speed", B, 3402751, (At::Speed, "minecraft:effect.speed", 0.2f32 as f64, Op::MulTotal)),
    dm("slowness", "Slowness", H, 9154528, (At::Speed, "minecraft:effect.slowness", -0.15f32 as f64, Op::MulTotal)),
    dm("haste", "Haste", B, 14270531, (At::AttackSpeed, "minecraft:effect.haste", 0.1f32 as f64, Op::MulTotal)),
    dm("mining_fatigue", "Mining Fatigue", H, 4866583, (At::AttackSpeed, "minecraft:effect.mining_fatigue", -0.1f32 as f64, Op::MulTotal)),
    dm("strength", "Strength", B, 16762624, (At::Damage, "minecraft:effect.strength", 3.0, Op::Add)),
    d("instant_health", "Instant Health", B, 16262179),
    d("instant_damage", "Instant Damage", H, 11101546),
    dm("jump_boost", "Jump Boost", B, 16646020, (At::SafeFall, "minecraft:effect.jump_boost", 1.0, Op::Add)),
    d("nausea", "Nausea", H, 5578058),
    d("regeneration", "Regeneration", B, 13458603),
    d("resistance", "Resistance", B, 9520880),
    d("fire_resistance", "Fire Resistance", B, 16750848),
    d("water_breathing", "Water Breathing", B, 10017472),
    d("invisibility", "Invisibility", B, 16185078),
    d("blindness", "Blindness", H, 2039587),
    d("night_vision", "Night Vision", B, 12779366),
    d("hunger", "Hunger", H, 5797459),
    dm("weakness", "Weakness", H, 4738376, (At::Damage, "minecraft:effect.weakness", -4.0, Op::Add)),
    d("poison", "Poison", H, 8889187),
    d("wither", "Wither", H, 7561558),
    dm("health_boost", "Health Boost", B, 16284963, (At::MaxHealth, "minecraft:effect.health_boost", 4.0, Op::Add)),
    dm("absorption", "Absorption", B, 2445989, (At::MaxAbsorption, "minecraft:effect.absorption", 4.0, Op::Add)),
    d("saturation", "Saturation", B, 16262179),
    d("glowing", "Glowing", N, 9740385),
    d("levitation", "Levitation", H, 13565951),
    dm("luck", "Luck", B, 5882118, (At::Luck, "minecraft:effect.luck", 1.0, Op::Add)),
    dm("unluck", "Bad Luck", H, 12624973, (At::Luck, "minecraft:effect.unluck", -1.0, Op::Add)),
    d("slow_falling", "Slow Falling", B, 15978425),
    d("conduit_power", "Conduit Power", B, 1950417),
    d("dolphins_grace", "Dolphin's Grace", B, 8954814),
    d("bad_omen", "Bad Omen", N, 745784),
    d("hero_of_the_village", "Hero of the Village", B, 4521796),
    Def { name: "darkness", display: "Darkness", cat: H, color: 2696993, modifier: None, blend: 22, colored: true },
    dp("trial_omen", "Trial Omen", N, 1484454),
    dp("raid_omen", "Raid Omen", N, 14565464),
    dp("wind_charged", "Wind Charged", H, 12438015),
    dp("weaving", "Weaving", H, 7891290),
    dp("oozing", "Oozing", H, 10092451),
    dp("infested", "Infested", H, 9214860),
];
impl Eff {
    pub const ALL: [Eff; 39] = [
        Eff::Speed, Eff::Slowness, Eff::Haste, Eff::MiningFatigue, Eff::Strength, Eff::InstantHealth, Eff::InstantDamage, Eff::JumpBoost, Eff::Nausea, Eff::Regeneration,
        Eff::Resistance, Eff::FireResistance, Eff::WaterBreathing, Eff::Invisibility, Eff::Blindness, Eff::NightVision, Eff::Hunger, Eff::Weakness, Eff::Poison, Eff::Wither,
        Eff::HealthBoost, Eff::Absorption, Eff::Saturation, Eff::Glowing, Eff::Levitation, Eff::Luck, Eff::Unluck, Eff::SlowFalling, Eff::ConduitPower, Eff::DolphinsGrace,
        Eff::BadOmen, Eff::HeroOfTheVillage, Eff::Darkness, Eff::TrialOmen, Eff::RaidOmen, Eff::WindCharged, Eff::Weaving, Eff::Oozing, Eff::Infested,
    ];
    /// The registry (network) id.
    pub fn id(self) -> i32 { self as i32 }
    pub fn def(self) -> &'static Def { &DEFS[self as usize] }
    pub fn name(self) -> &'static str { self.def().name }
    pub fn of(n: &str) -> Option<Eff> { let n = n.trim_start_matches("minecraft:"); Eff::ALL.iter().copied().find(|e| e.name() == n) }
    /// MobEffect.isInstantenous (InstantenousMobEffect: instant health, instant damage, saturation).
    pub fn instantaneous(self) -> bool { matches!(self, Eff::InstantHealth | Eff::InstantDamage | Eff::Saturation) }
    /// MobEffect.shouldApplyEffectTickThisTick(duration or tickCount, amplifier). Java's shifts take the amount mod 32.
    pub fn should_apply(self, i: i32, j: i32) -> bool {
        let every = |base: i32| { let k = base.wrapping_shr(j as u32); if k > 0 { i % k == 0 } else { true } };
        match self {
            Eff::Poison => every(25),
            Eff::Wither => every(40),
            Eff::Regeneration => every(50),
            Eff::InstantHealth | Eff::InstantDamage | Eff::Saturation => i >= 1,
            Eff::Hunger | Eff::Absorption | Eff::BadOmen => true,
            Eff::RaidOmen => i == 1,
            _ => false,
        }
    }
}

/// MobEffectInstance.
#[derive(Clone, Debug, PartialEq)]
pub struct Inst { pub eff: Eff, pub dur: i32, pub amp: i32, pub ambient: bool, pub visible: bool, pub icon: bool, pub hidden: Option<Box<Inst>> }
impl Inst {
    /// new MobEffectInstance(effect, duration, amplifier): not ambient, visible, with its icon.
    pub fn new(eff: Eff, dur: i32, amp: i32) -> Inst { Inst::full(eff, dur, amp, false, true, true) }
    pub fn full(eff: Eff, dur: i32, amp: i32, ambient: bool, visible: bool, icon: bool) -> Inst { Inst { eff, dur, amp: amp.clamp(0, 255), ambient, visible, icon, hidden: None } }
    /// The copy constructor: the details without the hidden instance.
    fn copy(&self) -> Inst { Inst { hidden: None, ..self.clone() } }
    /// setDetailsFrom.
    fn set_details(&mut self, o: &Inst) { self.dur = o.dur; self.amp = o.amp; self.ambient = o.ambient; self.visible = o.visible; self.icon = o.icon; }
    pub fn infinite(&self) -> bool { self.dur == -1 }
    pub fn ends_within(&self, i: i32) -> bool { !self.infinite() && self.dur <= i }
    fn shorter_than(&self, o: &Inst) -> bool { !self.infinite() && (self.dur < o.dur || o.infinite()) }
    fn remaining(&self) -> bool { self.infinite() || self.dur > 0 }
    /// tickDownDuration (mapDuration: infinite and 0 stay), the hidden instance's first.
    fn tick_down(&mut self) { if let Some(h) = self.hidden.as_mut() { h.tick_down(); } if !self.infinite() && self.dur != 0 { self.dur -= 1; } }
    /// MobEffectInstance.update: a stronger effect takes over (the old one hidden when it would outlast it), a longer one of the same level
    /// extends, a longer weaker one is hidden; then ambient, visible and showIcon follow. True when anything the client sees changed.
    pub fn update(&mut self, o: &Inst) -> bool {
        let mut bl = false;
        if o.amp > self.amp {
            if o.shorter_than(self) { let h2 = self.hidden.take(); let mut h = self.copy(); h.hidden = h2; self.hidden = Some(Box::new(h)); }
            self.amp = o.amp; self.dur = o.dur; bl = true;
        } else if self.shorter_than(o) {
            if o.amp == self.amp { self.dur = o.dur; bl = true; }
            else if let Some(h) = self.hidden.as_mut() { h.update(o); }
            else { self.hidden = Some(Box::new(o.copy())); }
        }
        if !o.ambient && self.ambient || bl { self.ambient = o.ambient; bl = true; }
        if o.visible != self.visible { self.visible = o.visible; bl = true; }
        if o.icon != self.icon { self.icon = o.icon; bl = true; }
        bl
    }
    /// The second half of MobEffectInstance.tick, after applyEffectTick: the countdown, and the hidden instance taking over at 0 (true then).
    fn count_down(&mut self) -> bool {
        if !self.remaining() { return false; }
        self.tick_down();
        if self.dur == 0 { if let Some(h) = self.hidden.take() { let h = *h; self.set_details(&h); self.hidden = h.hidden; return true; } }
        false
    }
    /// ClientboundUpdateMobEffectPacket's flags: ambient 1, visible 2, show icon 4, blend 8.
    pub fn flags(&self, blend: bool) -> i32 { self.ambient as i32 | (self.visible as i32) << 1 | (self.icon as i32) << 2 | (blend as i32) << 3 }
}

/// A living entity's effects: activeEffects (registry order), effectsDirty, the absorption amount, and the synched state tickEffects last set
/// (DATA_EFFECT_PARTICLES as the visible effects, DATA_EFFECT_AMBIENCE_ID, the invisible and glowing shared flags).
#[derive(Clone, Debug, Default)]
pub struct Effects { pub list: Vec<Inst>, pub dirty: bool, pub absorption: f32, pub particles: Vec<Eff>, pub ambience: bool, pub invisible: bool, pub glowing: bool }
impl Effects {
    pub fn get(&self, e: Eff) -> Option<&Inst> { self.list.iter().find(|i| i.eff == e) }
    pub fn get_mut(&mut self, e: Eff) -> Option<&mut Inst> { self.list.iter_mut().find(|i| i.eff == e) }
    pub fn has(&self, e: Eff) -> bool { self.get(e).is_some() }
    /// The amplifier of an active effect.
    pub fn amp(&self, e: Eff) -> Option<i32> { self.get(e).map(|i| i.amp) }
    fn insert(&mut self, i: Inst) { let at = self.list.iter().position(|x| x.eff > i.eff).unwrap_or(self.list.len()); self.list.insert(at, i); }
    fn take(&mut self, e: Eff) -> Option<Inst> { let at = self.list.iter().position(|x| x.eff == e)?; Some(self.list.remove(at)) }
    /// Entity.DATA_SHARED_FLAGS_ID bits of the effects: invisible (5), glowing (6).
    pub fn shared_flags(&self) -> i32 { (self.invisible as i32) << 5 | (self.glowing as i32) << 6 }
    /// LivingEntity.getJumpBoostPower.
    pub fn jump_boost(&self) -> f32 { self.amp(Eff::JumpBoost).map_or(0.0, |a| 0.1 * (a as f32 + 1.0)) }
    /// LivingEntity.getDamageAfterMagicAbsorb's resistance (the enchantments' protection is not modelled): starvation bypasses the effects,
    /// the void and /kill bypass resistance.
    pub fn after_resistance(&self, ty: &str, mut f: f32) -> f32 {
        if ty == "starve" { return f; }
        if let Some(a) = self.amp(Eff::Resistance) { if !matches!(ty, "out_of_world" | "outOfWorld" | "generic_kill") { let j = 25 - (a + 1) * 5; f = (f * j as f32 / 25.0).max(0.0); } }
        if f <= 0.0 { 0.0 } else { f }
    }
    /// LivingEntity.actuallyHurt's absorption: what is left for the health; the absorption goes down by what it took (setAbsorptionAmount
    /// clamps to [0, max]).
    pub fn absorb(&mut self, f: f32, max_absorption: f32) -> f32 {
        let g = (f - self.absorption).max(0.0);
        self.absorption = (self.absorption - (f - g)).clamp(0.0, max_absorption);
        g
    }
    /// updateInvisibilityStatus + updateGlowingStatus when effectsDirty: whether the shared flags changed.
    fn refresh(&mut self) -> bool {
        let (inv, glow) = (self.invisible, self.glowing);
        if self.list.is_empty() { self.particles.clear(); self.invisible = false; }
        else {
            self.invisible = self.has(Eff::Invisibility);
            self.particles = self.list.iter().filter(|i| i.visible).map(|i| i.eff).collect();
            self.ambience = self.list.iter().all(|i| !i.visible || i.ambient);
        }
        self.glowing = self.has(Eff::Glowing);
        self.dirty = false;
        inv != self.invisible || glow != self.glowing
    }
}

/// The attribute instance an effect's modifier goes to.
fn attr(a: &mut Attrs, at: At) -> &mut Attr {
    match at { At::Speed => &mut a.speed, At::AttackSpeed => &mut a.attack_speed, At::Damage => &mut a.damage, At::SafeFall => &mut a.safe_fall, At::MaxHealth => &mut a.max_health, At::MaxAbsorption => &mut a.max_absorption, At::Luck => &mut a.luck }
}
/// MobEffect.addAttributeModifiers: the template's amount x (amplifier + 1), replacing the old one.
pub fn add_mods(a: &mut Attrs, e: Eff, amp: i32) { if let Some((at, id, v, op)) = e.def().modifier { attr(a, at).set(id, op, v * (amp + 1) as f64); } }
/// MobEffect.removeAttributeModifiers.
pub fn remove_mods(a: &mut Attrs, e: Eff) { if let Some((at, id, ..)) = e.def().modifier { attr(a, at).remove(id); } }

/// LivingEntity.canBeAffected with its overrides: Spider (and CaveSpider) refuse poison, WitherSkeleton and WitherBoss wither; the tags
/// IMMUNE_TO_INFESTED (silverfish) and IMMUNE_TO_OOZING (slime) decide alone for their types; IGNORES_POISON_AND_REGEN (#undead). Players: all.
pub fn can_be_affected(kind: Option<Kind>, e: Eff) -> bool {
    let Some(k) = kind else { return true };
    if matches!(k, Kind::Spider | Kind::CaveSpider) && e == Eff::Poison { return false; }
    if matches!(k, Kind::WitherSkeleton | Kind::Wither) && e == Eff::Wither { return false; }
    if k == Kind::Silverfish { return e != Eff::Infested; }
    if k == Kind::Slime { return e != Eff::Oozing; }
    !k.undead() || !matches!(e, Eff::Regeneration | Eff::Poison)
}

/// What addEffect did.
enum Change { Added(Inst), Updated(Inst), Same }
/// LivingEntity.addEffect's map step (canBeAffected is the caller's).
fn put(fx: &mut Effects, inst: &Inst) -> Change {
    match fx.get_mut(inst.eff) {
        None => { fx.insert(inst.clone()); Change::Added(inst.clone()) }
        Some(old) => if old.update(inst) { Change::Updated(old.clone()) } else { Change::Same },
    }
}

impl Server {
    // ---- mobs ----
    /// LivingEntity.addEffect for a mob (the source entity is only for advancements and passengers: unused).
    pub fn mob_add_effect(&mut self, m: &mut Mob, inst: Inst) -> bool {
        // WitherBoss.addEffect: never (mob/boss/)
        if !can_be_affected(Some(m.kind), inst.eff) || crate::serve::mob::boss::refuses_effects(m.kind) { return false; }
        let r = match put(&mut m.fx, &inst) {
            // onEffectAdded (MobEffect.onEffectAdded plays the bad omen / trial omen / raid omen sound: no sound packets here)
            Change::Added(i) => { m.fx.dirty = true; add_mods(&mut m.a, i.eff, i.amp); true }
            Change::Updated(i) => { self.mob_effect_updated(m, &i, true); true }
            Change::Same => false,
        };
        // onEffectStarted with the instance given (absorption)
        if inst.eff == Eff::Absorption { let v = m.fx.absorption.max((4 * (1 + inst.amp)) as f32); m.fx.absorption = v.clamp(0.0, m.a.max_absorption.value() as f32); }
        r
    }
    /// LivingEntity.onEffectUpdated (refreshDirtyAttributes when the modifiers were redone).
    fn mob_effect_updated(&mut self, m: &mut Mob, i: &Inst, redo: bool) {
        m.fx.dirty = true;
        if redo { remove_mods(&mut m.a, i.eff); add_mods(&mut m.a, i.eff, i.amp); self.mob_refresh_attrs(m); }
    }
    /// LivingEntity.onEffectRemoved.
    fn mob_effect_removed(&mut self, m: &mut Mob, i: &Inst) { m.fx.dirty = true; remove_mods(&mut m.a, i.eff); self.mob_refresh_attrs(m); }
    /// refreshDirtyAttributes -> onAttributeUpdated: the health and the absorption down to their new maximum.
    fn mob_refresh_attrs(&mut self, m: &mut Mob) {
        let max = m.max_hp(); if m.hp > max { m.set_hp(max); }
        let ma = m.a.max_absorption.value() as f32; if m.fx.absorption > ma { m.fx.absorption = ma.max(0.0); }
    }
    /// LivingEntity.removeEffect.
    pub fn mob_remove_effect(&mut self, m: &mut Mob, e: Eff) -> bool { match m.fx.take(e) { Some(i) => { self.mob_effect_removed(m, &i); true } None => false } }
    /// LivingEntity.removeAllEffects (milk, totems, /effect clear).
    pub fn mob_clear_effects(&mut self, m: &mut Mob) -> bool {
        let all = std::mem::take(&mut m.fx.list);
        for i in &all { self.mob_effect_removed(m, i); }
        !all.is_empty()
    }
    /// LivingEntity.remove(KILLED) -> triggerOnDeathMobEffects: each effect's onMobRemoved, then the map is cleared (no attribute changes).
    pub fn mob_effects_on_removed(&mut self, m: &mut Mob) {
        for i in m.fx.list.clone() {
            match i.eff {
                // UNIT cave: OozingMobEffect.onMobRemoved (slimes of size 2 around the body, capped by maxEntityCramming)
                Eff::Oozing => self.oozing_slimes(m),
                // UNIT cave: WeavingMobEffect.onMobRemoved (2-3 cobwebs in a 15-try random cube when mobGriefing)
                Eff::Weaving => self.weaving_cobwebs(m),
                // UNIT end: WindChargedMobEffect.onMobRemoved (a wind burst of power 3 + nextFloat x 2)
                Eff::WindCharged => {}
                _ => {}
            }
        }
        m.fx.list.clear();
    }
    /// The effects' part of LivingEntity.hurt once the hit counted: MobEffectInstance.onMobHurt (InfestedMobEffect: 1 in 10 a silverfish or
    /// two, with their draws on the hurt entity's random and the level's).
    pub fn mob_effects_on_hurt(&mut self, m: &mut Mob) {
        if !m.fx.has(Eff::Infested) { return; }
        if m.rng.next_float() <= 0.1 {
            let j = m.rng.next_int_b(2) + 1;
            for _ in 0..j {
                // spawnSilverfish: Mth.randomBetween(random, -pi/2, pi/2) for the throw, the level's nextFloat for the yaw
                let h = m.rng.next_float() * std::f32::consts::PI + -std::f32::consts::FRAC_PI_2;
                let yaw = self.s.rt.random.next_float() * 360.0;
                // the silverfish itself (mob/cave.rs)
                self.infested_silverfish(m, h, yaw);
            }
        }
    }
    /// MobEffect.applyEffectTick on a mob: false removes the effect.
    fn mob_apply_effect(&mut self, m: &mut Mob, e: Eff, amp: i32) -> bool {
        match e {
            Eff::Regeneration => if m.hp < m.max_hp() { heal_mob(m, 1.0); },
            Eff::Poison => if m.hp > 1.0 { self.mob_hurt(m, 1.0, Src::env("magic")); },
            Eff::Wither => { self.mob_hurt(m, 1.0, Src::env("wither")); }
            Eff::InstantHealth | Eff::InstantDamage => {
                if (e == Eff::InstantDamage) == m.kind.undead() { heal_mob(m, 4i32.wrapping_shl(amp as u32).max(0) as f32); }
                else { self.mob_hurt(m, 6i32.wrapping_shl(amp as u32) as f32, Src::env("magic")); }
            }
            Eff::Absorption => return m.fx.absorption > 0.0,
            // Hunger and Saturation act on players only; BadOmen and RaidOmen on server players only
            _ => {}
        }
        true
    }
    /// LivingEntity.tickEffects for a mob (LivingEntity.baseTick, after the hurt-by timers).
    pub fn mob_tick_effects(&mut self, m: &mut Mob) {
        let effs: Vec<Eff> = m.fx.list.iter().map(|i| i.eff).collect();
        for e in effs {
            let Some(i) = m.fx.get(e) else { break };
            if i.remaining() {
                let t = if i.infinite() { m.tick_count } else { i.dur };
                let amp = i.amp;
                if e.should_apply(t, amp) && !self.mob_apply_effect(m, e, amp) {
                    // removeEffect inside the iteration: the HashMap's iterator throws ConcurrentModificationException on its next step, which
                    // tickEffects catches: the loop ends there
                    self.mob_remove_effect(m, e);
                    break;
                }
            }
            let Some(i) = m.fx.get_mut(e) else { break };
            let swapped = i.count_down();
            let (left, i) = (i.remaining(), i.clone());
            if swapped { self.mob_effect_updated(m, &i, true); }
            if !left { if let Some(x) = m.fx.take(e) { self.mob_effect_removed(m, &x); } }
            else if i.dur % 600 == 0 { self.mob_effect_updated(m, &i, false); }
        }
        if m.fx.dirty && m.fx.refresh() { m.dirty.flags = true; }
        // the particle roll: on the server only its draws on the entity's random matter (getRandom of the list, getRandomX / Y / Z)
        if !m.fx.particles.is_empty() {
            let i = if m.fx.invisible { 15 } else { 4 };
            let j = if m.fx.ambience { 5 } else { 1 };
            if m.rng.next_int_b(i * j) == 0 { let _ = m.rng.next_int_b(m.fx.particles.len() as i32); for _ in 0..3 { let _ = m.rng.next_double(); } }
        }
    }

    // ---- players ----
    fn send_effect(&mut self, pi: usize, i: &Inst, blend: bool) {
        let eid = self.players[pi].eid;
        self.send(pi, "entity_effect", J::o(vec![("entityId", J::n(eid)), ("effectId", J::n(i.eff.id())), ("amplifier", J::n(i.amp)), ("duration", J::n(i.dur)), ("flags", J::n(i.flags(blend)))]));
    }
    /// LivingEntity.addEffect for a player (ServerPlayer.onEffectAdded / onEffectUpdated send update_mob_effect to the player).
    pub fn player_add_effect(&mut self, pi: usize, inst: Inst) -> bool {
        let r = match put(&mut self.players[pi].fx, &inst) {
            Change::Added(i) => { let p = &mut self.players[pi]; p.fx.dirty = true; add_mods(&mut p.attrs, i.eff, i.amp); self.send_effect(pi, &i, true); true }
            Change::Updated(i) => { self.player_effect_updated(pi, &i, true); true }
            Change::Same => false,
        };
        if inst.eff == Eff::Absorption { let p = &mut self.players[pi]; let v = p.fx.absorption.max((4 * (1 + inst.amp)) as f32); p.fx.absorption = v.clamp(0.0, p.attrs.max_absorption.value() as f32); }
        r
    }
    fn player_effect_updated(&mut self, pi: usize, i: &Inst, redo: bool) {
        let p = &mut self.players[pi];
        p.fx.dirty = true;
        if redo { remove_mods(&mut p.attrs, i.eff); add_mods(&mut p.attrs, i.eff, i.amp); p.refresh_attrs(); }
        self.send_effect(pi, i, false);
    }
    fn player_effect_removed(&mut self, pi: usize, i: &Inst) {
        let p = &mut self.players[pi];
        p.fx.dirty = true; remove_mods(&mut p.attrs, i.eff); p.refresh_attrs();
        let eid = p.eid;
        self.send(pi, "remove_entity_effect", J::o(vec![("entityId", J::n(eid)), ("effectId", J::n(i.eff.id()))]));
    }
    pub fn player_remove_effect(&mut self, pi: usize, e: Eff) -> bool { match self.players[pi].fx.take(e) { Some(i) => { self.player_effect_removed(pi, &i); true } None => false } }
    pub fn player_clear_effects(&mut self, pi: usize) -> bool {
        let all = std::mem::take(&mut self.players[pi].fx.list);
        for i in &all { self.player_effect_removed(pi, i); }
        !all.is_empty()
    }
    /// MobEffect.applyEffectTick on a player.
    fn player_apply_effect(&mut self, pi: usize, e: Eff, amp: i32) -> bool {
        match e {
            Eff::Regeneration => if self.players[pi].hp < self.players[pi].max_hp() { self.players[pi].heal(1.0); },
            Eff::Poison => if self.players[pi].hp > 1.0 { self.hurt(pi, 1.0, "magic"); },
            Eff::Wither => self.hurt(pi, 1.0, "wither"),
            // a player is never undead: health heals, damage hurts
            Eff::InstantHealth => self.players[pi].heal(4i32.wrapping_shl(amp as u32).max(0) as f32),
            Eff::InstantDamage => self.hurt(pi, 6i32.wrapping_shl(amp as u32) as f64, "magic"),
            // HungerMobEffect: causeFoodExhaustion(0.005F x (amplifier + 1))
            Eff::Hunger => self.exhaust(pi, (0.005f32 * (amp + 1) as f32) as f64),
            // SaturationMobEffect: FoodData.eat(amplifier + 1, 1.0F): saturation + n x 1 x 2, both capped
            Eff::Saturation => { let p = &mut self.players[pi]; let n = amp + 1; p.food = (n + p.food).clamp(0, 20); p.sat = ((n as f32 * 1.0 * 2.0) as f64 + p.sat).clamp(0.0, p.food as f64); }
            Eff::Absorption => return self.players[pi].fx.absorption > 0.0,
            // BadOmenMobEffect: in a village (not Peaceful, not a spectator) without a raid at its top omen level it turns into raid omen
            // (600 ticks) and returns false
            // (mob/illager/raid.rs)
            Eff::BadOmen => return self.bad_omen_tick(pi, amp),
            // RaidOmenMobEffect at 1 tick left: createOrExtendRaid at the raid omen position, then false (mob/illager/raid.rs)
            Eff::RaidOmen => return self.raid_omen_tick(pi),
            _ => {}
        }
        true
    }
    /// LivingEntity.tickEffects for a player (in LivingEntity.baseTick, before the item in use). A player's entity random is not modelled:
    /// its particle roll is left out.
    pub fn player_tick_effects(&mut self, pi: usize) {
        let effs: Vec<Eff> = self.players[pi].fx.list.iter().map(|i| i.eff).collect();
        for e in effs {
            let Some(i) = self.players[pi].fx.get(e) else { break };
            if i.remaining() {
                let t = if i.infinite() { self.players[pi].tick_count as i32 } else { i.dur };
                let amp = i.amp;
                if e.should_apply(t, amp) && !self.player_apply_effect(pi, e, amp) {
                    // see mob_tick_effects: the detached instance still counts down, and on a multiple of 600 its update packet goes out
                    // before the iterator fails
                    if let Some(mut x) = self.players[pi].fx.take(e) {
                        self.player_effect_removed(pi, &x);
                        x.count_down();
                        if x.remaining() && x.dur % 600 == 0 { self.send_effect(pi, &x, false); }
                    }
                    break;
                }
            }
            let Some(i) = self.players[pi].fx.get_mut(e) else { break };
            let swapped = i.count_down();
            let (left, i) = (i.remaining(), i.clone());
            if swapped { self.player_effect_updated(pi, &i, true); }
            if !left { if let Some(x) = self.players[pi].fx.take(e) { self.player_effect_removed(pi, &x); } }
            else if i.dur % 600 == 0 { self.player_effect_updated(pi, &i, false); }
        }
        let p = &mut self.players[pi];
        if p.fx.dirty { p.fx.refresh(); }
    }

    // ---- the command ----
    /// A mob of the level by id, taken out of the list while `f` runs on it.
    fn with_mob<R>(&mut self, id: i32, f: impl FnOnce(&mut Server, &mut Mob) -> R) -> Option<R> {
        let i = *self.ents.ix.get(&id)?;
        let mut m = self.ents.mobs.get_mut(i)?.take()?;
        let r = f(self, &mut m);
        self.ents.mobs[i] = Some(m);
        Some(r)
    }
    /// EffectCommands: `give <targets> <effect> [<seconds>|infinite] [<amplifier>] [<hideParticles>]` (seconds x 20, 600 by default; an
    /// instantaneous effect takes the number as ticks, 1 by default) and `clear [<targets>] [<effect>]`, over the players `ts` and the mobs
    /// `mobs` the selector found; the feedback of the single / multiple target and the failures.
    pub fn effect_cmd(&mut self, sub: &str, ts: &[usize], mobs: &[i32], rest: &[String]) -> String {
        let arg = |i: usize| rest.get(i).map(|s| s.as_str()).unwrap_or("");
        let n = ts.len() + mobs.len();
        let who = if let Some(&p) = ts.first() { self.players[p].name.clone() } else { mobs.first().and_then(|&id| self.ents.get(id)).map_or(String::new(), |m| title(m.kind.name())) };
        let effect = |s: &str| Eff::of(s).ok_or_else(|| format!("Can't find element '{}' of type 'minecraft:mob_effect'", if s.contains(':') { s.to_string() } else { format!("minecraft:{}", s) }));
        match sub {
            "give" => {
                let e = match effect(arg(0)) { Ok(e) => e, Err(x) => return x };
                let int = |s: &str, lo: i32, hi: i32| s.parse::<i32>().ok().filter(|v| (lo..=hi).contains(v));
                let (dur, amp, show) = match arg(1) {
                    "" => (if e.instantaneous() { 1 } else { 600 }, 0, true),
                    x => {
                        let k = if x == "infinite" { -1 } else { match int(x, 1, 1000000) { Some(v) => if e.instantaneous() { v } else { v * 20 }, None => return "Invalid integer".into() } };
                        let amp = if arg(2).is_empty() { 0 } else { match int(arg(2), 0, 255) { Some(v) => v, None => return "Invalid integer".into() } };
                        (k, amp, arg(3) != "true")
                    }
                };
                let mut j = 0;
                for &p in ts { if self.player_add_effect(p, Inst::full(e, dur, amp, false, show, show)) { j += 1; } }
                for &id in mobs { if self.with_mob(id, |s, m| s.mob_add_effect(m, Inst::full(e, dur, amp, false, show, show))) == Some(true) { j += 1; } }
                if j == 0 { return "Unable to apply this effect (target is either immune to effects, or has something stronger)".into(); }
                if n == 1 { format!("Applied effect {} to {}", e.def().display, who) } else { format!("Applied effect {} to {} targets", e.def().display, n) }
            }
            "clear" => {
                let one = if arg(0).is_empty() { None } else { match effect(arg(0)) { Ok(e) => Some(e), Err(x) => return x } };
                let mut j = 0;
                for &p in ts { if match one { Some(e) => self.player_remove_effect(p, e), None => self.player_clear_effects(p) } { j += 1; } }
                for &id in mobs { if self.with_mob(id, |s, m| match one { Some(e) => s.mob_remove_effect(m, e), None => s.mob_clear_effects(m) }) == Some(true) { j += 1; } }
                match one {
                    None if j == 0 => "Target has no effects to remove".into(),
                    None => if n == 1 { format!("Removed every effect from {}", who) } else { format!("Removed every effect from {} targets", n) },
                    Some(_) if j == 0 => "Target doesn't have the requested effect".into(),
                    Some(e) => if n == 1 { format!("Removed effect {} from {}", e.def().display, who) } else { format!("Removed effect {} from {} targets", e.def().display, n) },
                }
            }
            _ => "Unknown or incomplete command, see below for error".into(),
        }
    }
}

/// An entity type's display name from its id (zombie -> Zombie, iron_golem -> Iron Golem).
fn title(id: &str) -> String { id.split('_').map(|w| { let mut c = w.chars(); c.next().map_or(String::new(), |f| f.to_uppercase().collect::<String>() + c.as_str()) }).collect::<Vec<_>>().join(" ") }

/// LivingEntity.heal: only a living entity heals (setHealth clamps to the max).
fn heal_mob(m: &mut Mob, f: f32) { if m.hp > 0.0 { let h = m.hp + f; m.set_hp(h); } }

#[cfg(test)]
mod tests {
    use super::super::tests::{cmd, q, world};
    use super::*;

    /// MobEffectInstance.update: a stronger shorter effect takes over and keeps the weaker one hidden; when it runs out the hidden one
    /// returns with what is left of it; a longer one of the same level extends; a shorter weaker one changes nothing.
    #[test]
    fn effect_update_stacks_amplifiers_and_hides_the_longer_weaker() {
        let mut a = Inst::new(Eff::Speed, 400, 0);
        assert!(a.update(&Inst::new(Eff::Speed, 100, 1)));
        assert_eq!((a.amp, a.dur, a.hidden.as_ref().map(|h| (h.amp, h.dur))), (1, 100, Some((0, 400))));
        assert!(!a.update(&Inst::new(Eff::Speed, 50, 0)));
        assert!(a.update(&Inst::new(Eff::Speed, 200, 1)));
        assert_eq!((a.amp, a.dur), (1, 200));
        // a weaker longer one goes under the hidden chain (the hidden 0 extends to 1000)
        assert!(!a.update(&Inst::new(Eff::Speed, 1000, 0)));
        assert_eq!(a.hidden.as_ref().map(|h| h.dur), Some(1000));
        for _ in 0..199 { assert!(!a.count_down()); }
        assert!(a.count_down());
        assert_eq!((a.amp, a.dur, a.hidden.is_none()), (0, 800, true));
        // an infinite one is never shorter; an infinite newcomer of the same level replaces a finite one
        let mut b = Inst::new(Eff::Speed, 100, 0);
        assert!(b.update(&Inst::new(Eff::Speed, -1, 0)));
        assert!(b.infinite());
        b.count_down();
        assert_eq!(b.dur, -1);
        // the ambient flag only goes from ambient to not; visible and the icon follow the newcomer
        let mut c = Inst::full(Eff::Speed, 100, 0, true, true, true);
        assert!(c.update(&Inst::full(Eff::Speed, 50, 0, false, false, true)));
        assert_eq!((c.ambient, c.visible, c.dur), (false, false, 100));
        assert_eq!(Inst::new(Eff::Speed, 1, 300).amp, 255);
    }

    /// The registry: 39 effects, ids in order, the modifiers' float amounts.
    #[test]
    fn effect_registry_ids_and_modifiers() {
        assert_eq!((Eff::Speed.id(), Eff::Poison.id(), Eff::BadOmen.id(), Eff::Infested.id()), (0, 18, 30, 38));
        assert_eq!(Eff::of("minecraft:hero_of_the_village"), Some(Eff::HeroOfTheVillage));
        let mut a = Attrs::living();
        a.speed.base = 0.1f32 as f64;
        add_mods(&mut a, Eff::Speed, 1);
        assert_eq!(a.speed.get("minecraft:effect.speed"), Some(0.2f32 as f64 * 2.0));
        assert!((a.speed.value() - 0.1f32 as f64 * (1.0 + 0.2f32 as f64 * 2.0)).abs() < 1e-12);
        remove_mods(&mut a, Eff::Speed);
        assert_eq!(a.speed.value(), 0.1f32 as f64);
        assert!(Eff::Wither.should_apply(40, 0) && !Eff::Wither.should_apply(41, 0) && Eff::Wither.should_apply(20, 1));
        // 25 >> 5 is 0 (every tick); Java's shift by 32 is a shift by 0
        assert!(Eff::Poison.should_apply(7, 5) && !Eff::Poison.should_apply(7, 32) && Eff::Poison.should_apply(25, 32));
        assert!(!can_be_affected(Some(Kind::Spider), Eff::Poison) && !can_be_affected(Some(Kind::Zombie), Eff::Regeneration) && can_be_affected(Some(Kind::Zombie), Eff::Wither));
        assert!(!can_be_affected(Some(Kind::WitherSkeleton), Eff::Wither) && !can_be_affected(Some(Kind::WitherSkeleton), Eff::Poison) && can_be_affected(Some(Kind::Silverfish), Eff::Poison));
    }

    fn joined() -> (Server, usize) {
        let mut s = world();
        q(&mut s, r#"{"op":"join","p":"bot"}"#);
        // past the spawn protection
        for _ in 0..61 { q(&mut s, r#"{"op":"tick"}"#); }
        let pi = s.pidx("bot").unwrap_or(0);
        (s, pi)
    }

    /// Poison hurts 1 every 25 ticks at level 0 and never takes the last point; the packets go to the player.
    #[test]
    fn effect_poison_never_kills() {
        let (mut s, pi) = joined();
        s.players[pi].hp = 3.0;
        s.rules.insert("naturalRegeneration".into(), "false".into());
        let out = cmd(&mut s, "effect give bot poison 30");
        assert_eq!(out, "Applied effect Poison to bot");
        let r = q(&mut s, r#"{"op":"tick"}"#);
        assert!(r.dump().contains("entity_effect"), "{}", r.dump());
        for _ in 0..600 { q(&mut s, r#"{"op":"tick"}"#); }
        assert_eq!(s.players[pi].hp, 1.0);
        assert!(!s.players[pi].dead);
    }

    /// Wither hurts every 40 ticks (20 at level 1) down to death.
    #[test]
    fn effect_wither_kills() {
        let (mut s, pi) = joined();
        s.players[pi].hp = 2.0;
        s.rules.insert("naturalRegeneration".into(), "false".into());
        cmd(&mut s, "effect give bot wither 10 1");
        for _ in 0..41 { q(&mut s, r#"{"op":"tick"}"#); }
        assert!(s.players[pi].dead, "hp {}", s.players[pi].hp);
    }

    /// Regeneration heals one point every 50 >> amplifier ticks of the remaining duration.
    #[test]
    fn effect_regeneration_interval_by_amplifier() {
        for (amp, want) in [(0, 2.0), (1, 4.0), (2, 8.0)] {
            let (mut s, pi) = joined();
            s.rules.insert("naturalRegeneration".into(), "false".into());
            s.players[pi].hp = 10.0;
            s.player_add_effect(pi, Inst::new(Eff::Regeneration, 100, amp));
            for _ in 0..100 { q(&mut s, r#"{"op":"tick"}"#); }
            assert_eq!(s.players[pi].hp, 10.0 + want, "amplifier {}", amp);
            assert!(!s.players[pi].fx.has(Eff::Regeneration));
        }
    }

    /// Instant health heals the living and hurts the undead (6 << amplifier as magic); instant damage the other way round.
    #[test]
    fn effect_instant_health_inverted_for_undead() {
        let (mut s, _) = joined();
        let mut z = s.new_mob(Kind::Zombie, [0.5, 100.0, 0.5], 0.0);
        let mut c = s.new_mob(Kind::Cow, [3.5, 100.0, 0.5], 0.0);
        c.hp = 4.0;
        assert!(s.mob_add_effect(&mut z, Inst::new(Eff::InstantHealth, 1, 0)));
        assert!(s.mob_add_effect(&mut c, Inst::new(Eff::InstantHealth, 1, 0)));
        s.mob_tick_effects(&mut z);
        s.mob_tick_effects(&mut c);
        assert_eq!((z.hp, c.hp), (20.0 - 6.0, 8.0));
        assert!(z.fx.list.is_empty() && c.fx.list.is_empty());
        let mut z2 = s.new_mob(Kind::Zombie, [0.5, 100.0, 0.5], 0.0);
        z2.hp = 10.0;
        s.mob_add_effect(&mut z2, Inst::new(Eff::InstantDamage, 1, 1));
        s.mob_tick_effects(&mut z2);
        assert_eq!(z2.hp, 18.0);
        // the undead refuse regeneration and poison
        assert!(!s.mob_add_effect(&mut z2, Inst::new(Eff::Poison, 100, 0)));
    }

    /// Health boost raises the max health while it lasts and the health is clamped when it goes; speed and strength modify the mob's
    /// attributes; absorption takes damage first.
    #[test]
    fn effect_attribute_modifiers_applied_and_removed() {
        let (mut s, pi) = joined();
        s.player_add_effect(pi, Inst::new(Eff::HealthBoost, 20, 1));
        assert_eq!(s.players[pi].max_hp(), 28.0);
        s.players[pi].hp = 27.0;
        for _ in 0..21 { q(&mut s, r#"{"op":"tick"}"#); }
        assert_eq!((s.players[pi].max_hp(), s.players[pi].hp), (20.0, 20.0));
        let mut z = s.new_mob(Kind::Zombie, [0.5, 100.0, 0.5], 0.0);
        let base = z.a.speed.value();
        s.mob_add_effect(&mut z, Inst::new(Eff::Speed, 3, 0));
        s.mob_add_effect(&mut z, Inst::new(Eff::Strength, 3, 0));
        assert!((z.a.speed.value() - base * (1.0 + 0.2f32 as f64)).abs() < 1e-12);
        assert_eq!(z.a.damage.value(), 6.0);
        for _ in 0..3 { s.mob_tick_effects(&mut z); }
        assert_eq!((z.a.speed.value(), z.a.damage.value()), (base, 3.0));
        s.mob_add_effect(&mut z, Inst::new(Eff::Absorption, 100, 0));
        assert_eq!(z.fx.absorption, 4.0);
        s.mob_hurt(&mut z, 5.0, Src::env("magic"));
        assert_eq!((z.fx.absorption, z.hp), (0.0, 19.0));
        // resistance II takes 40 %
        let mut c = s.new_mob(Kind::Cow, [3.5, 100.0, 0.5], 0.0);
        s.mob_add_effect(&mut c, Inst::new(Eff::Resistance, 100, 1));
        s.mob_hurt(&mut c, 5.0, Src::env("magic"));
        assert_eq!(c.hp, 7.0);
    }

    /// /effect give | clear: seconds x 20, infinite, the amplifier, hideParticles; the messages and failures of EffectCommands.
    #[test]
    fn effect_command_give_and_clear() {
        let (mut s, pi) = joined();
        assert_eq!(cmd(&mut s, "effect give bot speed 10 2 true"), "Applied effect Speed to bot");
        let i = s.players[pi].fx.get(Eff::Speed).cloned().unwrap_or(Inst::new(Eff::Luck, 0, 0));
        assert_eq!((i.dur, i.amp, i.visible), (200, 2, false));
        assert_eq!(cmd(&mut s, "effect give bot speed 5 1 true"), "Unable to apply this effect (target is either immune to effects, or has something stronger)");
        assert_eq!(cmd(&mut s, "effect give bot night_vision infinite"), "Applied effect Night Vision to bot");
        assert!(s.players[pi].fx.get(Eff::NightVision).map_or(false, |i| i.infinite()));
        assert_eq!(cmd(&mut s, "effect give bot minecraft:jump_boost"), "Applied effect Jump Boost to bot");
        assert_eq!(s.players[pi].fx.get(Eff::JumpBoost).map(|i| i.dur), Some(600));
        assert_eq!(cmd(&mut s, "effect clear bot speed"), "Removed effect Speed from bot");
        assert_eq!(cmd(&mut s, "effect clear bot speed"), "Target doesn't have the requested effect");
        let r = cmd(&mut s, "effect clear bot");
        assert_eq!(r, "Removed every effect from bot");
        assert_eq!(cmd(&mut s, "effect clear bot"), "Target has no effects to remove");
        assert!(s.players[pi].fx.list.is_empty());
        // a mob through @e[type=...]
        let z = s.new_mob(Kind::Zombie, [0.5, 100.0, 0.5], 0.0);
        let id = z.id;
        s.add_mob(z);
        assert_eq!(cmd(&mut s, "effect give @e[type=zombie] glowing 5"), "Applied effect Glowing to Zombie");
        assert!(s.ents.get(id).map_or(false, |m| m.fx.has(Eff::Glowing)));
        assert_eq!(cmd(&mut s, "effect give @e[type=zombie] regeneration 5"), "Unable to apply this effect (target is either immune to effects, or has something stronger)");
    }

    /// A mob's tick: the effect counts down in baseTick and the glowing flag reaches the shared flags.
    #[test]
    fn effect_mob_tick_counts_down_and_sets_the_flags() {
        let (mut s, _) = joined();
        let mut c = s.new_mob(Kind::Cow, [0.5, 100.0, 0.5], 0.0);
        s.mob_add_effect(&mut c, Inst::new(Eff::Glowing, 2, 0));
        s.mob_tick_effects(&mut c);
        assert_eq!((c.fx.shared_flags(), c.fx.get(Eff::Glowing).map(|i| i.dur)), (64, Some(1)));
        s.mob_tick_effects(&mut c);
        s.mob_tick_effects(&mut c);
        assert_eq!(c.fx.shared_flags(), 0);
    }
}

//! The horse family as vanilla 1.21.1 runs it (unit U2, docs/proposed/fabric-engine/unit-U2.md):
//!   AbstractHorse:  the flags (tame 2, saddle 4, bred 8, eating 16, standing 32, mouth 64), temper and taming (RunAroundLikeCrazyGoal:
//!                   1 in adjustedTickDelay(50), nextInt(maxTemper) < temper tames, else +5, the rider thrown off, makeMad, event 6),
//!                   handleEating (the foods' heal, growth and temper; golden carrots and apples put a tame adult in love), mobInteract
//!                   (the inventory screen when sneaking, saddles, body armour, riding), doPlayerRide, the eating / mouth / standing / tail
//!                   counters and their random draws (aiStep: tail 1 in 200, heal 1 in 900, grass 1 in 300), RandomStandGoal, hurt's
//!                   1 in 3 rearing, causeFallDamage on the passengers too, the riding (getRiddenInput, tickRidden, getControllingPassenger,
//!                   handleStartJump from the jump bar), isImmobile, the passenger point with the standing offset, the dismount spots,
//!                   breeding (canParent, setOffspringAttributes with createOffspringAttribute), finalizeSpawn (randomizeAttributes:
//!                   generateMaxHealth, generateSpeed, generateJumpStrength; AgeableMobGroupData 0.2), followMommy, dropEquipment.
//!   Horse:          Variant and Markings (finalizeSpawn's HorseGroupData), getBreedOffspring (a mule with a donkey, else the 9 / 5 draws
//!                   of the coat), horse armour (AnimalArmorItem EQUESTRIAN: the armour attribute).
//!   Donkey, Mule:   AbstractChestedHorse (the chest: equipChest, inventory columns 5, ChestedHorse and Items saved); a donkey and a horse
//!                   make a mule; mules do not breed.
//!   SkeletonHorse, ZombieHorse: untamed ones refuse every interaction; the trap's lightning (SkeletonTrapGoal) needs lightning: // UNIT
//!                   lightning; the trap's 18000-tick timeout is kept.
//!   llama.rs:       Llama and TraderLlama. camel.rs: Camel and CamelAi.
//! Leads: mob/leash.rs, the HorseInventoryMenu: menu.rs (unit U14). Not modelled: the body armour's equipment packet.
pub mod camel;
pub mod llama;
pub mod menu;
#[cfg(test)]
mod tests;

use super::super::items::{Item, Slot};
use super::goals::{self, reduced, Cond, MOVE, LOOK, TARGET, G};
use super::{bb_of, collides, Kind, Mob, Server, Src};
use crate::json::J;

pub const TAME: u8 = 2;
pub const SADDLE: u8 = 4;
pub const BRED: u8 = 8;
pub const EATING: u8 = 16;
pub const STANDING: u8 = 32;
pub const MOUTH: u8 = 64;

/// AbstractHorse (and its kinds') state.
#[derive(Clone, Debug, Default)]
pub struct Hb {
    /// DATA_ID_FLAGS.
    pub flags: u8,
    pub temper: i32,
    /// The owner's UUID (the player's entity id stands for it).
    pub owner: Option<i32>,
    /// The SimpleContainer: slot 0 the saddle, then 3 x inventoryColumns chest slots.
    pub inv: Vec<Slot>,
    /// EquipmentSlot.BODY: horse armour or a llama's carpet.
    pub body: Slot,
    pub eating_counter: i32, pub mouth_counter: i32, pub stand_counter: i32, pub tail_counter: i32, pub sprint_counter: i32,
    pub is_jumping: bool, pub jump_pending: f32, pub allow_stand_sliding: bool,
    pub eat_anim: f32, pub eat_anim_o: f32, pub stand_anim: f32, pub stand_anim_o: f32, pub mouth_anim: f32, pub mouth_anim_o: f32,
    /// Horse.DATA_ID_TYPE_VARIANT (variant | markings << 8), Llama.DATA_VARIANT_ID.
    pub variant: i32,
    /// AbstractChestedHorse.DATA_ID_CHEST.
    pub chest: bool,
    /// Llama.DATA_STRENGTH_ID, didSpit, caravanHead / caravanTail.
    pub strength: i32, pub did_spit: bool, pub caravan_head: Option<i32>, pub caravan_tail: Option<i32>,
    /// TraderLlama.despawnDelay; SkeletonHorse isTrap and trapTime.
    pub despawn_delay: i32, pub trap: bool, pub trap_time: i32,
    /// Camel: DASH, LAST_POSE_CHANGE_TICK, dashCooldown.
    pub dash: bool, pub last_pose: i64, pub dash_cooldown: i32,
    /// The game time at the camel's last tick (its pose clock reads it).
    pub now: i64,
}
impl Hb {
    pub fn flag(&self, f: u8) -> bool { self.flags & f != 0 }
}
fn hb(m: &Mob) -> &Hb { m.hb.as_deref().unwrap_or(&NO_HB) }
static NO_HB: Hb = Hb { flags: 0, temper: 0, owner: None, inv: Vec::new(), body: None, eating_counter: 0, mouth_counter: 0, stand_counter: 0, tail_counter: 0, sprint_counter: 0,
    is_jumping: false, jump_pending: 0.0, allow_stand_sliding: false, eat_anim: 0.0, eat_anim_o: 0.0, stand_anim: 0.0, stand_anim_o: 0.0, mouth_anim: 0.0, mouth_anim_o: 0.0,
    variant: 0, chest: false, strength: 0, did_spit: false, caravan_head: None, caravan_tail: None, despawn_delay: 0, trap: false, trap_time: 0, dash: false, last_pose: 0, dash_cooldown: 0, now: 0 };
/// AbstractHorse.setFlag.
pub fn set_flag(m: &mut Mob, f: u8, on: bool) {
    let Some(h) = m.hb.as_mut() else { return };
    let n = if on { h.flags | f } else { h.flags & !f };
    if n != h.flags { h.flags = n; m.dirty.own = true; }
}
pub fn flag(m: &Mob, f: u8) -> bool { hb(m).flag(f) }
/// isTamed (Camel always).
/// SkeletonHorse.isTrap.
pub fn hb_trap(m: &Mob) -> bool { m.hb.as_ref().map_or(false, |h| h.trap) }
pub fn tamed(m: &Mob) -> bool { m.kind == Kind::Camel || flag(m, TAME) }
pub fn saddled(m: &Mob) -> bool { flag(m, SADDLE) }
pub fn chested(k: Kind) -> bool { matches!(k, Kind::Donkey | Kind::Mule | Kind::Llama | Kind::TraderLlama) }
pub fn llama(k: Kind) -> bool { matches!(k, Kind::Llama | Kind::TraderLlama) }
/// Saddleable.isSaddleable: AbstractHorse alive, adult, tame (Llama never; Camel always tame).
pub fn saddleable(m: &Mob) -> bool { !llama(m.kind) && m.alive() && !m.baby && tamed(m) }
/// AbstractHorse.syncSaddleToClients: the saddle flag follows slot 0.
pub fn sync_saddle(m: &mut Mob) { let s = hb(m).inv.first().map_or(false, |x| x.is_some()); set_flag(m, SADDLE, s); }
/// AbstractHorse.canPerformRearing (Llama, Camel: false).
pub fn can_rear(k: Kind) -> bool { !llama(k) && k != Kind::Camel }
/// getMaxTemper: 100, Llama 30.
pub fn max_temper(k: Kind) -> i32 { if llama(k) { 30 } else { 100 } }
/// getInventoryColumns: a chest 5 (Llama: its strength), else 0.
pub fn columns(m: &Mob) -> usize { let h = hb(m); if !h.chest || !chested(m.kind) { 0 } else if llama(m.kind) { h.strength.clamp(0, 5) as usize } else { 5 } }
/// PlayerRideableJumping.canJump: saddled (Camel: and not refusing to move).
pub fn can_jump(m: &Mob) -> bool { saddled(m) && !(m.kind == Kind::Camel && camel::refuse_to_move(m)) }
/// Mob.getAmbientSoundInterval: AbstractHorse 400.
pub fn ambient_interval(_k: Kind) -> i32 { 400 }
/// Mob.getMaxSpawnClusterSize: AbstractHorse 6, the others 4.
pub fn max_spawn_cluster(k: Kind) -> i32 { if k.family() == super::Fam::Horse { 6 } else { 4 } }
/// LivingEntity.isImmobile of the kinds: AbstractHorse (dead, ridden and saddled) or eating or standing; Llama dead or eating.
pub fn immobile(m: &Mob) -> bool {
    if m.hb.is_none() { return false; }
    if llama(m.kind) { return flag(m, EATING); }
    flag(m, EATING) || flag(m, STANDING)
}
/// Camel.travel: a sitting camel (or one changing pose) on the ground keeps only its vertical motion.
pub fn refuse_travel(m: &Mob) -> bool { m.kind == Kind::Camel && camel::refuse_to_move(m) && m.ground }
/// The horse armours' armour (AnimalArmorItem with the materials' BODY defence).
fn horse_armor(id: &str) -> Option<f64> { match id { "leather_horse_armor" => Some(3.0), "iron_horse_armor" => Some(5.0), "golden_horse_armor" => Some(7.0), "diamond_horse_armor" => Some(11.0), _ => None } }
/// isBodyArmorItem: Horse's equestrian armour, Llama's carpets.
pub fn body_item_ok(k: Kind, id: &str) -> bool { match k { Kind::Horse => horse_armor(id).is_some(), Kind::Llama | Kind::TraderLlama => id.ends_with("_carpet") && id != "moss_carpet", _ => false } }
/// AbstractHorse.generateMaxHealth / generateJumpStrength / generateSpeed at their extremes (the float constants as Java keeps them).
const MIN_HEALTH: f64 = 15.0; const MAX_HEALTH: f64 = 30.0;
fn min_jump() -> f64 { (0.4f32 as f64) as f32 as f64 } fn max_jump() -> f64 { (0.4f32 as f64 + 0.6) as f32 as f64 }
fn min_speed() -> f64 { (0.45f32 as f64 * 0.25) as f32 as f64 } fn max_speed() -> f64 { ((0.45f32 as f64 + 0.9) * 0.25) as f32 as f64 }
/// AbstractHorse.createOffspringAttribute.
pub fn offspring_attribute(d: f64, e: f64, f: f64, g: f64, r: &mut crate::jrand::JRandom) -> f64 {
    let d = d.clamp(f, g); let e = e.clamp(f, g);
    let h = 0.15 * (g - f);
    let i = (d - e).abs() + h * 2.0;
    let j = (d + e) / 2.0;
    let k = (r.next_double() + r.next_double() + r.next_double()) / 3.0 - 0.5;
    let l = j + i * k;
    if l > g { g - (l - g) } else if l < f { f + (f - l) } else { l }
}

/// The goals of the family's kinds that goals.rs does not have.
#[derive(Clone, Debug)]
pub enum HG {
    /// RunAroundLikeCrazyGoal (speed, the position).
    RunAround { speed: f64, pos: [f64; 3] },
    /// RandomStandGoal.
    Stand { next: i32 },
    /// LlamaFollowCaravanGoal (speedModifier, distCheckCounter).
    Caravan { speed: f64, dist_check: i32 },
    /// RangedAttackGoal (speed, attackIntervalMin, attackIntervalMax, attackRadius; target, seeTime, attackTime).
    Ranged { speed: f64, min: i32, max: i32, radius: f32, target: Option<i32>, see: i32, attack: i32 },
    /// Llama.LlamaHurtByTargetGoal: HurtByTargetGoal that stops after a spit.
    LlamaHurtBy(Box<G>),
    /// Llama.LlamaAttackWolfGoal: NearestAttackableTargetGoal<Wolf> (interval 16); the llama registers the pet family's goal now (pet/mod.rs
    /// llama_attack_wolf), this one is kept for its draw only.
    AttackWolf,
    /// TraderLlama.TraderLlamaDefendWanderingTraderGoal (TargetGoal, mustSee false): the trader's last attacker, once per hurt timestamp.
    DefendTrader { t: goals::Tgt, ts: i32, who: Option<i32> },
    /// SkeletonHorse's SkeletonTrapGoal (mob/lightning.rs).
    SkeletonTrap,
}
impl HG {
    pub fn flags(&self) -> u8 { match self { HG::RunAround { .. } | HG::Caravan { .. } => MOVE, HG::Ranged { .. } => MOVE | LOOK, HG::Stand { .. } | HG::SkeletonTrap => 0, HG::LlamaHurtBy(_) | HG::AttackWolf | HG::DefendTrader { .. } => TARGET } }
    pub fn every_tick(&self) -> bool { matches!(self, HG::Ranged { .. }) }
    pub fn can_use(&mut self, srv: &mut Server, m: &mut Mob) -> bool {
        match self {
            HG::RunAround { pos, .. } => {
                if tamed(m) || srv.passengers_of(m.id).is_empty() { return false; }
                match goals::default_random_pos(srv, m, 5, 4) { Some(p) => { *pos = p; true } None => false }
            }
            HG::Stand { next } => {
                *next += 1;
                if *next > 0 && m.rng.next_int_b(1000) < *next { *next = -ambient_interval(m.kind); return !immobile(m) && m.rng.next_int_b(10) == 0; }
                false
            }
            HG::Caravan { .. } => llama::caravan_can_use(srv, m),
            HG::Ranged { target, .. } => { *target = m.target.filter(|t| srv.liv(*t).map_or(false, |l| l.alive)); target.is_some() }
            HG::LlamaHurtBy(g) => goals::goal_can_use(srv, m, g),
            HG::AttackWolf => { let _ = m.rng.next_int_b(reduced(16)) != 0; false }
            HG::DefendTrader { t, ts, who } => {
                let Some(tr) = srv.leashed_to_trader(m) else { return false };
                let Some((by, i)) = srv.ents.get(tr).map(|x| (x.hurt_by, x.hurt_by_ts)) else { return false };
                *who = by;
                let Some(l) = by.and_then(|b| srv.liv(b)) else { return false };
                i != *ts && goals::can_attack(srv, m, t, &l, &Cond::combat(-1.0))
            }
            HG::SkeletonTrap => srv.skeleton_trap_can_use(m),
        }
    }
    pub fn can_continue(&mut self, srv: &mut Server, m: &mut Mob) -> bool {
        match self {
            HG::RunAround { .. } => !tamed(m) && !m.nav.is_done() && !srv.passengers_of(m.id).is_empty(),
            HG::Stand { .. } => false,
            HG::Caravan { speed, dist_check } => llama::caravan_continue(srv, m, speed, dist_check),
            HG::Ranged { target, .. } => {
                // RangedAttackGoal.canContinueToUse: canUse, or the old target alive while the path runs
                let t = *target;
                *target = m.target.filter(|x| srv.liv(*x).map_or(false, |l| l.alive));
                target.is_some() || (t.and_then(|t| srv.liv(t)).map_or(false, |l| l.alive) && !m.nav.is_done())
            }
            HG::LlamaHurtBy(g) => {
                if let Some(h) = m.hb.as_mut() { if h.did_spit { h.did_spit = false; return false; } }
                goals::goal_continue(srv, m, g)
            }
            HG::AttackWolf => false,
            HG::DefendTrader { t, .. } => goals::target_continue(srv, m, t),
            HG::SkeletonTrap => srv.skeleton_trap_can_use(m),
        }
    }
    pub fn start(&mut self, srv: &mut Server, m: &mut Mob) {
        match self {
            HG::RunAround { speed, pos } => { let (p, s) = (*pos, *speed); srv.move_to_pos(m, p, s); }
            HG::Stand { .. } => { srv.stand_if_possible(m); /* playStandSound: Entity.playSound, no draw */ }
            HG::LlamaHurtBy(g) => goals::goal_start(srv, m, g),
            HG::DefendTrader { t, ts, who } => {
                m.target = *who; t.target_mob = *who;
                if let Some(tr) = srv.leashed_to_trader(m) { *ts = srv.ents.get(tr).map_or(0, |x| x.hurt_by_ts); }
                t.reach_cache = 0; t.reach_cache_time = 0; t.unseen = 0;
            }
            _ => {}
        }
    }
    pub fn stop(&mut self, srv: &mut Server, m: &mut Mob) {
        match self {
            HG::Caravan { speed, .. } => { llama::leave_caravan(srv, m); *speed = 2.1; }
            HG::Ranged { target, see, attack, .. } => { *target = None; *see = 0; *attack = -1; }
            HG::LlamaHurtBy(g) => goals::goal_stop(srv, m, g),
            _ => {}
        }
    }
    pub fn tick(&mut self, srv: &mut Server, m: &mut Mob) {
        match self {
            HG::RunAround { .. } => srv.run_around_tick(m),
            HG::Caravan { speed, .. } => llama::caravan_tick(srv, m, *speed),
            HG::Ranged { speed, min, max, radius, target, see, attack } => llama::ranged_tick(srv, m, *speed, *min, *max, *radius, *target, see, attack),
            HG::LlamaHurtBy(g) => goals::goal_tick(srv, m, g),
            HG::SkeletonTrap => srv.skeleton_trap_tick(m),
            _ => {}
        }
    }
}

/// AbstractHorse.registerGoals + addBehaviourGoals, Llama's and TraderLlama's registerGoals, Camel's brain; the inventory.
pub fn register(srv: &mut Server, m: &mut Mob) {
    let mut h = Hb::default();
    h.inv = vec![None; 1];
    m.hb = Some(Box::new(h));
    // Animal's constructor: the fire maluses
    use super::blocks::Pt;
    m.malus[Pt::DangerFire as usize] = Some(16.0);
    m.malus[Pt::DamageFire as usize] = Some(-1.0);
    let look = || G::LookAt { dist: 6.0, prob: 0.02, at: None, time: 0 };
    let rl = || G::RandomLook { rx: 0.0, rz: 0.0, time: 0 };
    let stroll = |s: f64| G::Stroll { speed: s, interval: 120, prob: 0.001, want: [0.0; 3], force: false };
    let tempt = |s: f64, items: &'static [&'static str]| G::Tempt { speed: s, items, player: None, calm: 0, p: [0.0; 3], rot: [0.0; 2] };
    let parent = |s: f64| G::FollowParent { speed: s, parent: None, recalc: 0 };
    let breed = || G::Breed { speed: 1.0, partner: None, love: 0 };
    match m.kind {
        Kind::Camel => camel::init(srv, m),
        Kind::Llama | Kind::TraderLlama => {
            let g = &mut m.goals;
            g.add(0, G::Float); g.add(1, G::Horse(HG::RunAround { speed: 1.2, pos: [0.0; 3] })); g.add(2, G::Horse(HG::Caravan { speed: 2.1, dist_check: 0 }));
            g.add(3, G::Horse(HG::Ranged { speed: 1.25, min: 40, max: 40, radius: 20.0, target: None, see: 0, attack: -1 })); g.add(3, G::Panic { speed: 1.2, pos: [0.0; 3] });
            g.add(4, breed()); g.add(5, tempt(1.25, &["hay_block"])); g.add(6, parent(1.0)); g.add(7, stroll(0.7)); g.add(8, look()); g.add(9, rl());
            let hurt = G::HurtBy { t: goals::Tgt { must_see: true, unseen_memory: 60, ..goals::Tgt::default() }, ts: 0, alert: false };
            m.targets.add(1, G::Horse(HG::LlamaHurtBy(Box::new(hurt)))); m.targets.add(2, G::Pet(super::pet::llama_attack_wolf()));
            if m.kind == Kind::TraderLlama { m.goals.add(1, G::Panic { speed: 2.0, pos: [0.0; 3] }); m.targets.add(1, G::Horse(HG::DefendTrader { t: goals::Tgt::default(), ts: 0, who: None })); if let Some(h) = m.hb.as_mut() { h.despawn_delay = 47999; } }
        }
        k => {
            let g = &mut m.goals;
            g.add(1, G::Panic { speed: 1.2, pos: [0.0; 3] }); g.add(1, G::Horse(HG::RunAround { speed: 1.2, pos: [0.0; 3] })); g.add(2, breed());
            g.add(4, parent(1.0)); g.add(6, stroll(0.7)); g.add(7, look()); g.add(8, rl());
            g.add(9, G::Horse(HG::Stand { next: -ambient_interval(k) }));
            // addBehaviourGoals (SkeletonHorse and ZombieHorse: none)
            if !matches!(k, Kind::SkeletonHorse | Kind::ZombieHorse) { g.add(0, G::Float); g.add(3, tempt(1.25, &["golden_carrot", "golden_apple", "enchanted_golden_apple"])); }
        }
    }
}

/// The entity data of the kinds: AgeableMob 16, AbstractHorse.DATA_ID_FLAGS 17, Horse variant 18 / AbstractChestedHorse chest 18, Llama
/// strength 19 and variant 20, Camel DASH 18 and LAST_POSE_CHANGE_TICK 19 (and the pose 6 while sitting).
pub fn meta(m: &Mob, all: bool) -> Vec<J> {
    let e = |k: i64, t: &str, v: J| J::Arr(vec![J::n(k as f64), J::st(t), v]);
    let h = hb(m);
    let mut out = vec![];
    if all && m.baby || !all { out.push(e(16, "boolean", J::Bool(m.baby))); }
    if !all || h.flags != 0 { out.push(e(17, "byte", J::n(h.flags as f64))); }
    match m.kind {
        Kind::Horse => if !all || h.variant != 0 { out.push(e(18, "int", J::n(h.variant as f64))); },
        Kind::Camel => {
            if !all || h.dash { out.push(e(18, "boolean", J::Bool(h.dash))); }
            if !all || h.last_pose != 0 { out.push(e(19, "long", J::n(h.last_pose as f64))); }
            let sit = camel::sitting(m);
            if !all || sit { out.push(e(6, "pose", J::n(if sit { 10.0 } else { 0.0 }))); }
        }
        k if chested(k) => {
            if !all || h.chest { out.push(e(18, "boolean", J::Bool(h.chest))); }
            if llama(k) { if !all || h.strength != 0 { out.push(e(19, "int", J::n(h.strength as f64))); } if !all || h.variant != 0 { out.push(e(20, "int", J::n(h.variant as f64))); } }
        }
        _ => {}
    }
    out
}
/// AbstractHorse.canMate of the kinds (Horse with Horse or Donkey, Donkey with Donkey or Horse, Llama with Llama or TraderLlama, Camel
/// with Camel; Mule, SkeletonHorse, ZombieHorse never), each through canParent.
pub fn can_mate(srv: &Server, m: &Mob, o: &Mob) -> bool {
    let ok = match m.kind {
        Kind::Horse | Kind::Donkey => matches!(o.kind, Kind::Horse | Kind::Donkey),
        Kind::Llama | Kind::TraderLlama => llama(o.kind),
        Kind::Camel => o.kind == Kind::Camel,
        _ => false,
    };
    ok && can_parent(srv, m) && can_parent(srv, o)
}
/// AbstractHorse.canParent: no passengers, not riding, tame, adult, full health, in love.
fn can_parent(srv: &Server, m: &Mob) -> bool {
    srv.passengers_of(m.id).is_empty() && srv.vehicle_id(m.id).is_none() && tamed(m) && !m.baby && m.hp >= m.max_hp() && m.own.in_love > 0
}

impl Server {
    /// The kinds' finalizeSpawn before Mob.finalizeSpawn (the level's random): Horse's variant and markings, Llama's strength and variant,
    /// TraderLlama's event age, Camel's pose tick, then AbstractHorse.randomizeAttributes and AgeableMob's baby roll.
    pub fn horse_finalize(&mut self, m: &mut Mob, reason: &str, group: &mut Option<super::spawn::Group>) {
        use super::spawn::Group;
        let herd_variant = |g: &Option<Group>| if let Some(Group::Herd { variant, .. }) = g { Some(*variant) } else { None };
        match m.kind {
            Kind::Horse => {
                let v = match herd_variant(group) { Some(v) => v, None => { let v = self.s.rt.random.next_int_b(7); *group = Some(Group::Herd { count: 0, baby_chance: 0.05, should_spawn_baby: true, variant: v }); v } };
                let mk = self.s.rt.random.next_int_b(5);
                if let Some(h) = m.hb.as_mut() { h.variant = (v & 0xFF) | (mk << 8 & 0xFF00); }
            }
            Kind::Llama | Kind::TraderLlama => {
                if m.kind == Kind::TraderLlama { if reason == "event" { self.set_age(m, 0); } if group.is_none() { *group = Some(Group::Ageable { count: 0, baby_chance: 0.05, should_spawn_baby: false }); } }
                let r = &mut self.s.rt.random;
                let i = if r.next_float() < 0.04 { 5 } else { 3 };
                let st = 1 + r.next_int_b(i);
                let v = match herd_variant(group) { Some(v) => v, None => { let v = self.s.rt.random.next_int_b(4); *group = Some(Group::Herd { count: 0, baby_chance: 0.05, should_spawn_baby: true, variant: v }); v } };
                if let Some(h) = m.hb.as_mut() { h.strength = st.clamp(1, 5); h.variant = v; }
            }
            Kind::Camel => { let t = self.game_time(); if let Some(h) = m.hb.as_mut() { h.last_pose = (t - 52 - 1).max(0); } }
            _ => {}
        }
        // AbstractHorse.finalizeSpawn: AgeableMobGroupData(0.2) when none, randomizeAttributes
        if group.is_none() { *group = Some(Group::Ageable { count: 0, baby_chance: 0.2, should_spawn_baby: true }); }
        let r = &mut self.s.rt.random;
        match m.kind {
            Kind::Horse => {
                let hp = 15.0 + r.next_int_b(8) as f32 + r.next_int_b(9) as f32;
                let sp = (0.45f32 as f64 + r.next_double() * 0.3 + r.next_double() * 0.3 + r.next_double() * 0.3) * 0.25;
                let jp = 0.4f32 as f64 + r.next_double() * 0.2 + r.next_double() * 0.2 + r.next_double() * 0.2;
                m.a.max_health.base = hp as f64; m.a.speed.base = sp; m.a.jump.base = jp;
                m.a.max_health.touch(); m.a.speed.touch(); m.a.jump.touch();
            }
            Kind::Donkey | Kind::Mule | Kind::Llama | Kind::TraderLlama => { let hp = 15.0 + r.next_int_b(8) as f32 + r.next_int_b(9) as f32; m.a.max_health.base = hp as f64; m.a.max_health.touch(); }
            Kind::SkeletonHorse | Kind::ZombieHorse => { m.a.jump.base = 0.4f32 as f64 + r.next_double() * 0.2 + r.next_double() * 0.2 + r.next_double() * 0.2; m.a.jump.touch(); }
            _ => {}
        }
        // the health stays above the new max health until the tick's refreshDirtyAttributes (mob/mod.rs, unit DT8)
        // AgeableMob.finalizeSpawn
        if let Some(Group::Ageable { count, baby_chance, should_spawn_baby } | Group::Herd { count, baby_chance, should_spawn_baby, .. }) = group {
            let baby = *should_spawn_baby && *count > 0 && self.s.rt.random.next_float() <= *baby_chance;
            *count += 1;
            if baby { self.set_age(m, -24000); }
        }
    }
    /// AbstractHorse.tick after super.tick: the mouth, stand, tail and sprint counters and the animations; Camel.tick.
    pub fn horse_tick_end(&mut self, m: &mut Mob) {
        let Some(h) = m.hb.as_mut() else { return };
        let mut unset = 0u8;
        if h.mouth_counter > 0 { h.mouth_counter += 1; if h.mouth_counter > 30 { h.mouth_counter = 0; unset |= MOUTH; } }
        if h.stand_counter > 0 { h.stand_counter += 1; if h.stand_counter > 20 { h.stand_counter = 0; unset |= STANDING; } }
        if h.tail_counter > 0 { h.tail_counter += 1; if h.tail_counter > 8 { h.tail_counter = 0; } }
        if h.sprint_counter > 0 { h.sprint_counter += 1; if h.sprint_counter > 300 { h.sprint_counter = 0; } }
        if unset & MOUTH != 0 { set_flag(m, MOUTH, false); }
        if unset & STANDING != 0 { set_flag(m, STANDING, false); }
        let (eating, standing, mouth) = (flag(m, EATING), flag(m, STANDING), flag(m, MOUTH));
        let Some(h) = m.hb.as_mut() else { return };
        h.eat_anim_o = h.eat_anim;
        if eating { h.eat_anim = (h.eat_anim + (1.0 - h.eat_anim) * 0.4 + 0.05).min(1.0); } else { h.eat_anim = (h.eat_anim + ((0.0 - h.eat_anim) * 0.4 - 0.05)).max(0.0); }
        h.stand_anim_o = h.stand_anim;
        if standing {
            h.eat_anim = 0.0; h.eat_anim_o = h.eat_anim;
            h.stand_anim = (h.stand_anim + (1.0 - h.stand_anim) * 0.4 + 0.05).min(1.0);
        } else {
            h.allow_stand_sliding = false;
            h.stand_anim = (h.stand_anim + ((0.8 * h.stand_anim * h.stand_anim * h.stand_anim - h.stand_anim) * 0.6 - 0.05)).max(0.0);
        }
        h.mouth_anim_o = h.mouth_anim;
        if mouth { h.mouth_anim = (h.mouth_anim + (1.0 - h.mouth_anim) * 0.7 + 0.05).min(1.0); } else { h.mouth_anim = (h.mouth_anim + ((0.0 - h.mouth_anim) * 0.7 - 0.05)).max(0.0); }
        if m.kind == Kind::Camel { self.camel_tick_end(m); }
    }
    /// AbstractHorse.aiStep before super.aiStep: the tail, 1 in 200.
    pub fn horse_ai_step_pre(&mut self, m: &mut Mob) { let t = self.game_time(); if let Some(h) = m.hb.as_mut() { h.now = t; } if m.rng.next_int_b(200) == 0 { if let Some(h) = m.hb.as_mut() { h.tail_counter = 1; } } }
    /// AbstractHorse.aiStep after super.aiStep: heal 1 in 900, grass eating (1 in 300 over a grass block, 50 ticks), followMommy; then
    /// TraderLlama.maybeDespawn and SkeletonHorse's trap timeout.
    pub fn horse_ai_step_post(&mut self, m: &mut Mob) {
        if !m.alive() { return; }
        if m.rng.next_int_b(900) == 0 && m.death_time == 0 { let h = m.hp; if h > 0.0 { m.set_hp(h + 1.0); } }
        if !llama(m.kind) {
            let ridden = !self.passengers_of(m.id).is_empty();
            if !flag(m, EATING) && !ridden && m.rng.next_int_b(300) == 0 {
                let c = m.cell();
                if self.s.name(c[0], c[1] - 1, c[2]) == "grass_block" { set_flag(m, EATING, true); }
            }
            if flag(m, EATING) { let done = m.hb.as_mut().map_or(false, |h| { h.eating_counter += 1; if h.eating_counter > 50 { h.eating_counter = 0; true } else { false } }); if done { set_flag(m, EATING, false); } }
        }
        // followMommy (Llama: only outside a caravan): the path is made and dropped (Navigation.createPath)
        let in_caravan = hb(m).caravan_head.is_some();
        if flag(m, BRED) && m.baby && !flag(m, EATING) && !(llama(m.kind) && in_caravan) {
            let b = m.bb();
            let q = [b[0] - 16.0, b[1] - 16.0, b[2] - 16.0, b[3] + 16.0, b[4] + 16.0, b[5] + 16.0];
            let c = Cond { los: false, ..Cond::non_combat(16.0) };
            let mut best: Option<(f64, super::Liv)> = None;
            for l in self.entities_in(q, Some(m.id)) {
                if !self.ents.get(l.id).map_or(false, |o| o.hb.is_some() && flag(o, BRED)) || !self.cond_test(m, &c, &l) { continue; }
                let d = super::dist2(l.pos, m.pos);
                if best.as_ref().map_or(true, |b| d < b.0) { best = Some((d, l)); }
            }
            if let Some((d, l)) = best { if d > 4.0 { let _ = self.create_path_entity(m, &l, 0); } }
        }
        if m.kind == Kind::TraderLlama { self.trader_llama_despawn(m); }
        if m.kind == Kind::SkeletonHorse { if let Some(h) = m.hb.as_mut() { if h.trap { let t = h.trap_time; h.trap_time += 1; if t >= 18000 { m.removed = true; } } } }
    }
    /// AbstractHorse.standIfPossible.
    pub fn stand_if_possible(&mut self, m: &mut Mob) {
        if !can_rear(m.kind) { return; }
        if let Some(h) = m.hb.as_mut() { h.stand_counter = 1; }
        set_flag(m, EATING, false); set_flag(m, STANDING, true);
    }
    /// AbstractHorse.makeMad: rear and the angry sound (makeSound: the voice pitch's two draws when the kind has one).
    fn make_mad(&mut self, m: &mut Mob) {
        if flag(m, STANDING) { return; }
        self.stand_if_possible(m);
        if matches!(m.kind, Kind::Horse | Kind::Donkey | Kind::Mule | Kind::Llama | Kind::TraderLlama) { m.voice(); }
    }
    /// AbstractHorse.tameWithName: the owner, the tame flag, entity event 7.
    pub fn tame_with_name(&mut self, m: &mut Mob, player: i32) {
        if let Some(h) = m.hb.as_mut() { h.owner = Some(player); }
        set_flag(m, TAME, true);
        self.ents.ev.push(super::track::Ev::Status(m.id, 7));
    }
    /// RunAroundLikeCrazyGoal.tick.
    fn run_around_tick(&mut self, m: &mut Mob) {
        if tamed(m) || m.rng.next_int_b(reduced(50)) != 0 { return; }
        let Some(&first) = self.passengers_of(m.id).first() else { return };
        if self.players.iter().any(|p| p.eid == first) {
            let (i, j) = (hb(m).temper, max_temper(m.kind));
            if j > 0 && m.rng.next_int_b(j) < i { self.tame_with_name(m, first); return; }
            self.modify_temper(m, 5);
        }
        self.eject_passengers(m.id);
        self.make_mad(m);
        self.ents.ev.push(super::track::Ev::Status(m.id, 6));
    }
    pub fn modify_temper(&mut self, m: &mut Mob, i: i32) { let mx = max_temper(m.kind); if let Some(h) = m.hb.as_mut() { h.temper = (h.temper + i).clamp(0, mx); } }
    /// AbstractHorse.hurt after a hit that counted: 1 in 3 it rears.
    pub fn horse_hurt(&mut self, m: &mut Mob) { if m.rng.next_int_b(3) == 0 { self.stand_if_possible(m); } }
    /// AbstractHorse.causeFallDamage (Llama: only from 6 blocks): the horse and every passenger take the damage.
    pub fn horse_fall_damage(&mut self, m: &mut Mob, f: f32, g: f32) {
        let h = m.a.safe_fall.value() as f32;
        let i = (((f - h) * g) as f64 * m.a.fall_mult.value()).ceil() as i32;
        if i <= 0 || (llama(m.kind) && f < 6.0) { return; }
        self.mob_hurt(m, i as f32, Src::env("fall"));
        for r in self.all_riders(m.id) {
            match self.players.iter().position(|p| p.eid == r) { Some(pi) => { self.player_hurt(pi, i as f32, Src::env("fall")); } None => { self.hurt_mob_id(r, i as f32, Src::env("fall")); } }
        }
    }
    fn all_riders(&self, v: i32) -> Vec<i32> { let mut out = vec![]; for p in self.passengers_of(v) { out.push(p); out.extend(self.all_riders(p)); } out }
    /// AbstractHorse.handleEating (Llama's and Camel's own): heal, grow, temper, love; eating() opens the mouth and plays the eating sound.
    fn handle_eating(&mut self, pi: usize, m: &mut Mob, held: &str) -> bool {
        if m.kind == Kind::Camel { return self.camel_eating(pi, m, held); }
        let eid = self.players[pi].eid;
        // (heal, growth seconds, temper, puts a tame adult in love)
        let (f, i, j, love) = if llama(m.kind) {
            match held { "wheat" => (2.0, 10, 3, false), "hay_block" => (10.0, 90, 6, true), _ => (0.0, 0, 0, false) }
        } else {
            match held {
                "wheat" => (2.0, 20, 3, false), "sugar" => (1.0, 30, 3, false), "hay_block" => (20.0, 180, 0, false), "apple" => (3.0, 60, 3, false),
                "golden_carrot" => (4.0, 60, 5, true), "golden_apple" | "enchanted_golden_apple" => (10.0, 240, 10, true), _ => (0.0, 0, 0, false),
            }
        };
        let mut bl = false;
        if love && tamed(m) && m.own.age == 0 && m.own.in_love <= 0 { bl = true; self.set_in_love(m, Some(eid)); }
        if m.hp < m.max_hp() && f > 0.0 { let h = m.hp; if h > 0.0 { m.set_hp(h + f); } bl = true; }
        if m.baby && i > 0 { self.age_up(m, i, false); bl = true; }
        if j > 0 && (bl || !tamed(m)) && hb(m).temper < max_temper(m.kind) { self.modify_temper(m, j); bl = true; }
        if bl {
            if llama(m.kind) { let _ = m.rng.next_float(); let _ = m.rng.next_float(); }
            else {
                // eating(): openMouth, then the eating sound's pitch (Horse, Donkey, Mule have one)
                if let Some(h) = m.hb.as_mut() { h.mouth_counter = 1; }
                set_flag(m, MOUTH, true);
                if matches!(m.kind, Kind::Horse | Kind::Donkey | Kind::Mule) { let _ = m.rng.next_float(); let _ = m.rng.next_float(); }
            }
        }
        bl
    }
    /// The kinds' mobInteract (Horse, AbstractChestedHorse, SkeletonHorse / ZombieHorse, AbstractHorse, Camel): true when consumed.
    pub fn horse_interact(&mut self, pi: usize, m: &mut Mob, slot: usize, held: &str) -> bool {
        if m.kind == Kind::Camel { return self.camel_interact(pi, m, slot, held); }
        if matches!(m.kind, Kind::SkeletonHorse | Kind::ZombieHorse) && !tamed(m) { return false; }
        let ridden = !self.passengers_of(m.id).is_empty();
        let sneak = self.players[pi].sneak;
        if matches!(m.kind, Kind::Horse | Kind::Donkey | Kind::Mule | Kind::Llama | Kind::TraderLlama) {
            let bl = !m.baby && tamed(m) && sneak;
            if !ridden && !bl && !held.is_empty() {
                if super::breed::is_food(m.kind, held) { let ok = self.handle_eating(pi, m, held); if ok { self.consume_hand(pi, slot, 1); } return ok; }
                if !tamed(m) { self.make_mad(m); return true; }
                if chested(m.kind) && !hb(m).chest && held == "chest" {
                    if let Some(h) = m.hb.as_mut() { h.chest = true; }
                    m.dirty.own = true;
                    self.consume_hand(pi, slot, 1);
                    resize_inventory(m);
                    return true;
                }
            }
        }
        self.abstract_horse_interact(pi, m, slot, held)
    }
    /// AbstractHorse.mobInteract.
    fn abstract_horse_interact(&mut self, pi: usize, m: &mut Mob, slot: usize, held: &str) -> bool {
        if !self.passengers_of(m.id).is_empty() || m.baby { return self.animal_mob_interact(pi, m, slot, held); }
        if tamed(m) && self.players[pi].sneak { self.horse_open_inventory(pi, m); return true; }
        if !held.is_empty() {
            if held == "saddle" && self.saddle_interact(pi, m, slot) { return true; }
            if body_item_ok(m.kind, held) && hb(m).body.is_none() {
                if let Some(h) = m.hb.as_mut() { h.body = Some(Item::new(held, 1)); }
                set_body_armor(m);
                self.consume_hand(pi, slot, 1);
                return true;
            }
        }
        self.do_player_ride(pi, m);
        true
    }
    /// AbstractHorse.doPlayerRide (TraderLlama: not while leashed to its trader).
    pub fn do_player_ride(&mut self, pi: usize, m: &mut Mob) {
        if m.kind == Kind::TraderLlama && self.leashed_to_trader(m).is_some() { return; }
        set_flag(m, EATING, false); set_flag(m, STANDING, false);
        self.players[pi].yaw = m.yaw as f64; self.players[pi].pitch = m.pitch as f64;
        let eid = self.players[pi].eid;
        self.start_riding(eid, m.id, false);
    }
    /// AbstractHorse.openCustomInventoryScreen: tame and not ridden by another -> ServerPlayer.openHorseInventory (mob/horse/menu.rs).
    pub fn horse_open_inventory(&mut self, pi: usize, m: &mut Mob) {
        let eid = self.players[pi].eid;
        let ok = tamed(m) && (self.passengers_of(m.id).is_empty() || self.passengers_of(m.id).contains(&eid));
        if ok { self.open_horse_inventory(pi, m); }
    }
    /// AbstractHorse.dropEquipment (the inventory, AbstractChestedHorse's chest), the body item (dropped when killed: chance 2).
    pub fn horse_drop_equipment(&mut self, m: &mut Mob) {
        let items: Vec<Item> = hb(m).inv.iter().flatten().cloned().collect();
        for it in items { self.spawn_at_item(m, it, 0.0); }
        if chested(m.kind) && hb(m).chest { self.spawn_at(m, "chest", 1, 0.0); if let Some(h) = m.hb.as_mut() { h.chest = false; } }
        if let Some(b) = m.hb.as_mut().and_then(|h| h.body.take()) { self.spawn_at_item(m, b, 0.0); }
    }
    /// The kinds' getBreedOffspring with setOffspringAttributes (this horse's random).
    pub fn horse_offspring(&mut self, m: &mut Mob, o: &mut Mob) -> Option<Mob> {
        let pos = m.pos;
        let kind = match (m.kind, o.kind) {
            (Kind::Horse, Kind::Donkey) | (Kind::Donkey, Kind::Horse) => Kind::Mule,
            (Kind::Llama, _) => Kind::Llama, (Kind::TraderLlama, _) => Kind::TraderLlama,
            (k, _) => k,
        };
        let mut c = self.new_mob(kind, pos, 0.0);
        if kind == Kind::Horse {
            let (a, b) = (hb(m).variant, hb(o).variant);
            let i = m.rng.next_int_b(9);
            let v = if i < 4 { a & 0xFF } else if i < 8 { b & 0xFF } else { m.rng.next_int_b(7) };
            let j = m.rng.next_int_b(5);
            let mk = if j < 2 { (a & 0xFF00) >> 8 } else if j < 4 { (b & 0xFF00) >> 8 } else { m.rng.next_int_b(5) };
            if let Some(h) = c.hb.as_mut() { h.variant = (v & 0xFF) | (mk << 8 & 0xFF00); }
        }
        if kind != Kind::Camel && !matches!(kind, Kind::SkeletonHorse | Kind::ZombieHorse) {
            c.a.max_health.base = offspring_attribute(m.a.max_health.base, o.a.max_health.base, MIN_HEALTH, MAX_HEALTH, &mut m.rng);
            c.a.jump.base = offspring_attribute(m.a.jump.base, o.a.jump.base, min_jump(), max_jump(), &mut m.rng);
            c.a.speed.base = offspring_attribute(m.a.speed.base, o.a.speed.base, min_speed(), max_speed(), &mut m.rng);
            c.a.max_health.touch(); c.a.jump.touch(); c.a.speed.touch();
            if c.hp > c.max_hp() { let f = c.max_hp(); c.set_hp(f); }
        }
        if llama(kind) {
            let mut i = m.rng.next_int_b(hb(m).strength.max(hb(o).strength).max(1)) + 1;
            if m.rng.next_float() < 0.03 { i += 1; }
            let v = if m.rng.next_int_b(2) != 0 { hb(m).variant } else { hb(o).variant };
            if let Some(h) = c.hb.as_mut() { h.strength = i.clamp(1, 5); h.variant = v; }
        }
        Some(c)
    }
    /// AbstractHorse.getRiddenInput (Camel: none while it refuses to move): the rider's strafe halved, backwards a quarter.
    pub fn horse_ridden_input(&mut self, m: &Mob, pi: usize, _input: [f64; 3]) -> [f64; 3] {
        let h = hb(m);
        if m.kind == Kind::Camel && camel::refuse_to_move(m) { return [0.0; 3]; }
        if m.ground && h.jump_pending == 0.0 && flag(m, STANDING) && !h.allow_stand_sliding { return [0.0; 3]; }
        let inp = self.ents.ride.input.get(&self.players[pi].eid).copied().unwrap_or_default();
        let f = inp.xxa * 0.5;
        let mut g = inp.zza;
        if g <= 0.0 { g *= 0.25; }
        [f as f64, 0.0, g as f64]
    }
    /// AbstractHorse.tickRidden on the server: the rider's look (getRiddenRotation: pitch halved; Camel keeps its own while refusing to
    /// move), the body and head with it; Camel stands up when pushed forward.
    pub fn horse_tick_ridden(&mut self, m: &mut Mob, pi: usize, _inp: [f64; 3]) {
        if !(m.kind == Kind::Camel && camel::refuse_to_move(m)) {
            let (yaw, pitch) = (self.players[pi].yaw as f32, self.players[pi].pitch as f32);
            m.yaw = yaw % 360.0; m.pitch = (pitch * 0.5) % 360.0;
        }
        m.yaw_o = m.yaw; m.body = m.yaw; m.head = m.yaw;
        if m.kind == Kind::Camel {
            let z = self.ents.ride.input.get(&self.players[pi].eid).map_or(0.0, |i| i.zza);
            if z > 0.0 && camel::sitting(m) && !self.camel_in_transition(m) { self.camel_stand_up(m); }
        }
    }
    /// handleStartJump: AbstractHorse rears (allowStandSliding, standIfPossible, the jump sound: no draw); Camel dashes.
    pub fn horse_start_jump(&mut self, m: &mut Mob, _data: i32) {
        if m.kind == Kind::Camel { camel::set_dash(m, true); return; }
        if let Some(h) = m.hb.as_mut() { h.allow_stand_sliding = true; }
        self.stand_if_possible(m);
    }
    /// Camel.canAddPassenger: up to 2 (vanilla's `size() <= 2`).
    pub fn fam_can_add_passenger(&self, v: i32, n: usize) -> Option<bool> { (self.ents.get(v)?.kind == Kind::Camel).then_some(n <= 2) }
    /// getPassengerAttachmentPoint of Pig, Cow, Sheep (EntityType.passengerAttachments, scaled for babies) and of the horse family
    /// (AbstractHorse's standing offset, Llama's default point, Camel's body anchor), turned by the vehicle's yRot.
    pub fn fam_passenger_point(&self, v: i32, rider: i32, ix: usize) -> Option<[f64; 3]> {
        let m = self.ents.get(v)?;
        let y_rot = |p: [f64; 3]| super::ride::y_rot(p, -m.yaw * super::DEG);
        let s = if m.baby { 0.5f32 } else { 1.0 };
        let base = |y: f32, z: f32| [0.0, (y * s) as f64, (z * s) as f64];
        let w = m.kind.dims().1;
        let p = match m.kind {
            Kind::Pig => base(0.86875, 0.0), Kind::Cow => base(1.36875, 0.0), Kind::Sheep => base(1.2375, 0.0),
            Kind::Camel => return Some(self.camel_passenger_point(m, rider, ix)),
            Kind::Llama | Kind::TraderLlama => return Some(y_rot(if m.baby { base(w - 0.8125, -0.3) } else { base(1.37, -0.3) })),
            Kind::Horse => if m.baby { base(w + 0.125, 0.0) } else { base(1.44375, 0.0) },
            Kind::Donkey | Kind::Mule => if m.baby { base(w - 0.15625, 0.0) } else { base(if m.kind == Kind::Donkey { 1.1125 } else { 1.2125 }, 0.0) },
            Kind::SkeletonHorse | Kind::ZombieHorse => base(1.31875, 0.0),
            _ => return None,
        };
        let p = y_rot(p);
        if m.hb.is_none() { return Some(p); }
        // AbstractHorse: + (0, 0.15 x standAnimO x f, -0.7 x standAnimO x f) turned by the yRot
        let (sa, f) = (hb(m).stand_anim_o as f64, s as f64);
        let q = y_rot([0.0, 0.15 * sa * f, -0.7 * sa * f]);
        Some([p[0] + q[0], p[1] + q[1], p[2] + q[2]])
    }
    /// AbstractHorse.getDismountLocationForPassenger: one step out to the rider's right (main arm right: yRot + 90), then the left, each
    /// climbing from the box's bottom to 0.75 above its top; else the horse's position.
    pub fn horse_dismount(&mut self, v: i32, rider: i32) -> Option<[f64; 3]> {
        let m = self.ents.get(v)?;
        let (pos, yaw, w, b) = (m.pos, m.yaw, m.w, m.bb());
        let rw = self.ents.get(rider).map_or(0.6, |r| r.w);
        for side in [90.0f32, -90.0] {
            let e = super::ride::escape_vector(w as f64, rw as f64, yaw + side);
            if let Some(p) = self.dismount_in_direction([pos[0] + e[0], b[1], pos[2] + e[2]], b[4] + 0.75, rider) { return Some(p); }
        }
        Some(pos)
    }
    fn dismount_in_direction(&self, at: [f64; 3], top: f64, rider: i32) -> Option<[f64; 3]> {
        for (w, h) in self.rider_poses(rider) {
            let mut c = [at[0].floor() as i32, at[1].floor() as i32, at[2].floor() as i32];
            loop {
                let fh = self.block_floor_height(c);
                if c[1] as f64 + fh > top { break; }
                if fh.is_finite() && fh < 1.0 {
                    let p = [at[0], c[1] as f64 + fh, at[2]];
                    if !collides(&self.s, &bb_of(p, w, h)) { return Some(p); }
                }
                c[1] += 1;
                if !((c[1] as f64) < top) { break; }
            }
        }
        None
    }
    /// The saved fields: AbstractHorse (EatingHaystack, Bred, Temper, Tame, SaddleItem), Horse Variant, AbstractChestedHorse ChestedHorse
    /// and Items, Llama Strength and Variant, TraderLlama DespawnDelay, SkeletonHorse SkeletonTrap(Time), Camel LastPoseTick; the attributes'
    /// bases (max health, speed, jump strength).
    pub fn read_horse(&mut self, m: &mut Mob, t: &crate::nbt::N) {
        let d = self.d.clone();
        let int = |k: &str| t.get(k).map_or(0, |v| v.int());
        for a in t.get("attributes").map_or(&[][..], |l| l.list()) {
            let base = match a.get("base") { Some(crate::nbt::N::Double(x)) => *x, Some(x) => x.int() as f64, None => continue };
            match a.get("id").map_or("", |x| x.str()).trim_start_matches("minecraft:") {
                "generic.max_health" => m.a.max_health.base = base, "generic.movement_speed" => m.a.speed.base = base, "generic.jump_strength" => m.a.jump.base = base, _ => {}
            }
        }
        if m.kind == Kind::Llama || m.kind == Kind::TraderLlama { if let Some(h) = m.hb.as_mut() { h.strength = (int("Strength") as i32).clamp(1, 5); } }
        let saddle = t.get("SaddleItem").and_then(|e| Item::from_nbt(&crate::serve::saved::to_item_nbt(e), &d)).filter(|i| i.id == "saddle");
        let items: Vec<(usize, Item)> = t.get("Items").map_or(&[][..], |l| l.list()).iter().filter_map(|e| { let s = (e.get("Slot")?.int() & 255) as usize; Item::from_nbt(&crate::serve::saved::to_item_nbt(e), &d).map(|i| (s, i)) }).collect();
        let Some(h) = m.hb.as_mut() else { return };
        h.temper = int("Temper") as i32;
        h.flags = (if int("EatingHaystack") != 0 { EATING } else { 0 }) | (if int("Bred") != 0 { BRED } else { 0 }) | (if int("Tame") != 0 { TAME } else { 0 });
        h.chest = chested(m.kind) && int("ChestedHorse") != 0;
        if matches!(m.kind, Kind::Horse | Kind::Llama | Kind::TraderLlama) { h.variant = int("Variant") as i32; }
        if let Some(v) = t.get("DespawnDelay") { h.despawn_delay = v.int() as i32; }
        let trap = int("SkeletonTrap") != 0; h.trap_time = int("SkeletonTrapTime") as i32;
        if m.kind == Kind::Camel { h.last_pose = int("LastPoseTick"); }
        super::lightning::set_trap(m, trap);
        resize_inventory(m);
        if let Some(h) = m.hb.as_mut() {
            h.inv[0] = saddle;
            let n = h.inv.len();
            for (s, it) in items { if s < n - 1 { h.inv[s + 1] = Some(it); } }
        }
        sync_saddle(m);
        if m.kind == Kind::Camel { camel::refresh_dims(m); }
        m.dirty.own = true;
    }
}
/// AbstractHorse.createInventory: the container sized 1 + 3 x columns, the old items kept in their slots.
pub fn resize_inventory(m: &mut Mob) {
    let n = 1 + 3 * columns(m);
    if let Some(h) = m.hb.as_mut() { h.inv.resize(n, None); h.inv.truncate(n); }
    sync_saddle(m);
}
/// Mob.setBodyArmorItem: the armour attribute of horse armour (its BODY modifier).
fn set_body_armor(m: &mut Mob) {
    let a = hb(m).body.as_ref().and_then(|i| horse_armor(&i.id));
    m.a.armor.remove("body_armor");
    if let Some(v) = a { m.a.armor.set("body_armor", super::attr::Op::Add, v); }
}

//! The bosses and the rest of Fam::End of vanilla 1.21.1 (unit U11, docs/proposed/fabric-engine/unit-U11.md): the wither (wither.rs), the
//! breeze and the wind charges (breeze.rs), the warden and the vibration system (warden.rs, vibration.rs). This file holds the family's
//! state, the goal dispatch, the hurting projectiles they shoot (WitherSkull, BreezeWindCharge, WindCharge as AbstractHurtingProjectile)
//! and the ExplosionDamageCalculator their explosions use (boom.rs `explode_with`).
pub mod breeze;
pub mod vibration;
pub mod warden;
pub mod wither;
#[cfg(test)]
mod tests;

use super::goals::{Tgt, G};
use super::{meets, Kind, Mob, Server, Src};
use crate::jrand::JRandom;
use crate::json::J;

/// The family's own state on a mob (`Mob.boss`).
#[derive(Clone, Debug, Default)]
pub struct Boss {
    // WitherBoss: DATA_ID_INV, DATA_TARGET_A/B/C, xRotHeads, yRotHeads (and the old ones), nextHeadUpdate, idleHeadUpdates, destroyBlocksTick
    pub inv: i32, pub alt: [i32; 3], pub x_heads: [f32; 2], pub y_heads: [f32; 2], pub x_heads_o: [f32; 2], pub y_heads_o: [f32; 2],
    pub next_head: [i32; 2], pub idle_head: [i32; 2], pub destroy_tick: i32,
    /// Entity.isNoGravity as FlyingMoveControl sets it.
    pub no_gravity: bool,
    /// The straight-line stand-in of FlyingPathNavigation: the node wanted and the speed (see the module notes of wither.rs).
    pub fly_to: Option<([f64; 3], f64)>,
    /// ServerBossEvent: the players that see the bar, its progress.
    pub bar: Vec<i32>, pub bar_progress: f32,
    /// The breeze's state (breeze.rs).
    pub br: breeze::Br,
    /// The warden's state (warden.rs).
    pub wd: Option<Box<warden::Wd>>,
}
/// The level's state of the family: the hurting projectiles in flight, the vibration listeners (vibration.rs).
#[derive(Clone, Debug, Default)]
pub struct Store { pub shots: Vec<Shot>, pub vib: vibration::Store }

/// The kind of a hurting projectile.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ShotKind {
    /// WitherSkull (DATA_DANGEROUS).
    Skull { dangerous: bool },
    /// BreezeWindCharge (`breeze`) or the player's WindCharge (noDeflectTicks).
    Wind { breeze: bool, no_deflect: i32 },
}
/// An AbstractHurtingProjectile of the family in flight.
#[derive(Clone, Debug)]
pub struct Shot {
    pub id: i32, pub kind: ShotKind, pub owner: Option<i32>, pub pos: [f64; 3], pub vel: [f64; 3], pub yaw: f32, pub pitch: f32,
    /// accelerationPower, Projectile.leftOwner.
    pub accel: f64, pub left_owner: bool, pub removed: bool, pub rng: JRandom,
}
impl Shot {
    /// The box: the skull 0.3125 cube at the feet; AbstractWindCharge.makeBoundingBox (0.3125 wide and high, 0.15 below the position).
    pub fn bb(&self) -> [f64; 6] {
        let r = 0.3125f32 as f64 / 2.0;
        match self.kind { ShotKind::Skull { .. } => super::bb_of(self.pos, 0.3125, 0.3125), ShotKind::Wind { .. } => [self.pos[0] - r, self.pos[1] - 0.15f32 as f64, self.pos[2] - r, self.pos[0] + r, self.pos[1] - 0.15f32 as f64 + 0.3125f32 as f64, self.pos[2] + r] }
    }
    pub fn name(&self) -> &'static str { match self.kind { ShotKind::Skull { .. } => "wither_skull", ShotKind::Wind { breeze: true, .. } => "breeze_wind_charge", ShotKind::Wind { .. } => "wind_charge" } }
}

/// The ExplosionDamageCalculator of an explosion (the default: blocks by their resistance, entities hurt, knockback x 1).
#[derive(Clone, Copy, Debug)]
pub struct Calc {
    /// SimpleExplosionDamageCalculator.damagesEntities.
    pub damages: bool,
    /// SimpleExplosionDamageCalculator.knockbackMultiplier (None: 1).
    pub kb: Option<f32>,
    /// The immune blocks (BLOCKS_WIND_CHARGE_EXPLOSIONS: barrier, bedrock) at 3600000.
    pub wind: bool,
    /// EntityBasedExplosionDamageCalculator of a dangerous WitherSkull: min(0.8, f) for every block WitherBoss.canDestroy.
    pub dangerous_skull: bool,
    /// The source is a BREEZE_WIND_CHARGE (Explosion.canTriggerBlocks asks mobGriefing).
    pub breeze: bool,
}
impl Default for Calc { fn default() -> Self { Calc { damages: true, kb: None, wind: false, dangerous_skull: false, breeze: false } } }
impl Calc {
    pub fn resistance(&self, name: &str, r: f32) -> f32 {
        if self.wind { return if matches!(name, "barrier" | "bedrock") { 3600000.0 } else { r }; }
        if self.dangerous_skull && wither::can_destroy(name) { return r.min(0.8); }
        r
    }
    /// getKnockbackMultiplier (a flying player's 0 is not modelled: the players' abilities.flying is not kept).
    pub fn knockback(&self, _srv: &Server, _l: &super::Liv) -> f32 { self.kb.unwrap_or(1.0) }
    pub fn can_trigger(&self, srv: &Server) -> bool { if self.breeze { srv.rule("mobGriefing") } else { true } }
}

/// The family's goals (goals.rs `G::Boss`).
#[derive(Clone, Debug)]
pub enum GB {
    /// WitherBoss.WitherDoNothingGoal.
    DoNothing,
    /// RangedAttackGoal(1.0, 40, 20) of the wither: its target, seeTime, attackTime.
    Ranged { target: Option<i32>, see: i32, attack: i32 },
    /// WaterAvoidingRandomFlyingGoal(1.0): the wanted position.
    FlyStroll { want: [f64; 3] },
    /// NearestAttackableTargetGoal<LivingEntity>(0, false, false, LIVING_ENTITY_SELECTOR) of the wither.
    Nearest { t: Tgt, target: Option<i32> },
}
impl GB {
    pub fn flags(&self) -> u8 {
        use super::goals::{JUMP, LOOK, MOVE, TARGET};
        match self { GB::DoNothing => MOVE | JUMP | LOOK, GB::Ranged { .. } => MOVE | LOOK, GB::FlyStroll { .. } => MOVE, GB::Nearest { .. } => TARGET }
    }
    pub fn every_tick(&self) -> bool { matches!(self, GB::Ranged { .. }) }
}
/// The kinds of this file's family that are implemented.
pub fn mine(k: Kind) -> bool { matches!(k, Kind::Wither | Kind::Breeze | Kind::Warden) }
pub fn sv(m: &Mob) -> &Boss { static D: std::sync::OnceLock<Boss> = std::sync::OnceLock::new(); m.boss.as_deref().unwrap_or_else(|| D.get_or_init(Boss::default)) }
pub fn st(m: &mut Mob) -> &mut Boss { m.boss.get_or_insert_with(Box::default) }
/// Entity.isNoGravity (FlyingMoveControl of the wither; the warden never).
pub fn no_gravity(m: &Mob) -> bool { m.boss.as_ref().map_or(false, |b| b.no_gravity) }
/// checkDespawn: the wither never despawns but on peaceful (noActionTime 0).
pub fn never_despawn(m: &Mob) -> bool { m.kind == Kind::Wither }
/// Mob.removeWhenFarAway: the warden's is false (Warden.removeWhenFarAway); None: the default.
pub fn remove_when_far(m: &Mob) -> Option<bool> { if m.kind == Kind::Warden { Some(false) } else { None } }
/// xpReward: the wither 50, the breeze 10, the warden 5.
pub fn xp_reward(k: Kind) -> Option<i32> { match k { Kind::Wither => Some(50), Kind::Breeze => Some(10), Kind::Warden => Some(5), _ => None } }
/// The effects the kind refuses (WitherBoss.addEffect: all; canBeAffected: WITHER).
pub fn refuses_effects(k: Kind) -> bool { k == Kind::Wither }

pub fn register(srv: &mut Server, m: &mut Mob) {
    m.boss = Some(Box::default());
    match m.kind { Kind::Wither => wither::register(srv, m), Kind::Breeze => breeze::register(srv, m), Kind::Warden => warden::register(srv, m), _ => {} }
}
pub fn can_use(srv: &mut Server, m: &mut Mob, g: &mut GB) -> bool { wither::can_use(srv, m, g) }
pub fn can_continue(srv: &mut Server, m: &mut Mob, g: &mut GB) -> bool { wither::can_continue(srv, m, g) }
pub fn start(srv: &mut Server, m: &mut Mob, g: &mut GB) { wither::start(srv, m, g) }
pub fn stop(srv: &mut Server, m: &mut Mob, g: &mut GB) { wither::stop(srv, m, g) }
pub fn tick(srv: &mut Server, m: &mut Mob, g: &mut GB) { wither::tick(srv, m, g) }

impl Server {
    /// The family's aiStep before LivingEntity's (WitherBoss.aiStep's motion; Breeze's none).
    pub fn boss_ai_step_pre(&mut self, m: &mut Mob) { if m.kind == Kind::Wither { self.wither_ai_step_pre(m); } }
    /// The family's aiStep after LivingEntity's (the wither's heads and particle draws).
    pub fn boss_ai_step_post(&mut self, m: &mut Mob) { if m.kind == Kind::Wither { self.wither_ai_step_post(m); } }
    /// customServerAiStep of the family.
    pub fn boss_custom_step(&mut self, m: &mut Mob) {
        match m.kind { Kind::Wither => self.wither_custom_step(m), Kind::Breeze => self.breeze_custom_step(m), Kind::Warden => self.warden_custom_step(m), _ => {} }
    }
    /// The family's tick around LivingEntity.tick (Warden.tick, Breeze.tick); before = true runs before it.
    pub fn boss_tick(&mut self, m: &mut Mob, before: bool) {
        match m.kind { Kind::Warden => self.warden_tick(m, before), Kind::Breeze if !before => self.breeze_tick_post(m), _ => {} }
    }
    /// The family's hurt (WitherBoss.hurt, Breeze.hurt, Warden.hurt): Some(result) when it decided.
    pub fn boss_hurt(&mut self, m: &mut Mob, f: f32, src: Src) -> Option<bool> {
        match m.kind { Kind::Wither => self.wither_hurt(m, f, src), Kind::Breeze => self.breeze_hurt(m, f, src), Kind::Warden => self.warden_hurt(m, f, src), _ => None }
    }
    /// dropCustomDeathLoot of the family (the wither's nether star).
    pub fn boss_death_loot(&mut self, m: &mut Mob) { if m.kind == Kind::Wither { self.spawn_at(m, "nether_star", 1, 0.0); } }
    /// The family's entity data.
    pub fn boss_meta(&self, m: &Mob, all: bool) -> Vec<J> {
        match m.kind { Kind::Wither => wither::meta(m, all), Kind::Warden => warden::meta(m, all), _ => vec![] }
    }
    /// readAdditionalSaveData of the family.
    pub fn boss_read(&mut self, m: &mut Mob, t: &crate::nbt::N) {
        match m.kind { Kind::Wither => { let i = t.get("Invul").map_or(0, |v| v.int() as i32); wither::set_inv(m, i); } Kind::Warden => warden::read(m, t), _ => {} }
    }

    // ---- the hurting projectiles ----
    /// new WitherSkull / WindCharge (AbstractHurtingProjectile(type, x, y, z, direction, level)): at `at`, the direction normalised x
    /// accelerationPower (0.1; the wind charges 0 with their motion set by `shoot`), the owner's rotation.
    pub fn shoot_shot(&mut self, kind: ShotKind, owner: Option<i32>, at: [f64; 3], vel: [f64; 3], yaw: f32, pitch: f32, accel: f64) -> i32 {
        let id = self.next_eid; self.next_eid += 1;
        let rng = self.ents.rng();
        self.ents.boss.shots.push(Shot { id, kind, owner, pos: at, vel, yaw, pitch, accel, left_owner: false, removed: false, rng });
        id
    }
    /// The family's projectiles' ticks (after the entity list), the gone ones leave.
    pub fn tick_shots(&mut self) {
        let mut list = std::mem::take(&mut self.ents.boss.shots);
        for b in list.iter_mut() { if !b.removed { self.shot_tick(b); } }
        let gone: Vec<i32> = list.iter().filter(|b| b.removed).map(|b| b.id).collect();
        list.retain(|b| !b.removed);
        list.extend(std::mem::take(&mut self.ents.boss.shots));
        self.ents.boss.shots = list;
        for id in gone { for v in 0..self.players.len() { self.destroy_for(v, id); } }
    }
    /// AbstractWindCharge.tick (above the build height + 30: the burst) and AbstractHurtingProjectile.tick.
    fn shot_tick(&mut self, b: &mut Shot) {
        if let ShotKind::Wind { .. } = b.kind {
            if b.pos[1].floor() as i32 > crate::tile::MINY + crate::tile::HEIGHT + 30 { let p = b.pos; self.wind_explode(b, p); b.removed = true; return; }
        }
        let owner_gone = b.owner.map_or(false, |o| self.ents.get(o).map_or(false, |m| m.removed));
        if owner_gone || self.s.blk(b.pos[0].floor() as i32, 0, b.pos[2].floor() as i32).is_none() { b.removed = true; return; }
        if !b.left_owner {
            let bb = b.bb();
            let q = expand_inflate(&bb, b.vel, 1.0);
            b.left_owner = !b.owner.and_then(|o| self.liv(o)).map_or(false, |o| meets(&o.bb(), &q));
        }
        // ProjectileUtil.getHitResultOnMoveVector(this, canHitEntity, COLLIDER)
        let from = b.pos;
        let mut to = [from[0] + b.vel[0], from[1] + b.vel[1], from[2] + b.vel[2]];
        let block = super::clip(&self.s, from, to);
        if let Some((p, _)) = block { to = p; }
        let q = expand_inflate(&b.bb(), b.vel, 1.0);
        let mut hit: Option<(f64, i32)> = None;
        for l in self.entities_in(q, None) {
            if !l.alive || l.spectator || (Some(l.id) == b.owner && !b.left_owner) { continue; }
            let e = l.bb(); let e = [e[0] - 0.3, e[1] - 0.3, e[2] - 0.3, e[3] + 0.3, e[4] + 0.3, e[5] + 0.3];
            if let Some(t) = super::arrow::segment_enters(&e, from, to) { let d = t * t; if hit.map_or(true, |h| d < h.0) { hit = Some((d, l.id)); } }
        }
        if let Some((_, id)) = hit { self.shot_hit(b, Some(id), None); }
        else if let Some((p, c)) = block { self.shot_hit(b, None, Some((p, c))); }
        if b.removed { return; }
        // the motion: getInertia (skull 0.95, dangerous 0.73; wind 1), getLiquidInertia (0.8; wind 1), the acceleration along the motion
        let c = [b.pos[0].floor() as i32, b.pos[1].floor() as i32, b.pos[2].floor() as i32];
        let water = self.bf(c).fluid == 1;
        let h = match b.kind { ShotKind::Skull { dangerous } => if water { 0.8f32 } else if dangerous { 0.73f32 } else { 0.95f32 }, ShotKind::Wind { .. } => 1.0f32 } as f64;
        let v = b.vel; let n = super::cave::normalize(v);
        let next = [b.pos[0] + v[0], b.pos[1] + v[1], b.pos[2] + v[2]];
        b.vel = [(v[0] + n[0] * b.accel) * h, (v[1] + n[1] * b.accel) * h, (v[2] + n[2] * b.accel) * h];
        b.pos = next;
        // WindCharge.tick: noDeflectTicks
        if let ShotKind::Wind { no_deflect, .. } = &mut b.kind { if *no_deflect > 0 { *no_deflect -= 1; } }
    }
    /// Projectile.onHit of the family's projectiles.
    fn shot_hit(&mut self, b: &mut Shot, ent: Option<i32>, block: Option<([f64; 3], [i32; 3])>) {
        match b.kind {
            ShotKind::Skull { .. } => self.skull_hit(b, ent),
            ShotKind::Wind { .. } => match (ent, block) {
                (Some(id), _) => self.wind_hit_entity(b, id),
                (None, Some((p, c))) => {
                    // AbstractWindCharge.onHitBlock: the burst a quarter block out of the hit face
                    let f = super::thrown::face_of(p, c);
                    let at = [p[0] + f[0] as f64 * 0.25, p[1] + f[1] as f64 * 0.25, p[2] + f[2] as f64 * 0.25];
                    self.wind_explode(b, at);
                }
                _ => {}
            },
        }
        b.removed = true;
    }
    /// The projectiles' packets: AddEntity (data: the owner's id) within 4 chunks, the motion every 10 ticks (WITHER_SKULL, WIND_CHARGE and
    /// BREEZE_WIND_CHARGE: tracking range 4, update interval 10); then the bosses' bars.
    pub fn track_boss(&mut self) {
        let list: Vec<(i32, &'static str, [f64; 3], [f64; 3], f32, f32, Option<i32>)> = self.ents.boss.shots.iter().filter(|b| !b.removed).map(|b| (b.id, b.name(), b.pos, b.vel, b.yaw, b.pitch, b.owner)).collect();
        for v in 0..self.players.len() {
            for &(id, name, pos, vel, yaw, pitch, owner) in &list {
                let (w, has) = (self.watches(v, pos, 4), self.players[v].tracking.contains(&id));
                if w && !has { self.spawn_object_to(v, id, name, pos, vel, yaw, pitch, owner.map_or(0, |o| o as i64)); }
                else if !w && has { self.destroy_for(v, id); }
            }
        }
        for (id, _, pos, vel, ..) in list { self.send_object_changes(id, pos, vel, 10, false); }
        self.wither_bars();
    }
    pub fn shot_count(&self) -> usize { self.ents.boss.shots.iter().filter(|b| !b.removed).count() }
}
/// AABB.expandTowards(v).inflate(d).
pub fn expand_inflate(b: &[f64; 6], v: [f64; 3], d: f64) -> [f64; 6] {
    [b[0].min(b[0] + v[0]) - d, b[1].min(b[1] + v[1]) - d, b[2].min(b[2] + v[2]) - d, b[3].max(b[3] + v[0]) + d, b[4].max(b[4] + v[1]) + d, b[5].max(b[5] + v[2]) + d]
}

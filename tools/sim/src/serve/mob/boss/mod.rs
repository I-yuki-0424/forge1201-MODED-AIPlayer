//! The bosses and the rest of Fam::End of vanilla 1.21.1 (unit U11, docs/proposed/fabric-engine/unit-U11.md): the wither (wither.rs), the
//! breeze (breeze.rs) and the wind charges (wind.rs). This file holds the family's state, the goal dispatch, the hurting projectiles they
//! shoot (WitherSkull, BreezeWindCharge and WindCharge as AbstractHurtingProjectile) and the ExplosionDamageCalculator their explosions use
//! (boom.rs `explode_with`), the GameEvent / vibration core with the sculk sensor (vibration.rs) and the warden's AngerManagement
//! (anger.rs); unit U12 added the calibrated sensor and the shrieker (shrieker.rs), the warden (warden.rs) and the allay (allay.rs: a
//! Fam::Pet kind on this family's hooks, the other vibration listener). The ender dragon is open (unit-U11.md, unit-U12.md).
pub mod allay;
pub mod anger;
pub mod breeze;
pub mod shrieker;
pub mod crystal;
pub mod dragon;
pub mod fight;
pub mod vibration;
pub mod warden;
pub mod wind;
pub mod wither;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod u12_tests;
#[cfg(test)]
mod dragon_tests;

use super::goals::Tgt;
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
    /// The straight-line stand-in of FlyingPathNavigation: the node wanted and the speed, the ticks it has run (see the module notes of
    /// wither.rs).
    pub fly_to: Option<([f64; 3], f64)>, pub fly_ticks: i32,
    /// ServerBossEvent: the players that see the bar, its progress.
    pub bar: Vec<i32>, pub bar_progress: f32,
    /// Entity.getPose of the breeze (Pose ordinal: 0 standing, 6 long jumping, 15 sliding, 16 shooting, 17 inhaling).
    pub pose: u8,
    /// LivingEntity.discardFriction (the breeze's long jump), Breeze.soundTick.
    pub discard_friction: bool, pub sound_tick: i32,
    /// The warden's AngerManagement, CLIENT_ANGER_LEVEL and the guard of its hurt around LivingEntity.hurt (warden.rs).
    pub anger: anger::Anger, pub client_anger: i32, pub in_hurt: bool,
    /// The allay's DATA_DANCING, DATA_CAN_DUPLICATE, duplicationCooldown, jukeboxPos and its one-slot inventory (allay.rs).
    pub dancing: bool, pub can_dup: bool, pub dup_cooldown: i64, pub jukebox: Option<[i32; 3]>, pub bag: Option<crate::serve::items::Item>,
    /// The ender dragon's own state (dragon.rs).
    pub drg: Option<Box<dragon::Drg>>,
}
/// The level's state of the family: the hurting projectiles in flight, the last bar progress sent per (boss, player).
#[derive(Clone, Debug, Default)]
pub struct Store { pub shots: Vec<Shot>, pub bars: std::collections::HashMap<(i32, i32), f32>,
    /// ItemCooldowns of the wind charge item per player (the game time it ends).
    pub wind_cooldown: std::collections::HashMap<i32, i64>,
    /// The sculk sensors' vibration data (vibration.rs).
    pub vib: vibration::Store,
    /// The dragon fight and the end crystals (dragon.rs, fight.rs, crystal.rs).
    pub dragon: dragon::Store }

/// The kind of a hurting projectile.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ShotKind {
    /// WitherSkull (DATA_DANGEROUS).
    Skull { dangerous: bool },
    /// BreezeWindCharge (`breeze`) or the player's WindCharge (noDeflectTicks).
    Wind { breeze: bool, no_deflect: i32 },
    /// DragonFireball (dragon.rs).
    Dragon,
}
/// An AbstractHurtingProjectile of the family in flight.
#[derive(Clone, Debug)]
pub struct Shot {
    pub id: i32, pub kind: ShotKind, pub owner: Option<i32>, pub pos: [f64; 3], pub vel: [f64; 3], pub yaw: f32, pub pitch: f32,
    /// accelerationPower, Projectile.leftOwner.
    pub accel: f64, pub left_owner: bool, pub removed: bool, pub rng: JRandom,
}
impl Shot {
    /// The box: the skull's 0.3125 cube at the feet; AbstractWindCharge.makeBoundingBox (0.3125 wide and high, 0.15 below the position).
    pub fn bb(&self) -> [f64; 6] {
        let r = (0.3125f32 / 2.0) as f64;
        match self.kind {
            ShotKind::Skull { .. } => super::bb_of(self.pos, 0.3125, 0.3125),
            ShotKind::Dragon => super::bb_of(self.pos, 1.0, 1.0),
            ShotKind::Wind { .. } => [self.pos[0] - r, self.pos[1] - 0.15f32 as f64, self.pos[2] - r, self.pos[0] + r, self.pos[1] - 0.15f32 as f64 + 0.3125f32 as f64, self.pos[2] + r],
        }
    }
    pub fn name(&self) -> &'static str { match self.kind { ShotKind::Skull { .. } => "wither_skull", ShotKind::Wind { breeze: true, .. } => "breeze_wind_charge", ShotKind::Wind { .. } => "wind_charge", ShotKind::Dragon => "dragon_fireball" } }
}

/// The ExplosionDamageCalculator of an explosion (the default: blocks by their resistance, entities hurt, knockback x 1).
#[derive(Clone, Copy, Debug)]
pub struct Calc {
    /// SimpleExplosionDamageCalculator.damagesEntities.
    pub damages: bool,
    /// SimpleExplosionDamageCalculator.knockbackMultiplier (None: 1).
    pub kb: Option<f32>,
    /// EntityBasedExplosionDamageCalculator of a dangerous WitherSkull: min(0.8, f) for every block WitherBoss.canDestroy.
    pub dangerous_skull: bool,
    /// SimpleExplosionDamageCalculator's immune blocks (BLOCKS_WIND_CHARGE_EXPLOSIONS: barrier, bedrock) at 3600000.
    pub wind: bool,
    /// The source is a BREEZE_WIND_CHARGE (Explosion.canTriggerBlocks asks mobGriefing).
    pub breeze: bool,
    /// A primed MinecartTNT's getBlockExplosionResistance / shouldBlockExplode: rails and the blocks under rails resist 0 and stay (unit DT12).
    pub primed_cart: bool,
}
impl Default for Calc { fn default() -> Self { Calc { damages: true, kb: None, dangerous_skull: false, wind: false, breeze: false, primed_cart: false } } }
impl Calc {
    /// getBlockExplosionResistance.
    pub fn resistance(&self, name: &str, r: f32) -> f32 {
        if self.wind { return if matches!(name, "barrier" | "bedrock") { 3600000.0 } else { r }; }
        if self.dangerous_skull && wither::can_destroy(name) { r.min(0.8) } else { r }
    }
    /// Explosion.canTriggerBlocks under TRIGGER_BLOCK.
    pub fn can_trigger(&self, srv: &Server) -> bool { if self.breeze { srv.rule("mobGriefing") } else { true } }
    /// getKnockbackMultiplier.
    pub fn knockback(&self, _srv: &Server, _l: &super::Liv) -> f32 { self.kb.unwrap_or(1.0) }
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
pub fn mine(k: Kind) -> bool { matches!(k, Kind::Wither | Kind::Breeze | Kind::Warden | Kind::Allay | Kind::EnderDragon) }
pub fn sv(m: &Mob) -> &Boss { static D: std::sync::OnceLock<Boss> = std::sync::OnceLock::new(); m.boss.as_deref().unwrap_or_else(|| D.get_or_init(Boss::default)) }
pub fn st(m: &mut Mob) -> &mut Boss { m.boss.get_or_insert_with(Box::default) }
/// Entity.isNoGravity (FlyingMoveControl of the wither).
pub fn no_gravity(m: &Mob) -> bool { m.boss.as_ref().map_or(false, |b| b.no_gravity) }
/// checkDespawn: the wither never despawns but on peaceful (noActionTime 0).
pub fn never_despawn(m: &Mob) -> bool { matches!(m.kind, Kind::Wither | Kind::Warden | Kind::Allay | Kind::EnderDragon) }
/// xpReward: the wither 50, the breeze 10.
pub fn xp_reward(k: Kind) -> Option<i32> { match k { Kind::Wither => Some(50), Kind::Breeze => Some(10), Kind::Warden => Some(5), Kind::EnderDragon => Some(0), _ => None } }
/// The effects the kind refuses (WitherBoss.addEffect: all).
pub fn refuses_effects(k: Kind) -> bool { k == Kind::Wither || k == Kind::EnderDragon }
/// The family's move control instead of MoveControl.tick (FlyingMoveControl of the wither). True when it ran.
pub fn move_control(m: &mut Mob) -> bool {
    match m.kind { Kind::Wither => { wither::fly_move_control(m); true } Kind::Allay => { super::pet::fly::fly_move_control(m, 20.0, true); true } _ => false }
}

pub fn register(srv: &mut Server, m: &mut Mob) {
    m.boss = Some(Box::default());
    match m.kind { Kind::Wither => wither::register(srv, m), Kind::Breeze => breeze::init(srv, m), Kind::Warden => warden::init(srv, m), Kind::Allay => allay::init(srv, m), Kind::EnderDragon => dragon::init(srv, m), _ => {} }
}
/// Mob.canAttackType: the breeze attacks players and iron golems only.
pub fn can_attack_type(m: &Mob, t: &super::Liv) -> bool { m.kind != Kind::Breeze || t.player.is_some() || t.kind == Some(Kind::IronGolem) }
/// LivingEntity.discardFriction.
pub fn discard_friction(m: &Mob) -> bool { m.boss.as_ref().map_or(false, |b| b.discard_friction) }
pub fn can_use(srv: &mut Server, m: &mut Mob, g: &mut GB) -> bool { wither::can_use(srv, m, g) }
pub fn can_continue(srv: &mut Server, m: &mut Mob, g: &mut GB) -> bool { wither::can_continue(srv, m, g) }
pub fn start(srv: &mut Server, m: &mut Mob, g: &mut GB) { wither::start(srv, m, g) }
pub fn stop(srv: &mut Server, m: &mut Mob, g: &mut GB) { wither::stop(srv, m, g) }
pub fn tick(srv: &mut Server, m: &mut Mob, g: &mut GB) { wither::tick(srv, m, g) }

impl Server {
    /// The family's aiStep before LivingEntity's (WitherBoss.aiStep's motion; Breeze's none).
    pub fn boss_ai_step_pre(&mut self, m: &mut Mob) { if m.kind == Kind::Wither { self.wither_ai_step_pre(m); } }
    /// The family's aiStep after LivingEntity's (the wither's heads and particle draws).
    pub fn boss_ai_step_post(&mut self, m: &mut Mob) { if m.kind == Kind::Wither { self.wither_ai_step_post(m); } if m.kind == Kind::Allay { self.allay_ai_step_post(m); } }
    /// customServerAiStep of the family.
    pub fn boss_custom_step(&mut self, m: &mut Mob) { if m.kind == Kind::Wither { self.wither_custom_step(m); } }
    /// The family's navigation instead of PathNavigation.tick (the wither's straight-line FlyingPathNavigation). True when it ran.
    pub fn boss_nav_tick(&mut self, m: &mut Mob) -> bool { if m.kind == Kind::Wither { wither::fly_nav_tick(m); true } else { false } }
    /// The family's hurt (WitherBoss.hurt, Breeze.isInvulnerableTo): Some(result) when it decided.
    pub fn boss_hurt(&mut self, m: &mut Mob, f: f32, src: Src) -> Option<bool> {
        match m.kind {
            Kind::Wither => self.wither_hurt(m, f, src),
            Kind::EnderDragon => self.dragon_hurt(m, f, src),
            Kind::Breeze => if src.attacker.and_then(|a| self.ents.get(a)).map_or(false, |o| o.kind == Kind::Breeze) { Some(false) } else { None },
            Kind::Warden => self.warden_hurt(m, f, src),
            Kind::Allay => self.allay_hurt(m, &src),
            _ => None,
        }
    }
    /// The family's tick before LivingEntity.tick (Breeze.tick's sound clock).
    pub fn boss_tick_pre(&mut self, m: &mut Mob) { if m.kind == Kind::Breeze { breeze::tick_pre(m); } if m.kind == Kind::Warden { self.warden_tick_pre(m); } }
    /// The family's tick after Entity.tick (Allay.tick: the vibration ticker, no dancing while panicking).
    pub fn boss_tick_post(&mut self, m: &mut Mob) {
        if m.kind == Kind::Allay { self.tick_entity_vibration(m); if m.brain.as_ref().map_or(false, |b| b.has(super::brain::Mem::IsPanicking)) { allay::set_dancing(m, false); } }
    }
    /// Mob.finalizeSpawn's family part (Warden.finalizeSpawn).
    pub fn boss_finalize_pre(&mut self, m: &mut Mob, reason: &str) { if m.kind == Kind::Warden { self.warden_finalize(m, reason); } }
    /// The family's travel instead of LivingEntity.travel (Allay.travel). True when it ran.
    pub fn boss_travel(&mut self, m: &mut Mob, input: [f64; 3]) -> bool { if m.kind == Kind::Allay { self.allay_travel(m, input); true } else { false } }
    /// The family's mobInteract (Allay.mobInteract). True when it handled the interaction.
    pub fn boss_interact(&mut self, pi: usize, target: i32, slot: usize) -> bool {
        if self.ents.get(target).map_or(true, |m| m.kind != Kind::Allay || !m.alive()) { return false; }
        let Some(&i) = self.ents.ix.get(&target) else { return false };
        let Some(mut m) = self.ents.mobs[i].take() else { return false };
        let r = self.allay_interact(pi, &mut m, slot);
        self.ents.mobs[i] = Some(m);
        self.sync(pi);
        r
    }
    /// dropCustomDeathLoot of the family (the wither's nether star).
    pub fn boss_death_loot(&mut self, m: &mut Mob) { if m.kind == Kind::Wither { self.spawn_at(m, "nether_star", 1, 0.0); } if m.kind == Kind::Allay { self.allay_drop(m); } }
    /// The family's entity data.
    pub fn boss_meta(&self, m: &Mob, all: bool) -> Vec<J> {
        match m.kind { Kind::Wither => wither::meta(m, all), Kind::Breeze => breeze::meta(m, all), Kind::Warden => warden::meta(m, all), Kind::Allay => allay::meta(m, all), Kind::EnderDragon => dragon::meta(m, all), _ => vec![] }
    }
    /// readAdditionalSaveData of the family.
    pub fn boss_read(&mut self, m: &mut Mob, t: &crate::nbt::N) {
        if m.kind == Kind::Wither { let i = t.get("Invul").map_or(0, |v| v.int() as i32); wither::set_inv(m, i); }
        if m.kind == Kind::Allay {
            st(m).dup_cooldown = t.get("DuplicationCooldown").map_or(0, |v| v.int() as i32 as i64);
            st(m).can_dup = t.get("CanDuplicate").map_or(false, |v| v.int() != 0);
        }
        if m.kind == Kind::EnderDragon { self.dragon_read(m, t); }
    }

    // ---- the hurting projectiles ----
    /// new WitherSkull (AbstractHurtingProjectile(type, owner, direction, level)): at `at`, the motion (the direction normalised x
    /// accelerationPower 0.1), the owner's rotation.
    pub fn shoot_shot(&mut self, kind: ShotKind, owner: Option<i32>, at: [f64; 3], vel: [f64; 3], yaw: f32, pitch: f32, accel: f64) -> i32 {
        let id = self.alloc_eid();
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
        // Projectile.tick: PROJECTILE_SHOOT once (u15.rs)
        self.projectile_shot(b.id, b.pos, b.owner);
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
        // the motion: getInertia (0.95, a dangerous skull 0.73), getLiquidInertia 0.8 in water, the acceleration along the motion
        let c = [b.pos[0].floor() as i32, b.pos[1].floor() as i32, b.pos[2].floor() as i32];
        let water = self.bf(c).fluid == 1;
        let h = match b.kind { ShotKind::Skull { dangerous } => if water { 0.8f32 } else if dangerous { 0.73f32 } else { 0.95f32 }, ShotKind::Wind { .. } => 1.0f32, ShotKind::Dragon => if water { 0.8f32 } else { 0.95f32 } } as f64;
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
            ShotKind::Wind { .. } => self.wind_hit(b, ent, block),
            // DragonFireball.onHit: nothing on its owner
            ShotKind::Dragon => if !self.dragon_fireball_hit(b, ent) { return; },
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
        // the end crystals (crystal.rs)
        if !self.ents.boss.dragon.crystals.is_empty() { self.track_crystals(); }
    }
    pub fn shot_count(&self) -> usize { self.ents.boss.shots.iter().filter(|b| !b.removed).count() }
}
/// AABB.expandTowards(v).inflate(d).
pub fn expand_inflate(b: &[f64; 6], v: [f64; 3], d: f64) -> [f64; 6] {
    [b[0].min(b[0] + v[0]) - d, b[1].min(b[1] + v[1]) - d, b[2].min(b[2] + v[2]) - d, b[3].max(b[3] + v[0]) + d, b[4].max(b[4] + v[1]) + d, b[5].max(b[5] + v[2]) + d]
}

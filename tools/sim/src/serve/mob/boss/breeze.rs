//! Breeze and BreezeAi of vanilla 1.21.1 (unit U11):
//!   the constructor's maluses (DANGER_TRAPDOOR, DAMAGE_FIRE -1), xp 10, canAttackType (players, iron golems), isInvulnerableTo a breeze's
//!     damage, getFluidJumpThreshold = the eye height, the pose (entity data 6), Breeze.tick's sound clock (nextIntBetweenInclusive(1, 80)),
//!     getTarget from the brain's ATTACK_TARGET.
//!   the brain: sensors NEAREST_LIVING_ENTITIES, HURT_BY, NEAREST_PLAYERS, BREEZE_ATTACK_ENTITY_SENSOR (the nearest living entities within
//!     24 again, then the first non-creative, non-spectator attackable one as NEAREST_ATTACKABLE); CORE: Swim(0.8), LookAtTargetSink(45, 90);
//!     IDLE: StartAttacking(NEAREST_ATTACKABLE), StartAttacking(the HURT_BY entity), SlideToTargetSink(20, 40) (pose SLIDING while it moves,
//!     BREEZE_SHOOT for 60 ticks when it ends with a target), RunOne(DoNothing(20, 100) x 1, RandomStroll.stroll(0.6) x 2); FIGHT (ATTACK_TARGET
//!     present, WALK_TARGET absent): StopAttackingIfTargetInvalid(not attackable), Shoot, LongJump, ShootWhenStuck, Slide; the default activity
//!     FIGHT, updateActivity FIGHT then IDLE.
//!   Shoot (20 ticks; standing, the target between 2 and 16 away): pose SHOOTING, 15 ticks charging, then every 4 ticks (recovering) a
//!     BreezeWindCharge from the snout (eye y - 0.4) when facing the target (view . direction > 0.5): Projectile.shoot towards the target's
//!     y + 0.3 h from the breeze's y + 0.5 h, speed 0.7, inaccuracy 5 - 4 x difficulty; cooldown 10 when it ends.
//!   LongJump (200 ticks): on the ground or in water, not swimming, the target within 24 and further than 4, four air (or water) cells above,
//!     a point behind the target (BreezeUtil.randomPointBehindTarget: head yaw + 180 + gaussian x 45, 4..8 away) snapped to the surface
//!     (10 down, else 10 up), not dangerous, in sight from the feet (or 4 above it); inhaling 10 ticks, then LongJumpUtil's jump vector for the
//!     first of the shuffled angles 40, 55, 60, 75, 80 (max speed 1.4, x 0.95) with friction discarded; landed (or in water when it did not
//!     leave water): cooldown 10 (2 when hurt) and BREEZE_SHOOT for 100.
//!   ShootWhenStuck (in water or levitating): BREEZE_SHOOT for 60. Slide (on the ground, standing): within the inner circle (4 sideways,
//!     10 up and down) DefaultRandomPos.getPosAway(5, 5) when in sight and further from the target, else a point behind the target or in the
//!     middle circle (4..8 short of it): the walk target at speed 0.6, close enough 1.
//! Not modelled: the projectile deflection of DEFLECTS_PROJECTILES (arrows reversed off a breeze), LookControl's head limits (30, speed 25),
//! the sounds and particles (the jump's trail draws nothing on the server).
use super::super::brain::behavior::{Ctl, Task, Trigger};
use super::super::brain::behaviors::{can_attack, LookAtTargetSink, MoveToTargetSink, RandomStroll, StartAttacking, Swim};
use super::super::brain::sensor::{self, SensorImpl};
use super::super::brain::{containing, Act, Brain, Mem, MemSt, MemVal, WalkTarget};
use super::super::{clip, dist2, goals, Liv, Mob, Server, DEG};
use super::{st, sv, ShotKind};
use crate::jrand::{mth_cos, mth_sin, JRandom};
use crate::json::J;
use crate::serve::effect::Eff;
use MemSt::{Absent, Present, Registered};

pub const STANDING: u8 = 0;
pub const LONG_JUMPING: u8 = 6;
pub const SLIDING: u8 = 15;
pub const SHOOTING: u8 = 16;
pub const INHALING: u8 = 17;

const MEMS: [Mem; 17] = [Mem::LookTarget, Mem::NearestVisibleLivingEntities, Mem::NearestAttackable, Mem::CantReachWalkTargetSince, Mem::AttackTarget, Mem::WalkTarget,
    Mem::BreezeJumpCooldown, Mem::BreezeJumpInhaling, Mem::BreezeShoot, Mem::BreezeShootCharging, Mem::BreezeShootRecovering, Mem::BreezeShootCooldown, Mem::BreezeJumpTarget,
    Mem::BreezeLeavingWater, Mem::HurtBy, Mem::HurtByEntity, Mem::Path];

pub fn pose(m: &Mob) -> u8 { sv(m).pose }
/// Entity.setPose.
pub fn set_pose(m: &mut Mob, p: u8) { if sv(m).pose != p { st(m).pose = p; m.dirty.own = true; } }
/// The breeze's entity data: DATA_POSE 6.
pub fn meta(m: &Mob, all: bool) -> Vec<J> { if all && pose(m) == STANDING { vec![] } else { vec![J::Arr(vec![J::n(6.0), J::st("pose"), J::n(pose(m) as f64)])] } }
/// Breeze.tick before LivingEntity.tick: the whirl sound's clock.
pub fn tick_pre(m: &mut Mob) { let s = sv(m).sound_tick; let n = if s == 0 { 1 + m.rng.next_int_b(80) } else { s - 1 }; st(m).sound_tick = n; }

/// Breeze's constructor and BreezeAi.makeBrain.
pub fn init(srv: &mut Server, m: &mut Mob) {
    use super::super::blocks::Pt;
    for t in [Pt::DangerTrapdoor, Pt::DamageFire] { m.malus[t as usize] = Some(-1.0); }
    let sensors: Vec<Box<dyn SensorImpl>> = vec![Box::new(sensor::NearestLiving::default()), Box::new(sensor::HurtBy), Box::new(sensor::Players), Box::new(AttackSensor)];
    let mut br = Brain::new(srv, &MEMS, sensors);
    br.add_activity(Act::Core, 0, vec![Swim::new(0.8), LookAtTargetSink::new(45, 90)]);
    let run = Ctl::run_one(srv, vec![], vec![(Ctl::nothing(20, 100), 1), (RandomStroll::new(0.6, true), 2)]);
    br.add_activity_pairs(Act::Idle, vec![
        (0, Ctl::shot(StartAttacking { pred: |_, _| true, find: |_, _, br| br.get_entity(Mem::NearestAttackable) })),
        (1, Ctl::shot(StartAttacking { pred: |_, _| true, find: |srv, _, br| hurt_by(srv, br) })),
        (2, Ctl::beh(vec![(Mem::CantReachWalkTargetSince, Registered), (Mem::Path, Absent), (Mem::WalkTarget, Present)], 20, 40, SlideSink { inner: MoveToTargetSink::default() })),
        (3, run)]);
    br.add_activity_with_conditions(Act::Fight, vec![
        (0, Ctl::shot(StopIfNotAttackable)),
        (1, Ctl::beh(vec![(Mem::AttackTarget, Present), (Mem::BreezeShootCooldown, Absent), (Mem::BreezeShootCharging, Absent), (Mem::BreezeShootRecovering, Absent),
            (Mem::BreezeShoot, Present), (Mem::WalkTarget, Absent), (Mem::BreezeJumpTarget, Absent)], 20, 20, Shoot)),
        (2, Ctl::beh(vec![(Mem::AttackTarget, Present), (Mem::BreezeJumpCooldown, Absent), (Mem::BreezeJumpInhaling, Registered), (Mem::BreezeJumpTarget, Registered),
            (Mem::BreezeShoot, Absent), (Mem::WalkTarget, Absent), (Mem::BreezeLeavingWater, Registered)], 200, 200, LongJump)),
        (3, Ctl::beh(vec![(Mem::AttackTarget, Present), (Mem::BreezeJumpInhaling, Absent), (Mem::BreezeJumpTarget, Absent), (Mem::WalkTarget, Absent), (Mem::BreezeShoot, Absent)],
            60, 60, ShootWhenStuck)),
        (4, Ctl::beh(vec![(Mem::AttackTarget, Present), (Mem::WalkTarget, Absent), (Mem::BreezeJumpCooldown, Absent), (Mem::BreezeShoot, Absent)], 60, 60, Slide))],
        vec![(Mem::AttackTarget, Present), (Mem::WalkTarget, Absent)]);
    br.set_core_activities(&[Act::Core]);
    br.set_default_activity(Act::Fight);
    br.use_default_activity();
    br.after_tick = Some(after_tick);
    m.brain = Some(Box::new(br));
}
/// Breeze.customServerAiStep after the brain: BreezeAi.updateActivity; Breeze.getTarget is the brain's ATTACK_TARGET.
fn after_tick(_srv: &mut Server, m: &mut Mob, br: &mut Brain) {
    br.set_active_activity_to_first_valid(&[Act::Fight, Act::Idle]);
    m.target = br.get_entity(Mem::AttackTarget);
}
/// Breeze.getHurtBy: the living entity behind HURT_BY.
fn hurt_by(srv: &mut Server, br: &mut Brain) -> Option<i32> {
    match br.get(Mem::HurtBy) { Some(MemVal::Damage { by: Some(id), .. }) => srv.liv(*id).map(|l| l.id), _ => None }
}
/// The yaw of an entity's head (yHeadRot): a mob's head, a player's yaw.
fn head_yaw(srv: &Server, id: i32) -> f32 {
    if let Some(p) = srv.players.iter().find(|p| p.eid == id) { return p.yaw as f32; }
    srv.ents.get(id).map_or(0.0, |o| o.head)
}
/// Entity.lookAt(EYES, target).
pub fn look_at(m: &mut Mob, t: [f64; 3]) {
    let (d, e, f) = (t[0] - m.pos[0], t[1] - m.eye_y(), t[2] - m.pos[2]);
    let g = (d * d + f * f).sqrt();
    m.pitch = super::super::wrap(-((super::super::atan2(e, g) * 180.0f32 as f64 / std::f32::consts::PI as f64) as f32));
    m.yaw = super::super::wrap((super::super::atan2(f, d) * 180.0f32 as f64 / std::f32::consts::PI as f64) as f32 - 90.0);
    m.head = m.yaw; m.pitch_o = m.pitch; m.yaw_o = m.yaw;
}
/// Vec3.directionFromRotation(x, y).
fn direction_from_rotation(x: f32, y: f32) -> [f64; 3] {
    let pi = std::f32::consts::PI;
    let f = mth_cos(-y * DEG - pi); let g = mth_sin(-y * DEG - pi);
    let h = -mth_cos(-x * DEG); let i = mth_sin(-x * DEG);
    [(g * h) as f64, i as f64, (f * h) as f64]
}
/// BreezeUtil.randomPointBehindTarget.
pub fn random_point_behind(srv: &Server, t: &Liv, r: &mut JRandom) -> [f64; 3] {
    let f = head_yaw(srv, t.id) + 180.0 + r.next_gaussian() as f32 * 90.0 / 2.0;
    let g = 4.0 + r.next_float() * (8.0 - 4.0);
    let v = direction_from_rotation(0.0, f);
    [t.pos[0] + v[0] * g as f64, t.pos[1] + v[1] * g as f64, t.pos[2] + v[2] * g as f64]
}
/// BreezeUtil.hasLineOfSight: within 50 and a COLLIDER clip from the feet that misses.
pub fn has_line_of_sight(srv: &Server, m: &Mob, v: [f64; 3]) -> bool { !(dist2(v, m.pos).sqrt() > 50.0) && clip(&srv.s, m.pos, v).is_none() }
/// Shoot.isFacingTarget.
pub fn facing(m: &Mob, t: &Liv) -> bool {
    let v = super::super::cave::view_vector(m.pitch, m.yaw);
    let w = super::super::cave::normalize([t.pos[0] - m.pos[0], t.pos[1] - m.pos[1], t.pos[2] - m.pos[2]]);
    v[0] * w[0] + v[1] * w[1] + v[2] * w[2] > 0.5
}
/// LongJumpUtil.calculateJumpVectorForAngle(mob, target, maxSpeed, angle, false).
pub fn jump_vector(m: &Mob, t: [f64; 3], max: f32, angle: i32) -> Option<[f64; 3]> {
    let p = m.pos;
    let h0 = super::super::cave::normalize([t[0] - p[0], 0.0, t[2] - p[2]]);
    let w = [t[0] - h0[0] * 0.5 - p[0], t[1] - p[1], t[2] - h0[2] * 0.5 - p[2]];
    let g = angle as f32 * std::f32::consts::PI / 180.0;
    let d = w[2].atan2(w[0]);
    let e = w[0] * w[0] + w[2] * w[2];
    let h = e.sqrt();
    let j = w[1];
    let k = m.a.gravity.value();
    let l = ((2.0 * g) as f64).sin();
    let mm = (g as f64).cos().powf(2.0);
    let (n, o) = ((g as f64).sin(), (g as f64).cos());
    let (pp, q) = (d.sin(), d.cos());
    let r = e * k / (h * l - 2.0 * j * mm);
    if r < 0.0 { return None; }
    let s = r.sqrt();
    if s > max as f64 { return None; }
    let (tt, u) = (s * o, s * n);
    let sc = 0.95f32 as f64;
    Some([tt * q * sc, u * sc, tt * pp * sc])
}

impl Server {
    /// The breeze's BreezeWindCharge from the snout towards the target (Shoot.tick).
    pub fn breeze_shoot(&mut self, m: &Mob, t: &Liv) {
        let d = t.pos[0] - m.pos[0];
        let e = t.pos[1] + t.h as f64 * 0.3 - (m.pos[1] + m.h as f64 * 0.5);
        let f = t.pos[2] - m.pos[2];
        let id = self.shoot_shot(ShotKind::Wind { breeze: true, no_deflect: 0 }, Some(m.id), [m.pos[0], m.eye_y() - 0.4, m.pos[2]], [0.0; 3], m.yaw, m.pitch, 0.0);
        let inacc = (5 - self.difficulty as i32 * 4) as f32;
        if let Some(b) = self.ents.boss.shots.iter_mut().find(|b| b.id == id) {
            let (v, y, x) = super::super::thrown::shoot(&mut b.rng, [d, e, f], 0.7, inacc);
            b.vel = v; b.yaw = y; b.pitch = x;
        }
    }
}

/// BreezeAttackEntitySensor: NearestLivingEntitySensor within 24, then NEAREST_ATTACKABLE.
#[derive(Clone, Debug)]
pub struct AttackSensor;
impl SensorImpl for AttackSensor {
    fn name(&self) -> &'static str { "breeze_attack_entity_sensor" }
    fn requires(&self) -> Vec<Mem> { vec![Mem::NearestLivingEntities, Mem::NearestVisibleLivingEntities, Mem::NearestAttackable] }
    fn do_tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) {
        sensor::NearestLiving { xz: 24, y: 24 }.do_tick(srv, m, br);
        let ids = match br.get(Mem::NearestLivingEntities) { Some(MemVal::Entities(v)) => v.clone(), _ => vec![] };
        let mut found = None;
        for id in ids {
            let Some(l) = srv.liv(id) else { continue };
            if l.creative || l.spectator { continue; }
            if sensor::is_entity_attackable(srv, m, br, &l) { found = Some(id); break; }
        }
        br.set(Mem::NearestAttackable, found.map(MemVal::Entity));
    }
}
/// StopAttackingIfTargetInvalid.create(target -> !Sensor.isEntityAttackable(breeze, target)).
#[derive(Clone, Debug)]
pub struct StopIfNotAttackable;
impl Trigger for StopIfNotAttackable {
    fn name(&self) -> &'static str { "StopAttackingIfTargetInvalid" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _t: i64) -> bool {
        if !br.cond(&[(Mem::AttackTarget, Present), (Mem::CantReachWalkTargetSince, Registered)]) { return false; }
        let Some(id) = br.get_entity(Mem::AttackTarget) else { return false };
        let since = if let Some(MemVal::Long(l)) = br.get(Mem::CantReachWalkTargetSince) { Some(*l) } else { None };
        let ok = match srv.liv(id) {
            Some(l) => can_attack(srv, &l) && !since.map_or(false, |s| srv.game_time() - s > 200) && l.alive && sensor::is_entity_attackable(srv, m, br, &l),
            None => false,
        };
        if !ok { br.erase(Mem::AttackTarget); }
        true
    }
}
/// BreezeAi.SlideToTargetSink: MoveToTargetSink with the SLIDING pose.
#[derive(Clone, Debug)]
pub struct SlideSink { pub inner: MoveToTargetSink }
impl Task for SlideSink {
    fn name(&self) -> &'static str { "SlideToTargetSink" }
    fn extra(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) -> bool { self.inner.extra(srv, m, br) }
    fn still(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) -> bool { self.inner.still(srv, m, br, t) }
    fn tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) { self.inner.tick(srv, m, br, t) }
    fn start(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) { self.inner.start(srv, m, br, t); set_pose(m, SLIDING); }
    fn stop(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) {
        self.inner.stop(srv, m, br, t);
        set_pose(m, STANDING);
        if br.has(Mem::AttackTarget) { br.put_expiry(Mem::BreezeShoot, MemVal::Unit, 60); }
    }
}
/// Shoot.
#[derive(Clone, Debug)]
pub struct Shoot;
impl Task for Shoot {
    fn name(&self) -> &'static str { "Shoot" }
    fn extra(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) -> bool {
        if pose(m) != STANDING { return false; }
        let Some(l) = br.get_entity(Mem::AttackTarget).and_then(|t| srv.liv(t)) else { return false };
        let d = dist2(m.pos, l.pos);
        let ok = d > 4.0 && d < 256.0;
        if !ok { br.erase(Mem::BreezeShoot); }
        ok
    }
    fn still(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _t: i64) -> bool { br.has(Mem::AttackTarget) && br.has(Mem::BreezeShoot) }
    fn start(&mut self, _: &mut Server, m: &mut Mob, br: &mut Brain, _t: i64) {
        if br.has(Mem::AttackTarget) { set_pose(m, SHOOTING); }
        br.put_expiry(Mem::BreezeShootCharging, MemVal::Unit, 15);
    }
    fn stop(&mut self, _: &mut Server, m: &mut Mob, br: &mut Brain, _t: i64) {
        if pose(m) == SHOOTING { set_pose(m, STANDING); }
        br.put_expiry(Mem::BreezeShootCooldown, MemVal::Unit, 10);
        br.erase(Mem::BreezeShoot);
    }
    fn tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _t: i64) {
        let Some(l) = br.get_entity(Mem::AttackTarget).and_then(|t| srv.liv(t)) else { return };
        look_at(m, l.pos);
        if !br.has(Mem::BreezeShootCharging) && !br.has(Mem::BreezeShootRecovering) {
            br.put_expiry(Mem::BreezeShootRecovering, MemVal::Unit, 4);
            if facing(m, &l) { srv.breeze_shoot(m, &l); }
        }
    }
}
/// LongJump.
#[derive(Clone, Debug)]
pub struct LongJump;
impl LongJump {
    /// LongJump.canRun.
    fn can_run(srv: &mut Server, m: &mut Mob, br: &mut Brain) -> bool {
        if !m.ground && !m.in_water { return false; }
        if Swim::should(m) { return false; }
        if br.has(Mem::BreezeJumpTarget) { return true; }
        let Some(l) = br.get_entity(Mem::AttackTarget).and_then(|t| srv.liv(t)) else { return false };
        // outOfAggroRange: !closerThan(24)
        if !(dist2(l.pos, m.pos) < 24.0 * 24.0) { br.erase(Mem::AttackTarget); return false; }
        // tooCloseForJump: distanceTo - 4 <= 0 (float)
        if dist2(l.pos, m.pos).sqrt() as f32 - 4.0 <= 0.0 { return false; }
        let c = m.cell();
        for i in 1..=4 { let q = [c[0], c[1] + i, c[2]]; if !srv.bf(q).air && srv.bf(q).fluid != 1 { return false; } }
        let v = random_point_behind(srv, &l, &mut m.rng);
        let Some(p) = snap_to_surface(srv, v) else { return false };
        let below = [p[0], p[1] - 1, p[2]];
        if dangerous(srv, below) { return false; }
        let cen = |q: [i32; 3]| [q[0] as f64 + 0.5, q[1] as f64 + 0.5, q[2] as f64 + 0.5];
        if !has_line_of_sight(srv, m, cen(p)) && !has_line_of_sight(srv, m, cen([p[0], p[1] + 4, p[2]])) { return false; }
        br.put(Mem::BreezeJumpTarget, MemVal::Pos(p));
        true
    }
}
/// LongJump.snapToSurface.
fn snap_to_surface(srv: &Server, v: [f64; 3]) -> Option<[i32; 3]> {
    let up = |h: [f64; 3]| { let c = containing(h); [c[0], c[1] + 1, c[2]] };
    if let Some((h, _)) = clip(&srv.s, v, [v[0], v[1] - 10.0, v[2]]) { return Some(up(h)); }
    clip(&srv.s, v, [v[0], v[1] + 10.0, v[2]]).map(|(h, _)| up(h))
}
/// EntityType.isBlockDangerous of the breeze (not fire immune): burning blocks, wither roses, sweet berry bushes, cactus, powder snow.
fn dangerous(srv: &Server, p: [i32; 3]) -> bool {
    let n = srv.s.name(p[0], p[1], p[2]);
    srv.bf(p).burning || matches!(n, "wither_rose" | "sweet_berry_bush" | "cactus" | "powder_snow")
}
impl Task for LongJump {
    fn name(&self) -> &'static str { "LongJump" }
    fn extra(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) -> bool { LongJump::can_run(srv, m, br) }
    fn still(&mut self, _: &mut Server, m: &mut Mob, br: &mut Brain, _t: i64) -> bool { pose(m) != STANDING && !br.has(Mem::BreezeJumpCooldown) }
    fn start(&mut self, _: &mut Server, m: &mut Mob, br: &mut Brain, _t: i64) {
        if !br.has(Mem::BreezeJumpInhaling) { br.put_expiry(Mem::BreezeJumpInhaling, MemVal::Unit, 10); }
        set_pose(m, INHALING);
        if let Some(MemVal::Pos(p)) = br.get(Mem::BreezeJumpTarget) { let p = *p; look_at(m, [p[0] as f64 + 0.5, p[1] as f64 + 0.5, p[2] as f64 + 0.5]); }
    }
    fn tick(&mut self, _: &mut Server, m: &mut Mob, br: &mut Brain, _t: i64) {
        let bl = m.in_water;
        if !bl && br.has(Mem::BreezeLeavingWater) { br.erase(Mem::BreezeLeavingWater); }
        if !br.has(Mem::BreezeJumpInhaling) && pose(m) == INHALING {
            let target = if let Some(MemVal::Pos(p)) = br.get(Mem::BreezeJumpTarget) { Some(*p) } else { None };
            let v = target.and_then(|p| {
                let mut angles = vec![40, 55, 60, 75, 80];
                crate::jrand::shuffle(&mut angles, &mut m.rng);
                angles.into_iter().find_map(|a| jump_vector(m, [p[0] as f64 + 0.5, p[1] as f64, p[2] as f64 + 0.5], 1.4, a))
            });
            let Some(v) = v else { set_pose(m, STANDING); return };
            if bl { br.put(Mem::BreezeLeavingWater, MemVal::Unit); }
            set_pose(m, LONG_JUMPING);
            m.yaw = m.body;
            st(m).discard_friction = true;
            m.vel = v;
        } else if pose(m) == LONG_JUMPING && (m.ground || m.in_water && !br.has(Mem::BreezeLeavingWater)) {
            set_pose(m, STANDING);
            st(m).discard_friction = false;
            let hurt = br.has(Mem::HurtBy);
            br.put_expiry(Mem::BreezeJumpCooldown, MemVal::Unit, if hurt { 2 } else { 10 });
            br.put_expiry(Mem::BreezeShoot, MemVal::Unit, 100);
        }
    }
    fn stop(&mut self, _: &mut Server, m: &mut Mob, br: &mut Brain, _t: i64) {
        if matches!(pose(m), LONG_JUMPING | INHALING) { set_pose(m, STANDING); }
        br.erase(Mem::BreezeJumpTarget); br.erase(Mem::BreezeJumpInhaling); br.erase(Mem::BreezeLeavingWater);
    }
}
/// ShootWhenStuck.
#[derive(Clone, Debug)]
pub struct ShootWhenStuck;
impl Task for ShootWhenStuck {
    fn name(&self) -> &'static str { "ShootWhenStuck" }
    fn extra(&mut self, _: &mut Server, m: &mut Mob, _: &mut Brain) -> bool { m.in_water || m.fx.has(Eff::Levitation) }
    fn start(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _t: i64) { br.put_expiry(Mem::BreezeShoot, MemVal::Unit, 60); }
}
/// Slide.
#[derive(Clone, Debug)]
pub struct Slide;
/// DefaultRandomPos.getPosAway(mob, i, j, from).
fn default_pos_away(srv: &mut Server, m: &mut Mob, i: i32, j: i32, from: [f64; 3]) -> Option<[f64; 3]> {
    let v = [m.pos[0] - from[0], m.pos[1] - from[1], m.pos[2] - from[2]];
    goals::pick(srv, m, &mut |srv: &mut Server, m: &mut Mob| {
        let d = super::super::golem::random_direction_within_radians(&mut m.rng, i, j, 0, v[0], v[2], std::f32::consts::FRAC_PI_2 as f64)?;
        let p = goals::toward(m, d);
        if !goals::outside(p) && goals::stable_for(srv, m, p) && !goals::has_malus(srv, m, p) { Some(p) } else { None }
    })
}
impl Task for Slide {
    fn name(&self) -> &'static str { "Slide" }
    fn extra(&mut self, _: &mut Server, m: &mut Mob, _: &mut Brain) -> bool { m.ground && !m.in_water && pose(m) == STANDING }
    fn start(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _t: i64) {
        let Some(l) = br.get_entity(Mem::AttackTarget).and_then(|t| srv.liv(t)) else { return };
        // withinInnerCircleRange: closerThan(blockPosition().getCenter(), 4, 10)
        let c = m.cell();
        let (dx, dy, dz) = (l.pos[0] - (c[0] as f64 + 0.5), l.pos[1] - (c[1] as f64 + 0.5), l.pos[2] - (c[2] as f64 + 0.5));
        let inner = dx * dx + dz * dz < 16.0 && dy.abs() < 10.0;
        let mut v = None;
        if inner {
            if let Some(w) = default_pos_away(srv, m, 5, 5, l.pos) {
                if has_line_of_sight(srv, m, w) && dist2(l.pos, w) > dist2(l.pos, m.pos) { v = Some(w); }
            }
        }
        let v = match v {
            Some(v) => v,
            None => if m.rng.next_bool() { random_point_behind(srv, &l, &mut m.rng) } else {
                let w = [l.pos[0] - m.pos[0], l.pos[1] - m.pos[1], l.pos[2] - m.pos[2]];
                let len = (w[0] * w[0] + w[1] * w[1] + w[2] * w[2]).sqrt();
                let t = m.rng.next_double();
                let d = len - (8.0 + t * (4.0 - 8.0));
                let n = super::super::cave::normalize(w);
                [m.pos[0] + n[0] * d, m.pos[1] + n[1] * d, m.pos[2] + n[2] * d]
            },
        };
        br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::pos(containing(v), 0.6, 1)));
    }
}

//! Camel and CamelAi (unit U2): the pose clock (LAST_POSE_CHANGE_TICK: negative while sitting; sitDown, standUp, standUpInstantly,
//! getPoseTime, isInPoseTransition 40 / 52, refuseToMove; the sitting dimensions 1.7 x 0.945, eyes 0.845; the baby scale 0.45), the dash
//! (handleStartJump -> DASH, dashCooldown 55 from onSyncedDataUpdated, cleared under 50 on the ground), Camel.tick, travel, the move,
//! look and body controls, the two riders' seats (getBodyAnchorAnimationYOffset), mobInteract and handleEating (cactus), and the brain:
//!   CORE: Swim(0.8), CamelPanic(4.0) (AnimalPanic: LandRandomPos 5 / 4 or water when burning), LookAtTargetSink(45, 90),
//!         MoveToTargetSink, CountDownCooldownTicks(TEMPTATION_COOLDOWN_TICKS), CountDownCooldownTicks(GAZE_COOLDOWN_TICKS);
//!   IDLE: SetEntityLookTargetSometimes(player, 6, 30-60), AnimalMakeLove(CAMEL), RunOne(FollowTemptation 2.5 / 2.5 or 3.5,
//!         BabyFollowAdult 5-16 at 2.5), RandomLookAround(150-250, 30, 0, 0), RunOne(RandomStroll 2.0, SetWalkTargetFromLookTarget 2.0 / 3,
//!         RandomSitting(20), DoNothing(30, 60)); sensors NEAREST_LIVING_ENTITIES, HURT_BY, CAMEL_TEMPTATIONS (TemptingSensor), NEAREST_ADULT.
use super::super::brain::behavior::{Ctl, Task, Trigger};
use super::super::brain::behaviors::{LookAtTargetSink, MoveToTargetSink, RandomStroll, SetEntityLookTargetSometimes, Speed, Swim, WalkFromLook};
use super::super::brain::sensor::{self, SensorImpl};
use super::super::brain::{Act, Brain, Mem, MemSt, MemVal, Tracker, WalkTarget};
use super::super::{Kind, Liv, Mob, Server};
use super::hb;
use MemSt::{Absent, Present, Registered};

const MEMS: [Mem; 14] = [Mem::IsPanicking, Mem::HurtBy, Mem::HurtByEntity, Mem::WalkTarget, Mem::LookTarget, Mem::CantReachWalkTargetSince, Mem::Path, Mem::NearestVisibleLivingEntities,
    Mem::TemptingPlayer, Mem::TemptationCooldownTicks, Mem::GazeCooldownTicks, Mem::IsTempted, Mem::BreedTarget, Mem::NearestVisibleAdult];

pub fn sitting(m: &Mob) -> bool { hb(m).last_pose < 0 }
/// Camel.getPoseTime at the game time the camel last saw (`Hb.now`: set at its tick and at each call that changes its pose).
fn pose_time(m: &Mob) -> i64 { hb(m).now - hb(m).last_pose.abs() }
fn set_now(m: &mut Mob, t: i64) { if let Some(h) = m.hb.as_mut() { h.now = t; } }
pub fn in_transition(m: &Mob) -> bool { pose_time(m) < if sitting(m) { 40 } else { 52 } }
/// Camel.refuseToMove.
pub fn refuse_to_move(m: &Mob) -> bool { sitting(m) || in_transition(m) }
/// The dimensions of the pose (SITTING_DIMENSIONS) at the age scale.
pub fn refresh_dims(m: &mut Mob) {
    let f = if m.baby { 0.45 } else { 1.0 };
    let (w, h, e) = if sitting(m) { (1.7f32, 2.375f32 - 1.43, 0.845f32) } else { Kind::Camel.dims() };
    m.w = w * f; m.h = h * f; m.eye = e * f;
}
fn set_pose_tick(m: &mut Mob, t: i64) { if let Some(h) = m.hb.as_mut() { h.last_pose = t; } m.dirty.own = true; refresh_dims(m); }
/// Camel.setDashing with onSyncedDataUpdated's cooldown.
pub fn set_dash(m: &mut Mob, v: bool) {
    let first = m.first_tick;
    let Some(h) = m.hb.as_mut() else { return };
    if h.dash == v { return; }
    h.dash = v;
    if !first && h.dash_cooldown == 0 { h.dash_cooldown = 55; }
    m.dirty.own = true;
}
/// Entity.wouldNotSuffocateAtTargetPose: no suffocating block in the pose's box (deflated by 1e-7).
pub fn can_change_pose(srv: &Server, m: &Mob) -> bool {
    let f = if m.baby { 0.45 } else { 1.0 };
    let h = if sitting(m) { Kind::Camel.dims().1 } else { 2.375 - 1.43 } * f;
    let b = super::super::bb_of(m.pos, 1.7 * f, h);
    for x in (b[0] + 1e-7).floor() as i32..=(b[3] - 1e-7).floor() as i32 { for y in (b[1] + 1e-7).floor() as i32..=(b[4] - 1e-7).floor() as i32 { for z in (b[2] + 1e-7).floor() as i32..=(b[5] - 1e-7).floor() as i32 {
        if srv.bf([x, y, z]).suffocating { return false; }
    } } }
    true
}

/// Camel's constructor: CamelMoveControl / CamelLookControl, the navigation floating and walking over fences, makeBrain.
pub fn init(srv: &mut Server, m: &mut Mob) {
    let sensors: Vec<Box<dyn SensorImpl>> = vec![Box::new(sensor::NearestLiving::default()), Box::new(sensor::HurtBy), Box::new(Tempting), Box::new(sensor::Adult)];
    let mut br = Brain::new(srv, &MEMS, sensors);
    br.add_activity(Act::Core, 0, vec![Swim::new(0.8), Ctl::beh(vec![(Mem::IsPanicking, Registered), (Mem::HurtBy, Registered)], 100, 120, Panic { speed: 4.0 }),
        LookAtTargetSink::new(45, 90), MoveToTargetSink::new(150, 250), countdown(Mem::TemptationCooldownTicks), countdown(Mem::GazeCooldownTicks)]);
    let follow = Ctl::beh(vec![(Mem::LookTarget, Registered), (Mem::WalkTarget, Registered), (Mem::TemptationCooldownTicks, Absent), (Mem::IsTempted, Registered),
        (Mem::TemptingPlayer, Present), (Mem::BreedTarget, Absent), (Mem::IsPanicking, Absent)], 60, 60, FollowTemptation);
    let baby = Ctl::shot(If { inner: Box::new(BabyFollowAdult) });
    let run2 = Ctl::run_one(srv, vec![], vec![(follow, 1), (baby, 1)]);
    let stroll = Ctl::shot(If { inner: match RandomStroll::new(2.0, true) { Ctl::Shot(s) => s.trig, _ => Box::new(BabyFollowAdult) } });
    let from_look = Ctl::shot(WalkFromLook { pred: |m| !refuse_to_move(m), speed: Speed::Const(2.0), close: 3 });
    let run4 = Ctl::run_one(srv, vec![(Mem::WalkTarget, Absent)], vec![(stroll, 1), (from_look, 1), (Ctl::beh(vec![], 60, 60, RandomSitting { ticks: 20 * 20 }), 1), (Ctl::nothing(30, 60), 1)]);
    let love = Ctl::beh(vec![(Mem::NearestVisibleLivingEntities, Present), (Mem::BreedTarget, Absent), (Mem::WalkTarget, Registered), (Mem::LookTarget, Registered), (Mem::IsPanicking, Registered)], 350, 350, MakeLove { at: 0 });
    let look = Ctl::beh(vec![(Mem::LookTarget, Absent), (Mem::GazeCooldownTicks, Absent)], 60, 60, RandomLookAround);
    br.add_activity_pairs(Act::Idle, vec![(0, SetEntityLookTargetSometimes::new(|l: &Liv| l.player.is_some(), 6.0, 30, 60)), (1, love), (2, run2), (3, look), (4, run4)]);
    br.set_core_activities(&[Act::Core]);
    br.set_default_activity(Act::Idle);
    br.use_default_activity();
    br.after_tick = Some(|_srv, _m, br| br.set_active_activity_to_first_valid(&[Act::Idle]));
    m.brain = Some(Box::new(br));
}
fn countdown(mem: Mem) -> Ctl { Ctl::beh(vec![(mem, Present)], 60, 60, CountDown { mem }) }

/// BehaviorBuilder.triggerIf(not refuseToMove, inner).
#[derive(Clone, Debug)]
struct If { inner: Box<dyn Trigger> }
impl Trigger for If {
    fn name(&self) -> &'static str { self.inner.name() }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) -> bool { !refuse_to_move(m) && self.inner.trigger(srv, m, br, t) }
}
/// CountDownCooldownTicks.
#[derive(Clone, Debug)]
struct CountDown { mem: Mem }
impl Task for CountDown {
    fn name(&self) -> &'static str { "CountDownCooldownTicks" }
    // unit DT12: CountDownCooldownTicks.timedOut is false (the behaviour runs until the memory reaches 0, not 60 ticks)
    fn timed_out(&mut self, _: i64, _: i64) -> bool { false }
    fn still(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) -> bool { matches!(br.get(self.mem), Some(MemVal::Int(i)) if *i > 0) }
    fn tick(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) { if let Some(MemVal::Int(i)) = br.get(self.mem).cloned() { br.put(self.mem, MemVal::Int(i - 1)); } }
    fn stop(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) { br.erase(self.mem); }
}
/// CamelAi.CamelPanic (AnimalPanic with standUpInstantly at the start).
#[derive(Clone, Debug)]
struct Panic { speed: f32 }
impl Task for Panic {
    fn name(&self) -> &'static str { "CamelPanic" }
    fn extra(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain) -> bool {
        matches!(br.get(Mem::HurtBy), Some(MemVal::Damage { ty, .. }) if super::super::Src::env(ty).panic()) || br.has(Mem::IsPanicking)
    }
    fn still(&mut self, _: &mut Server, _: &mut Mob, _: &mut Brain, _: i64) -> bool { true }
    fn start(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) { srv.camel_stand_up_instantly(m); br.put(Mem::IsPanicking, MemVal::Bool(true)); br.erase(Mem::WalkTarget); }
    fn stop(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) { br.erase(Mem::IsPanicking); }
    fn tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) {
        if !m.nav.is_done() { return; }
        let p = if m.on_fire() { water_near(srv, m) } else { None };
        let p = p.or_else(|| super::super::goals::land_random_pos(srv, m, 5, 4));
        if let Some(v) = p { br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::vec(v, self.speed, 0))); }
    }
}
/// AnimalPanic.lookForWater for a mob 2 wide: the closest cell (5 around, 1 up or down) whose 2 x 2 to the south-east is all water.
fn water_near(srv: &Server, m: &Mob) -> Option<[f64; 3]> {
    let c = m.cell();
    let id = srv.s.blk(c[0], c[1], c[2]).unwrap_or(srv.d.air);
    if !crate::fluid::coll(&srv.d, id).is_empty() { return None; }
    let mut cands: Vec<[i32; 3]> = vec![];
    for dy in -1..=1 { for dx in -5..=5 { for dz in -5..=5 { cands.push([dx, dy, dz]); } } }
    cands.sort_by_key(|d| d[0].abs() + d[1].abs() + d[2].abs());
    let w = |p: [i32; 3]| srv.bf(p).fluid == 1;
    cands.into_iter().map(|d| [c[0] + d[0], c[1] + d[1], c[2] + d[2]]).find(|p| w(*p) && w([p[0] + 1, p[1], p[2]]) && w([p[0], p[1], p[2] + 1]) && w([p[0] + 1, p[1], p[2] + 1]))
        .map(|p| [p[0] as f64 + 0.5, p[1] as f64, p[2] as f64 + 0.5])
}
/// FollowTemptation (speed 2.5; close enough 2.5 for a calf, 3.5 for an adult).
#[derive(Clone, Debug)]
struct FollowTemptation;
impl Task for FollowTemptation {
    fn name(&self) -> &'static str { "FollowTemptation" }
    fn timed_out(&mut self, _: i64, _: i64) -> bool { false }
    fn still(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) -> bool { br.has(Mem::TemptingPlayer) && !br.has(Mem::BreedTarget) && !br.has(Mem::IsPanicking) }
    fn start(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) { br.put(Mem::IsTempted, MemVal::Bool(true)); }
    fn stop(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) {
        br.put(Mem::TemptationCooldownTicks, MemVal::Int(100)); br.put(Mem::IsTempted, MemVal::Bool(false)); br.erase(Mem::WalkTarget); br.erase(Mem::LookTarget);
    }
    fn tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) {
        let Some(p) = br.get_entity(Mem::TemptingPlayer).and_then(|p| srv.liv(p)) else { return };
        br.put(Mem::LookTarget, MemVal::Look(Tracker::Entity { id: p.id, eye: true }));
        let d = if m.baby { 2.5 } else { 3.5 };
        if super::super::dist2(m.pos, p.pos) < d * d { br.erase(Mem::WalkTarget); }
        else { br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::entity(p.id, 2.5, 2))); }
    }
}
/// BabyFollowAdult.create(UniformInt(5, 16), 2.5).
#[derive(Clone, Debug)]
struct BabyFollowAdult;
impl Trigger for BabyFollowAdult {
    fn name(&self) -> &'static str { "BabyFollowAdult" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::NearestVisibleAdult, Present), (Mem::LookTarget, Registered), (Mem::WalkTarget, Absent)]) || !m.baby { return false; }
        let Some(a) = br.get_entity(Mem::NearestVisibleAdult).and_then(|a| srv.liv(a)) else { return false };
        let d = super::super::dist2(m.pos, a.pos);
        if d < 17.0 * 17.0 && !(d < 25.0) {
            br.put(Mem::LookTarget, MemVal::Look(Tracker::Entity { id: a.id, eye: true }));
            br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::entity(a.id, 2.5, 4)));
            return true;
        }
        false
    }
}
/// RandomLookAround(UniformInt(150, 250), 30, 0, 0).
#[derive(Clone, Debug)]
struct RandomLookAround;
impl Task for RandomLookAround {
    fn name(&self) -> &'static str { "RandomLookAround" }
    fn timed_out(&mut self, _: i64, _: i64) -> bool { false }
    fn start(&mut self, _: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) {
        use crate::jrand::{mth_cos, mth_sin};
        let f = (m.rng.next_float() * 0.0 + 0.0).clamp(-90.0, 90.0);
        let g = super::super::wrap(m.yaw + 2.0 * m.rng.next_float() * 30.0 - 30.0);
        // Vec3.directionFromRotation(f, g)
        let (a, b) = (mth_cos(-g * super::super::DEG - std::f32::consts::PI), mth_sin(-g * super::super::DEG - std::f32::consts::PI));
        let (c, d) = (-mth_cos(-f * super::super::DEG), mth_sin(-f * super::super::DEG));
        let v = [(b * c) as f64, d as f64, (a * c) as f64];
        br.put(Mem::LookTarget, MemVal::Look(Tracker::point([m.pos[0] + v[0], m.eye_y() + v[1], m.pos[2] + v[2]])));
        let n = m.rng.next_int_b(250 - 150 + 1) + 150;
        br.put(Mem::GazeCooldownTicks, MemVal::Int(n));
    }
}
/// CamelAi.RandomSitting(20): sits down or stands up after 20 seconds in a pose.
#[derive(Clone, Debug)]
struct RandomSitting { ticks: i64 }
impl Task for RandomSitting {
    fn name(&self) -> &'static str { "RandomSitting" }
    fn extra(&mut self, srv: &mut Server, m: &mut Mob, _: &mut Brain) -> bool {
        !m.in_water && pose_time(m) >= self.ticks && !super::super::leash::leashed(m) && m.ground && srv.controller_of(m).is_none() && can_change_pose(srv, m)
    }
    fn start(&mut self, srv: &mut Server, m: &mut Mob, _: &mut Brain, _: i64) {
        if sitting(m) { srv.camel_stand_up(m); } else if !srv.is_panicking(m) { srv.camel_sit_down(m); }
    }
}
/// AnimalMakeLove(CAMEL): speed 1, close enough 2, a calf 60 + nextInt(50) ticks after the start.
#[derive(Clone, Debug)]
struct MakeLove { at: i64 }
fn lock_gaze(srv: &mut Server, br: &mut Brain, me: i32, other: i32) {
    br.put(Mem::LookTarget, MemVal::Look(Tracker::Entity { id: other, eye: true }));
    br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::entity(other, 1.0, 2)));
    if let Some(ob) = srv.ents.get_mut(other).and_then(|o| o.brain.as_mut()) {
        ob.put(Mem::LookTarget, MemVal::Look(Tracker::Entity { id: me, eye: true }));
        ob.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::entity(me, 1.0, 2)));
    }
}
impl MakeLove {
    fn partner(srv: &Server, m: &mut Mob, br: &mut Brain) -> Option<i32> {
        sensor::visible_find_closest(srv, m, br, &mut |s, me, l| l.kind == Some(Kind::Camel) && s.ents.get(l.id).map_or(false, |o| s.can_mate(me, o) && !s.is_panicking(o)))
    }
}
impl Task for MakeLove {
    fn name(&self) -> &'static str { "AnimalMakeLove" }
    fn extra(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) -> bool { m.own.in_love > 0 && MakeLove::partner(srv, m, br).is_some() }
    fn start(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) {
        let Some(o) = MakeLove::partner(srv, m, br) else { return };
        br.put(Mem::BreedTarget, MemVal::Entity(o));
        let me = m.id;
        if let Some(ob) = srv.ents.get_mut(o).and_then(|x| x.brain.as_mut()) { ob.put(Mem::BreedTarget, MemVal::Entity(me)); }
        lock_gaze(srv, br, me, o);
        self.at = t + (60 + m.rng.next_int_b(50)) as i64;
    }
    fn still(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) -> bool {
        let Some(o) = br.get_entity(Mem::BreedTarget) else { return false };
        let Some(om) = srv.ents.get(o) else { return false };
        if om.kind != Kind::Camel || !om.alive() || !srv.can_mate(m, om) || srv.is_panicking(om) || srv.is_panicking(m) { return false; }
        sensor::visible_contains(srv, m, br, o) && t <= self.at
    }
    fn tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) {
        let Some(o) = br.get_entity(Mem::BreedTarget) else { return };
        lock_gaze(srv, br, m.id, o);
        let Some(p) = srv.ent_pos(o) else { return };
        if super::super::dist2(m.pos, p) < 9.0 && t >= self.at {
            srv.spawn_child_from_breeding(m, o);
            br.erase(Mem::BreedTarget);
            if let Some(ob) = srv.ents.get_mut(o).and_then(|x| x.brain.as_mut()) { ob.erase(Mem::BreedTarget); }
        }
    }
    fn stop(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) { br.erase(Mem::BreedTarget); br.erase(Mem::WalkTarget); br.erase(Mem::LookTarget); self.at = 0; }
}
/// TemptingSensor(CamelAi.getTemptations): the nearest player within 10 (non-combat, sight ignored) holding a cactus, not riding the camel.
#[derive(Clone, Debug)]
struct Tempting;
impl SensorImpl for Tempting {
    fn name(&self) -> &'static str { "camel_temptations" }
    fn requires(&self) -> Vec<Mem> { vec![Mem::TemptingPlayer] }
    fn do_tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) {
        let c = super::super::goals::Cond { los: false, ..super::super::goals::Cond::non_combat(10.0) };
        let riders = srv.passengers_of(m.id);
        let mut list: Vec<Liv> = (0..srv.players.len()).map(|pi| srv.player_liv(pi)).filter(|l| !l.spectator).collect();
        list.retain(|l| {
            let p = &srv.players[l.player.unwrap_or(0)];
            let cactus = |s: &super::super::super::items::Slot| s.as_ref().map_or(false, |i| i.id == "cactus");
            srv.cond_test(m, &c, l) && super::super::dist2(l.pos, m.pos) < 100.0 && (cactus(p.held_item()) || cactus(&p.inv[45])) && !riders.contains(&l.id)
        });
        list.sort_by(|a, b| super::super::dist2(a.pos, m.pos).total_cmp(&super::super::dist2(b.pos, m.pos)));
        br.set(Mem::TemptingPlayer, list.first().map(|l| MemVal::Entity(l.id)));
    }
}

impl Server {
    pub fn camel_sit_down(&mut self, m: &mut Mob) { set_now(m, self.game_time()); if !sitting(m) { let t = self.game_time(); set_pose_tick(m, -t); } }
    pub fn camel_stand_up(&mut self, m: &mut Mob) { set_now(m, self.game_time()); if sitting(m) { let t = self.game_time(); set_pose_tick(m, t); } }
    pub fn camel_stand_up_instantly(&mut self, m: &mut Mob) { let t = self.game_time(); set_now(m, t); set_pose_tick(m, (t - 52 - 1).max(0)); }
    pub fn camel_in_transition(&mut self, m: &mut Mob) -> bool { set_now(m, self.game_time()); in_transition(m) }
    /// Camel.tick after AbstractHorse.tick: the dash ends under 50 on the ground (in a liquid, riding), the cooldown counts, a camel that
    /// refuses to move keeps its head within 30 of its body, a sitting camel in water stands up.
    pub fn camel_tick_end(&mut self, m: &mut Mob) {
        set_now(m, self.game_time());
        let riding = self.vehicle_id(m.id).is_some();
        let h = hb(m);
        if h.dash && h.dash_cooldown < 50 && (m.ground || m.in_water || m.in_lava() || riding) { set_dash(m, false); }
        if let Some(h) = m.hb.as_mut() { if h.dash_cooldown > 0 { h.dash_cooldown -= 1; } }
        if refuse_to_move(m) {
            // Mob.clampHeadRotationToBody (getMaxHeadYRot 30)
            let g = m.head;
            let hh = super::super::wrap(m.body - g);
            let i = super::super::wrap(m.body - g).clamp(-30.0, 30.0);
            m.head = g + hh - i;
        }
        if sitting(m) && m.in_water { self.camel_stand_up_instantly(m); }
    }
    /// Camel.handleEating (cactus): heal 2, in love when tame and of age, a calf grows 10 seconds; the eating sound's pitch.
    pub fn camel_eating(&mut self, pi: usize, m: &mut Mob, held: &str) -> bool {
        if held != "cactus" { return false; }
        let bl = m.hp < m.max_hp();
        if bl { let h = m.hp; m.set_hp(h + 2.0); }
        let bl2 = m.own.age == 0 && m.own.in_love <= 0;
        if bl2 { let eid = self.players[pi].eid; self.set_in_love(m, Some(eid)); }
        let bl3 = m.baby;
        if bl3 { self.age_up(m, 10, false); }
        if !bl && !bl2 && !bl3 { return false; }
        let _ = m.rng.next_float(); let _ = m.rng.next_float();
        true
    }
    /// Camel.mobInteract.
    pub fn camel_interact(&mut self, pi: usize, m: &mut Mob, slot: usize, held: &str) -> bool {
        set_now(m, self.game_time());
        if self.players[pi].sneak && !m.baby { self.horse_open_inventory(pi, m); return true; }
        if held == "saddle" && self.saddle_interact(pi, m, slot) { return true; }
        if held == "cactus" { let ok = self.camel_eating(pi, m, held); if ok { self.consume_hand(pi, slot, 1); } return ok; }
        if self.passengers_of(m.id).len() < 2 && !m.baby { self.do_player_ride(pi, m); }
        true
    }
    /// Camel.getPassengerAttachmentPoint: the body anchor's height (getBodyAnchorAnimationYOffset through the pose's transition), the
    /// seat 0.5 forward (the second -0.7, an animal 0.2 further), scaled and turned.
    pub fn camel_passenger_point(&self, m: &Mob, rider: i32, ix: usize) -> [f64; 3] {
        let f = if m.baby { 0.45f32 } else { 1.0 };
        let first = ix == 0;
        let n = self.passengers_of(m.id).len();
        let mut g = 0.5f32;
        let h = if m.removed { 0.01 } else { anchor_y(m, first, m.h, f) };
        if n > 1 { if !first { g = -0.7; } if self.ents.get(rider).map_or(false, |r| r.kind.animal()) { g += 0.2; } }
        super::super::ride::y_rot([0.0, h, (g * f) as f64], -m.yaw * super::super::DEG)
    }
    /// CamelMoveControl.tick's stand-up before MoveControl.tick (not while leashed).
    pub fn camel_move_control_pre(&mut self, m: &mut Mob) {
        set_now(m, self.game_time());
        if m.mv.op == 1 && !super::super::leash::leashed(m) && sitting(m) && !in_transition(m) && can_change_pose(self, m) { self.camel_stand_up(m); }
    }
}
/// Camel.getBodyAnchorAnimationYOffset(first, 0, dimensions of the pose, scale).
fn anchor_y(m: &Mob, first: bool, height: f32, g: f32) -> f64 {
    let mut d = (height - 0.375 * g) as f64;
    let h = g * 1.43;
    let i = h - g * 0.2;
    let j = h - i;
    let bl2 = in_transition(m);
    let bl3 = sitting(m);
    if bl2 {
        let k = if bl3 { 40 } else { 52 };
        let (l, mm) = if bl3 { (28, if first { 0.5 } else { 0.1 }) } else { (if first { 24 } else { 32 }, if first { 0.6 } else { 0.35 }) };
        let n = (pose_time(m) as f32).clamp(0.0, k as f32);
        let bl4 = n < l as f32;
        let o = if bl4 { n / l as f32 } else { (n - l as f32) / (k - l) as f32 };
        let p = h - mm * i;
        let lerp = |t: f32, a: f32, b: f32| a + t * (b - a);
        d += if bl3 { lerp(o, if bl4 { h } else { p }, if bl4 { p } else { j }) } else { lerp(o, if bl4 { j - h } else { j - p }, if bl4 { j - p } else { 0.0 }) } as f64;
    }
    if bl3 && !bl2 { d += j as f64; }
    d
}

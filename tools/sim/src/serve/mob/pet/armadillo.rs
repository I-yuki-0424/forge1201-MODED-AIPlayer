//! Armadillo and ArmadilloAi (vanilla 1.21.1, unit U10):
//!   Armadillo: ARMADILLO_STATE 17 (idle, rolling, scared, unrolling; inStateTicks reset when it changes), scuteTime (the mob's random:
//!     nextInt(6000) + 6000 in the constructor and after each drop), customServerAiStep (brain, updateActivity, the scute drop of an adult),
//!     tick (clampHeadRotationToBody while scared, inStateTicks), getAgeScale 0.6, isScaredBy (the box inflated 7 / 2 / 7: undead, the last
//!     attacker, a sprinting or riding player), rollUp (stopInPlace, resetLove) / rollOut, hurt ((f - 1) / 2 while scared), actuallyHurt
//!     (DANGER_DETECTED_RECENTLY for 80 ticks and rollUp when a living entity hit it, rollOut on PANIC_ENVIRONMENTAL_CAUSES), mobInteract
//!     (the brush: a scute from an adult, 16 durability; scared: nothing), canStayRolledUp, canFallInLove, getMaxHeadYRot (0 / 32), the
//!     body rotation frozen while scared, the saved fields, checkArmadilloSpawnRules (ARMADILLO_SPAWNABLE_ON).
//!   ArmadilloAi: CORE (Swim 0.8, ArmadilloPanic 2.0 on PANIC_ENVIRONMENTAL_CAUSES with rollOut, LookAtTargetSink, MoveToTargetSink not while
//!     scared, CountDownCooldownTicks of the temptation and the gaze, ARMADILLO_ROLLING_OUT), IDLE (SetEntityLookTargetSometimes, AnimalMakeLove
//!     1.0 / 1, RunOne of FollowTemptation (close 1 for a baby, 2) and BabyFollowAdult, RandomLookAround(150-250, 30, 0, 0), RunOne of the
//!     stroll, SetWalkTargetFromLookTarget and DoNothing), PANIC (ArmadilloBallUp: the peek timer from the mob's random, SCARED / UNROLLING
//!     by the danger memory's time to live), the ARMADILLO_SCARE_DETECTED sensor (MobSensor, scan rate 5).
//! Differences: leashes do not exist here (canStayRolledUp's isLeashed is false); the client animations (event 64's peek) only as the event.
use super::super::amphib::axolotl::{countdown, BabyFollowAdult, FollowTemptation, MakeLove, Panic, Tempting};
use super::super::brain::behavior::{Ctl, Task, Trigger};
use super::super::brain::behaviors::{LookAtTargetSink, MoveToTargetSink, RandomStroll, SetEntityLookTargetSometimes, Speed, Swim, WalkFromLook};
use super::super::brain::sensor::{self, SensorImpl};
use super::super::brain::{Act, Brain, Mem, MemSt, MemVal, Tracker};
use super::super::{Kind, Liv, Mob, Server, Src};
use super::st;
use MemSt::{Absent, Present, Registered};

/// Armadillo.ArmadilloState: (name, isThreatened, animationDuration) by id.
pub const STATES: [(&str, bool, i64); 4] = [("idle", false, 0), ("rolling", true, 10), ("scared", true, 50), ("unrolling", true, 30)];
pub const IDLE: u8 = 0; pub const ROLLING: u8 = 1; pub const SCARED: u8 = 2; pub const UNROLLING: u8 = 3;

#[derive(Clone, Debug, Default)]
pub struct ArmSt { pub state: u8, pub in_state: i64, pub scute_time: i32 }
fn a(m: &Mob) -> ArmSt { m.pet.as_ref().map(|p| p.arm.clone()).unwrap_or_default() }
fn am(m: &mut Mob) -> &mut ArmSt { &mut st(m).arm }
pub fn state(m: &Mob) -> u8 { a(m).state }
pub fn scared(m: &Mob) -> bool { m.kind == Kind::Armadillo && state(m) != IDLE }
/// ArmadilloState.shouldHideInShell(inStateTicks).
pub fn hides_in_shell(m: &Mob) -> bool { let s = a(m); match s.state { ROLLING => s.in_state > 5, SCARED => true, UNROLLING => s.in_state < 26, _ => false } }
/// Armadillo.switchToState (onSyncedDataUpdated resets inStateTicks when the value changes).
pub fn switch_to(m: &mut Mob, s: u8) { let x = am(m); if x.state != s { x.state = s; x.in_state = 0; m.dirty.own = true; } }
fn should_switch_to_scared(m: &Mob) -> bool { let s = a(m); s.state == ROLLING && s.in_state > STATES[ROLLING as usize].2 }
/// Armadillo.pickNextScuteDropTime (the mob's random).
fn next_scute(m: &mut Mob) -> i32 { m.rng.next_int_b(6000) + 6000 }
/// Armadillo.getMaxHeadYRot.
pub fn max_head_y_rot(m: &Mob) -> f32 { if scared(m) { 0.0 } else { 32.0 } }
/// Armadillo.hurt: (f - 1) / 2 while scared.
pub fn hurt_amount(m: &Mob, f: f32) -> f32 { if scared(m) { (f - 1.0) / 2.0 } else { f } }

const MEMS: [Mem; 15] = [Mem::IsPanicking, Mem::HurtBy, Mem::HurtByEntity, Mem::WalkTarget, Mem::LookTarget, Mem::CantReachWalkTargetSince, Mem::Path, Mem::NearestVisibleLivingEntities,
    Mem::TemptingPlayer, Mem::TemptationCooldownTicks, Mem::GazeCooldownTicks, Mem::IsTempted, Mem::BreedTarget, Mem::NearestVisibleAdult, Mem::DangerDetectedRecently];

/// Armadillo's constructor (scuteTime) and ArmadilloAi.makeBrain.
pub fn init(srv: &mut Server, m: &mut Mob) {
    let t = next_scute(m);
    am(m).scute_time = t;
    let sensors: Vec<Box<dyn SensorImpl>> = vec![Box::new(sensor::NearestLiving::default()), Box::new(sensor::HurtBy), Box::new(Tempting { item: "spider_eye", name: "armadillo_temptations" }),
        Box::new(sensor::Adult), Box::new(ScareDetector)];
    let mut br = Brain::new(srv, &MEMS, sensors);
    let sink = Ctl::beh(vec![(Mem::CantReachWalkTargetSince, Registered), (Mem::Path, Absent), (Mem::WalkTarget, Present)], 150, 250, ArmSink(MoveToTargetSink::default()));
    br.add_activity(Act::Core, 0, vec![Swim::new(0.8), Ctl::beh(vec![(Mem::IsPanicking, Registered), (Mem::HurtBy, Registered)], 100, 120, ArmPanic(Panic { speed: 2.0 })),
        LookAtTargetSink::new(45, 90), sink, countdown(Mem::TemptationCooldownTicks), countdown(Mem::GazeCooldownTicks), Ctl::shot(RollingOut)]);
    let tempt = Ctl::beh(vec![(Mem::LookTarget, Registered), (Mem::WalkTarget, Registered), (Mem::TemptationCooldownTicks, Absent), (Mem::IsTempted, Registered),
        (Mem::TemptingPlayer, Present), (Mem::BreedTarget, Absent), (Mem::IsPanicking, Absent)], 60, 60, ArmTempt(FollowTemptation { speed: Speed::Const(1.25), close: 2.0 }));
    let follow = Ctl::run_one(srv, vec![], vec![(tempt, 1), (Ctl::shot(BabyFollowAdult { speed: Speed::Const(1.25) }), 1)]);
    let look = Ctl::beh(vec![(Mem::LookTarget, Absent), (Mem::GazeCooldownTicks, Absent)], 60, 60, RandomLookAround);
    let walk = Ctl::run_one(srv, vec![(Mem::WalkTarget, Absent)], vec![(RandomStroll::new(1.0, true), 1), (Ctl::shot(WalkFromLook { pred: |_| true, speed: Speed::Const(1.0), close: 3 }), 1), (Ctl::nothing(30, 60), 1)]);
    br.add_activity_pairs(Act::Idle, vec![(0, SetEntityLookTargetSometimes::new(|l: &Liv| l.player.is_some(), 6.0, 30, 60)), (1, MakeLove::ctl(Kind::Armadillo, 1.0, 1)), (2, follow), (3, look), (4, walk)]);
    br.add_activity_with_conditions(Act::Panic, vec![(0, Ctl::beh(vec![], 6000, 6000, BallUp::default()))], vec![(Mem::DangerDetectedRecently, Present), (Mem::IsPanicking, Absent)]);
    br.set_core_activities(&[Act::Core]);
    br.set_default_activity(Act::Idle);
    br.use_default_activity();
    // Armadillo.customServerAiStep: ArmadilloAi.updateActivity after the brain's tick
    br.after_tick = Some(|_srv, _m, br| br.set_active_activity_to_first_valid(&[Act::Panic, Act::Idle]));
    m.brain = Some(Box::new(br));
}

/// Armadillo.canStayRolledUp (the brain passed while it ticks: isPanicking reads IS_PANICKING).
fn can_stay_rolled_up(srv: &Server, m: &Mob, br: Option<&Brain>) -> bool {
    let panicking = br.or(m.brain.as_deref()).map_or(false, |b| b.has(Mem::IsPanicking));
    !panicking && !m.in_water && !m.in_lava() && !srv.ents.ride.vehicle_of.contains_key(&m.id) && srv.passengers_of(m.id).is_empty()
}
/// Armadillo.rollUp: stopInPlace, resetLove, ROLLING.
fn roll_up(m: &mut Mob) {
    if scared(m) { return; }
    m.nav.stop(); m.xxa = 0.0; m.yya = 0.0; m.speed = 0.0; m.zza = 0.0;
    m.own.in_love = 0;
    switch_to(m, ROLLING);
}
/// Armadillo.rollOut.
fn roll_out(m: &mut Mob) { if scared(m) { switch_to(m, IDLE); } }
/// Armadillo.isScaredBy.
fn scared_by(srv: &Server, m: &Mob, l: &Liv) -> bool {
    let b = m.bb();
    let q = [b[0] - 7.0, b[1] - 2.0, b[2] - 7.0, b[3] + 7.0, b[4] + 2.0, b[5] + 7.0];
    if !super::super::meets(&q, &super::liv_bb(l)) { return false; }
    if l.kind.map_or(false, |k| k.undead()) { return true; }
    if m.hurt_by == Some(l.id) { return true; }
    match l.player { Some(pi) => !l.spectator && (srv.players[pi].sprint || srv.ents.ride.vehicle_of.contains_key(&l.id)), None => false }
}

impl Server {
    /// Armadillo.customServerAiStep after the brain and updateActivity: an adult's scute.
    pub fn armadillo_custom_step(&mut self, m: &mut Mob) {
        if m.alive() && !m.baby {
            am(m).scute_time -= 1;
            if a(m).scute_time <= 0 { self.spawn_at(m, "armadillo_scute", 1, 0.0); let t = next_scute(m); am(m).scute_time = t; }
        }
    }
    /// Armadillo.tick after Entity.tick: clampHeadRotationToBody while scared, inStateTicks.
    pub fn armadillo_tick(&mut self, m: &mut Mob) {
        if scared(m) {
            let f = max_head_y_rot(m); let g = m.head;
            let h = super::super::wrap(m.body - g); let i = super::super::wrap(m.body - g).clamp(-f, f);
            m.head = g + h - i;
        }
        am(m).in_state += 1;
    }
    /// Armadillo.actuallyHurt after LivingEntity's.
    pub fn armadillo_actually_hurt(&mut self, m: &mut Mob, src: &Src) {
        if m.hp <= 0.0 { return; }
        if src.attacker.map_or(false, |e| self.liv(e).is_some()) {
            if let Some(br) = m.brain.as_mut() { br.put_expiry(Mem::DangerDetectedRecently, MemVal::Bool(true), 80); }
            if can_stay_rolled_up(self, m, None) { roll_up(m); }
        } else if super::env_panic(src.ty) { roll_out(m); }
    }
    /// Armadillo.mobInteract: the brush takes an adult's scute (16 durability); scared, nothing else; then Animal's.
    pub fn armadillo_interact(&mut self, pi: usize, m: &mut Mob, slot: usize, held: &str) -> bool {
        if held == "brush" && !m.baby {
            self.spawn_at(m, "armadillo_scute", 1, 0.0);
            super::hurt_hand(self, pi, slot, 16);
            return true;
        }
        if scared(m) { return false; }
        self.animal_mob_interact(pi, m, slot, held)
    }
}

/// MoveToTargetSink with the armadillo's start condition (not while scared).
#[derive(Clone, Debug)]
struct ArmSink(MoveToTargetSink);
impl Task for ArmSink {
    fn name(&self) -> &'static str { "MoveToTargetSink" }
    fn extra(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) -> bool { if scared(m) { return false; } self.0.extra(srv, m, br) }
    fn start(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) { self.0.start(srv, m, br, t) }
    fn tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) { self.0.tick(srv, m, br, t) }
    fn stop(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) { self.0.stop(srv, m, br, t) }
    fn still(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) -> bool { self.0.still(srv, m, br, t) }
    fn timed_out(&mut self, end: i64, t: i64) -> bool { self.0.timed_out(end, t) }
}
/// ArmadilloAi.ArmadilloPanic: AnimalPanic on PANIC_ENVIRONMENTAL_CAUSES; start rolls out first.
#[derive(Clone, Debug)]
struct ArmPanic(Panic);
impl Task for ArmPanic {
    fn name(&self) -> &'static str { "ArmadilloPanic" }
    fn extra(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain) -> bool { matches!(br.get(Mem::HurtBy), Some(MemVal::Damage { ty, .. }) if super::env_panic(ty)) || br.has(Mem::IsPanicking) }
    fn still(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) -> bool { self.0.still(srv, m, br, t) }
    fn start(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) { roll_out(m); self.0.start(srv, m, br, t) }
    fn stop(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) { self.0.stop(srv, m, br, t) }
    fn tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) { self.0.tick(srv, m, br, t) }
}
/// FollowTemptation(1.25, a baby 1.0 / else 2.0 close enough).
#[derive(Clone, Debug)]
struct ArmTempt(FollowTemptation);
impl Task for ArmTempt {
    fn name(&self) -> &'static str { "FollowTemptation" }
    fn timed_out(&mut self, _: i64, _: i64) -> bool { false }
    fn still(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) -> bool { self.0.still(srv, m, br, t) }
    fn start(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) { self.0.start(srv, m, br, t) }
    fn stop(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) { self.0.stop(srv, m, br, t) }
    fn tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) { self.0.close = if m.baby { 1.0 } else { 2.0 }; self.0.tick(srv, m, br, t) }
}
/// ARMADILLO_ROLLING_OUT: without DANGER_DETECTED_RECENTLY a scared armadillo rolls out.
#[derive(Clone, Debug)]
struct RollingOut;
impl Trigger for RollingOut {
    fn name(&self) -> &'static str { "ArmadilloRollingOut" }
    fn trigger(&mut self, _: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::DangerDetectedRecently, Absent)]) { return false; }
        if scared(m) { roll_out(m); true } else { false }
    }
}
/// RandomLookAround(UniformInt(150, 250), 30, 0, 0).
#[derive(Clone, Debug)]
struct RandomLookAround;
impl Task for RandomLookAround {
    fn name(&self) -> &'static str { "RandomLookAround" }
    fn start(&mut self, _: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) {
        use crate::jrand::{mth_cos, mth_sin};
        let f = (m.rng.next_float() * 0.0 + 0.0).clamp(-90.0, 90.0);
        let g = super::super::wrap(m.yaw + 2.0 * m.rng.next_float() * 30.0 - 30.0);
        // Vec3.directionFromRotation(f, g)
        let r = std::f32::consts::PI / 180.0;
        let (h, i) = (mth_cos(-g * r - std::f32::consts::PI), mth_sin(-g * r - std::f32::consts::PI));
        let (j, k) = (-mth_cos(-f * r), mth_sin(-f * r));
        let v = [(i * j) as f64, k as f64, (h * j) as f64];
        br.put(Mem::LookTarget, MemVal::Look(Tracker::point([m.pos[0] + v[0], m.eye_y() + v[1], m.pos[2] + v[2]])));
        let c = m.rng.next_int_b(101) + 150;
        br.put(Mem::GazeCooldownTicks, MemVal::Int(c));
    }
}
/// ArmadilloAi.ArmadilloBallUp (Behavior(Map.of(), 6000)).
#[derive(Clone, Debug, Default)]
struct BallUp { peek: i32, danger_was: bool }
impl BallUp { fn pick(m: &mut Mob) -> i32 { STATES[SCARED as usize].2 as i32 + m.rng.next_int_b(301) + 100 } }
impl Task for BallUp {
    fn name(&self) -> &'static str { "ArmadilloBallUp" }
    fn extra(&mut self, _: &mut Server, m: &mut Mob, _: &mut Brain) -> bool { m.ground }
    fn still(&mut self, _: &mut Server, m: &mut Mob, _: &mut Brain, _: i64) -> bool { STATES[state(m) as usize].1 }
    fn start(&mut self, _: &mut Server, m: &mut Mob, _: &mut Brain, _: i64) { roll_up(m); }
    fn stop(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) { if !can_stay_rolled_up(srv, m, Some(br)) { roll_out(m); } }
    fn tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) {
        if self.peek > 0 { self.peek -= 1; }
        if should_switch_to_scared(m) { switch_to(m, SCARED); return; }
        let s = state(m);
        let t = br.ttl(Mem::DangerDetectedRecently);
        let bl = t > 75;
        if bl != self.danger_was { self.peek = Self::pick(m); }
        self.danger_was = bl;
        let unroll = STATES[UNROLLING as usize].2;
        if s == SCARED {
            if self.peek == 0 && m.ground && bl { srv.ents.ev.push(super::super::track::Ev::Status(m.id, 64)); self.peek = Self::pick(m); }
            if t < unroll { switch_to(m, UNROLLING); }
        } else if s == UNROLLING && t > unroll { switch_to(m, SCARED); }
    }
}
/// SensorType.ARMADILLO_SCARE_DETECTED: MobSensor(5, isScaredBy, canStayRolledUp, DANGER_DETECTED_RECENTLY, 80).
#[derive(Clone, Debug)]
struct ScareDetector;
impl SensorImpl for ScareDetector {
    fn name(&self) -> &'static str { "armadillo_scare_detected" }
    fn requires(&self) -> Vec<Mem> { vec![Mem::NearestLivingEntities] }
    fn scan_rate(&self) -> i32 { 5 }
    fn do_tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) {
        if !can_stay_rolled_up(srv, m, Some(br)) { br.erase(Mem::DangerDetectedRecently); return; }
        let Some(MemVal::Entities(ids)) = br.get(Mem::NearestLivingEntities).cloned() else { return };
        if ids.iter().filter_map(|&i| srv.liv(i)).any(|l| scared_by(srv, m, &l)) { br.put_expiry(Mem::DangerDetectedRecently, MemVal::Bool(true), 80); }
    }
}

/// The armadillo's entity data (17 the state).
pub fn meta(m: &Mob, all: bool, out: &mut Vec<crate::json::J>) {
    use crate::json::J;
    let s = state(m);
    if s != IDLE || !all { out.push(J::Arr(vec![J::n(17.0), J::st("armadillo_state"), J::n(s as f64)])); }
}
/// Armadillo.readAdditionalSaveData.
pub fn read(m: &mut Mob, t: &crate::nbt::N) {
    let s = t.get("state").map(|v| v.str().to_string()).unwrap_or_default();
    let i = STATES.iter().position(|x| x.0 == s).unwrap_or(0) as u8;
    switch_to(m, i);
    if let Some(v) = t.get("scute_time") { am(m).scute_time = v.int() as i32; }
}

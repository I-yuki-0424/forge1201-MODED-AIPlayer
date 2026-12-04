//! Goat and GoatAi (vanilla 1.21.1, unit U10):
//!   Goat: DATA_IS_SCREAMING_GOAT 17, DATA_HAS_LEFT_HORN 18, DATA_HAS_RIGHT_HORN 19, finalizeSpawn (GoatAi.initMemories: the long jump and
//!     ram cooldowns from the level's random, screaming 1 in 50, ageBoundaryReached, an adult loses one horn 1 in 10), ageBoundaryReached
//!     (attack damage 1 / 2, horns), getBreedOffspring (initMemories, a parent's screaming or 2 %), mobInteract (milking), dropHorn (the
//!     horn's motion draws), the event 58 / 59 head lowering (lowerHeadTick), the LONG_JUMPING dimensions (0.9 x 1.3 x 0.7), the maluses of
//!     powder snow, isFood (wheat), the saved fields, checkGoatSpawnRules.
//!   GoatAi: CORE (Swim 0.8, AnimalPanic 2.0, LookAtTargetSink, MoveToTargetSink, the three CountDownCooldownTicks), IDLE with its conditions
//!     (SetEntityLookTargetSometimes 6 / 30-60, AnimalMakeLove, FollowTemptation 1.25, BabyFollowAdult 5-16 at 1.25, RunOne of RandomStroll,
//!     SetWalkTargetFromLookTarget and DoNothing), LONG_JUMP (LongJumpMidJump, LongJumpToRandomPos: the candidates by ceil(distSqr) weight,
//!     WeightedRandom from the level's random, the landing spot, LongJumpUtil.calculateJumpVectorForAngle with its clear-transition check,
//!     the 8 block path test, the 40 tick preparation, discardFriction), RAM (RamTarget: the no-aggro hit, the knockback by speed and
//!     effects, horns snapping on SNAPS_GOAT_HORN blocks, finishRam; PrepareRamNearestTarget: the ramming start 4-7 blocks in a horizontal
//!     line, sorted by distance and reachable, the 20 tick wait, the block edge), updateActivity (RAM, LONG_JUMP, IDLE).
//! Differences: Collections.shuffle of the jump angles draws from the goat's random (vanilla: an unseeded shared Random); the horn item has no
//! instrument component; shields do not halve the ram's knockback (isDamageSourceBlocked); calculateFallDamage's -10 is not applied here
//! (// UNIT fall damage).
use super::super::brain::behavior::{Ctl, Task, Trigger};
use super::super::brain::behaviors::{LookAtTargetSink, MoveToTargetSink, RandomStroll, SetEntityLookTargetSometimes, Speed, Swim, WalkFromLook};
use super::super::brain::sensor::{self, SensorImpl};
use super::super::brain::{Act, Brain, Mem, MemSt, MemVal, Tracker, WalkTarget};
use super::super::goals::Cond;
use super::super::{Kind, Liv, Mob, Server, Src};
use super::st;
use MemSt::{Absent, Present, Registered};

#[derive(Clone, Debug, Default)]
pub struct GoatSt {
    /// DATA_IS_SCREAMING_GOAT, the horns lost (DATA_HAS_LEFT_HORN / RIGHT negated), isLoweringHead, lowerHeadTick, Entity.discardFriction,
    /// Pose.LONG_JUMPING.
    pub screaming: bool, pub no_left: bool, pub no_right: bool, pub lowering: bool, pub lower_tick: i32, pub discard_friction: bool, pub long_jumping: bool,
}
fn gs(m: &Mob) -> GoatSt { m.pet.as_ref().map(|p| p.goat.clone()).unwrap_or_default() }
fn gm(m: &mut Mob) -> &mut GoatSt { &mut st(m).goat }
pub fn screaming(m: &Mob) -> bool { gs(m).screaming }
pub fn horns(m: &Mob) -> (bool, bool) { let g = gs(m); (!g.no_left, !g.no_right) }
pub fn discard_friction(m: &Mob) -> bool { m.pet.as_ref().map_or(false, |p| p.goat.discard_friction) }
fn set_horns(m: &mut Mob, l: bool, r: bool) { let g = gm(m); g.no_left = !l; g.no_right = !r; m.dirty.own = true; }

const MEMS: [Mem; 16] = [Mem::LookTarget, Mem::NearestVisibleLivingEntities, Mem::WalkTarget, Mem::CantReachWalkTargetSince, Mem::Path, Mem::AteRecently, Mem::BreedTarget,
    Mem::LongJumpCooldownTicks, Mem::LongJumpMidJump, Mem::TemptingPlayer, Mem::NearestVisibleAdult, Mem::TemptationCooldownTicks, Mem::IsTempted, Mem::RamCooldownTicks, Mem::RamTarget, Mem::IsPanicking];
/// UniformInt.sample with the level's random.
fn sample(srv: &mut Server, a: i32, b: i32) -> i32 { srv.s.rt.random.next_int_b(b - a + 1) + a }
fn rams(m: &Mob) -> (i32, i32) { if screaming(m) { (100, 300) } else { (600, 6000) } }

/// Goat's constructor (the navigation floats, the powder snow maluses) and makeBrain.
pub fn init(srv: &mut Server, m: &mut Mob) {
    use super::super::blocks::Pt;
    m.malus[Pt::PowderSnow as usize] = Some(-1.0); m.malus[Pt::DangerPowderSnow as usize] = Some(-1.0);
    let sensors: Vec<Box<dyn SensorImpl>> = vec![Box::new(sensor::NearestLiving::default()), Box::new(sensor::Players), Box::new(sensor::NearestItems), Box::new(sensor::Adult), Box::new(sensor::HurtBy), Box::new(Tempting)];
    let mut br = Brain::new(srv, &MEMS, sensors);
    br.add_activity(Act::Core, 0, vec![Swim::new(0.8), Ctl::beh(vec![(Mem::IsPanicking, Registered), (Mem::HurtBy, Registered)], 100, 120, Panic { speed: 2.0 }),
        LookAtTargetSink::new(45, 90), MoveToTargetSink::new(150, 250), countdown(Mem::TemptationCooldownTicks), countdown(Mem::LongJumpCooldownTicks), countdown(Mem::RamCooldownTicks)]);
    let follow = Ctl::beh(vec![(Mem::LookTarget, Registered), (Mem::WalkTarget, Registered), (Mem::TemptationCooldownTicks, Absent), (Mem::IsTempted, Registered),
        (Mem::TemptingPlayer, Present), (Mem::BreedTarget, Absent), (Mem::IsPanicking, Absent)], 60, 60, FollowTemptation { speed: 1.25, close: 2.5 });
    let love = Ctl::beh(vec![(Mem::NearestVisibleLivingEntities, Present), (Mem::BreedTarget, Absent), (Mem::WalkTarget, Registered), (Mem::LookTarget, Registered), (Mem::IsPanicking, Registered)], 350, 350, MakeLove { at: 0 });
    let run = Ctl::run_one(srv, vec![], vec![(RandomStroll::new(1.0, true), 2), (Ctl::shot(WalkFromLook { pred: |_| true, speed: Speed::Const(1.0), close: 3 }), 2), (Ctl::nothing(30, 60), 1)]);
    br.add_activity_with_conditions(Act::Idle, vec![(0, SetEntityLookTargetSometimes::new(|l: &Liv| l.player.is_some(), 6.0, 30, 60)), (0, love), (1, follow),
        (2, Ctl::shot(BabyFollowAdult { speed: 1.25, min: 5, max: 16 })), (3, run)], vec![(Mem::RamTarget, Absent), (Mem::LongJumpMidJump, Absent)]);
    br.add_activity_with_conditions(Act::LongJump, vec![(0, Ctl::beh(vec![(Mem::LookTarget, Registered), (Mem::LongJumpMidJump, Present)], 100, 100, MidJump)),
        (1, Ctl::beh(vec![(Mem::LookTarget, Registered), (Mem::LongJumpCooldownTicks, Absent), (Mem::LongJumpMidJump, Absent)], 200, 200, LongJump::default()))],
        vec![(Mem::TemptingPlayer, Absent), (Mem::BreedTarget, Absent), (Mem::WalkTarget, Absent), (Mem::LongJumpCooldownTicks, Absent)]);
    br.add_activity_with_conditions(Act::Ram, vec![(0, Ctl::beh(vec![(Mem::RamCooldownTicks, Absent), (Mem::RamTarget, Present)], 200, 200, Ram { dir: [0.0; 3] })),
        (1, Ctl::beh(vec![(Mem::LookTarget, Registered), (Mem::RamCooldownTicks, Absent), (Mem::NearestVisibleLivingEntities, Present), (Mem::RamTarget, Absent)], 160, 160, PrepareRam::default()))],
        vec![(Mem::TemptingPlayer, Absent), (Mem::BreedTarget, Absent), (Mem::RamCooldownTicks, Absent)]);
    br.set_core_activities(&[Act::Core]);
    br.set_default_activity(Act::Idle);
    br.use_default_activity();
    // Goat.customServerAiStep: GoatAi.updateActivity after the brain's tick
    br.after_tick = Some(|_srv, _m, br| br.set_active_activity_to_first_valid(&[Act::Ram, Act::LongJump, Act::Idle]));
    m.brain = Some(Box::new(br));
}
fn countdown(mem: Mem) -> Ctl { Ctl::beh(vec![(mem, Present)], 60, 60, CountDown { mem }) }
/// GoatAi.initMemories.
fn init_memories(srv: &mut Server, m: &mut Mob) {
    let a = sample(srv, 600, 1200); let b = sample(srv, 600, 6000);
    if let Some(br) = m.brain.as_mut() { br.put(Mem::LongJumpCooldownTicks, MemVal::Int(a)); br.put(Mem::RamCooldownTicks, MemVal::Int(b)); }
}
/// Goat.ageBoundaryReached: a kid has 1 attack damage and no horns, an adult 2 and both.
pub fn age_boundary(m: &mut Mob) { if m.baby { m.a.damage.base = 1.0; set_horns(m, false, false); } else { m.a.damage.base = 2.0; set_horns(m, true, true); } }

impl Server {
    /// Goat.finalizeSpawn before AgeableMob's.
    pub fn goat_finalize(&mut self, m: &mut Mob) {
        init_memories(self, m);
        let s = self.s.rt.random.next_double() < 0.02;
        gm(m).screaming = s;
        age_boundary(m);
        if !m.baby && self.s.rt.random.next_float() < 0.1f32 {
            if self.s.rt.random.next_bool() { gm(m).no_left = true; } else { gm(m).no_right = true; }
        }
    }
    /// Goat.getBreedOffspring's own part (the level's random).
    pub fn goat_offspring(&mut self, m: &Mob, o: &Mob, c: &mut Mob) {
        init_memories(self, c);
        let p = if self.s.rt.random.next_bool() { m } else { o };
        let bl = screaming(p) || self.s.rt.random.next_double() < 0.02;
        gm(c).screaming = bl;
    }
    /// Goat.mobInteract: a bucket on an adult fills with milk; else Animal's.
    pub fn goat_interact(&mut self, pi: usize, m: &mut Mob, slot: usize, held: &str) -> bool {
        if held == "bucket" && !m.baby { self.fill_hand(pi, slot, "milk_bucket"); return true; }
        self.animal_mob_interact(pi, m, slot, held)
    }
    /// Goat.dropHorn: one horn (the goat's random when both), the item with randomBetween motions.
    pub fn goat_drop_horn(&mut self, m: &mut Mob) -> bool {
        let (l, r) = horns(m);
        if !l && !r { return false; }
        let left = if !l { false } else if !r { true } else { m.rng.next_bool() };
        if left { gm(m).no_left = true; } else { gm(m).no_right = true; }
        m.dirty.own = true;
        let d = m.rng.next_float() * 0.4 - 0.2; let e = m.rng.next_float() * 0.4 + 0.3; let f = m.rng.next_float() * 0.4 - 0.2;
        let id = crate::fluid::spawn(&mut self.s, "goat_horn", 1, m.pos, [d as f64, e as f64, f as f64], 0);
        self.ent_items.insert(id, super::super::super::items::Item::new("goat_horn", 1));
        true
    }
    /// Goat.aiStep before LivingEntity.aiStep: lowerHeadTick.
    pub fn goat_ai_step_pre(&mut self, m: &mut Mob) { let g = gm(m); if g.lowering { g.lower_tick += 1; } else { g.lower_tick -= 2; } g.lower_tick = g.lower_tick.clamp(0, 20); }
}
fn event(srv: &mut Server, m: &mut Mob, e: i8) { srv.ents.ev.push(super::super::track::Ev::Status(m.id, e)); gm(m).lowering = e == 58; }
/// The goat's dimensions in its pose (LONG_JUMPING: 0.9 x 1.3 scaled 0.7, times the age scale).
fn set_long_jumping(m: &mut Mob, b: bool) {
    gm(m).long_jumping = b;
    let (w, h, e) = Kind::Goat.dims();
    let k = if m.baby { 0.5 } else { 1.0 };
    if b { m.w = 0.9 * 0.7 * k; m.h = 1.3 * 0.7 * k; m.eye = m.h * 0.85; } else { m.w = w * k; m.h = h * k; m.eye = e * k; }
}

/// CountDownCooldownTicks.
#[derive(Clone, Debug)]
struct CountDown { mem: Mem }
impl Task for CountDown {
    fn name(&self) -> &'static str { "CountDownCooldownTicks" }
    fn still(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) -> bool { matches!(br.get(self.mem), Some(MemVal::Int(i)) if *i > 0) }
    fn tick(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) { if let Some(MemVal::Int(i)) = br.get(self.mem).cloned() { br.put(self.mem, MemVal::Int(i - 1)); } }
    fn stop(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) { br.erase(self.mem); }
}
/// AnimalPanic(speed) with PANIC_CAUSES: LandRandomPos 5 / 4 (water first when burning).
#[derive(Clone, Debug)]
struct Panic { speed: f32 }
impl Task for Panic {
    fn name(&self) -> &'static str { "AnimalPanic" }
    fn extra(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain) -> bool { matches!(br.get(Mem::HurtBy), Some(MemVal::Damage { ty, .. }) if Src::env(ty).panic()) || br.has(Mem::IsPanicking) }
    fn still(&mut self, _: &mut Server, _: &mut Mob, _: &mut Brain, _: i64) -> bool { true }
    fn start(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) { br.put(Mem::IsPanicking, MemVal::Bool(true)); br.erase(Mem::WalkTarget); }
    fn stop(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) { br.erase(Mem::IsPanicking); }
    fn tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) {
        if !m.nav.is_done() { return; }
        if let Some(v) = super::super::goals::land_random_pos(srv, m, 5, 4) { br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::vec(v, self.speed, 0))); }
    }
}
/// FollowTemptation(speed, closeEnough).
#[derive(Clone, Debug)]
struct FollowTemptation { speed: f32, close: f64 }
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
        if super::super::dist2(m.pos, p.pos) < self.close * self.close { br.erase(Mem::WalkTarget); }
        else { br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::entity(p.id, self.speed, 2))); }
    }
}
/// BabyFollowAdult.create(UniformInt(min, max), speed).
#[derive(Clone, Debug)]
struct BabyFollowAdult { speed: f32, min: i32, max: i32 }
impl Trigger for BabyFollowAdult {
    fn name(&self) -> &'static str { "BabyFollowAdult" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::NearestVisibleAdult, Present), (Mem::LookTarget, Registered), (Mem::WalkTarget, Absent)]) || !m.baby { return false; }
        let Some(a) = br.get_entity(Mem::NearestVisibleAdult).and_then(|a| srv.liv(a)) else { return false };
        let d = super::super::dist2(m.pos, a.pos);
        let (lo, hi) = (self.min as f64, (self.max + 1) as f64);
        if d < hi * hi && !(d < lo * lo) {
            br.put(Mem::LookTarget, MemVal::Look(Tracker::Entity { id: a.id, eye: true }));
            br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::entity(a.id, self.speed, self.min - 1)));
            return true;
        }
        false
    }
}
/// AnimalMakeLove(GOAT): speed 1, close enough 2, the kid 60 + nextInt(50) ticks after the start.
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
fn partner(srv: &Server, m: &mut Mob, br: &mut Brain) -> Option<i32> {
    sensor::visible_find_closest(srv, m, br, &mut |s, me, l| l.kind == Some(me.kind) && s.ents.get(l.id).map_or(false, |o| s.can_mate(me, o) && !s.is_panicking(o)))
}
impl Task for MakeLove {
    fn name(&self) -> &'static str { "AnimalMakeLove" }
    fn extra(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) -> bool { m.own.in_love > 0 && partner(srv, m, br).is_some() }
    fn start(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) {
        let Some(o) = partner(srv, m, br) else { return };
        br.put(Mem::BreedTarget, MemVal::Entity(o));
        let me = m.id;
        if let Some(ob) = srv.ents.get_mut(o).and_then(|x| x.brain.as_mut()) { ob.put(Mem::BreedTarget, MemVal::Entity(me)); }
        lock_gaze(srv, br, me, o);
        self.at = t + (60 + m.rng.next_int_b(50)) as i64;
    }
    fn still(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) -> bool {
        let Some(o) = br.get_entity(Mem::BreedTarget) else { return false };
        let Some(om) = srv.ents.get(o) else { return false };
        if om.kind != m.kind || !om.alive() || !srv.can_mate(m, om) || srv.is_panicking(om) || srv.is_panicking(m) { return false; }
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
/// TemptingSensor(GoatAi.getTemptations): the nearest player within 10 (non-combat, sight ignored) holding wheat.
#[derive(Clone, Debug)]
struct Tempting;
impl SensorImpl for Tempting {
    fn name(&self) -> &'static str { "goat_temptations" }
    fn requires(&self) -> Vec<Mem> { vec![Mem::TemptingPlayer] }
    fn do_tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) {
        let c = Cond { los: false, ..Cond::non_combat(10.0) };
        let mut list: Vec<Liv> = (0..srv.players.len()).map(|pi| srv.player_liv(pi)).filter(|l| !l.spectator).collect();
        list.retain(|l| {
            let p = &srv.players[l.player.unwrap_or(0)];
            let food = |s: &super::super::super::items::Slot| s.as_ref().map_or(false, |i| i.id == "wheat");
            srv.cond_test(m, &c, l) && super::super::dist2(l.pos, m.pos) < 100.0 && (food(p.held_item()) || food(&p.inv[45]))
        });
        list.sort_by(|a, b| super::super::dist2(a.pos, m.pos).total_cmp(&super::super::dist2(b.pos, m.pos)));
        br.set(Mem::TemptingPlayer, list.first().map(|l| MemVal::Entity(l.id)));
    }
}

/// LongJumpMidJump(TIME_BETWEEN_LONG_JUMPS).
#[derive(Clone, Debug)]
struct MidJump;
impl Task for MidJump {
    fn name(&self) -> &'static str { "LongJumpMidJump" }
    fn still(&mut self, _: &mut Server, m: &mut Mob, _: &mut Brain, _: i64) -> bool { !m.ground }
    fn start(&mut self, _: &mut Server, m: &mut Mob, _: &mut Brain, _: i64) { gm(m).discard_friction = true; set_long_jumping(m, true); }
    fn stop(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) {
        if m.ground { m.vel = [m.vel[0] * 0.1f32 as f64, m.vel[1], m.vel[2] * 0.1f32 as f64]; }
        gm(m).discard_friction = false; set_long_jumping(m, false);
        br.erase(Mem::LongJumpMidJump);
        let c = sample(srv, 600, 1200);
        br.put(Mem::LongJumpCooldownTicks, MemVal::Int(c));
    }
}
/// LongJumpToRandomPos(TIME_BETWEEN_LONG_JUMPS, 5, 5, 3.5714288).
#[derive(Clone, Debug, Default)]
struct LongJump { cands: Vec<([i32; 3], i32)>, initial: Option<[f64; 3]>, chosen: Option<[f64; 3]>, tries: i32, prepare: i64 }
impl Task for LongJump {
    fn name(&self) -> &'static str { "LongJumpToRandomPos" }
    fn extra(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) -> bool {
        let bl = m.ground && !m.in_water && !m.in_lava() && srv.s.name(m.cell()[0], m.cell()[1], m.cell()[2]) != "honey_block";
        if !bl { let c = sample(srv, 600, 1200) / 2; br.put(Mem::LongJumpCooldownTicks, MemVal::Int(c)); }
        bl
    }
    fn still(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        let bl = self.initial == Some(m.pos) && self.tries > 0 && !m.in_water && (self.chosen.is_some() || !self.cands.is_empty());
        if !bl && !br.has(Mem::LongJumpMidJump) { let c = sample(srv, 600, 1200) / 2; br.put(Mem::LongJumpCooldownTicks, MemVal::Int(c)); br.erase(Mem::LookTarget); }
        bl
    }
    fn start(&mut self, _: &mut Server, m: &mut Mob, _: &mut Brain, _: i64) {
        self.chosen = None; self.tries = 20; self.initial = Some(m.pos);
        let c = m.cell();
        self.cands.clear();
        // BlockPos.betweenClosedStream: x fastest, then y, then z
        for z in c[2] - 5..=c[2] + 5 { for y in c[1] - 5..=c[1] + 5 { for x in c[0] - 5..=c[0] + 5 {
            let p = [x, y, z];
            if p == c { continue; }
            let d = ((x - c[0]) as f64).powi(2) + ((y - c[1]) as f64).powi(2) + ((z - c[2]) as f64).powi(2);
            self.cands.push((p, d.ceil() as i32));
        } } }
    }
    fn tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) {
        if let Some(j) = self.chosen {
            if t - self.prepare >= 40 {
                m.yaw = m.body;
                gm(m).discard_friction = true;
                let d = (j[0] * j[0] + j[1] * j[1] + j[2] * j[2]).sqrt();
                let e = d + m.fx.jump_boost() as f64;
                m.vel = [j[0] * e / d, j[1] * e / d, j[2] * e / d]; m.impulse = true;
                br.put(Mem::LongJumpMidJump, MemVal::Bool(true));
            }
        } else { self.tries -= 1; self.pick(srv, m, br, t); }
    }
}
impl LongJump {
    fn pick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) {
        while !self.cands.is_empty() {
            // WeightedRandom.getRandomItem (the level's random), removed from the list
            let total: i64 = self.cands.iter().map(|c| c.1 as i64).sum();
            if total == 0 { break; }
            let mut i = srv.s.rt.random.next_int_b(total.min(i32::MAX as i64) as i32);
            let mut k = 0;
            for (n, c) in self.cands.iter().enumerate() { i -= c.1; if i < 0 { k = n; break; } }
            let (p, _) = self.cands.remove(k);
            let c = m.cell();
            if (c[0] == p[0] && c[2] == p[2]) || !landing_ok(srv, m, p) { continue; }
            let v = [p[0] as f64 + 0.5, p[1] as f64 + 0.5, p[2] as f64 + 0.5];
            let Some(j) = optimal_jump(srv, m, v) else { continue };
            br.put(Mem::LookTarget, MemVal::Look(Tracker::block(p)));
            // PathNavigation.createPath(pos, 0, 8): no ground snap, paths of at most 8
            let path = if m.pos[1] >= crate::tile::MINY as f64 && (m.ground || m.in_water || m.in_lava()) {
                let who = m.path_who(srv.difficulty);
                super::super::path::find_path(&srv.s, &srv.ents.table, &who, p, 8.0, 0, m.nav.max_visited, m.nav.mult)
            } else { None };
            if path.as_ref().map_or(true, |pa| !pa.reached) { self.chosen = Some(j); self.prepare = t; return; }
        }
    }
}
/// LongJumpToRandomPos.defaultAcceptableLandingSpot.
fn landing_ok(srv: &Server, m: &Mob, p: [i32; 3]) -> bool { srv.bf([p[0], p[1] - 1, p[2]]).solid_render && !super::super::goals::has_malus(srv, m, p) }
/// calculateOptimalJumpVector: the angles 65, 70, 75, 80 shuffled, the first that LongJumpUtil accepts.
fn optimal_jump(srv: &Server, m: &mut Mob, v: [f64; 3]) -> Option<[f64; 3]> {
    let mut list = [65, 70, 75, 80];
    for i in (2..=4usize).rev() { let j = m.rng.next_int_b(i as i32) as usize; list.swap(i - 1, j); }
    let f = (m.a.jump.value() * 3.5714288f32 as f64) as f32;
    list.iter().find_map(|&a| jump_vector(srv, m, v, f, a))
}
/// LongJumpUtil.calculateJumpVectorForAngle(mob, target, maxSpeed, angle, true).
pub fn jump_vector(srv: &Server, m: &Mob, v: [f64; 3], f: f32, i: i32) -> Option<[f64; 3]> {
    let p = m.pos;
    let h0 = [v[0] - p[0], 0.0, v[2] - p[2]];
    let l0 = (h0[0] * h0[0] + h0[2] * h0[2]).sqrt();
    let n0 = if l0 < 1.0E-4 { [0.0; 3] } else { [h0[0] / l0 * 0.5, 0.0, h0[2] / l0 * 0.5] };
    let v5 = [v[0] - n0[0] - p[0], v[1] - p[1], v[2] - n0[2] - p[2]];
    let g = i as f32 * std::f32::consts::PI / 180.0;
    let d = v5[2].atan2(v5[0]);
    let e = v5[0] * v5[0] + v5[2] * v5[2];
    let h = e.sqrt();
    let j = v5[1];
    let k = m.a.gravity.value();
    let l = ((2.0 * g) as f64).sin();
    let mm = (g as f64).cos().powi(2);
    let (n, o) = ((g as f64).sin(), (g as f64).cos());
    let (pp, q) = (d.sin(), d.cos());
    let r = e * k / (h * l - 2.0 * j * mm);
    if r < 0.0 { return None; }
    let s = r.sqrt();
    if s > f as f64 { return None; }
    let (t, u) = (s * o, s * n);
    let vv = (h / t).ceil() as i32 * 2;
    let mut w = 0.0;
    let mut prev: Option<[f64; 3]> = None;
    let k2 = if m.baby { 0.5 } else { 1.0 };
    let (dw, dh) = (0.9f32 * 0.7 * k2, 1.3f32 * 0.7 * k2);
    for _ in 0..(vv - 1).max(0) {
        w += h / vv as f64;
        let y = n / o * w - w.powi(2) * k / (2.0 * r * o.powi(2));
        let cur = [p[0] + w * q, p[1] + y, p[2] + w * pp];
        if let Some(a) = prev { if !clear_transition(srv, dw, dh, a, cur) { return None; } }
        prev = Some(cur);
    }
    let s95 = 0.95f32 as f64;
    Some([t * q * s95, u * s95, t * pp * s95])
}
/// LongJumpUtil.isClearTransition: boxes of the LONG_JUMPING dimensions along the step, none colliding with blocks.
fn clear_transition(srv: &Server, w: f32, h: f32, a: [f64; 3], b: [f64; 3]) -> bool {
    let v = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let d = w.min(h) as f64;
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    let i = (len / d).ceil() as i32;
    let n = if len < 1.0E-4 { [0.0; 3] } else { [v[0] / len, v[1] / len, v[2] / len] };
    let mut c = a;
    for j in 0..i {
        c = if j == i - 1 { b } else { let s = d * 0.9f32 as f64; [c[0] + n[0] * s, c[1] + n[1] * s, c[2] + n[2] * s] };
        if super::super::collides(&srv.s, &super::super::bb_of(c, w, h)) { return false; }
    }
    true
}

/// BlockTags.SNAPS_GOAT_HORN.
pub fn snaps_horn(n: &str) -> bool {
    matches!(n, "stone" | "packed_ice" | "iron_ore" | "coal_ore" | "copper_ore" | "emerald_ore" | "acacia_log" | "birch_log" | "oak_log" | "jungle_log" | "spruce_log" | "dark_oak_log" | "mangrove_log" | "cherry_log")
}
/// RamTarget's RAM_TARGET_CONDITIONS: forCombat, not a goat (the world border holds everything here).
fn ram_ok(srv: &Server, m: &mut Mob, l: &Liv) -> bool { l.kind != Some(Kind::Goat) && srv.cond_test(m, &Cond::combat(-1.0), l) }
/// RamTarget(TIME_BETWEEN_RAMS, conditions, 3.0, knockback 2.5 / 1.0 for a kid).
#[derive(Clone, Debug)]
pub struct Ram { pub dir: [f64; 3] }
fn finish_ram(srv: &mut Server, m: &mut Mob, br: &mut Brain) {
    event(srv, m, 59);
    let (a, b) = rams(m);
    let c = sample(srv, a, b);
    br.put(Mem::RamCooldownTicks, MemVal::Int(c));
    br.erase(Mem::RamTarget);
}
impl Task for Ram {
    fn name(&self) -> &'static str { "RamTarget" }
    fn extra(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain) -> bool { br.has(Mem::RamTarget) }
    fn still(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) -> bool { br.has(Mem::RamTarget) }
    fn start(&mut self, _: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) {
        let c = m.cell();
        let Some(MemVal::Vec3(v)) = br.get(Mem::RamTarget).cloned() else { return };
        let d = [c[0] as f64 - v[0], 0.0, c[2] as f64 - v[2]];
        let l = (d[0] * d[0] + d[2] * d[2]).sqrt();
        self.dir = if l < 1.0E-4 { [0.0; 3] } else { [d[0] / l, 0.0, d[2] / l] };
        br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::vec(v, 3.0, 0)));
    }
    fn tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) {
        let b = m.bb();
        let mut hit = None;
        for l in srv.entities_in(b, Some(m.id)) { if ram_ok(srv, m, &l) { hit = Some(l); break; } }
        if let Some(l) = hit {
            let src = Src { ty: "mob_attack_no_aggro", attacker: Some(m.id), direct: Some(m.id), pos: Some(m.pos), direct_vel: None };
            let dmg = m.a.damage.value() as f32;
            match l.player { Some(pi) => { srv.player_hurt(pi, dmg, src); } None => { srv.hurt_mob_id(l.id, dmg, src); } }
            let amp = |n: &str| crate::serve::effect::Eff::of(n).and_then(|e| m.fx.amp(e)).map_or(0, |a| a + 1);
            let f = 0.25 * (amp("speed") - amp("slowness")) as f32;
            let g = (m.speed * 1.65).clamp(0.2, 3.0) + f;
            let k = if m.baby { 1.0 } else { 2.5 };
            let d = (g as f64) * k;
            match l.player { Some(pi) => srv.player_knockback(pi, d, self.dir[0], self.dir[2]), None => if let Some(o) = srv.ents.get_mut(l.id) { super::super::knockback(o, d, self.dir[0], self.dir[2]); } }
            finish_ram(srv, m, br);
            return;
        }
        // hasRammedHornBreakingBlock
        let h = [m.vel[0], 0.0, m.vel[2]];
        let hl = (h[0] * h[0] + h[2] * h[2]).sqrt();
        let n = if hl < 1.0E-4 { [0.0; 3] } else { [h[0] / hl, 0.0, h[2] / hl] };
        let q = [(m.pos[0] + n[0]).floor() as i32, m.pos[1].floor() as i32, (m.pos[2] + n[2]).floor() as i32];
        if snaps_horn(&srv.s.name(q[0], q[1], q[2])) || snaps_horn(&srv.s.name(q[0], q[1] + 1, q[2])) {
            srv.goat_drop_horn(m);
            finish_ram(srv, m, br);
            return;
        }
        let w = if let Some(MemVal::Walk(w)) = br.get(Mem::WalkTarget) { w.target.position(srv) } else { None };
        let r = if let Some(MemVal::Vec3(v)) = br.get(Mem::RamTarget) { Some(*v) } else { None };
        let done = match (w, r) { (Some(a), Some(b)) => super::super::dist2(a, b) < 0.25 * 0.25, _ => true };
        if done { finish_ram(srv, m, br); }
    }
}
/// PrepareRamNearestTarget(cooldown on fail, 4, 7, 1.25, conditions, 20): the candidate (start, the target's cell then, the target).
#[derive(Clone, Debug, Default)]
struct PrepareRam { cand: Option<([i32; 3], [i32; 3], i32)>, reached: Option<i64> }
impl PrepareRam {
    fn choose(&mut self, srv: &mut Server, m: &mut Mob, t: &Liv) {
        self.reached = None;
        let tp = t.cell();
        self.cand = start_position(srv, m, tp).map(|s| (s, tp, t.id));
    }
}
/// isWalkableBlock: the ground navigation's stable destination and no malus.
fn walkable(srv: &Server, m: &Mob, p: [i32; 3]) -> bool { srv.bf([p[0], p[1] - 1, p[2]]).solid_render && !super::super::goals::has_malus(srv, m, p) }
/// calculateRammingStartPosition: from the target's cell along north, east, south, west up to 7 walkable cells, at least 4 away, sorted by
/// distance to the goat, the first with a reachable path.
pub fn start_position(srv: &mut Server, m: &mut Mob, b: [i32; 3]) -> Option<[i32; 3]> {
    if !walkable(srv, m, b) { return None; }
    let mut list = vec![];
    for d in [[0, -1], [1, 0], [0, 1], [-1, 0]] {
        let mut p = b;
        for _ in 0..7 { p = [p[0] + d[0], p[1], p[2] + d[1]]; if !walkable(srv, m, p) { p = [p[0] - d[0], p[1], p[2] - d[1]]; break; } }
        if (p[0] - b[0]).abs() + (p[2] - b[2]).abs() >= 4 { list.push(p); }
    }
    let c = m.cell();
    list.sort_by(|x, y| crate::poi::dist_sqr(c, *x).total_cmp(&crate::poi::dist_sqr(c, *y)));
    list.into_iter().find(|p| srv.create_path(m, *p, 0).map_or(false, |pa| pa.reached))
}
impl Task for PrepareRam {
    fn name(&self) -> &'static str { "PrepareRamNearestTarget" }
    fn start(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) {
        let ids = sensor::visible_find_all(srv, m, br, &mut |_, _, l| l.kind != Some(Kind::Goat));
        for id in ids { let Some(l) = srv.liv(id) else { continue }; if ram_ok(srv, m, &l) { self.choose(srv, m, &l); break; } }
    }
    fn stop(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) {
        if !br.has(Mem::RamTarget) { event(srv, m, 59); let c = rams(m).0; br.put(Mem::RamCooldownTicks, MemVal::Int(c)); }
    }
    fn still(&mut self, srv: &mut Server, _: &mut Mob, _: &mut Brain, _: i64) -> bool { self.cand.map_or(false, |c| srv.liv(c.2).map_or(false, |l| l.alive)) }
    fn tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) {
        let Some((start, tp, id)) = self.cand else { return };
        br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::pos(start, 1.25, 0)));
        br.put(Mem::LookTarget, MemVal::Look(Tracker::Entity { id, eye: true }));
        let Some(l) = srv.liv(id) else { return };
        if l.cell() != tp {
            event(srv, m, 59);
            m.nav.stop();
            self.choose(srv, m, &l);
        } else if m.cell() == start {
            event(srv, m, 58);
            let r = *self.reached.get_or_insert(t);
            if t - r >= 20 {
                let e = [0.5 * (tp[0] - start[0]).signum() as f64, 0.5 * (tp[2] - start[2]).signum() as f64];
                br.put(Mem::RamTarget, MemVal::Vec3([tp[0] as f64 + 0.5 + e[0], tp[1] as f64, tp[2] as f64 + 0.5 + e[1]]));
                self.cand = None;
            }
        }
    }
}

/// The goat's entity data (17 screaming, 18 / 19 the horns).
pub fn meta(m: &Mob, all: bool, out: &mut Vec<crate::json::J>) {
    use crate::json::J;
    let e = |k: i64, t: &str, v: J| J::Arr(vec![J::n(k as f64), J::st(t), v]);
    let g = gs(m);
    if g.screaming || !all { out.push(e(17, "boolean", J::Bool(g.screaming))); }
    if g.no_left || !all { out.push(e(18, "boolean", J::Bool(!g.no_left))); }
    if g.no_right || !all { out.push(e(19, "boolean", J::Bool(!g.no_right))); }
}
/// Goat.readAdditionalSaveData.
pub fn read(m: &mut Mob, t: &crate::nbt::N) {
    let b = |k: &str| t.get(k).map_or(false, |v| v.int() != 0);
    let g = gm(m); g.screaming = b("IsScreamingGoat"); g.no_left = !b("HasLeftHorn"); g.no_right = !b("HasRightHorn");
}

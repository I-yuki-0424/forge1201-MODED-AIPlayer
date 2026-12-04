//! Hoglin, Zoglin and their brains (unit U5) as vanilla 1.21.1 builds them.
//!   HoglinAi.makeBrain: CORE (LookAtTargetSink 45 / 90, MoveToTargetSink); IDLE (BecomePassiveIfMemoryPresent(NEAREST_REPELLENT, 200),
//!     AnimalMakeLove(HOGLIN, 0.6, 2), SetWalkTargetAwayFrom.pos(repellent, 1.0, 8, true), StartAttacking (not pacified, not breeding: the
//!     nearest attackable player), adults away from the nearest adult piglin (0.4, 8), SetEntityLookTargetSometimes(8, 30-60),
//!     BabyFollowAdult(5-16, 0.6), the idle RunOne (RandomStroll 0.4, SetWalkTargetFromLookTarget 0.4 / 3, DoNothing 30-60)); FIGHT
//!     (BecomePassive, AnimalMakeLove, SetWalkTargetFromAttackTargetIfTargetOutOfReach 1.0, MeleeAttack 40 / 15 for a baby,
//!     StopAttackingIfTargetInvalid, EraseMemoryIf(isBreeding)); AVOID (SetWalkTargetAwayFrom.entity(AVOID_TARGET, 1.3, 15), the idle
//!     RunOne, the look, wantsToStopFleeing); updateActivity (FIGHT, AVOID, IDLE); onHitTarget, wasHurtBy, maybeRetaliate, the broadcasts
//!     (setAttackTarget: ATTACK_TARGET for 200 ticks), HoglinSpecificSensor (HOGLIN_REPELLENTS within 8 / 4, the adult piglins and hoglins).
//!   HoglinBase.hurtAndThrowTarget (damage f / 2 + nextInt(f) for an adult; the throw: knockback minus resistance, a yRot of nextInt(21) -
//!     10 taken as radians as vanilla does, the lift), the attack animation (entity event 4, 10 ticks), Hoglin.finalizeSpawn (baby 1 in 5),
//!     ageBoundaryReached (a baby's damage 0.5), breeding with crimson fungus (the offspring persistent), canFallInLove (not pacified).
//!   Zoglin: its brain (CORE, IDLE with StartAttacking of the nearest visible attackable non-zoglin non-creeper, FIGHT), setBaby (damage 0.5),
//!     hurt's retaliation.
//! Ordering note: Hoglin.doHurtTarget calls HoglinAi.onHitTarget before the hit; here the brain is out of the mob while it ticks, so the
//! retreat / broadcast of onHitTarget runs right after the brain's tick (the same tick, after the hit).
use super::brain::behavior::{Ctl, Task, Trigger};
use super::brain::behaviors::{LookAtTargetSink, MeleeAttack, MoveToTargetSink, RandomStroll, SetEntityLookTargetSometimes, SetWalkTargetAwayFrom, Speed, StartAttacking, StopAttackingIfTargetInvalid, WalkFromLook, WalkToAttackTarget};
use super::brain::sensor::{self, SensorImpl};
use super::brain::{Act, Brain, Mem, MemSt, MemVal, Tracker, WalkTarget};
use super::nether::{get, st};
use super::{dist2, Kind, Liv, Mob, Server, Src};
use MemSt::{Absent, Present, Registered};

const MEMS: [Mem; 20] = [Mem::BreedTarget, Mem::NearestLivingEntities, Mem::NearestVisibleLivingEntities, Mem::NearestVisiblePlayer, Mem::NearestVisibleAttackablePlayer, Mem::LookTarget,
    Mem::WalkTarget, Mem::CantReachWalkTargetSince, Mem::Path, Mem::AttackTarget, Mem::AttackCoolingDown, Mem::NearestVisibleAdultPiglin, Mem::AvoidTarget, Mem::VisibleAdultPiglinCount,
    Mem::VisibleAdultHoglinCount, Mem::NearestVisibleAdultHoglins, Mem::NearestVisibleAdult, Mem::NearestRepellent, Mem::Pacified, Mem::IsPanicking];
const ZOGLIN_MEMS: [Mem; 10] = [Mem::NearestLivingEntities, Mem::NearestVisibleLivingEntities, Mem::NearestVisiblePlayer, Mem::NearestVisibleAttackablePlayer, Mem::LookTarget, Mem::WalkTarget,
    Mem::CantReachWalkTargetSince, Mem::Path, Mem::AttackTarget, Mem::AttackCoolingDown];

/// BlockTags.HOGLIN_REPELLENTS.
pub fn repellent(n: &str) -> bool { matches!(n, "warped_fungus" | "potted_warped_fungus" | "nether_portal" | "respawn_anchor") }
/// Zoglin.setBaby: DATA_BABY_ID, a baby's attack damage 0.5 (never put back), the age-scaled dimensions.
pub fn zoglin_set_baby(m: &mut Mob, b: bool) {
    m.baby = b; m.dirty.own = true;
    if b { m.a.damage.base = 0.5; }
    let (w, h, e) = Kind::Zoglin.dims();
    let f = if b { 0.5 } else { 1.0 };
    m.w = w * f; m.h = h * f; m.eye = e * f;
}
/// Hoglin.ageBoundaryReached: a baby hits for 0.5, an adult for 6.
pub fn age_boundary(m: &mut Mob) { if m.kind == Kind::Hoglin { m.a.damage.base = if m.baby { 0.5 } else { 6.0 }; } }

pub fn init(srv: &mut Server, m: &mut Mob) {
    let br = if m.kind == Kind::Hoglin { hoglin_brain(srv) } else { zoglin_brain(srv) };
    m.brain = Some(Box::new(br));
}
fn idle_move(srv: &mut Server) -> Ctl {
    Ctl::run_one(srv, vec![], vec![(RandomStroll::new(0.4, true), 2), (WalkFromLook::new(0.4, 3), 2), (Ctl::nothing(30, 60), 1)])
}
fn look_sometimes() -> Ctl { SetEntityLookTargetSometimes::new(|_| true, 8.0, 30, 60) }
fn passive() -> Ctl { Ctl::shot(BecomePassive) }
fn make_love() -> Ctl { Ctl::beh(vec![(Mem::NearestVisibleLivingEntities, Present), (Mem::BreedTarget, Absent), (Mem::WalkTarget, Registered), (Mem::LookTarget, Registered), (Mem::IsPanicking, Registered)], 350, 350, MakeLove { at: 0 }) }
fn hoglin_brain(srv: &mut Server) -> Brain {
    let sensors: Vec<Box<dyn SensorImpl>> = vec![Box::new(sensor::NearestLiving::default()), Box::new(sensor::Players), Box::new(sensor::Adult), Box::new(Specific)];
    let mut br = Brain::new(srv, &MEMS, sensors);
    br.add_activity(Act::Core, 0, vec![LookAtTargetSink::new(45, 90), MoveToTargetSink::new(150, 250)]);
    let im = idle_move(srv);
    br.add_activity(Act::Idle, 10, vec![passive(), make_love(), Ctl::shot(SetWalkTargetAwayFrom { mem: Mem::NearestRepellent, speed: 1.0, dist: 8, rewrite: true }),
        Ctl::shot(StartAttacking { pred: |_, _| true, find: |srv, m, br| find_target(srv, m, br) }),
        Ctl::shot(IfAdult { inner: SetWalkTargetAwayFrom { mem: Mem::NearestVisibleAdultPiglin, speed: 0.4, dist: 8, rewrite: false } }),
        look_sometimes(), Ctl::shot(BabyFollow { speed: 0.6 }), im]);
    br.add_activity_and_remove_memory_when_stopped(Act::Fight, 10, vec![passive(), make_love(), Ctl::shot(WalkToAttackTarget { speed: Speed::Const(1.0) }),
        Ctl::shot(Age { baby: false, inner: MeleeAttack { cooldown: 40 } }), Ctl::shot(Age { baby: true, inner: MeleeAttack { cooldown: 15 } }), StopAttackingIfTargetInvalid::new(),
        Ctl::shot(EraseIfBreeding)], Mem::AttackTarget);
    let im = idle_move(srv);
    br.add_activity_and_remove_memory_when_stopped(Act::Avoid, 10, vec![Ctl::shot(SetWalkTargetAwayFrom { mem: Mem::AvoidTarget, speed: 1.3, dist: 15, rewrite: false }), im, look_sometimes(),
        Ctl::shot(StopFleeing)], Mem::AvoidTarget);
    br.set_core_activities(&[Act::Core]);
    br.set_default_activity(Act::Idle);
    br.use_default_activity();
    br.after_tick = Some(|srv, m, br| {
        let before = br.active_non_core();
        br.set_active_activity_to_first_valid(&[Act::Fight, Act::Avoid, Act::Idle]);
        if before != br.active_non_core() { m.voice(); }
        m.aggressive = br.has(Mem::AttackTarget);
        // HoglinAi.onHitTarget of this tick's hit (see the module note)
        if let Some(t) = super::nether::st(m).pending_hit.take() { if let Some(l) = srv.liv(t) { on_hit_target(srv, m, br, &l); } }
    });
    br
}
fn zoglin_brain(srv: &mut Server) -> Brain {
    let sensors: Vec<Box<dyn SensorImpl>> = vec![Box::new(sensor::NearestLiving::default()), Box::new(sensor::Players)];
    let mut br = Brain::new(srv, &ZOGLIN_MEMS, sensors);
    br.add_activity(Act::Core, 0, vec![LookAtTargetSink::new(45, 90), MoveToTargetSink::new(150, 250)]);
    let im = idle_move(srv);
    br.add_activity(Act::Idle, 10, vec![Ctl::shot(StartAttacking { pred: |_, _| true, find: |srv, m, br| zoglin_target(srv, m, br) }),
        look_sometimes(), im]);
    br.add_activity_and_remove_memory_when_stopped(Act::Fight, 10, vec![Ctl::shot(WalkToAttackTarget { speed: Speed::Const(1.0) }),
        Ctl::shot(Age { baby: false, inner: MeleeAttack { cooldown: 40 } }), Ctl::shot(Age { baby: true, inner: MeleeAttack { cooldown: 15 } }), StopAttackingIfTargetInvalid::new()], Mem::AttackTarget);
    br.set_core_activities(&[Act::Core]);
    br.set_default_activity(Act::Idle);
    br.use_default_activity();
    br.after_tick = Some(|_srv, m, br| {
        let before = br.active_non_core();
        br.set_active_activity_to_first_valid(&[Act::Fight, Act::Idle]);
        if br.active_non_core() == Some(Act::Fight) && before != Some(Act::Fight) { m.voice(); }
        m.aggressive = br.has(Mem::AttackTarget);
    });
    br
}
/// Zoglin.findNearestValidAttackTarget: the closest visible living entity that is not a zoglin or a creeper and can be attacked.
fn zoglin_target(srv: &Server, m: &mut Mob, br: &mut Brain) -> Option<i32> {
    let ids = sensor::visible_find_all(srv, m, br, &mut |_, _, l| !matches!(l.kind, Some(Kind::Zoglin) | Some(Kind::Creeper)));
    for id in ids { if let Some(l) = srv.liv(id) { if sensor::is_entity_attackable(srv, m, br, &l) { return Some(id); } } }
    None
}
fn pacified(br: &Brain) -> bool { br.has(Mem::Pacified) }
fn breeding(br: &Brain) -> bool { br.has(Mem::BreedTarget) }
/// HoglinAi.findNearestValidAttackTarget.
fn find_target(_srv: &mut Server, _m: &mut Mob, br: &mut Brain) -> Option<i32> { if !pacified(br) && !breeding(br) { br.get_entity(Mem::NearestVisibleAttackablePlayer) } else { None } }
fn count(br: &Brain, mm: Mem) -> i32 { if let Some(MemVal::Int(i)) = br.get(mm) { *i } else { 0 } }
/// HoglinAi.piglinsOutnumberHoglins.
fn piglins_outnumber(m: &Mob, br: &Brain) -> bool { !m.baby && count(br, Mem::VisibleAdultPiglinCount) > count(br, Mem::VisibleAdultHoglinCount) + 1 }
fn adult_hoglins(br: &Brain) -> Vec<i32> { if let Some(MemVal::Entities(v)) = br.get(Mem::NearestVisibleAdultHoglins) { v.clone() } else { vec![] } }
fn nearest_of(srv: &Server, m: &Mob, cur: Option<i32>, other: i32) -> i32 {
    match cur.and_then(|c| srv.liv(c)) { Some(c) => { let o = srv.liv(other).map_or(f64::MAX, |l| dist2(l.pos, m.pos)); if dist2(c.pos, m.pos) < o { c.id } else { other } } None => other }
}
fn with_brain(srv: &mut Server, id: i32, f: &mut dyn FnMut(&mut Server, &mut Mob, &mut Brain)) {
    let Some(&i) = srv.ents.ix.get(&id) else { return };
    let Some(mut o) = srv.ents.mobs[i].take() else { return };
    if let Some(mut b) = o.brain.take() { f(srv, &mut o, &mut b); o.brain = Some(b); }
    srv.ents.mobs[i] = Some(o);
}
fn set_avoid(srv: &mut Server, br: &mut Brain, t: i32) {
    br.erase(Mem::AttackTarget); br.erase(Mem::WalkTarget);
    let d = srv.s.rt.random.next_int_between_inclusive(100, 400) as i64;
    br.put_expiry(Mem::AvoidTarget, MemVal::Entity(t), d);
}
fn retreat_from_nearest(srv: &mut Server, m: &Mob, br: &mut Brain, l: i32) {
    let t = nearest_of(srv, m, br.get_entity(Mem::AvoidTarget), l);
    let t = nearest_of(srv, m, br.get_entity(Mem::AttackTarget), t);
    set_avoid(srv, br, t);
}
fn set_attack_target(br: &mut Brain, t: i32) { br.erase(Mem::CantReachWalkTargetSince); br.erase(Mem::BreedTarget); br.put_expiry(Mem::AttackTarget, MemVal::Entity(t), 200); }
fn broadcast_attack(srv: &mut Server, br: &Brain, l: i32) {
    for id in adult_hoglins(br) {
        with_brain(srv, id, &mut |srv, o, ob| { if !pacified(ob) { let t = nearest_of(srv, o, ob.get_entity(Mem::AttackTarget), l); set_attack_target(ob, t); } });
    }
}
/// HoglinAi.onHitTarget.
fn on_hit_target(srv: &mut Server, m: &mut Mob, br: &mut Brain, l: &Liv) {
    if m.baby { return; }
    if l.kind == Some(Kind::Piglin) && piglins_outnumber(m, br) {
        set_avoid(srv, br, l.id);
        for id in adult_hoglins(br) { let lid = l.id; with_brain(srv, id, &mut |srv, o, ob| retreat_from_nearest(srv, o, ob, lid)); }
    } else { broadcast_attack(srv, br, l.id); }
}
/// HoglinAi.wasHurtBy.
pub fn was_hurt_by(srv: &mut Server, m: &mut Mob, br: &mut Brain, l: &Liv) {
    br.erase(Mem::Pacified); br.erase(Mem::BreedTarget);
    if m.baby { retreat_from_nearest(srv, m, br, l.id); return; }
    // maybeRetaliate
    if br.is_active(Act::Avoid) && l.kind == Some(Kind::Piglin) { return; }
    if l.kind == Some(Kind::Hoglin) { return; }
    if much_further(srv, m, br, l) { return; }
    if !sensor::is_entity_attackable(srv, m, br, l) { return; }
    set_attack_target(br, l.id);
    broadcast_attack(srv, br, l.id);
}
fn much_further(srv: &Server, m: &Mob, br: &Brain, l: &Liv) -> bool {
    let Some(t) = br.get_entity(Mem::AttackTarget).and_then(|t| srv.liv(t)) else { return false };
    dist2(l.pos, m.pos) > dist2(t.pos, m.pos) + 16.0
}
/// Zoglin.hurt's retaliation: canAttack and not much further than the current target: ATTACK_TARGET for 200 ticks.
pub fn zoglin_hurt_by(srv: &mut Server, m: &mut Mob, br: &mut Brain, l: &Liv) {
    if srv.can_attack_liv(l) && !much_further(srv, m, br, l) { br.erase(Mem::CantReachWalkTargetSince); br.put_expiry(Mem::AttackTarget, MemVal::Entity(l.id), 200); }
}
/// Hoglin / Zoglin.doHurtTarget: the attack animation (entity event 4), Hoglin's onHitTarget (after the brain's tick), hurtAndThrowTarget.
pub fn do_hurt_target(srv: &mut Server, m: &mut Mob, t: &Liv) -> bool {
    st(m).attack_anim = 10;
    srv.ents.ev.push(super::track::Ev::Status(m.id, 4));
    if m.kind == Kind::Hoglin { st(m).pending_hit = Some(t.id); }
    if m.kind == Kind::Zoglin { m.voice(); }
    hurt_and_throw(srv, m, t)
}
/// HoglinBase.hurtAndThrowTarget.
pub fn hurt_and_throw(srv: &mut Server, m: &mut Mob, t: &Liv) -> bool {
    let f = m.a.damage.value() as f32;
    let g = if !m.baby && f as i32 > 0 { f / 2.0 + srv.s.rt.random.next_int_b(f as i32) as f32 } else { f };
    let src = Src { ty: "mob_attack", attacker: Some(m.id), direct: Some(m.id), pos: Some(m.pos), direct_vel: None };
    let bl = match t.player { Some(pi) => srv.player_hurt(pi, g, src), None => srv.hurt_mob_id(t.id, g, src) };
    if bl && !m.baby { throw_target(srv, m, t); }
    bl
}
/// HoglinBase.throwTarget.
pub fn throw_target(srv: &mut Server, m: &Mob, t: &Liv) {
    let d = m.a.attack_kb.value();
    let e = match t.player { Some(pi) => srv.players[pi].inv[5..9].iter().flatten().map(|i| super::armor_of(&i.id).2).sum::<f64>(), None => srv.ents.get(t.id).map_or(0.0, |o| o.a.kb_res.value()) };
    let f = d - e;
    if f <= 0.0 { return; }
    let (g, h) = (t.pos[0] - m.pos[0], t.pos[2] - m.pos[2]);
    let r = &mut srv.s.rt.random;
    let i = (r.next_int_b(21) - 10) as f32;
    let j = f * (r.next_float() * 0.5 + 0.2) as f64;
    let n = super::cave::normalize([g, 0.0, h]);
    let v = super::ride::y_rot([n[0] * j, 0.0, n[2] * j], i);
    let k = f * srv.s.rt.random.next_float() as f64 * 0.5;
    match t.player {
        Some(pi) => { let eid = srv.players[pi].eid; srv.ents.ev.push(super::track::Ev::Velocity(eid, [v[0], k, v[2]])); }
        None => if let Some(o) = srv.ents.get_mut(t.id) { o.vel = [o.vel[0] + v[0], o.vel[1] + k, o.vel[2] + v[2]]; o.impulse = true; o.hurt_marked = true; },
    }
}

impl Server {
    /// Hoglin.getBreedOffspring: a new hoglin, persistent.
    pub(super) fn hoglin_offspring(&mut self, m: &Mob) -> Mob { let mut c = self.new_mob(m.kind, m.pos, 0.0); if m.kind == Kind::Hoglin { c.persistent = true; } c }
}

// ---- sensors and behaviours ----
/// HoglinSpecificSensor.
#[derive(Clone, Debug)]
struct Specific;
impl SensorImpl for Specific {
    fn name(&self) -> &'static str { "hoglin_specific_sensor" }
    fn requires(&self) -> Vec<Mem> { vec![Mem::NearestVisibleLivingEntities, Mem::NearestRepellent, Mem::NearestVisibleAdultPiglin, Mem::NearestVisibleAdultHoglins, Mem::VisibleAdultPiglinCount, Mem::VisibleAdultHoglinCount] }
    fn do_tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) {
        br.set(Mem::NearestRepellent, super::piglin::find_repellent(srv, m.cell(), |s, p| repellent(s.s.name(p[0], p[1], p[2]))).map(MemVal::Pos));
        let (mut piglin, mut n) = (None, 0);
        let mut hoglins = vec![];
        for id in sensor::visible_find_all(srv, m, br, &mut |_, _, l| !l.baby && matches!(l.kind, Some(Kind::Piglin) | Some(Kind::Hoglin))) {
            let Some(l) = srv.liv(id) else { continue };
            if l.kind == Some(Kind::Piglin) { n += 1; if piglin.is_none() { piglin = Some(id); } }
            if l.kind == Some(Kind::Hoglin) { hoglins.push(id); }
        }
        let h = hoglins.len() as i32;
        br.set(Mem::NearestVisibleAdultPiglin, piglin.map(MemVal::Entity));
        br.put(Mem::NearestVisibleAdultHoglins, MemVal::Entities(hoglins));
        br.put(Mem::VisibleAdultPiglinCount, MemVal::Int(n)); br.put(Mem::VisibleAdultHoglinCount, MemVal::Int(h));
    }
}
/// BecomePassiveIfMemoryPresent(NEAREST_REPELLENT, 200).
#[derive(Clone, Debug)]
struct BecomePassive;
impl Trigger for BecomePassive {
    fn name(&self) -> &'static str { "BecomePassiveIfMemoryPresent" }
    fn trigger(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::AttackTarget, Registered), (Mem::Pacified, Absent), (Mem::NearestRepellent, Present)]) { return false; }
        br.put_expiry(Mem::Pacified, MemVal::Bool(true), 200); br.erase(Mem::AttackTarget); true
    }
}
/// BehaviorBuilder.triggerIf(Hoglin::isAdult, inner).
#[derive(Clone, Debug)]
struct IfAdult { inner: SetWalkTargetAwayFrom }
impl Trigger for IfAdult {
    fn name(&self) -> &'static str { "SetWalkTargetAwayFrom" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) -> bool { !m.baby && self.inner.trigger(srv, m, br, t) }
}
/// triggerIf(isAdult / isBaby, MeleeAttack).
#[derive(Clone, Debug)]
struct Age { baby: bool, inner: MeleeAttack }
impl Trigger for Age {
    fn name(&self) -> &'static str { "MeleeAttack" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) -> bool { m.baby == self.baby && self.inner.trigger(srv, m, br, t) }
}
/// EraseMemoryIf(isBreeding, ATTACK_TARGET).
#[derive(Clone, Debug)]
struct EraseIfBreeding;
impl Trigger for EraseIfBreeding {
    fn name(&self) -> &'static str { "EraseMemoryIf" }
    fn trigger(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) -> bool { if br.has(Mem::AttackTarget) && breeding(br) { br.erase(Mem::AttackTarget); return true; } false }
}
/// EraseMemoryIf(wantsToStopFleeing, AVOID_TARGET).
#[derive(Clone, Debug)]
struct StopFleeing;
impl Trigger for StopFleeing {
    fn name(&self) -> &'static str { "EraseMemoryIf" }
    fn trigger(&mut self, _: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if br.has(Mem::AvoidTarget) && !m.baby && !piglins_outnumber(m, br) { br.erase(Mem::AvoidTarget); return true; }
        false
    }
}
/// BabyFollowAdult.create(UniformInt(5, 16), speed): a baby between 5 and 17 from the nearest adult walks to it (close enough 4).
#[derive(Clone, Debug)]
struct BabyFollow { speed: f32 }
impl Trigger for BabyFollow {
    fn name(&self) -> &'static str { "BabyFollowAdult" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::NearestVisibleAdult, Present), (Mem::LookTarget, Registered), (Mem::WalkTarget, Absent)]) || !m.baby { return false; }
        let Some(a) = br.get_entity(Mem::NearestVisibleAdult).and_then(|a| srv.liv(a)) else { return false };
        let d = dist2(m.pos, a.pos);
        if d < 17.0 * 17.0 && !(d < 25.0) {
            br.put(Mem::LookTarget, MemVal::Look(Tracker::Entity { id: a.id, eye: true }));
            br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::entity(a.id, self.speed, 4)));
            return true;
        }
        false
    }
}
/// AnimalMakeLove(HOGLIN, 0.6, 2).
#[derive(Clone, Debug)]
struct MakeLove { at: i64 }
fn lock_gaze(srv: &mut Server, br: &mut Brain, me: i32, other: i32) {
    br.put(Mem::LookTarget, MemVal::Look(Tracker::Entity { id: other, eye: true }));
    br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::entity(other, 0.6, 2)));
    if let Some(ob) = srv.ents.get_mut(other).and_then(|o| o.brain.as_mut()) {
        ob.put(Mem::LookTarget, MemVal::Look(Tracker::Entity { id: me, eye: true }));
        ob.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::entity(me, 0.6, 2)));
    }
}
fn partner(srv: &Server, m: &mut Mob, br: &mut Brain) -> Option<i32> {
    sensor::visible_find_closest(srv, m, br, &mut |s, me, l| l.kind == Some(Kind::Hoglin) && s.ents.get(l.id).map_or(false, |o| s.can_mate(me, o) && !s.is_panicking(o)))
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
        if om.kind != Kind::Hoglin || !om.alive() || !srv.can_mate(m, om) || srv.is_panicking(om) || srv.is_panicking(m) { return false; }
        sensor::visible_contains(srv, m, br, o) && t <= self.at
    }
    fn tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) {
        let Some(o) = br.get_entity(Mem::BreedTarget) else { return };
        lock_gaze(srv, br, m.id, o);
        let Some(p) = srv.ent_pos(o) else { return };
        if dist2(m.pos, p) < 9.0 && t >= self.at {
            srv.spawn_child_from_breeding(m, o);
            br.erase(Mem::BreedTarget);
            if let Some(ob) = srv.ents.get_mut(o).and_then(|x| x.brain.as_mut()) { ob.erase(Mem::BreedTarget); }
        }
    }
    fn stop(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) {
        br.erase(Mem::BreedTarget); br.erase(Mem::WalkTarget); br.erase(Mem::LookTarget);
        let _ = (srv, m);
    }
}
pub fn _get(m: &Mob) -> i32 { get(m, |n| n.attack_anim, 0) }

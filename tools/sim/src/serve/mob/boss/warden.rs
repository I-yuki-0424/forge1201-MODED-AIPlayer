//! Warden and WardenAi of vanilla 1.21.1 (unit U12):
//!   the constructor's maluses (UNPASSABLE_RAIL 0, DAMAGE_OTHER / POWDER_SNOW / LAVA 8, DAMAGE_FIRE / DANGER_FIRE 0), xp 5, never despawned by
//!     distance, the poses (entity data 6: ROARING 11, SNIFFING 12, EMERGING 13, DIGGING 14; the box 1 high while digging or emerging),
//!     CLIENT_ANGER_LEVEL (entity data 16, synced every 20 ticks), isInvulnerableTo while digging or emerging (but BYPASSES_INVULNERABILITY),
//!     hurt (the attacker's anger + 100, the attack target when none, the damage direct or the attacker within 5), doPush (TOUCH_COOLDOWN 20,
//!     anger 35, a disturbance), doHurtTarget (entity event 4, the voice pitch's draws, the sonic boom cooldown 40), finalizeSpawn (DIG_COOLDOWN
//!     1200; TRIGGERED: EMERGING with IS_EMERGING for 134), Warden.tick (the vibration ticker first; persistent: DIG_COOLDOWN kept),
//!     customServerAiStep (the brain, darkness every 120 ticks to the survival players within 20, AngerManagement.tick every 20,
//!     WardenAi.updateActivity: EMERGE, DIG, ROAR, FIGHT, INVESTIGATE, SNIFF, IDLE), canTargetEntity, getEntityAngryAt.
//!   The vibration user (radius 16 at the eyes, WARDEN_CAN_LISTEN; canReceiveVibration: alive, no VIBRATION_COOLDOWN, not digging or
//!     emerging, a living source it can target; onReceiveVibration: VIBRATION_COOLDOWN 40, entity event 61, the projectile's owner within 30
//!     (RECENT_PROJECTILE: anger 35 and its position, else anger 10; RECENT_PROJECTILE 100) or the source's anger 35, the disturbance while not
//!     angry).
//!   WardenAi's brain: sensors NEAREST_PLAYERS and WARDEN_ENTITY_SENSOR (the living entities within 24, then the first targetable player, else
//!     the first other, as NEAREST_ATTACKABLE); CORE: Swim(0.8), SetWardenLookTarget, LookAtTargetSink(45, 90), MoveToTargetSink; EMERGE:
//!     Emerging(134); DIG: ForceUnmount, Digging(100) (on the ground: DIGGING, then discarded; in a fluid: discarded at once); IDLE:
//!     SetRoarTarget, TryToSniff (SNIFF_COOLDOWN 100..200), RunOne(stroll 0.5 x 2, DoNothing(30, 60)); INVESTIGATE: SetRoarTarget,
//!     GoToTargetLocation(DISTURBANCE_LOCATION, 2, 0.7); SNIFF: SetRoarTarget, Sniffing(84) (the nearest attackable within 6 / 20 angers, or
//!     becomes the disturbance); ROAR: Roar(84) (anger + 20, ROAR_SOUND_DELAY 25, the attack target when it ends); FIGHT: the dig cooldown
//!     setter, StopAttackingIfTargetInvalid (not angry or not targetable: the anger cleared), SetEntityLookTarget(the target, follow range),
//!     SetWalkTargetFromAttackTargetIfTargetOutOfReach(1.2), SonicBoom, MeleeAttack(18).
//!   SonicBoom (60 ticks, the target within 15 / 20): ATTACK_COOLING_DOWN 60, entity event 62, at 34 ticks the boom from the chest (1.6 up)
//!     to the target's eyes: 10 sonic_boom damage (armour ignored by its tags) and the push 2.5 / 0.5 x (1 - knockback resistance); the
//!     cooldown 40 when it ends.
//! Not modelled: the warden's own navigation (GroundPathNavigation with XZ distances, canFloat), nextStep, the AddEntity data 1 of an
//! emerging warden, the sounds but their pitch draws, the sonic boom particles, ignoreExplosion, isPushable, the dimension of a pose change
//! moving the eyes of the vibration listener mid-tick.
use super::super::brain::behavior::{Ctl, Task, Trigger};
use super::super::brain::behaviors::{LookAtTargetSink, MeleeAttack, MoveToTargetSink, RandomStroll, Speed, StopAttackingIfTargetInvalid, Swim, WalkToAttackTarget};
use super::super::brain::sensor::{self, SensorImpl};
use super::super::brain::{Act, Brain, Mem, MemSt, MemVal, Tracker, WalkTarget};
use super::super::track::Ev;
use super::super::{dist2, goals, Kind, Liv, Mob, Server, Src};
use super::anger::{Level, Suspect};
use super::vibration::{Ge, Info};
use super::{st, sv};
use crate::json::J;
use MemSt::{Absent, Present, Registered};

pub const STANDING: u8 = 0;
pub const ROARING: u8 = 11;
pub const SNIFFING: u8 = 12;
pub const EMERGING: u8 = 13;
pub const DIGGING: u8 = 14;
/// WardenAi's durations: Mth.ceil(133.59999), ceil(100), ceil(84), ceil(83.2); the dig cooldown.
pub const EMERGE_DURATION: i32 = 134;
pub const DIGGING_DURATION: i32 = 100;
pub const ROAR_DURATION: i32 = 84;
pub const SNIFFING_DURATION: i32 = 84;
pub const DIGGING_COOLDOWN: i64 = 1200;

const MEMS: [Mem; 26] = [Mem::NearestLivingEntities, Mem::NearestVisibleLivingEntities, Mem::NearestVisiblePlayer, Mem::NearestVisibleAttackablePlayer, Mem::NearestVisibleNemesis,
    Mem::LookTarget, Mem::WalkTarget, Mem::CantReachWalkTargetSince, Mem::Path, Mem::AttackTarget, Mem::AttackCoolingDown, Mem::NearestAttackable, Mem::RoarTarget,
    Mem::DisturbanceLocation, Mem::RecentProjectile, Mem::IsSniffing, Mem::IsEmerging, Mem::RoarSoundDelay, Mem::DigCooldown, Mem::RoarSoundCooldown, Mem::SniffCooldown,
    Mem::TouchCooldown, Mem::VibrationCooldown, Mem::SonicBoomCooldown, Mem::SonicBoomSoundCooldown, Mem::SonicBoomSoundDelay];

pub fn pose(m: &Mob) -> u8 { sv(m).pose }
/// Entity.setPose with refreshDimensions: digging and emerging make the box 1 high (EntityDimensions.fixed: eyes at 0.85).
pub fn set_pose(m: &mut Mob, p: u8) {
    if sv(m).pose == p { return; }
    st(m).pose = p; m.dirty.own = true;
    let (w, h, e) = m.kind.dims();
    if p == DIGGING || p == EMERGING { m.w = w; m.h = 1.0; m.eye = 0.85; } else { m.w = w; m.h = h; m.eye = e; }
}
pub fn digging_or_emerging(m: &Mob) -> bool { matches!(pose(m), DIGGING | EMERGING) }
/// The warden's entity data: DATA_POSE 6, CLIENT_ANGER_LEVEL 16.
pub fn meta(m: &Mob, all: bool) -> Vec<J> {
    let mut v = vec![];
    if !all || pose(m) != STANDING { v.push(J::Arr(vec![J::n(6.0), J::st("pose"), J::n(pose(m) as f64)])); }
    if !all || sv(m).client_anger != 0 { v.push(J::Arr(vec![J::n(16.0), J::st("int"), J::n(sv(m).client_anger as f64)])); }
    v
}
/// Warden.canTargetEntity: living, not creative or spectator, not a warden (or an armor stand), alive.
pub fn can_target(l: &Liv) -> bool { l.alive && !l.creative && !l.spectator && l.kind != Some(Kind::Warden) }
fn closer_xz_y(m: &Mob, p: [f64; 3], xz: f64, y: f64) -> bool { let (dx, dy, dz) = (p[0] - m.pos[0], p[1] - m.pos[1], p[2] - m.pos[2]); dx * dx + dz * dz < xz * xz && dy * dy < y * y }
fn cell_of(p: [f64; 3]) -> [i32; 3] { [p[0].floor() as i32, p[1].floor() as i32, p[2].floor() as i32] }
/// Warden.VibrationUser.canReceiveVibration.
pub fn can_receive(_srv: &Server, m: &Mob, source: Option<&Liv>) -> bool {
    if !m.alive() || m.dead || m.brain.as_ref().map_or(true, |b| b.has(Mem::VibrationCooldown)) || digging_or_emerging(m) { return false; }
    source.map_or(true, |l| can_target(l))
}
/// Warden.getAngerLevel with the brain's ATTACK_TARGET as getTarget.
pub fn anger_level(m: &Mob, br: &Brain) -> Level { Level::by_anger(sv(m).anger.active_anger(br.get_entity(Mem::AttackTarget))) }
/// Warden.getEntityAngryAt.
pub fn entity_angry_at(m: &Mob, br: &Brain) -> Option<i32> { if anger_level(m, br).is_angry() { sv(m).anger.active_entity(&|_| true) } else { None } }
/// WardenAi.setDigCooldown.
pub fn set_dig_cooldown(br: &mut Brain) { if br.has(Mem::DigCooldown) { br.put_expiry(Mem::DigCooldown, MemVal::Unit, DIGGING_COOLDOWN); } }
/// The entity's UUID (a player's stands in by its entity id).
fn uuid_of(srv: &Server, id: i32) -> u128 { srv.ents.get(id).map_or(id as u128, |m| m.uuid) }
fn suspect(srv: &Server, id: i32) -> Option<Suspect> { srv.liv(id).map(|l| Suspect { id, uuid: uuid_of(srv, id), player: l.player.is_some() }) }
/// Warden.increaseAngerAt(entity, i, playSound).
pub fn increase_anger_at(srv: &mut Server, m: &mut Mob, br: &mut Brain, id: Option<i32>, i: i32, sound: bool) {
    let Some(l) = id.and_then(|i| srv.liv(i)) else { return };
    if !can_target(&l) { return; }
    set_dig_cooldown(br);
    let bl2 = !br.get_entity(Mem::AttackTarget).map_or(false, |t| srv.players.iter().any(|p| p.eid == t));
    let Some(s) = suspect(srv, l.id) else { return };
    let j = st(m).anger.increase(s, i);
    if l.player.is_some() && bl2 && Level::by_anger(j).is_angry() { br.erase(Mem::AttackTarget); }
    // playListeningSound: not while roaring; getVoicePitch's two floats
    if sound && pose(m) != ROARING { voice(m); }
}
/// LivingEntity.getVoicePitch's draws.
fn voice(m: &mut Mob) { let _ = m.rng.next_float(); let _ = m.rng.next_float(); }
/// WardenAi.setDisturbanceLocation.
pub fn set_disturbance_location(m: &Mob, br: &mut Brain, p: [i32; 3]) {
    if entity_angry_at(m, br).is_some() || br.has(Mem::AttackTarget) { return; }
    set_dig_cooldown(br);
    br.put_expiry(Mem::SniffCooldown, MemVal::Unit, 100);
    br.put_expiry(Mem::LookTarget, MemVal::Look(Tracker::block(p)), 100);
    br.put_expiry(Mem::DisturbanceLocation, MemVal::Pos(p), 100);
    br.erase(Mem::WalkTarget);
}
/// SonicBoom.setCooldown.
pub fn set_boom_cooldown(br: &mut Brain, i: i64) { br.put_expiry(Mem::SonicBoomCooldown, MemVal::Unit, i); }
/// Warden.setAttackTarget.
pub fn set_attack_target(br: &mut Brain, id: i32) {
    br.erase(Mem::RoarTarget);
    br.put(Mem::AttackTarget, MemVal::Entity(id));
    br.erase(Mem::CantReachWalkTargetSince);
    set_boom_cooldown(br, 200);
}

/// The constructor and WardenAi.makeBrain.
pub fn init(srv: &mut Server, m: &mut Mob) {
    use super::super::blocks::Pt;
    for (t, v) in [(Pt::UnpassableRail, 0.0), (Pt::DamageOther, 8.0), (Pt::PowderSnow, 8.0), (Pt::Lava, 8.0), (Pt::DamageFire, 0.0), (Pt::DangerFire, 0.0)] { m.malus[t as usize] = Some(v); }
    st(m).anger = super::anger::Anger::new(m.rng.next_int_between_inclusive(0, 2), vec![]);
    let sensors: Vec<Box<dyn SensorImpl>> = vec![Box::new(sensor::Players), Box::new(WardenSensor)];
    let mut br = Brain::new(srv, &MEMS, sensors);
    br.add_activity(Act::Core, 0, vec![Swim::new(0.8), Ctl::shot(SetWardenLookTarget), LookAtTargetSink::new(45, 90), MoveToTargetSink::new(150, 250)]);
    br.add_activity_and_remove_memory_when_stopped(Act::Emerge, 5, vec![Ctl::beh(vec![(Mem::IsEmerging, Present), (Mem::WalkTarget, Absent), (Mem::LookTarget, Registered)], EMERGE_DURATION, EMERGE_DURATION, Emerging)], Mem::IsEmerging);
    br.add_activity_with_conditions(Act::Dig, vec![(0, Ctl::beh(vec![], 60, 60, ForceUnmount)),
        (1, Ctl::beh(vec![(Mem::AttackTarget, Absent), (Mem::WalkTarget, Absent)], DIGGING_DURATION, DIGGING_DURATION, Digging))],
        vec![(Mem::RoarTarget, Absent), (Mem::DigCooldown, Absent)]);
    let run = Ctl::run_one(srv, vec![(Mem::IsSniffing, Absent)], vec![(RandomStroll::new(0.5, true), 2), (Ctl::nothing(30, 60), 1)]);
    br.add_activity(Act::Idle, 10, vec![Ctl::shot(SetRoarTarget), Ctl::shot(TryToSniff), run]);
    br.add_activity_and_remove_memory_when_stopped(Act::Investigate, 5, vec![Ctl::shot(SetRoarTarget), Ctl::shot(GoToTargetLocation { mem: Mem::DisturbanceLocation, close: 2, speed: 0.7 })], Mem::DisturbanceLocation);
    br.add_activity_and_remove_memory_when_stopped(Act::Sniff, 5, vec![Ctl::shot(SetRoarTarget), Ctl::beh(vec![(Mem::IsSniffing, Present), (Mem::AttackTarget, Absent), (Mem::WalkTarget, Absent),
        (Mem::LookTarget, Registered), (Mem::NearestAttackable, Registered), (Mem::DisturbanceLocation, Registered), (Mem::SniffCooldown, Registered)], SNIFFING_DURATION, SNIFFING_DURATION, Sniffing)], Mem::IsSniffing);
    br.add_activity_and_remove_memory_when_stopped(Act::Roar, 10, vec![Ctl::beh(vec![(Mem::RoarTarget, Present), (Mem::AttackTarget, Absent), (Mem::RoarSoundCooldown, Registered), (Mem::RoarSoundDelay, Registered)], ROAR_DURATION, ROAR_DURATION, Roar)], Mem::RoarTarget);
    let stop = Ctl::shot(StopAttackingIfTargetInvalid { invalid: |_, m, l| !Level::by_anger(sv(m).anger.active_anger(Some(l.id))).is_angry() || !can_target(l), on_stop: on_target_invalid, tired: false });
    br.add_activity_and_remove_memory_when_stopped(Act::Fight, 10, vec![Ctl::shot(DigCooldownSetter), stop, Ctl::shot(LookAtTarget),
        Ctl::shot(WalkToAttackTarget { speed: Speed::Const(1.2) }),
        Ctl::beh(vec![(Mem::AttackTarget, Present), (Mem::SonicBoomCooldown, Absent), (Mem::SonicBoomSoundCooldown, Registered), (Mem::SonicBoomSoundDelay, Registered)], 60, 60, SonicBoom),
        Ctl::shot(WardenMelee(MeleeAttack { cooldown: 18 }))], Mem::AttackTarget);
    br.set_core_activities(&[Act::Core]);
    br.set_default_activity(Act::Idle);
    br.use_default_activity();
    br.after_tick = Some(after_tick);
    m.brain = Some(Box::new(br));
}
/// WardenAi.onTargetInvalid.
fn on_target_invalid(srv: &mut Server, m: &mut Mob, br: &mut Brain, id: i32) {
    if !srv.liv(id).map_or(false, |l| can_target(&l)) { st(m).anger.clear(id); }
    set_dig_cooldown(br);
}
/// Warden.customServerAiStep after the brain: the darkness pulse, AngerManagement.tick and the client anger every 20 ticks,
/// WardenAi.updateActivity; getTarget is the brain's ATTACK_TARGET.
fn after_tick(srv: &mut Server, m: &mut Mob, br: &mut Brain) {
    if (m.tick_count + m.id) % 120 == 0 { srv.apply_darkness_around(m.pos, Some(m.id), 20.0); }
    if m.tick_count % 20 == 0 {
        let level = |u: u128| -> Option<Suspect> {
            if let Some(o) = srv.ents.live().find(|o| o.uuid == u) { return Some(Suspect { id: o.id, uuid: u, player: false }); }
            srv.players.iter().find(|p| crate::serve::players::offline_uuid(&p.name) == u).map(|p| Suspect { id: p.eid, uuid: u, player: true })
        };
        let keep = |s: &Suspect| srv.liv(s.id).map_or(false, |l| can_target(&l));
        let gone = |s: &Suspect| if srv.liv(s.id).is_some() { None } else { Some(false) };
        st(m).anger.tick(&level, &keep, &gone);
        let a = sv(m).anger.active_anger(br.get_entity(Mem::AttackTarget));
        if sv(m).client_anger != a { st(m).client_anger = a; m.dirty.own = true; }
    }
    br.set_active_activity_to_first_valid(&[Act::Emerge, Act::Dig, Act::Roar, Act::Fight, Act::Investigate, Act::Sniff, Act::Idle]);
    m.target = br.get_entity(Mem::AttackTarget);
}

// ---- sensors ----
/// WardenEntitySensor: NearestLivingEntitySensor within 24 x 24, then NEAREST_ATTACKABLE.
#[derive(Clone, Debug)]
struct WardenSensor;
impl SensorImpl for WardenSensor {
    fn name(&self) -> &'static str { "warden_entity_sensor" }
    fn requires(&self) -> Vec<Mem> { vec![Mem::NearestLivingEntities, Mem::NearestVisibleLivingEntities, Mem::NearestAttackable] }
    fn do_tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) {
        let list = sensor::nearest_living(srv, m, 24.0, 24.0);
        br.put(Mem::NearestLivingEntities, MemVal::Entities(list.iter().map(|l| l.id).collect()));
        br.put(Mem::NearestVisibleLivingEntities, MemVal::Visible(sensor::NearestVisible::new(list.iter().map(|l| l.id).collect())));
        let found = list.iter().find(|l| can_target(l) && l.player.is_some()).or_else(|| list.iter().find(|l| can_target(l) && l.player.is_none())).map(|l| l.id);
        br.set(Mem::NearestAttackable, found.map(MemVal::Entity));
    }
}

// ---- behaviours ----
/// SetWardenLookTarget: the roar target's cell, else the disturbance, as LOOK_TARGET.
#[derive(Clone, Debug)]
struct SetWardenLookTarget;
impl Trigger for SetWardenLookTarget {
    fn name(&self) -> &'static str { "SetWardenLookTarget" }
    fn trigger(&mut self, srv: &mut Server, _m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::LookTarget, Registered), (Mem::DisturbanceLocation, Registered), (Mem::RoarTarget, Registered), (Mem::AttackTarget, Absent)]) { return false; }
        let p = br.get_entity(Mem::RoarTarget).and_then(|r| srv.liv(r)).map(|l| cell_of(l.pos)).or_else(|| match br.get(Mem::DisturbanceLocation) { Some(MemVal::Pos(p)) => Some(*p), _ => None });
        match p { None => false, Some(p) => { br.put(Mem::LookTarget, MemVal::Look(Tracker::block(p))); true } }
    }
}
/// Emerging(134).
#[derive(Clone, Debug)]
struct Emerging;
impl Task for Emerging {
    fn name(&self) -> &'static str { "Emerging" }
    fn still(&mut self, _: &mut Server, _: &mut Mob, _: &mut Brain, _: i64) -> bool { true }
    fn start(&mut self, _: &mut Server, m: &mut Mob, _: &mut Brain, _: i64) { set_pose(m, EMERGING); }
    fn stop(&mut self, _: &mut Server, m: &mut Mob, _: &mut Brain, _: i64) { if pose(m) == EMERGING { set_pose(m, STANDING); } }
}
/// ForceUnmount.
#[derive(Clone, Debug)]
struct ForceUnmount;
impl Task for ForceUnmount {
    fn name(&self) -> &'static str { "ForceUnmount" }
    fn extra(&mut self, srv: &mut Server, m: &mut Mob, _: &mut Brain) -> bool { srv.vehicle_id(m.id).is_some() }
    fn start(&mut self, srv: &mut Server, m: &mut Mob, _: &mut Brain, _: i64) { srv.stop_riding(m.id); }
}
/// Digging(100): on the ground DIGGING, in water or lava gone at once; discarded when it ends.
#[derive(Clone, Debug)]
struct Digging;
impl Task for Digging {
    fn name(&self) -> &'static str { "Digging" }
    fn extra(&mut self, _: &mut Server, m: &mut Mob, _: &mut Brain) -> bool { m.ground || m.in_water || m.in_lava() }
    fn still(&mut self, _: &mut Server, m: &mut Mob, _: &mut Brain, _: i64) -> bool { !m.removed }
    fn start(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) { if m.ground { set_pose(m, DIGGING); } else { self.stop(srv, m, br, t); } }
    fn stop(&mut self, _: &mut Server, m: &mut Mob, _: &mut Brain, _: i64) { if !m.removed { m.removed = true; } }
}
/// SetRoarTarget.create(Warden::getEntityAngryAt).
#[derive(Clone, Debug)]
struct SetRoarTarget;
impl Trigger for SetRoarTarget {
    fn name(&self) -> &'static str { "SetRoarTarget" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::RoarTarget, Absent), (Mem::AttackTarget, Absent), (Mem::CantReachWalkTargetSince, Registered)]) { return false; }
        let Some(id) = entity_angry_at(m, br).filter(|&i| srv.liv(i).map_or(false, |l| can_target(&l))) else { return false };
        br.put(Mem::RoarTarget, MemVal::Entity(id));
        br.erase(Mem::CantReachWalkTargetSince);
        true
    }
}
/// TryToSniff: IS_SNIFFING, SNIFF_COOLDOWN UniformInt(100, 200) on the level's random, the walk target erased, SNIFFING.
#[derive(Clone, Debug)]
struct TryToSniff;
impl Trigger for TryToSniff {
    fn name(&self) -> &'static str { "TryToSniff" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::IsSniffing, Registered), (Mem::WalkTarget, Registered), (Mem::SniffCooldown, Absent), (Mem::NearestAttackable, Present), (Mem::DisturbanceLocation, Absent)]) { return false; }
        br.put(Mem::IsSniffing, MemVal::Unit);
        let t = srv.s.rt.random.next_int_between_inclusive(100, 200) as i64;
        br.put_expiry(Mem::SniffCooldown, MemVal::Unit, t);
        br.erase(Mem::WalkTarget);
        set_pose(m, SNIFFING);
        true
    }
}
/// GoToTargetLocation.create(memory, closeEnough, speed): a cell next to the remembered one (the level's random) as walk and look target.
#[derive(Clone, Debug)]
pub struct GoToTargetLocation { pub mem: Mem, pub close: i32, pub speed: f32 }
impl Trigger for GoToTargetLocation {
    fn name(&self) -> &'static str { "GoToTargetLocation" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::LookTarget, Registered), (Mem::WalkTarget, Absent), (self.mem, Present)]) { return false; }
        let Some(MemVal::Pos(p)) = br.get(self.mem).cloned() else { return false };
        let c = m.cell();
        let d = ((p[0] - c[0]).pow(2) + (p[1] - c[1]).pow(2) + (p[2] - c[2]).pow(2)) as f64;
        if !(d < (self.close * self.close) as f64) {
            let r = &mut srv.s.rt.random;
            let (a, b) = (r.next_int_b(3) - 1, r.next_int_b(3) - 1);
            let q = [p[0] + a, p[1], p[2] + b];
            br.put(Mem::LookTarget, MemVal::Look(Tracker::block(q)));
            br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::pos(q, self.speed, self.close)));
        }
        true
    }
}
/// Sniffing(84): when it ends the nearest attackable within 6 sideways and 20 up or down angers it (35), or becomes the disturbance.
#[derive(Clone, Debug)]
struct Sniffing;
impl Task for Sniffing {
    fn name(&self) -> &'static str { "Sniffing" }
    fn still(&mut self, _: &mut Server, _: &mut Mob, _: &mut Brain, _: i64) -> bool { true }
    fn stop(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) {
        if pose(m) == SNIFFING { set_pose(m, STANDING); }
        br.erase(Mem::IsSniffing);
        let Some(l) = br.get_entity(Mem::NearestAttackable).and_then(|i| srv.liv(i)).filter(can_target) else { return };
        if closer_xz_y(m, l.pos, 6.0, 20.0) { increase_anger_at(srv, m, br, Some(l.id), 35, true); }
        if !br.has(Mem::DisturbanceLocation) { set_disturbance_location(m, br, cell_of(l.pos)); }
    }
}
/// Roar(84).
#[derive(Clone, Debug)]
struct Roar;
impl Task for Roar {
    fn name(&self) -> &'static str { "Roar" }
    fn still(&mut self, _: &mut Server, _: &mut Mob, _: &mut Brain, _: i64) -> bool { true }
    fn start(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) {
        br.put_expiry(Mem::RoarSoundDelay, MemVal::Unit, 25);
        br.erase(Mem::WalkTarget);
        let t = br.get_entity(Mem::RoarTarget);
        // BehaviorUtils.lookAtEntity
        if let Some(t) = t { br.put(Mem::LookTarget, MemVal::Look(Tracker::Entity { id: t, eye: true })); }
        set_pose(m, ROARING);
        increase_anger_at(srv, m, br, t, 20, false);
    }
    fn tick(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) {
        if !br.has(Mem::RoarSoundDelay) && !br.has(Mem::RoarSoundCooldown) { br.put_expiry(Mem::RoarSoundCooldown, MemVal::Unit, (ROAR_DURATION - 25) as i64); }
    }
    fn stop(&mut self, _: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) {
        if pose(m) == ROARING { set_pose(m, STANDING); }
        if let Some(t) = br.get_entity(Mem::RoarTarget) { set_attack_target(br, t); }
        br.erase(Mem::RoarTarget);
    }
}
/// WardenAi.DIG_COOLDOWN_SETTER.
#[derive(Clone, Debug)]
struct DigCooldownSetter;
impl Trigger for DigCooldownSetter {
    fn name(&self) -> &'static str { "DigCooldownSetter" }
    fn trigger(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::DigCooldown, Registered)]) { return false; }
        if br.has(Mem::DigCooldown) { br.put_expiry(Mem::DigCooldown, MemVal::Unit, DIGGING_COOLDOWN); }
        true
    }
}
/// SetEntityLookTarget.create(isTarget, follow range): the attack target, when visible and within the follow range.
#[derive(Clone, Debug)]
struct LookAtTarget;
impl Trigger for LookAtTarget {
    fn name(&self) -> &'static str { "SetEntityLookTarget" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::LookTarget, Absent), (Mem::NearestVisibleLivingEntities, Present)]) { return false; }
        let t = br.get_entity(Mem::AttackTarget);
        let g = m.a.follow.value() as f32; let g = (g * g) as f64;
        match sensor::visible_find_closest(srv, m, br, &mut |_, m, l| Some(l.id) == t && dist2(l.pos, m.pos) <= g) {
            None => false,
            Some(id) => { br.put(Mem::LookTarget, MemVal::Look(Tracker::Entity { id, eye: true })); true }
        }
    }
}
/// MeleeAttack.create(18) with Warden.doHurtTarget's SonicBoom.setCooldown(40).
#[derive(Clone, Debug)]
struct WardenMelee(MeleeAttack);
impl Trigger for WardenMelee {
    fn name(&self) -> &'static str { "MeleeAttack" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) -> bool { let r = self.0.trigger(srv, m, br, t); if r { set_boom_cooldown(br, 40); } r }
}
/// SonicBoom.
#[derive(Clone, Debug)]
struct SonicBoom;
impl Task for SonicBoom {
    fn name(&self) -> &'static str { "SonicBoom" }
    fn extra(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) -> bool { br.get_entity(Mem::AttackTarget).and_then(|t| srv.liv(t)).map_or(false, |l| closer_xz_y(m, l.pos, 15.0, 20.0)) }
    fn still(&mut self, _: &mut Server, _: &mut Mob, _: &mut Brain, _: i64) -> bool { true }
    fn start(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) {
        br.put_expiry(Mem::AttackCoolingDown, MemVal::Bool(true), 60);
        br.put_expiry(Mem::SonicBoomSoundDelay, MemVal::Unit, 34);
        srv.ents.ev.push(Ev::Status(m.id, 62));
    }
    fn tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) {
        let t = br.get_entity(Mem::AttackTarget).and_then(|t| srv.liv(t));
        if let Some(l) = &t { goals::set_look_at(m, l.pos, 10.0, 40.0); }
        if br.has(Mem::SonicBoomSoundDelay) || br.has(Mem::SonicBoomSoundCooldown) { return; }
        br.put_expiry(Mem::SonicBoomSoundCooldown, MemVal::Unit, (60 - 34) as i64);
        let Some(l) = t.filter(|l| can_target(l) && closer_xz_y(m, l.pos, 15.0, 20.0)) else { return };
        srv.sonic_boom(m, &l);
    }
    fn stop(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) { set_boom_cooldown(br, 40); }
}

impl Server {
    /// SonicBoom.tick's boom: from the chest (WARDEN_CHEST 1.6 up) to the target's eyes, 10 sonic_boom damage, the push.
    pub fn sonic_boom(&mut self, m: &Mob, l: &Liv) {
        let a = [m.pos[0], m.pos[1] + 1.6f32 as f64, m.pos[2]];
        let v = [l.pos[0] - a[0], l.eye_y() - a[1], l.pos[2] - a[2]];
        let n = super::super::cave::normalize(v);
        let src = Src { ty: "sonic_boom", attacker: Some(m.id), direct: Some(m.id), pos: Some(m.pos), direct_vel: None };
        if !self.hurt_any(l.id, 10.0, src) { return; }
        match l.player {
            Some(pi) => {
                let r = 1.0 - self.players[pi].inv[5..9].iter().flatten().map(|i| super::super::armor_of(&i.id).2).sum::<f64>().min(1.0);
                let (d, e) = (0.5 * r, 2.5 * r);
                let eid = self.players[pi].eid;
                self.ents.ev.push(Ev::Velocity(eid, [n[0] * e, n[1] * d, n[2] * e]));
            }
            None => if let Some(o) = self.ents.get_mut(l.id) {
                let r = 1.0 - o.a.kb_res.value();
                let (d, e) = (0.5 * r, 2.5 * r);
                o.vel = [o.vel[0] + n[0] * e, o.vel[1] + n[1] * d, o.vel[2] + n[2] * e];
                o.impulse = true;
            },
        }
    }
    /// Warden.VibrationUser.onReceiveVibration.
    pub fn warden_receive(&mut self, m: &mut Mob, bp: [i32; 3], info: Info) {
        if !m.alive() || m.dead { return; }
        let Some(mut br) = m.brain.take() else { return };
        br.put_expiry(Mem::VibrationCooldown, MemVal::Unit, 40);
        self.ents.ev.push(Ev::Status(m.id, 61));
        voice(m);
        let mut bp2 = bp;
        let owner = info.owner.and_then(|o| self.liv(o));
        if let Some(o) = &owner {
            if dist2(o.pos, m.pos) < 900.0 {
                if br.has(Mem::RecentProjectile) {
                    if can_target(&o) { bp2 = cell_of(o.pos); }
                    increase_anger_at(self, m, &mut br, Some(o.id), 35, true);
                } else { increase_anger_at(self, m, &mut br, Some(o.id), 10, true); }
            }
            br.put_expiry(Mem::RecentProjectile, MemVal::Unit, 100);
        } else { increase_anger_at(self, m, &mut br, info.source, 35, true); }
        if !anger_level(m, &br).is_angry() {
            let a = sv(m).anger.active_entity(&|_| true);
            if owner.is_some() || a.is_none() || a == info.source { set_disturbance_location(m, &mut br, bp2); }
        }
        m.brain = Some(br);
    }
    /// Warden.tick before Entity.tick: the vibration ticker, the dig cooldown of a persistent warden.
    pub fn warden_tick_pre(&mut self, m: &mut Mob) {
        self.tick_entity_vibration(m);
        if m.persistent { if let Some(br) = m.brain.as_deref_mut() { set_dig_cooldown(br); } }
    }
    /// Warden.finalizeSpawn before Mob's.
    pub fn warden_finalize(&mut self, m: &mut Mob, reason: &str) {
        let Some(br) = m.brain.as_deref_mut() else { return };
        br.put_expiry(Mem::DigCooldown, MemVal::Unit, DIGGING_COOLDOWN);
        if reason == "triggered" { br.put_expiry(Mem::IsEmerging, MemVal::Unit, EMERGE_DURATION as i64); set_pose(m, EMERGING); }
    }
    /// Warden.hurt around LivingEntity.hurt (isInvulnerableTo while digging or emerging).
    pub fn warden_hurt(&mut self, m: &mut Mob, f: f32, src: Src) -> Option<bool> {
        if digging_or_emerging(m) && !matches!(src.ty, "out_of_world" | "generic_kill") { return Some(false); }
        if sv(m).in_hurt { return None; }
        st(m).in_hurt = true;
        let bl = self.mob_hurt(m, f, src);
        st(m).in_hurt = false;
        if !digging_or_emerging(m) {
            if let Some(mut br) = m.brain.take() {
                increase_anger_at(self, m, &mut br, src.attacker, 80 + 20, false);
                if let Some(l) = src.attacker.and_then(|a| self.liv(a)) {
                    if !br.has(Mem::AttackTarget) && (src.attacker == src.direct || dist2(l.pos, m.pos) < 25.0) { set_attack_target(&mut br, l.id); }
                }
                m.brain = Some(br);
            }
        }
        Some(bl)
    }
    /// Warden.doPush: TOUCH_COOLDOWN 20, anger 35 and the disturbance at the pushed entity.
    pub fn warden_do_push(&mut self, m: &mut Mob, l: &Liv) {
        let Some(mut br) = m.brain.take() else { return };
        if !br.has(Mem::TouchCooldown) {
            br.put_expiry(Mem::TouchCooldown, MemVal::Unit, 20);
            increase_anger_at(self, m, &mut br, Some(l.id), 35, true);
            set_disturbance_location(m, &mut br, cell_of(l.pos));
        }
        m.brain = Some(br);
    }
    /// Warden.doHurtTarget before Mob's: entity event 4, the impact sound's voice pitch.
    pub fn warden_hurt_target_pre(&mut self, m: &mut Mob) { self.ents.ev.push(Ev::Status(m.id, 4)); voice(m); }
    /// Warden.increaseAngerAt(entity) for a caller outside the brain's tick (tests, projectile hits).
    pub fn warden_anger(&mut self, m: &mut Mob, id: i32, i: i32) {
        let Some(mut br) = m.brain.take() else { return };
        increase_anger_at(self, m, &mut br, Some(id), i, true);
        m.brain = Some(br);
    }
}
/// Ge used by the warden's tests.
pub fn heard(ev: Ge) -> bool { super::vibration::Lk::Warden.listens(ev) }

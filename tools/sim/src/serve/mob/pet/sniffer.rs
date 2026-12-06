//! Sniffer and SnifferAi (vanilla 1.21.1, unit U10):
//!   Sniffer: DATA_STATE 17 (idling, feeling happy, scenting, sniffing, searching, digging, rising), DATA_DROP_SEED_AT_TICK 18, the maluses
//!     (water, danger powder snow, damage cautious), the DIGGING dimensions (height - 0.4, eyes 0.81), canSniff, canDig with the head block
//!     (2.25 ahead, 0.2 up) and SNIFFER_DIGGABLE_BLOCK, the explored positions (the last 20 kept), calculateDigPosition (LandRandomPos 10 +
//!     2i / 3 for i < 5, the first diggable cell below), dropSeed (SNIFFER_DIGGING: torchflower seeds or a pitcher pod from the level's
//!     random, 120 ticks after the dig starts, at the head block), spawnChildFromBreeding (a sniffer egg item instead of a baby),
//!     canMate (both idling, scenting or happy), getMaxHeadYRot 50, die (idling), SNIFFER_FOOD.
//!   SnifferAi: CORE (Swim, AnimalPanic 2.0 with resetSniffing, MoveToTargetSink 500-700, the temptation cooldown), IDLE (AnimalMakeLove and
//!     FollowTemptation (close 2.5 / 3.5) with resetSniffing, LookAtTargetSink, FeelingHappy, RunOne of SetWalkTargetFromLookTarget,
//!     Scenting, Sniffing, SetEntityLookTarget, the stroll and DoNothing), SNIFF (Searching), DIG (Digging 160-180 with the 9600 tick
//!     sniff cooldown, FinishedDigging 40), updateActivity.
//! Differences: onPathfindingStart / Done (the water malus 0 while burning or in water) are not modelled; jumpFromGround's extra push;
//! dropSeed runs at the end of the tick before the drop tick (vanilla: at the start of that tick, before Entity.tick); the sniffer egg
//! block (SnifferEggBlock's hatching) is not here: the egg is only an item.
use super::super::amphib::axolotl::{countdown, FollowTemptation, MakeLove, Panic, Tempting};
use super::super::brain::behavior::{Ctl, Task};
use super::super::brain::behaviors::{LookAtTargetSink, MoveToTargetSink, RandomStroll, SetEntityLookTarget, Speed, Swim, WalkFromLook};
use super::super::brain::sensor::{self, SensorImpl};
use super::super::brain::{Act, Brain, GPos, Mem, MemSt, MemVal, WalkTarget};
use super::super::{Kind, Liv, Mob, Server};
use super::st;
use MemSt::{Absent, Present, Registered};

pub const IDLING: u8 = 0; pub const HAPPY: u8 = 1; pub const SCENTING: u8 = 2; pub const SNIFFING: u8 = 3; pub const SEARCHING: u8 = 4; pub const DIGGING: u8 = 5; pub const RISING: u8 = 6;
pub const DIGGABLE: &[&str] = &["dirt", "grass_block", "podzol", "coarse_dirt", "rooted_dirt", "moss_block", "mud", "muddy_mangrove_roots"];

#[derive(Clone, Debug, Default)]
pub struct SnifSt { pub state: u8, pub drop_at: i32 }
fn s(m: &Mob) -> SnifSt { m.pet.as_ref().map(|p| p.snif.clone()).unwrap_or_default() }
pub fn state(m: &Mob) -> u8 { s(m).state }
/// Sniffer.setState with refreshDimensions (DIGGING: the height 0.4 less, the eyes at 0.81, times the age scale).
fn set_state(m: &mut Mob, x: u8) {
    if s(m).state == x { return; }
    st(m).snif.state = x; m.dirty.own = true;
    let (w, h, e) = Kind::Sniffer.dims();
    let k = if m.baby { 0.5 } else { 1.0 };
    if x == DIGGING { m.w = w * k; m.h = (h - 0.4) * k; m.eye = 0.81 * k; } else { m.w = w * k; m.h = h * k; m.eye = e * k; }
}
/// Sniffer.transitionTo (DIGGING: onDiggingStart, the drop tick and event 63).
fn transition(srv: &mut Server, m: &mut Mob, x: u8) {
    set_state(m, x);
    if x == DIGGING { let t = m.tick_count + 120; if s(m).drop_at != t { st(m).snif.drop_at = t; m.dirty.own = true; } srv.ents.ev.push(super::super::track::Ev::Status(m.id, 63)); }
}
/// SnifferAi.resetSniffing.
fn reset_sniffing(srv: &mut Server, m: &mut Mob, br: &mut Brain) { br.erase(Mem::SnifferDigging); br.erase(Mem::SnifferSniffingTarget); transition(srv, m, IDLING); }
fn tempted(br: &Brain) -> bool { matches!(br.get(Mem::IsTempted), Some(MemVal::Bool(true))) }
fn passenger(srv: &Server, m: &Mob) -> bool { srv.ents.ride.vehicle_of.contains_key(&m.id) }
/// Sniffer.canSniff.
fn can_sniff(srv: &Server, m: &Mob, br: &Brain) -> bool { !tempted(br) && !br.has(Mem::IsPanicking) && !m.in_water && m.own.in_love <= 0 && m.ground && !passenger(srv, m) && !super::super::leash::leashed(m) }
/// Sniffer.getHeadBlock: 2.25 along getForward, 0.2 up.
fn head_block(m: &Mob) -> [i32; 3] {
    let f = super::fly::view_vector(m.pitch, m.yaw);
    [(m.pos[0] + f[0] * 2.25).floor() as i32, (m.pos[1] + 0.2f32 as f64).floor() as i32, (m.pos[2] + f[2] * 2.25).floor() as i32]
}
fn explored(br: &Brain) -> Vec<GPos> { match br.get(Mem::SnifferExploredPositions) { Some(MemVal::Globals(v)) => v.clone(), _ => vec![] } }
/// Sniffer.canDig(pos).
fn can_dig_at(srv: &mut Server, m: &mut Mob, br: &Brain, p: [i32; 3]) -> bool {
    DIGGABLE.contains(&srv.s.name(p[0], p[1], p[2])) && !explored(br).iter().any(|g| g.pos == p && g.dim == 0)
        && srv.create_path(m, p, 1).map_or(false, |pa| pa.reached)
}
/// Sniffer.canDig().
fn can_dig(srv: &mut Server, m: &mut Mob, br: &Brain) -> bool {
    if br.has(Mem::IsPanicking) || tempted(br) || m.baby || m.in_water || !m.ground || passenger(srv, m) { return false; }
    let h = head_block(m);
    can_dig_at(srv, m, br, [h[0], h[1] - 1, h[2]])
}
/// Sniffer.calculateDigPosition.
fn dig_position(srv: &mut Server, m: &mut Mob, br: &Brain) -> Option<[i32; 3]> {
    for i in 0..5 {
        let Some(v) = super::super::goals::land_random_pos(srv, m, 10 + 2 * i, 3) else { continue };
        let p = [v[0].floor() as i32, v[1].floor() as i32 - 1, v[2].floor() as i32];
        if can_dig_at(srv, m, br, p) { return Some(p); }
    }
    None
}

const MEMS: [Mem; 15] = [Mem::LookTarget, Mem::WalkTarget, Mem::CantReachWalkTargetSince, Mem::Path, Mem::IsPanicking, Mem::SnifferSniffingTarget, Mem::SnifferDigging, Mem::SnifferHappy,
    Mem::SniffCooldown, Mem::SnifferExploredPositions, Mem::NearestVisibleLivingEntities, Mem::BreedTarget, Mem::TemptingPlayer, Mem::TemptationCooldownTicks, Mem::IsTempted];

/// Sniffer's constructor (the maluses) and SnifferAi.makeBrain.
pub fn init(srv: &mut Server, m: &mut Mob) {
    use super::super::blocks::Pt;
    for t in [Pt::Water, Pt::DangerPowderSnow, Pt::DamageCautious] { m.malus[t as usize] = Some(-1.0); }
    let sensors: Vec<Box<dyn SensorImpl>> = vec![Box::new(sensor::NearestLiving::default()), Box::new(sensor::HurtBy), Box::new(sensor::Players), Box::new(Tempting { item: "torchflower_seeds", name: "sniffer_temptations" })];
    let mut br = Brain::new(srv, &MEMS, sensors);
    br.add_activity(Act::Core, 0, vec![Swim::new(0.8), Ctl::beh(vec![(Mem::IsPanicking, Registered), (Mem::HurtBy, Registered)], 100, 120, SPanic(Panic { speed: 2.0 })),
        MoveToTargetSink::new(500, 700), countdown(Mem::TemptationCooldownTicks)]);
    let love = Ctl::beh(vec![(Mem::NearestVisibleLivingEntities, Present), (Mem::BreedTarget, Absent), (Mem::WalkTarget, Registered), (Mem::LookTarget, Registered), (Mem::IsPanicking, Registered)], 350, 350,
        SLove(MakeLove { kind: Kind::Sniffer, speed: 1.0, close: 2, at: 0 }));
    let tempt = Ctl::beh(vec![(Mem::LookTarget, Registered), (Mem::WalkTarget, Registered), (Mem::TemptationCooldownTicks, Absent), (Mem::IsTempted, Registered),
        (Mem::TemptingPlayer, Present), (Mem::BreedTarget, Absent), (Mem::IsPanicking, Absent)], 60, 60, STempt(FollowTemptation { speed: Speed::Const(1.25), close: 3.5 }));
    let happy = Ctl::beh(vec![(Mem::SnifferHappy, Present)], 40, 100, St { kind: 0, end: i64::MAX });
    let scent = Ctl::beh(vec![(Mem::IsPanicking, Absent), (Mem::SnifferDigging, Absent), (Mem::SnifferSniffingTarget, Absent), (Mem::SnifferHappy, Absent), (Mem::BreedTarget, Absent)], 40, 80, St { kind: 1, end: i64::MAX });
    let sniff = Ctl::beh(vec![(Mem::WalkTarget, Absent), (Mem::SnifferSniffingTarget, Absent), (Mem::SniffCooldown, Absent)], 40, 80, St { kind: 2, end: i64::MAX });
    let run = Ctl::run_one(srv, vec![], vec![(Ctl::shot(WalkFromLook { pred: |_| true, speed: Speed::Const(1.0), close: 3 }), 2), (scent, 1), (sniff, 1),
        (SetEntityLookTarget::new(|l: &Liv| l.player.is_some(), 6.0), 1), (RandomStroll::new(1.0, true), 1), (Ctl::nothing(5, 20), 2)]);
    br.add_activity_with_conditions(Act::Idle, vec![(0, love), (1, tempt), (2, LookAtTargetSink::new(45, 90)), (3, happy), (4, run)], vec![(Mem::SnifferDigging, Absent)]);
    br.add_activity_with_conditions(Act::Sniff, vec![(0, Ctl::beh(vec![(Mem::WalkTarget, Present), (Mem::IsPanicking, Absent), (Mem::SnifferSniffingTarget, Present)], 600, 600, St { kind: 3, end: i64::MAX }))],
        vec![(Mem::IsPanicking, Absent), (Mem::SnifferSniffingTarget, Present), (Mem::WalkTarget, Present)]);
    br.add_activity_with_conditions(Act::Dig, vec![
        (0, Ctl::beh(vec![(Mem::IsPanicking, Absent), (Mem::WalkTarget, Absent), (Mem::SnifferDigging, Present), (Mem::SniffCooldown, Absent)], 160, 180, St { kind: 4, end: i64::MAX })),
        (0, Ctl::beh(vec![(Mem::IsPanicking, Absent), (Mem::WalkTarget, Absent), (Mem::SnifferDigging, Present), (Mem::SniffCooldown, Present)], 40, 40, St { kind: 5, end: i64::MAX }))],
        vec![(Mem::IsPanicking, Absent), (Mem::WalkTarget, Absent), (Mem::SnifferDigging, Present)]);
    br.set_core_activities(&[Act::Core]);
    br.set_default_activity(Act::Idle);
    br.use_default_activity();
    br.after_tick = Some(|_srv, _m, br| br.set_active_activity_to_first_valid(&[Act::Dig, Act::Sniff, Act::Idle]));
    m.brain = Some(Box::new(br));
}

/// AnimalPanic(2.0) whose start resets the sniffing.
#[derive(Clone, Debug)]
struct SPanic(Panic);
impl Task for SPanic {
    fn name(&self) -> &'static str { "AnimalPanic" }
    fn extra(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) -> bool { self.0.extra(srv, m, br) }
    fn still(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) -> bool { self.0.still(srv, m, br, t) }
    fn start(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) { reset_sniffing(srv, m, br); self.0.start(srv, m, br, t) }
    fn stop(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) { self.0.stop(srv, m, br, t) }
    fn tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) { self.0.tick(srv, m, br, t) }
}
/// AnimalMakeLove(SNIFFER) whose start resets the sniffing.
#[derive(Clone, Debug)]
struct SLove(MakeLove);
impl Task for SLove {
    fn name(&self) -> &'static str { "AnimalMakeLove" }
    fn extra(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) -> bool { self.0.extra(srv, m, br) }
    fn still(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) -> bool { self.0.still(srv, m, br, t) }
    fn start(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) { reset_sniffing(srv, m, br); self.0.start(srv, m, br, t) }
    fn stop(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) { self.0.stop(srv, m, br, t) }
    fn tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) { self.0.tick(srv, m, br, t) }
}
/// FollowTemptation(1.25, a baby 2.5 / else 3.5) whose start resets the sniffing.
#[derive(Clone, Debug)]
struct STempt(FollowTemptation);
impl Task for STempt {
    fn name(&self) -> &'static str { "FollowTemptation" }
    fn timed_out(&mut self, _: i64, _: i64) -> bool { false }
    fn still(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) -> bool { self.0.still(srv, m, br, t) }
    fn start(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) { reset_sniffing(srv, m, br); self.0.start(srv, m, br, t) }
    fn stop(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) { self.0.stop(srv, m, br, t) }
    fn tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) { self.0.close = if m.baby { 2.5 } else { 3.5 }; self.0.tick(srv, m, br, t) }
}
/// SnifferAi's own behaviours: 0 FeelingHappy, 1 Scenting, 2 Sniffing, 3 Searching, 4 Digging, 5 FinishedDigging. `end` keeps the
/// behaviour's end timestamp for Behavior.timedOut in stop.
#[derive(Clone, Debug)]
struct St { kind: u8, end: i64 }
impl Task for St {
    fn name(&self) -> &'static str { ["FeelingHappy", "Scenting", "Sniffing", "Searching", "Digging", "FinishedDigging"][self.kind as usize] }
    fn timed_out(&mut self, end: i64, t: i64) -> bool { self.end = end; t > end }
    fn extra(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) -> bool {
        match self.kind { 1 => !tempted(br), 2 => !m.baby && can_sniff(srv, m, br), 3 | 4 => can_sniff(srv, m, br), _ => true }
    }
    fn still(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        match self.kind {
            0 | 1 => true,
            2 => can_sniff(srv, m, br),
            3 => {
                if !can_sniff(srv, m, br) { transition(srv, m, IDLING); return false; }
                let w = match br.get(Mem::WalkTarget) { Some(MemVal::Walk(w)) => w.target.block_pos(srv), _ => None };
                let t = match br.get(Mem::SnifferSniffingTarget) { Some(MemVal::Pos(p)) => Some(*p), _ => None };
                matches!((w, t), (Some(a), Some(b)) if a == b)
            }
            4 => br.has(Mem::SnifferDigging) && can_dig(srv, m, br) && m.own.in_love <= 0,
            _ => br.has(Mem::SnifferDigging),
        }
    }
    fn start(&mut self, srv: &mut Server, m: &mut Mob, _: &mut Brain, _: i64) {
        self.end = i64::MAX;
        let x = [HAPPY, SCENTING, SNIFFING, SEARCHING, DIGGING, RISING][self.kind as usize];
        transition(srv, m, x);
    }
    fn stop(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) {
        let timed_out = t > self.end;
        match self.kind {
            0 => { transition(srv, m, IDLING); br.erase(Mem::SnifferHappy); }
            1 => transition(srv, m, IDLING),
            2 => {
                transition(srv, m, IDLING);
                if timed_out { if let Some(p) = dig_position(srv, m, br) { br.put(Mem::SnifferSniffingTarget, MemVal::Pos(p)); br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::pos(p, 1.25, 0))); } }
            }
            3 => {
                if can_dig(srv, m, br) && can_sniff(srv, m, br) { br.put(Mem::SnifferDigging, MemVal::Bool(true)); }
                br.erase(Mem::WalkTarget); br.erase(Mem::SnifferSniffingTarget);
            }
            4 => { if timed_out { br.put_expiry(Mem::SniffCooldown, MemVal::Unit, 9600); } else { reset_sniffing(srv, m, br); } }
            _ => {
                transition(srv, m, IDLING);
                if timed_out {
                    // Sniffer.storeExploredPosition(getOnPos()): the first 20 kept, the new one in front
                    let p = srv.on_pos(m, 0.2);
                    let mut v: Vec<GPos> = explored(br).into_iter().take(20).collect();
                    v.insert(0, GPos { dim: 0, pos: p });
                    br.put(Mem::SnifferExploredPositions, MemVal::Globals(v));
                }
                br.erase(Mem::SnifferDigging);
                br.put(Mem::SnifferHappy, MemVal::Bool(true));
            }
        }
    }
}

impl Server {
    /// Sniffer.tick's DIGGING part (dropSeed: SNIFFER_DIGGING, one draw of the level's random between the two entries).
    pub fn sniffer_tick(&mut self, m: &mut Mob) {
        if state(m) != DIGGING || s(m).drop_at != m.tick_count { return; }
        let item = if self.s.rt.random.next_int_b(2) == 0 { "torchflower_seeds" } else { "pitcher_pod" };
        let h = head_block(m);
        let r = &mut self.s.rt.random;
        let vel = [r.next_double() * 0.2 - 0.1, 0.2, r.next_double() * 0.2 - 0.1];
        let id = crate::fluid::spawn(&mut self.s, item, 1, [h[0] as f64, h[1] as f64, h[2] as f64], vel, 10);
        self.ent_items.insert(id, super::super::super::items::Item::new(item, 1));
    }
    /// Sniffer.spawnChildFromBreeding: a sniffer egg item at the parent (its motion from the level's random), then
    /// finalizeSpawnChildFromBreeding.
    pub fn sniffer_breed(&mut self, m: &mut Mob, o: &mut Mob) {
        let r = &mut self.s.rt.random;
        let vel = [r.next_double() * 0.2 - 0.1, 0.2, r.next_double() * 0.2 - 0.1];
        self.set_age(m, 6000); self.set_age(o, 6000);
        m.own.in_love = 0; o.own.in_love = 0;
        self.ents.ev.push(super::super::track::Ev::Status(m.id, 18));
        if self.rule("doMobLoot") { let xp = m.rng.next_int_b(7) + 1; self.add_orb(m.pos, xp); }   // unit DT12
        let id = crate::fluid::spawn(&mut self.s, "sniffer_egg", 1, m.pos, vel, 10);
        self.ent_items.insert(id, super::super::super::items::Item::new("sniffer_egg", 1));
    }
}
/// Sniffer.canMate's state part.
pub fn mate_state_ok(m: &Mob) -> bool { matches!(state(m), IDLING | SCENTING | HAPPY) }
/// Sniffer.die: back to idling.
pub fn die(m: &mut Mob) { set_state(m, IDLING); }
/// The sniffer's entity data (17 the state, 18 the drop tick).
pub fn meta(m: &Mob, all: bool, out: &mut Vec<crate::json::J>) {
    use crate::json::J;
    let x = s(m);
    if x.state != 0 || !all { out.push(J::Arr(vec![J::n(17.0), J::st("sniffer_state"), J::n(x.state as f64)])); }
    if x.drop_at != 0 || !all { out.push(J::Arr(vec![J::n(18.0), J::st("int"), J::n(x.drop_at as f64)])); }
}

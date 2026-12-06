//! The Brain framework's checks against vanilla 1.21.1's code (each test names what it holds to).
use super::behavior::{Ctl, Order, Running, Task, Trigger};
use super::behaviors::{LookAtTargetSink, MoveToTargetSink};
use super::sensor::{self, SensorImpl};
use super::*;
use crate::jrand::JRandom;
use crate::json;
use crate::serve::mob::{spawn, Kind};
use crate::serve::tests::{d, q};
use crate::sim::Sim;
use crate::tile::{Chunk, Section, Tile, MINY};
use std::rc::Rc;

/// A flat world of n x n chunks around (0, 0): stone up to y 63, air above; player `A` at (0.5, 64, 0.5).
fn flat(n: i32) -> Server {
    let d = d();
    let stone = d.bid("stone");
    let chunks = (0..n * n).map(|_| Some(Chunk { secs: (0..crate::tile::SECS).map(|s| Section::Uniform(if (s as i32) * 16 + MINY < 64 { stone } else { 0 })).collect() })).collect();
    let tile = Rc::new(Tile { extra: Default::default(), name: "t".into(), site: [0, 64, 0], cx0: -(n / 2), cz0: -(n / 2), w: n, h: n, chunks });
    let mut s = Sim::new(d.clone(), tile, 1);
    s.hostile_scale = 0.0; s.tick = 6000; s.journal = Some(vec![]);
    let mut srv = Server::new(d, s);
    srv.spawn = [0.5, 64.0, 0.5];
    srv.handle(&json::parse(r#"{"op":"join","p":"A"}"#).unwrap());
    srv.handle(&json::parse(r#"{"op":"confirm","p":"A","tp":1}"#).unwrap());
    srv
}
/// A behaviour that can always continue (Behavior with canStillUse true).
#[derive(Clone, Debug)]
struct Hold;
impl Task for Hold {
    fn name(&self) -> &'static str { "Hold" }
    fn still(&mut self, _: &mut Server, _: &mut Mob, _: &mut Brain, _: i64) -> bool { true }
}
/// A OneShot that writes its number into the NEAREST_LIVING_ENTITIES list (the call log) and answers `ok`.
#[derive(Clone, Debug)]
struct Log(i32, bool);
impl Trigger for Log {
    fn name(&self) -> &'static str { "Log" }
    fn trigger(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) -> bool {
        let mut v = match br.get(Mem::NearestLivingEntities) { Some(MemVal::Entities(v)) => v.clone(), _ => vec![] };
        v.push(self.0);
        br.put(Mem::NearestLivingEntities, MemVal::Entities(v));
        self.1
    }
}
fn log(br: &Brain) -> Vec<i32> { match br.get(Mem::NearestLivingEntities) { Some(MemVal::Entities(v)) => v.clone(), _ => vec![] } }
/// A sensor that counts its doTick calls in PLAY_DEAD_TICKS.
#[derive(Clone, Debug)]
struct Count(i32);
impl SensorImpl for Count {
    fn name(&self) -> &'static str { if self.0 == 20 { "count20" } else { "count5" } }
    fn requires(&self) -> Vec<Mem> { vec![Mem::PlayDeadTicks, Mem::RamCooldownTicks] }
    fn scan_rate(&self) -> i32 { self.0 }
    fn do_tick(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain) {
        let k = if self.0 == 20 { Mem::PlayDeadTicks } else { Mem::RamCooldownTicks };
        let n = if let Some(MemVal::Int(n)) = br.get(k) { *n } else { 0 };
        br.put(k, MemVal::Int(n + 1));
    }
}

/// ExpirableValue + Brain.forgetOutdatedMemories: setMemoryWithExpiry(v, 3) survives three passes (ttl 3 -> 2 -> 1 -> 0, hasExpired is asked
/// before tick) and is erased on the fourth; a plain setMemory never expires (ttl Long.MAX_VALUE); getTimeUntilExpiry of an empty memory is 0.
#[test]
fn brain_memory_expiry_timing() {
    let mut s = flat(1);
    let mut br = Brain::new(&mut s, &[Mem::AttackCoolingDown, Mem::WalkTarget], vec![]);
    br.put_expiry(Mem::AttackCoolingDown, MemVal::Bool(true), 3);
    br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::pos([1, 2, 3], 1.0, 0)));
    let mut seen = vec![];
    for _ in 0..5 { br.forget_outdated(); seen.push((br.has(Mem::AttackCoolingDown), br.ttl(Mem::AttackCoolingDown))); }
    assert_eq!(seen, vec![(true, 2), (true, 1), (true, 0), (false, 0), (false, 0)]);
    assert!(br.has(Mem::WalkTarget));
    assert_eq!(br.ttl(Mem::WalkTarget), i64::MAX);
}

/// forgetOutdatedMemories with erase-on-expiry: ttl 0 goes at the first pass, ttl 1 at the second; an empty collection set as a memory
/// erases it (Brain.setMemoryInternal's isEmptyCollection); a memory that is not registered is never set; checkMemory's three statuses.
#[test]
fn brain_forget_outdated_memories_erases_before_tick() {
    let mut s = flat(1);
    let mut br = Brain::new(&mut s, &[Mem::AttackCoolingDown, Mem::HeardBellTime, Mem::NearestLivingEntities], vec![]);
    br.put_expiry(Mem::AttackCoolingDown, MemVal::Bool(true), 0);
    br.put_expiry(Mem::HeardBellTime, MemVal::Long(5), 1);
    br.forget_outdated();
    assert!(!br.has(Mem::AttackCoolingDown) && br.has(Mem::HeardBellTime));
    br.forget_outdated();
    assert!(!br.has(Mem::HeardBellTime));
    br.put(Mem::NearestLivingEntities, MemVal::Entities(vec![7]));
    assert!(br.has(Mem::NearestLivingEntities));
    br.put(Mem::NearestLivingEntities, MemVal::Entities(vec![]));
    assert!(br.check(Mem::NearestLivingEntities, MemSt::Absent) && br.check(Mem::NearestLivingEntities, MemSt::Registered));
    br.put(Mem::Home, MemVal::Unit);
    assert!(!br.has(Mem::Home) && !br.check(Mem::Home, MemSt::Registered) && !br.check(Mem::Home, MemSt::Absent));
}

/// Behavior.tryStart: endTimestamp = gameTime + minDuration + Level.random.nextInt(maxDuration + 1 - minDuration); tickOrStop keeps a
/// behaviour that can continue until gameTime > endTimestamp (timedOut), then doStop. The entry condition is checked first (no draw when
/// it fails).
#[test]
fn brain_behavior_duration_draw() {
    let mut s = flat(1);
    let mut m = s.new_mob(Kind::Pig, [0.5, 64.0, 0.5], 0.0);
    let mut br = Brain::new(&mut s, &[Mem::WalkTarget], vec![]);
    let mut c = Ctl::beh(vec![(Mem::WalkTarget, MemSt::Present)], 150, 250, Hold);
    s.s.rt.random = JRandom::new(42);
    assert!(!c.try_start(&mut s, &mut m, &mut br, 1000));
    assert_eq!(s.s.rt.random.state(), JRandom::new(42).state(), "no draw without the entry condition");
    br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::pos([0, 64, 0], 1.0, 0)));
    assert!(c.try_start(&mut s, &mut m, &mut br, 1000));
    let end = 1000 + 150 + JRandom::new(42).next_int_b(101) as i64;
    let Ctl::Beh(b) = &c else { panic!() };
    assert_eq!(b.end, end);
    c.tick_or_stop(&mut s, &mut m, &mut br, end);
    assert_eq!(c.status(), Status::Running);
    c.tick_or_stop(&mut s, &mut m, &mut br, end + 1);
    assert_eq!(c.status(), Status::Stopped);
    // min == max still draws nextInt(1) (a power of two: one next(31))
    let mut r = JRandom::new(9); r.next(31);
    s.s.rt.random = JRandom::new(9);
    let mut c2 = Ctl::beh(vec![], 60, 60, Hold);
    c2.try_start(&mut s, &mut m, &mut br, 0);
    assert_eq!(s.s.rt.random.state(), r.state());
    // DoNothing draws the same way and stops after its end
    s.s.rt.random = JRandom::new(3);
    let mut dn = Ctl::nothing(5, 9);
    dn.try_start(&mut s, &mut m, &mut br, 100);
    let e = 100 + 5 + JRandom::new(3).next_int_b(5) as i64;
    dn.tick_or_stop(&mut s, &mut m, &mut br, e); assert_eq!(dn.status(), Status::Running);
    dn.tick_or_stop(&mut s, &mut m, &mut br, e + 1); assert_eq!(dn.status(), Status::Stopped);
}

/// GateBehavior: RUN_ONE stops at the first member that starts, TRY_ALL tries every stopped member; the gate runs even when nothing started
/// and stops on its next tickOrStop when no member runs (OneShots stop at their first tickOrStop); exitErasedMemories go on doStop.
#[test]
fn brain_gate_run_one_vs_try_all() {
    let mut s = flat(1);
    let mut m = s.new_mob(Kind::Pig, [0.5, 64.0, 0.5], 0.0);
    let mut br = Brain::new(&mut s, &[Mem::NearestLivingEntities, Mem::HeardBellTime], vec![]);
    let list = || vec![(Ctl::shot(Log(0, false)), 1), (Ctl::shot(Log(1, true)), 1), (Ctl::shot(Log(2, true)), 1)];
    let mut one = Ctl::gate(&mut s, vec![], vec![Mem::HeardBellTime], Order::Ordered, Running::RunOne, list());
    assert!(one.try_start(&mut s, &mut m, &mut br, 0));
    assert_eq!(log(&br), vec![0, 1]);
    br.erase(Mem::NearestLivingEntities);
    let mut all = Ctl::gate(&mut s, vec![], vec![], Order::Ordered, Running::TryAll, list());
    all.try_start(&mut s, &mut m, &mut br, 0);
    assert_eq!(log(&br), vec![0, 1, 2]);
    br.put(Mem::HeardBellTime, MemVal::Long(1));
    one.tick_or_stop(&mut s, &mut m, &mut br, 1);
    assert_eq!(one.status(), Status::Stopped);
    assert!(!br.has(Mem::HeardBellTime), "exit-erased memory");
    let mut none = Ctl::gate(&mut s, vec![], vec![], Order::Ordered, Running::RunOne, vec![(Ctl::shot(Log(5, false)), 1)]);
    assert!(none.try_start(&mut s, &mut m, &mut br, 2));
    assert_eq!(none.status(), Status::Running);
    none.tick_or_stop(&mut s, &mut m, &mut br, 3);
    assert_eq!(none.status(), Status::Stopped);
}

/// ShufflingList.shuffle (SHUFFLED gates, RunOne): each entry draws nextFloat from the list's own random in list order, its key is
/// -f^(1 / weight) with the exponent a float, the list is sorted ascending (stable). Checked against that computation by hand for weights
/// 1, 2, 5, 1 and a seeded list random, over several shuffles (the order of one shuffle is the start of the next).
#[test]
fn brain_shuffled_gate_order_matches_shufflinglist() {
    let mut s = flat(1);
    let mut m = s.new_mob(Kind::Pig, [0.5, 64.0, 0.5], 0.0);
    let mut br = Brain::new(&mut s, &[Mem::NearestLivingEntities], vec![]);
    let w = [1, 2, 5, 1];
    let mut g = Ctl::gate(&mut s, vec![], vec![], Order::Shuffled, Running::TryAll, (0..4).map(|i| (Ctl::shot(Log(i, false)), w[i as usize])).collect());
    if let Ctl::Gate(gg) = &mut g { gg.list.rng = JRandom::new(7); }
    let mut r = JRandom::new(7);
    let mut cur: Vec<i32> = vec![0, 1, 2, 3];
    for round in 0..3 {
        let mut keyed: Vec<(f64, i32)> = cur.iter().map(|&i| { let f = r.next_float(); (-(f as f64).powf((1.0f32 / w[i as usize] as f32) as f64), i) }).collect();
        keyed.sort_by(|a, b| a.0.total_cmp(&b.0));
        cur = keyed.iter().map(|k| k.1).collect();
        br.erase(Mem::NearestLivingEntities);
        g.try_start(&mut s, &mut m, &mut br, round);
        assert_eq!(log(&br), cur, "round {}", round);
        g.tick_or_stop(&mut s, &mut m, &mut br, round);
    }
    // RUN_ONE over the shuffled list: the first in shuffled order that starts
    let mut one = Ctl::run_one(&mut s, vec![], (0..4).map(|i| (Ctl::shot(Log(10 + i, i >= 2)), w[i as usize])).collect());
    if let Ctl::Gate(gg) = &mut one { gg.list.rng = JRandom::new(11); }
    let mut r = JRandom::new(11);
    let mut keyed: Vec<(f64, i32)> = (0..4).map(|i| { let f = r.next_float(); (-(f as f64).powf((1.0f32 / w[i as usize] as f32) as f64), 10 + i) }).collect();
    keyed.sort_by(|a, b| a.0.total_cmp(&b.0));
    let order: Vec<i32> = keyed.iter().map(|k| k.1).collect();
    let stop = order.iter().position(|&i| i >= 12).unwrap();
    br.erase(Mem::NearestLivingEntities);
    one.try_start(&mut s, &mut m, &mut br, 0);
    assert_eq!(log(&br), order[..=stop].to_vec());
}

/// Schedule.VILLAGER_DEFAULT.getActivityAt (10 IDLE, 2000 WORK, 9000 MEET, 11000 IDLE, 12000 REST; before 10 the last keyframe: REST),
/// VILLAGER_BABY, SIMPLE, EMPTY; Brain.updateActivityFromSchedule switches at most every 21 game ticks, keeps the core activities, falls back
/// to the default activity when the requirements are not met and erases the memories of the activity it leaves.
#[test]
fn brain_activity_from_schedule() {
    let v = Schedule::villager_default();
    let at: Vec<Act> = [10, 2000, 9000, 11000, 12000, 5, 1999, 8999, 23999].iter().map(|&t| v.activity_at(t)).collect();
    assert_eq!(at, vec![Act::Idle, Act::Work, Act::Meet, Act::Idle, Act::Rest, Act::Rest, Act::Idle, Act::Work, Act::Rest]);
    let b = Schedule::villager_baby();
    assert_eq!([0, 10, 3000, 6000, 10000, 12000].map(|t| b.activity_at(t)), [Act::Rest, Act::Idle, Act::Play, Act::Idle, Act::Play, Act::Rest]);
    assert_eq!([0, 4999, 5000, 11000].map(|t| Schedule::simple().activity_at(t)), [Act::Rest, Act::Rest, Act::Work, Act::Rest]);
    assert_eq!(Schedule::empty().activity_at(12345), Act::Idle);
    let mut s = flat(1);
    let mut br = Brain::new(&mut s, &[Mem::MeetingPoint, Mem::HeardBellTime], vec![]);
    br.set_schedule(Schedule::villager_default());
    br.set_core_activities(&[Act::Core]);
    br.set_default_activity(Act::Idle);
    br.add_activity(Act::Core, 0, vec![]);
    br.add_activity(Act::Idle, 10, vec![]);
    br.add_activity(Act::Work, 10, vec![]);
    br.add_activity_full(Act::Meet, vec![], vec![(Mem::MeetingPoint, MemSt::Present)], vec![Mem::HeardBellTime]);
    br.add_activity(Act::Rest, 10, vec![]);
    br.use_default_activity();
    let set = |br: &mut Brain, day: i64, game: i64| { br.update_activity_from_schedule(day, game); let mut a = br.active.clone(); a.sort(); a };
    assert_eq!(set(&mut br, 10, 100), vec![Act::Core, Act::Idle]);
    assert_eq!(set(&mut br, 2000, 120), vec![Act::Core, Act::Idle], "20 ticks later: no update");
    assert_eq!(set(&mut br, 2000, 121), vec![Act::Core, Act::Work]);
    // MEET needs MEETING_POINT: without it the default activity
    assert_eq!(set(&mut br, 9000, 142), vec![Act::Core, Act::Idle]);
    br.put(Mem::MeetingPoint, MemVal::Global(GPos { dim: 0, pos: [0, 64, 0] }));
    assert_eq!(set(&mut br, 9000, 163), vec![Act::Core, Act::Meet]);
    br.put(Mem::HeardBellTime, MemVal::Long(5));
    assert_eq!(set(&mut br, 11000, 184), vec![Act::Core, Act::Idle]);
    assert!(!br.has(Mem::HeardBellTime), "MEET's memory erased when it stops");
    assert_eq!(set(&mut br, 12000, 205), vec![Act::Core, Act::Rest]);
    assert_eq!(br.active_non_core(), Some(Act::Rest));
    // Activity.hashCode = String.hashCode; HashMap order by bucket
    assert_eq!(java_string_hash("core"), 3059615);
    assert_eq!(java_string_hash("idle"), 3227604);
    let h: Vec<i32> = [Act::Core, Act::Idle, Act::Work, Act::Rest, Act::Meet].iter().map(|a| a.hash()).collect();
    let mut by: Vec<(usize, usize)> = h.iter().enumerate().map(|(i, &x)| { let x = x as u32; (((x ^ (x >> 16)) & 15) as usize, i) }).collect();
    by.sort();
    assert_eq!(java_hash_order(&h), by.iter().map(|b| b.1).collect::<Vec<_>>());
}

/// Sensor: timeToTick starts at RANDOM.nextInt(scanRate) from the sensors' shared random, in the order the brain makes them; tick runs
/// doTick when --timeToTick <= 0 and restarts the countdown at the scan rate.
#[test]
fn brain_sensor_scan_rate_and_initial_offset() {
    let mut s = flat(1);
    let mut m = s.new_mob(Kind::Pig, [0.5, 64.0, 0.5], 0.0);
    s.ents.sensor_rng = JRandom::new(99);
    let mut br = Brain::new(&mut s, &[], vec![Box::new(Count(20)), Box::new(Count(5))]);
    let mut r = JRandom::new(99);
    let (a, b) = (r.next_int_b(20) as i64, r.next_int_b(5) as i64);
    assert_eq!((br.sensors[0].time_to_tick, br.sensors[1].time_to_tick), (a, b));
    assert!(br.check(Mem::PlayDeadTicks, MemSt::Registered), "the sensors' required memories are registered");
    let mut fired20 = vec![]; let mut fired5 = vec![];
    for t in 1..=60i64 {
        let n20 = if let Some(MemVal::Int(n)) = br.get(Mem::PlayDeadTicks) { *n } else { 0 };
        let n5 = if let Some(MemVal::Int(n)) = br.get(Mem::RamCooldownTicks) { *n } else { 0 };
        tick(&mut s, &mut m, &mut br);
        if br.get(Mem::PlayDeadTicks).map_or(false, |v| matches!(v, MemVal::Int(n) if *n != n20)) { fired20.push(t); }
        if br.get(Mem::RamCooldownTicks).map_or(false, |v| matches!(v, MemVal::Int(n) if *n != n5)) { fired5.push(t); }
    }
    let first = |o: i64| o.max(1);
    let exp20: Vec<i64> = (0..).map(|k| first(a) + 20 * k).take_while(|&t| t <= 60).collect();
    let exp5: Vec<i64> = (0..).map(|k| first(b) + 5 * k).take_while(|&t| t <= 60).collect();
    assert_eq!((fired20, fired5), (exp20, exp5));
}

/// NearestLivingEntitySensor: the living entities whose box meets the mob's box inflated by 16, itself left out, nearest first;
/// NEAREST_VISIBLE_LIVING_ENTITIES answers by Sensor.isEntityTargetable (line of sight, range 16, non-combat); PlayerSensor: the players
/// closer than 16, the nearest visible one and the nearest attackable one.
#[test]
fn brain_nearest_living_entity_sensor_sorting_and_range() {
    let mut s = flat(3);
    let far = spawn::summon(&mut s, Kind::Cow, [8.5, 64.0, -8.0]);
    let near = spawn::summon(&mut s, Kind::Cow, [8.5, 64.0, 11.5]);
    let out = spawn::summon(&mut s, Kind::Cow, [8.5, 64.0, -9.0]);
    let mid = spawn::summon(&mut s, Kind::Sheep, [18.5, 64.0, 8.5]);
    let mut m = s.new_mob(Kind::Pig, [8.5, 64.0, 8.5], 0.0);
    let mut br = Brain::new(&mut s, &[], vec![Box::new(sensor::NearestLiving::default()), Box::new(sensor::Players)]);
    for x in &mut br.sensors { x.time_to_tick = 1; }
    tick(&mut s, &mut m, &mut br);
    let me = s.players[0].eid;
    let ids = log(&br);
    assert_eq!(ids, vec![near, mid, me, far], "nearest first, the cow at z -9 outside the box: {:?} (out {})", ids, out);
    assert!(sensor::visible_contains(&s, &mut m, &mut br, mid));
    // a wall between the pig and the near cow: not visible (the line-of-sight cache is per AI step)
    for x in 6..=11 { for y in 64..=66 { crate::serve::tests::cmd(&mut s, &format!("setblock {} {} 10 minecraft:stone", x, y)); } }
    m.seen.clear();
    for x in &mut br.sensors { x.time_to_tick = 1; }
    tick(&mut s, &mut m, &mut br);
    assert!(!sensor::visible_contains(&s, &mut m, &mut br, near));
    assert_eq!(br.get_entity(Mem::NearestVisiblePlayer), Some(me));
    assert_eq!(br.get_entity(Mem::NearestVisibleAttackablePlayer), Some(me));
    assert!(matches!(br.get(Mem::NearestPlayers), Some(MemVal::Entities(v)) if *v == vec![me]));
}

/// A made-up brain mob (a pig without goals, a brain with the core activity LookAtTargetSink + MoveToTargetSink): it walks to its
/// WALK_TARGET through the navigation on a flat world; once there MoveToTargetSink stops and erases WALK_TARGET and PATH.
#[test]
fn brain_mob_walks_to_walk_target_through_move_to_target_sink() {
    let mut s = flat(3);
    let mut m = s.new_mob(Kind::Pig, [0.5, 64.0, 8.5], 0.0);
    m.goals = Default::default(); m.targets = Default::default(); m.ground = true;
    let mut br = Brain::new(&mut s, &[Mem::WalkTarget, Mem::LookTarget, Mem::Path, Mem::CantReachWalkTargetSince], vec![]);
    br.set_core_activities(&[Act::Core]);
    br.set_default_activity(Act::Idle);
    br.add_activity(Act::Core, 0, vec![LookAtTargetSink::new(45, 90), MoveToTargetSink::new(150, 250)]);
    br.use_default_activity();
    br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::pos([12, 64, 8], 1.0, 0)));
    m.brain = Some(Box::new(br));
    let id = s.add_mob(m);
    let mut had_path = false;
    for _ in 0..200 {
        q(&mut s, r#"{"op":"tick"}"#);
        let mm = s.ents.get(id).unwrap();
        if mm.brain.as_ref().unwrap().has(Mem::Path) { had_path = true; }
        if !mm.brain.as_ref().unwrap().has(Mem::WalkTarget) { break; }
    }
    let mm = s.ents.get(id).unwrap();
    let c = mm.cell();
    assert!(had_path, "PATH was set while walking");
    assert_eq!(c, [12, 64, 8], "at the target cell: {:?}", mm.pos);
    let b = mm.brain.as_ref().unwrap();
    assert!(!b.has(Mem::WalkTarget) && !b.has(Mem::Path) && !b.has(Mem::CantReachWalkTargetSince));
    assert!(b.running().is_empty(), "{:?}", b.running());
}

/// Brain.tick's order: startEachNonRunningBehavior walks the priorities ascending, inside a priority the activities in HashMap order
/// (String.hashCode buckets) and only the active ones, each activity's behaviours in insertion order; tickEachRunningBehavior then stops the
/// OneShots started in the same tick; a behaviour of an inactive activity never starts; stopAll stops what runs.
#[test]
fn brain_tick_order_by_priority_and_activity() {
    let mut s = flat(1);
    let mut m = s.new_mob(Kind::Pig, [0.5, 64.0, 0.5], 0.0);
    let mut br = Brain::new(&mut s, &[Mem::NearestLivingEntities], vec![]);
    br.set_core_activities(&[Act::Core]);
    br.add_activity_pairs(Act::Idle, vec![(3, Ctl::shot(Log(30, true))), (1, Ctl::shot(Log(10, true))), (3, Ctl::shot(Log(31, true)))]);
    br.add_activity_pairs(Act::Core, vec![(3, Ctl::shot(Log(32, true))), (2, Ctl::shot(Log(20, true)))]);
    br.add_activity_pairs(Act::Work, vec![(0, Ctl::shot(Log(99, true)))]);
    br.add_activity_pairs(Act::Rest, vec![(3, Ctl::beh(vec![], 5, 5, Hold))]);
    br.set_active_activity_if_possible(Act::Idle);
    tick(&mut s, &mut m, &mut br);
    // priority 3: Idle and Core in their HashMap order
    let h = [Act::Idle.hash(), Act::Core.hash(), Act::Rest.hash()];
    let order = java_hash_order(&h);
    let mut p3 = vec![];
    for i in order { match i { 0 => p3.extend([30, 31]), 1 => p3.push(32), _ => {} } }
    let mut exp = vec![10, 20]; exp.extend(p3);
    assert_eq!(log(&br), exp);
    assert!(br.running().is_empty(), "OneShots stop in the tick they start");
    br.set_active_activity_if_possible(Act::Rest);
    assert_eq!(br.active_non_core(), Some(Act::Rest));
    tick(&mut s, &mut m, &mut br);
    assert_eq!(br.running(), vec!["Hold".to_string()]);
    stop_all(&mut s, &mut m, &mut br);
    assert!(br.running().is_empty());
    // an activity that was never added has no requirements entry: never met, the default (IDLE) instead
    br.set_active_activity_if_possible(Act::Panic);
    assert!(br.is_active(Act::Idle) && !br.is_active(Act::Panic));
}

/// HurtBySensor: HURT_BY holds the last damage source for 40 ticks of game time (LivingEntity.getLastDamageSource), HURT_BY_ENTITY its
/// living cause until that one is dead.
#[test]
fn brain_hurt_by_sensor() {
    let mut s = flat(1);
    let mut m = s.new_mob(Kind::Pig, [0.5, 64.0, 0.5], 0.0);
    let mut br = Brain::new(&mut s, &[], vec![Box::new(sensor::HurtBy)]);
    let me = s.players[0].eid;
    let t0 = s.game_time();
    m.last_damage = Some("player_attack"); m.last_damage_by = Some(me); m.last_damage_stamp = t0;
    br.sensors[0].time_to_tick = 1;
    tick(&mut s, &mut m, &mut br);
    assert!(matches!(br.get(Mem::HurtBy), Some(MemVal::Damage { ty: "player_attack", by: Some(b) }) if *b == me));
    assert_eq!(br.get_entity(Mem::HurtByEntity), Some(me));
    m.last_damage_stamp = t0 - 41;
    br.sensors[0].time_to_tick = 1;
    tick(&mut s, &mut m, &mut br);
    assert!(!br.has(Mem::HurtBy) && m.last_damage.is_none());
    assert_eq!(br.get_entity(Mem::HurtByEntity), Some(me), "the entity stays while it lives");
}

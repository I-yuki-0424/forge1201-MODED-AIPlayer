//! VillagerGoalPackages (world/entity/ai/behavior) and the behaviours its packages use, each a `Task` (a Behavior subclass) or a `Trigger`
//! (a BehaviorBuilder OneShot, memory conditions in the group's order). Raids are not modelled: the pre-raid, raid and hide packages are
//! registered in their places, SetRaidStatus / ResetRaidStatus / RingBell make their draws, and the behaviours that need a raid
//! (MoveToSkySeeingSpot and LocateHidingPlace behind triggerIf, CelebrateVillagersSurvivedRaid) never start (`Inert`). HIDE needs
//! HEARD_BELL_TIME, which nothing sets (bells are not modelled). GiveGiftToHero never starts (no hero effect); ShowTradesToPlayer runs its
//! 40-tick look (no offers to show).
use super::{can_breed, closer_to_center, gpos, gval, plantable, request_refresh, Prof, Vil, FOODS};
use crate::poi::{Occupancy, PoiType};
use crate::serve::items::Item;
use crate::serve::mob::brain::behavior::{Ctl, Order, Running, Shuffling, Task, Trigger};
use crate::serve::mob::brain::behaviors::{close_doors, default_pos_towards, InteractWithDoor, LookAtTargetSink, MoveToTargetSink, SetEntityLookTarget, SetWalkTargetAwayFrom, Swim, UpdateActivityFromSchedule, WalkFromLook};
use crate::serve::mob::brain::sensor::{visible_contains, visible_find_closest};
use crate::serve::mob::brain::{containing, Act, Brain, Mem, MemSt, MemVal, Schedule, Tracker, WalkTarget};
use crate::serve::mob::goals::{self, land_random_pos};
use crate::serve::mob::track::Ev;
use crate::serve::mob::{Cat, Kind, Liv, Mob, Server};
use MemSt::{Absent, Present, Registered};

type P = [i32; 3];
fn dist2(a: [f64; 3], b: [f64; 3]) -> f64 { (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2) }
fn vil(m: &Mob) -> Option<&Vil> { m.vil.as_deref() }
fn prof(m: &Mob) -> Prof { vil(m).map_or(Prof::None, |v| v.prof) }
fn sleeping(m: &Mob) -> bool { vil(m).map_or(false, |v| v.sleeping.is_some()) }
fn distm(a: P, b: P) -> i32 { (a[0] - b[0]).abs() + (a[1] - b[1]).abs() + (a[2] - b[2]).abs() }
fn bottom_center(p: P) -> [f64; 3] { [p[0] as f64 + 0.5, p[1] as f64, p[2] as f64 + 0.5] }
fn is_bed(srv: &Server, p: P) -> bool { srv.s.name(p[0], p[1], p[2]).ends_with("_bed") }
fn bed_occupied(srv: &Server, p: P) -> bool { is_bed(srv, p) && srv.s.blk(p[0], p[1], p[2]).and_then(|b| srv.d.prop_any(b, "occupied")).as_deref() == Some("true") }
/// Level.canSeeSky: full sky light.
fn can_see_sky(srv: &mut Server, p: P) -> bool { crate::ticking::sky_light(&mut srv.s, p) >= 15 }
/// BehaviorUtils.setWalkAndLookTargetMemories.
fn walk_look(br: &mut Brain, t: Tracker, f: f32, i: i32) { br.put(Mem::LookTarget, MemVal::Look(t)); br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget { target: t, speed: f, close: i })); }
/// BehaviorUtils.lockGazeAndWalkToEachOther: both look at and walk to the other's eyes.
fn lock_gaze(srv: &mut Server, m: &Mob, br: &mut Brain, other: i32, f: f32, i: i32) {
    walk_look(br, Tracker::Entity { id: other, eye: true }, f, i);
    if let Some(ob) = srv.ents.get_mut(other).and_then(|o| o.brain.as_mut()) { walk_look(ob, Tracker::Entity { id: m.id, eye: true }, f, i); }
}
/// BehaviorUtils.targetIsValid(brain, memory, VILLAGER): a villager, alive, in NEAREST_VISIBLE_LIVING_ENTITIES.
fn target_valid(srv: &Server, m: &mut Mob, br: &mut Brain, mm: Mem) -> bool {
    let Some(id) = br.get_entity(mm) else { return false };
    let Some(l) = srv.liv(id) else { return false };
    l.kind == Some(Kind::Villager) && l.alive && visible_contains(srv, m, br, id)
}
/// Runs `f` on another mob taken out of the entity list (its navigation and brain).
fn with_other<R>(srv: &mut Server, id: i32, f: impl FnOnce(&mut Server, &mut Mob) -> R) -> Option<R> {
    let i = *srv.ents.ix.get(&id)?;
    let mut o = srv.ents.mobs.get_mut(i)?.take()?;
    let r = f(srv, &mut o);
    srv.ents.mobs[i] = Some(o);
    Some(r)
}

/// The POI predicates of the packages (taken from the profession when the brain is built, as the Java's).
#[derive(Clone, Copy, Debug)]
pub enum PoiPred { Held(Prof), Acquirable(Prof), Home, Meeting }
impl PoiPred {
    pub fn test(self, t: PoiType) -> bool { match self { PoiPred::Held(p) => p.held(t), PoiPred::Acquirable(p) => p.acquirable(t), PoiPred::Home => t == PoiType::Home, PoiPred::Meeting => t == PoiType::Meeting } }
}

// ---- the packages ----
fn is_villager(l: &Liv) -> bool { l.kind == Some(Kind::Villager) }
fn is_player(l: &Liv) -> bool { l.player.is_some() }
fn is_cat(_: &Liv) -> bool { false }
fn cat_creature(l: &Liv) -> bool { l.kind.map_or(false, |k| k.cat() == Cat::Creature) }
fn cat_water_creature(l: &Liv) -> bool { l.kind.map_or(false, |k| k.cat() == Cat::WaterCreature) }
fn cat_axolotls(l: &Liv) -> bool { l.kind.map_or(false, |k| k.cat() == Cat::Axolotls) }
fn cat_underground(l: &Liv) -> bool { l.kind.map_or(false, |k| k.cat() == Cat::UndergroundWater) }
fn cat_water_ambient(l: &Liv) -> bool { l.kind.map_or(false, |k| k.cat() == Cat::WaterAmbient) }
fn cat_monster(l: &Liv) -> bool { l.kind.map_or(false, |k| k.cat() == Cat::Monster) }
/// VillagerGoalPackages.getFullLookBehavior.
fn full_look(srv: &mut Server) -> (i32, Ctl) {
    let l = |p: fn(&Liv) -> bool, w: i32| (SetEntityLookTarget::new(p, 8.0), w);
    (5, Ctl::run_one(srv, vec![], vec![l(is_cat, 8), l(is_villager, 2), l(is_player, 2), l(cat_creature, 1), l(cat_water_creature, 1), l(cat_axolotls, 1), l(cat_underground, 1),
        l(cat_water_ambient, 1), l(cat_monster, 1), (Ctl::nothing(30, 60), 2)]))
}
/// VillagerGoalPackages.getMinimalLookBehavior.
fn minimal_look(srv: &mut Server) -> (i32, Ctl) {
    (5, Ctl::run_one(srv, vec![], vec![(SetEntityLookTarget::new(is_villager, 8.0), 2), (SetEntityLookTarget::new(is_player, 8.0), 2), (Ctl::nothing(30, 60), 8)]))
}
fn shot(t: impl Trigger + 'static) -> Ctl { Ctl::shot(t) }
/// TriggerGate.triggerOneShuffled.
fn trigger_one_shuffled(srv: &mut Server, list: Vec<(Box<dyn Trigger>, i32)>) -> Ctl {
    let mut l = Shuffling::new(srv.ents.shuffle_rng());
    for (t, w) in list { l.add(t, w); }
    Ctl::shot(TriggerGate { list: l })
}
fn interact_with(want: Option<Kind>, breed: bool, mem: Mem, f: f32) -> Ctl { shot(InteractWith { want, max: 8, breed, mem, speed: f, close: 2 }) }

/// VillagerGoalPackages.getCorePackage.
fn core_package(_srv: &mut Server, p: Prof, f: f32) -> Vec<(i32, Ctl)> {
    vec![(0, Swim::new(0.8)), (0, InteractWithDoor::new()), (0, LookAtTargetSink::new(45, 90)), (0, Ctl::beh(vec![], 60, 60, VillagerPanicTrigger)), (0, shot(WakeUp)),
        (0, shot(ReactToBell)), (0, shot(SetRaidStatus)), (0, shot(ValidateNearbyPoi { pred: PoiPred::Held(p), mem: Mem::JobSite })),
        (0, shot(ValidateNearbyPoi { pred: PoiPred::Acquirable(p), mem: Mem::PotentialJobSite })), (1, MoveToTargetSink::new(150, 250)), (2, shot(PoiCompetitorScan)),
        (3, Ctl::beh(vec![(Mem::WalkTarget, Registered), (Mem::LookTarget, Registered)], i32::MAX, i32::MAX, LookAndFollowTradingPlayerSink { speed: f })),
        (5, shot(GoToWantedItem { speed: f, i: 4 })),
        (6, shot(AcquirePoi::new(PoiPred::Acquirable(p), Mem::JobSite, Mem::PotentialJobSite, true, None))),
        (7, Ctl::beh(vec![(Mem::PotentialJobSite, Present)], 1200, 1200, GoToPotentialJobSite { speed: f })), (8, shot(YieldJobSite { speed: f })),
        (10, shot(AcquirePoi::new(PoiPred::Home, Mem::Home, Mem::Home, false, Some(14)))), (10, shot(AcquirePoi::new(PoiPred::Meeting, Mem::MeetingPoint, Mem::MeetingPoint, true, Some(14)))),
        (10, shot(AssignProfessionFromJobSite)), (10, shot(ResetProfession))]
}
/// VillagerGoalPackages.getWorkPackage (the farmer's WorkAtComposter, everyone else's WorkAtPoi).
fn work_package(srv: &mut Server, p: Prof, f: f32) -> Vec<(i32, Ctl)> {
    let farmer = p == Prof::Farmer;
    let work = Ctl::beh(vec![(Mem::JobSite, Present), (Mem::LookTarget, Registered)], 60, 60, WorkAtPoi { composter: farmer, last_check: 0 });
    let ml = minimal_look(srv);
    let ro = Ctl::run_one(srv, vec![], vec![(work, 7), (shot(StrollAroundPoi { mem: Mem::JobSite, speed: 0.4, i: 4, next: 0 }), 2),
        (shot(StrollToPoi { mem: Mem::JobSite, speed: 0.4, i: 1, j: 10, next: 0 }), 5), (shot(StrollToPoiList { speed: f, i: 1, j: 6, next: 0 }), 5),
        (Ctl::beh(vec![(Mem::LookTarget, Absent), (Mem::WalkTarget, Absent), (Mem::SecondaryJobSite, Present)], 60, 60, HarvestFarmland::default()), if farmer { 2 } else { 5 }),
        (Ctl::beh(vec![(Mem::LookTarget, Absent), (Mem::WalkTarget, Absent)], 60, 60, UseBonemeal::default()), if farmer { 4 } else { 7 })]);
    vec![ml, (5, ro), (10, show_trades()), (10, shot(SetLookAndInteract { max: 4 })), (2, shot(SetWalkTargetFromBlockMemory { mem: Mem::JobSite, speed: f, i: 9, j: 100, k: 1200 })),
        (3, give_gift()), (99, UpdateActivityFromSchedule::new())]
}
fn show_trades() -> Ctl { Ctl::beh(vec![(Mem::InteractionTarget, Present)], 400, 1600, ShowTradesToPlayer::default()) }
fn give_gift() -> Ctl { Ctl::beh(vec![(Mem::WalkTarget, Registered), (Mem::LookTarget, Registered), (Mem::InteractionTarget, Registered), (Mem::NearestVisiblePlayer, Present)], 100, 100, Inert("GiveGiftToHero")) }
/// VillagerGoalPackages.getPlayPackage.
fn play_package(srv: &mut Server, f: f32) -> Vec<(i32, Ctl)> {
    let fl = full_look(srv);
    let ro = Ctl::run_one(srv, vec![(Mem::VisibleVillagerBabies, Absent)], vec![(interact_with(Some(Kind::Villager), false, Mem::InteractionTarget, f), 2), (interact_with(None, false, Mem::InteractionTarget, f), 1),
        (shot(VillageBoundRandomStroll { speed: f, i: 10, j: 7 }), 1), (WalkFromLook::new(f, 2), 1), (jump_on_bed(f), 2), (Ctl::nothing(20, 40), 2)]);
    vec![(0, MoveToTargetSink::new(80, 120)), fl, (5, shot(PlayTagWithOtherKids)), (5, ro), (99, UpdateActivityFromSchedule::new())]
}
fn jump_on_bed(f: f32) -> Ctl { Ctl::beh(vec![(Mem::NearestBed, Present), (Mem::WalkTarget, Absent)], 60, 60, JumpOnBed { speed: f, bed: None, time: 0, jumps: 0, cooldown: 0 }) }
/// VillagerGoalPackages.getRestPackage.
fn rest_package(srv: &mut Server, f: f32) -> Vec<(i32, Ctl)> {
    // InsideBrownianWalk's Collections.shuffle(list) draws from java.util.Collections' own static Random (clock-seeded, reached by no seed):
    // a fixed stand-in that takes nothing from the mob counter (which vanilla's villager does not advance here)
    let rng = crate::jrand::JRandom::new(0x0C01_1EC7);
    let ro = Ctl::run_one(srv, vec![(Mem::Home, Absent)], vec![(shot(SetClosestHomeAsWalkTarget { speed: f, cache: vec![], next: 0 }), 1),
        (shot(InsideBrownianWalk { speed: f, rng }), 4), (shot(GoToClosestVillage { speed: f, close: 4 }), 2), (Ctl::nothing(20, 40), 2)]);
    let ml = minimal_look(srv);
    vec![(2, shot(SetWalkTargetFromBlockMemory { mem: Mem::Home, speed: f, i: 1, j: 150, k: 1200 })), (3, shot(ValidateNearbyPoi { pred: PoiPred::Home, mem: Mem::Home })),
        (3, Ctl::beh(vec![(Mem::Home, Present), (Mem::LastWoken, Registered)], 60, 60, SleepInBed { next_ok: 0 })), (5, ro), ml, (99, UpdateActivityFromSchedule::new())]
}
/// VillagerGoalPackages.getMeetPackage.
fn meet_package(srv: &mut Server, f: f32) -> Vec<(i32, Ctl)> {
    let tg = trigger_one_shuffled(srv, vec![(Box::new(StrollAroundPoi { mem: Mem::MeetingPoint, speed: 0.4, i: 40, next: 0 }), 2), (Box::new(SocializeAtBell), 2)]);
    let gate = Ctl::gate(srv, vec![], vec![Mem::InteractionTarget], Order::Ordered, Running::RunOne, vec![(trade_with_villager(), 1)]);
    let fl = full_look(srv);
    vec![(2, tg), (10, show_trades()), (10, shot(SetLookAndInteract { max: 4 })), (2, shot(SetWalkTargetFromBlockMemory { mem: Mem::MeetingPoint, speed: f, i: 6, j: 100, k: 200 })),
        (3, give_gift()), (3, shot(ValidateNearbyPoi { pred: PoiPred::Meeting, mem: Mem::MeetingPoint })), (3, gate), fl, (99, UpdateActivityFromSchedule::new())]
}
fn trade_with_villager() -> Ctl { Ctl::beh(vec![(Mem::InteractionTarget, Present), (Mem::NearestVisibleLivingEntities, Present)], 60, 60, TradeWithVillager { trades: vec![] }) }
/// VillagerGoalPackages.getIdlePackage.
fn idle_package(srv: &mut Server, f: f32) -> Vec<(i32, Ctl)> {
    let ro = Ctl::run_one(srv, vec![], vec![(interact_with(Some(Kind::Villager), false, Mem::InteractionTarget, f), 2), (interact_with(Some(Kind::Villager), true, Mem::BreedTarget, f), 1),
        (interact_with(None, false, Mem::InteractionTarget, f), 1), (shot(VillageBoundRandomStroll { speed: f, i: 10, j: 7 }), 1), (WalkFromLook::new(f, 2), 1), (jump_on_bed(f), 1), (Ctl::nothing(30, 60), 1)]);
    let g1 = Ctl::gate(srv, vec![], vec![Mem::InteractionTarget], Order::Ordered, Running::RunOne, vec![(trade_with_villager(), 1)]);
    let g2 = Ctl::gate(srv, vec![], vec![Mem::BreedTarget], Order::Ordered, Running::RunOne,
        vec![(Ctl::beh(vec![(Mem::BreedTarget, Present), (Mem::NearestVisibleLivingEntities, Present)], 350, 350, VillagerMakeLove { birth: 0 }), 1)]);
    let fl = full_look(srv);
    vec![(2, ro), (3, give_gift()), (3, shot(SetLookAndInteract { max: 4 })), (3, show_trades()), (3, g1), (3, g2), fl, (99, UpdateActivityFromSchedule::new())]
}
/// VillagerGoalPackages.getPanicPackage.
fn panic_package(srv: &mut Server, f: f32) -> Vec<(i32, Ctl)> {
    let g = f * 1.5;
    let ml = minimal_look(srv);
    vec![(0, shot(VillagerCalmDown)), (1, shot(SetWalkTargetAwayFrom { mem: Mem::NearestHostile, speed: g, dist: 6, rewrite: false })),
        (1, shot(SetWalkTargetAwayFrom { mem: Mem::HurtByEntity, speed: g, dist: 6, rewrite: false })), (3, shot(VillageBoundRandomStroll { speed: g, i: 2, j: 2 })), ml]
}
/// VillagerGoalPackages.getPreRaidPackage.
fn pre_raid_package(srv: &mut Server, f: f32) -> Vec<(i32, Ctl)> {
    let tg = trigger_one_shuffled(srv, vec![(Box::new(SetWalkTargetFromBlockMemory { mem: Mem::MeetingPoint, speed: f * 1.5, i: 2, j: 150, k: 200 }), 6),
        (Box::new(VillageBoundRandomStroll { speed: f * 1.5, i: 10, j: 7 }), 2)]);
    let ml = minimal_look(srv);
    vec![(0, shot(RingBell)), (0, tg), ml, (99, shot(ResetRaidStatus))]
}
/// VillagerGoalPackages.getRaidPackage (both sequences start with a raid check that fails without raids).
fn raid_package(srv: &mut Server) -> Vec<(i32, Ctl)> {
    // the first sequence's TriggerGate.triggerOneShuffled(MoveToSkySeeingSpot 5, VillageBoundRandomStroll 2) makes its ShufflingList now
    // (its random takes a value of the shuffle counter, so the later lists get vanilla's)
    let _sky = srv.ents.shuffle_rng();
    let ml = minimal_look(srv);
    vec![(0, shot(Inert("sequence(raidExistsAndNotVictory, MoveToSkySeeingSpot | VillageBoundRandomStroll)"))), (0, Ctl::beh(vec![], 600, 600, Inert("CelebrateVillagersSurvivedRaid"))),
        (2, shot(Inert("sequence(raidExistsAndActive, LocateHidingPlace)"))), ml, (99, shot(ResetRaidStatus))]
}
/// VillagerGoalPackages.getHidePackage.
fn hide_package(srv: &mut Server) -> Vec<(i32, Ctl)> {
    let ml = minimal_look(srv);
    vec![(0, shot(SetHiddenState { i: 15 * 20, j: 3, count: 0 })), (1, shot(Inert("LocateHidingPlace"))), ml]
}
/// Villager.registerBrainGoals.
pub fn register_brain_goals(srv: &mut Server, m: &mut Mob, br: &mut Brain) {
    let p = prof(m);
    if m.baby {
        br.set_schedule(Schedule::villager_baby());
        let l = play_package(srv, 0.5); br.add_activity_pairs(Act::Play, l);
    } else {
        br.set_schedule(Schedule::villager_default());
        let l = work_package(srv, p, 0.5); br.add_activity_with_conditions(Act::Work, l, vec![(Mem::JobSite, Present)]);
    }
    let l = core_package(srv, p, 0.5); br.add_activity_pairs(Act::Core, l);
    let l = meet_package(srv, 0.5); br.add_activity_with_conditions(Act::Meet, l, vec![(Mem::MeetingPoint, Present)]);
    let l = rest_package(srv, 0.5); br.add_activity_pairs(Act::Rest, l);
    let l = idle_package(srv, 0.5); br.add_activity_pairs(Act::Idle, l);
    let l = panic_package(srv, 0.5); br.add_activity_pairs(Act::Panic, l);
    let l = pre_raid_package(srv, 0.5); br.add_activity_pairs(Act::PreRaid, l);
    let l = raid_package(srv); br.add_activity_pairs(Act::Raid, l);
    let l = hide_package(srv); br.add_activity_pairs(Act::Hide, l);
    br.set_core_activities(&[Act::Core]);
    br.set_default_activity(Act::Idle);
    br.set_active_activity_if_possible(Act::Idle);
    br.update_activity_from_schedule(srv.day, srv.game_time());
}

// ---- generic pieces ----
/// A behaviour that needs what the server does not model (raids, the hero effect): it never starts.
#[derive(Clone, Debug)]
pub struct Inert(pub &'static str);
impl Task for Inert { fn name(&self) -> &'static str { self.0 } fn extra(&mut self, _: &mut Server, _: &mut Mob, _: &mut Brain) -> bool { false } }
impl Trigger for Inert { fn name(&self) -> &'static str { self.0 } fn trigger(&mut self, _: &mut Server, _: &mut Mob, _: &mut Brain, _: i64) -> bool { false } }

/// TriggerGate.triggerGate(list, SHUFFLED, RUN_ONE): shuffled each time, the first trigger that fires ends it; always true.
#[derive(Clone, Debug)]
pub struct TriggerGate { pub list: Shuffling<Box<dyn Trigger>> }
impl Trigger for TriggerGate {
    fn name(&self) -> &'static str { "TriggerGate" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) -> bool {
        self.list.shuffle();
        for e in self.list.entries.iter_mut() { if e.0.trigger(srv, m, br, t) { break; } }
        true
    }
}

// ---- core ----
/// VillagerPanicTrigger: hurt (HURT_BY) or a hostile near (NEAREST_HOSTILE) switches to PANIC (clearing the targets when it was not
/// active); while it lasts, every 100 ticks of game time spawnGolemIfNeeded(.., 3).
#[derive(Clone, Debug)]
pub struct VillagerPanicTrigger;
fn panicking(br: &Brain) -> bool { br.has(Mem::HurtBy) || br.has(Mem::NearestHostile) }
impl Task for VillagerPanicTrigger {
    fn name(&self) -> &'static str { "VillagerPanicTrigger" }
    fn still(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) -> bool { panicking(br) }
    fn start(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) {
        if !panicking(br) { return; }
        if !br.is_active(Act::Panic) { for mm in [Mem::Path, Mem::WalkTarget, Mem::LookTarget, Mem::BreedTarget, Mem::InteractionTarget] { br.erase(mm); } }
        br.set_active_activity_if_possible(Act::Panic);
    }
    fn tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) { if t % 100 == 0 { srv.spawn_golem_if_needed(m, br, 3); } }
}
/// WakeUp: a sleeper outside REST stands up.
#[derive(Clone, Debug)]
pub struct WakeUp;
impl Trigger for WakeUp {
    fn name(&self) -> &'static str { "WakeUp" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool { if !br.is_active(Act::Rest) && sleeping(m) { srv.stop_sleeping(m, br); true } else { false } }
}
/// ReactToBell: HEARD_BELL_TIME and no raid -> HIDE.
#[derive(Clone, Debug)]
pub struct ReactToBell;
impl Trigger for ReactToBell {
    fn name(&self) -> &'static str { "ReactToBell" }
    fn trigger(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) -> bool { if !br.cond(&[(Mem::HeardBellTime, Present)]) { return false; } br.set_active_activity_if_possible(Act::Hide); true }
}
/// SetRaidStatus: 1 in 20 (Level.random) it looks for a raid (none).
#[derive(Clone, Debug)]
pub struct SetRaidStatus;
impl Trigger for SetRaidStatus {
    fn name(&self) -> &'static str { "SetRaidStatus" }
    fn trigger(&mut self, srv: &mut Server, _: &mut Mob, _: &mut Brain, _: i64) -> bool { srv.s.rt.random.next_int_b(20) == 0 }
}
/// ResetRaidStatus: 1 in 20 (Level.random); no raid: IDLE as the default activity and the schedule's activity.
#[derive(Clone, Debug)]
pub struct ResetRaidStatus;
impl Trigger for ResetRaidStatus {
    fn name(&self) -> &'static str { "ResetRaidStatus" }
    fn trigger(&mut self, srv: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if srv.s.rt.random.next_int_b(20) != 0 { return false; }
        br.set_default_activity(Act::Idle);
        br.update_activity_from_schedule(srv.day, srv.game_time());
        true
    }
}
/// RingBell: 1 in 20 (nextFloat > 0.95) near the meeting point; the bell's ring (BellBlock.attemptToRing) is not modelled.
#[derive(Clone, Debug)]
pub struct RingBell;
impl Trigger for RingBell {
    fn name(&self) -> &'static str { "RingBell" }
    fn trigger(&mut self, srv: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) -> bool { if !br.cond(&[(Mem::MeetingPoint, Present)]) { return false; } !(srv.s.rt.random.next_float() <= 0.95) }
}
/// SetHiddenState(15 s, 3): counts the ticks spent within 3 of the hiding place; after 300 ticks or 15 s of hiding the memories go.
#[derive(Clone, Debug)]
pub struct SetHiddenState { pub i: i32, pub j: i32, pub count: i32 }
impl Trigger for SetHiddenState {
    fn name(&self) -> &'static str { "SetHiddenState" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, l: i64) -> bool {
        if !br.cond(&[(Mem::HidingPlace, Present), (Mem::HeardBellTime, Present)]) { return false; }
        let heard = if let Some(MemVal::Long(h)) = br.get(Mem::HeardBellTime) { *h } else { 0 };
        if self.count <= self.i && heard + 300 > l {
            if let Some(p) = gpos(br, Mem::HidingPlace) { let c = m.cell(); if dist2(bottom_center(p), bottom_center(c)) < (self.j * self.j) as f64 { self.count += 1; } }
        } else {
            br.erase(Mem::HeardBellTime); br.erase(Mem::HidingPlace);
            br.update_activity_from_schedule(srv.day, srv.game_time());
            self.count = 0;
        }
        true
    }
}
/// ValidateNearbyPoi(predicate, memory): within 16 of the remembered POI, it is forgotten when the POI there no longer fits, or when it is
/// a bed someone else sleeps in (then also released).
#[derive(Clone, Debug)]
pub struct ValidateNearbyPoi { pub pred: PoiPred, pub mem: Mem }
impl Trigger for ValidateNearbyPoi {
    fn name(&self) -> &'static str { "ValidateNearbyPoi" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(self.mem, Present)]) { return false; }
        let Some(p) = gpos(br, self.mem) else { return false };
        if !closer_to_center(p, m.pos, 16.0) { return false; }
        let pred = self.pred;
        if !srv.s.rt.poi.exists(p, &|t| pred.test(t)) { br.erase(self.mem); }
        else if bed_occupied(srv, p) && !sleeping(m) { br.erase(self.mem); srv.s.rt.poi.release(p); }
        true
    }
}
/// PoiCompetitorScan: the villagers that hold the same job site with a matching profession; of each pair the one with less xp (ties:
/// the later one wins) loses JOB_SITE.
#[derive(Clone, Debug)]
pub struct PoiCompetitorScan;
impl Trigger for PoiCompetitorScan {
    fn name(&self) -> &'static str { "PoiCompetitorScan" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::JobSite, Present), (Mem::NearestLivingEntities, Present)]) { return false; }
        let Some(p) = gpos(br, Mem::JobSite) else { return false };
        let Some(t) = srv.s.rt.poi.get_type(p) else { return true };
        let list = match br.get(Mem::NearestLivingEntities) { Some(MemVal::Entities(v)) => v.clone(), _ => vec![] };
        let xp = |srv: &Server, id: i32, m: &Mob| if id == m.id { vil(m).map_or(0, |v| v.xp) } else { srv.ents.get(id).and_then(|o| o.vil.as_ref()).map_or(0, |v| v.xp) };
        let mut winner = m.id;
        for id in list {
            if id == m.id { continue; }
            let Some(o) = srv.ents.get(id) else { continue };
            if o.kind != Kind::Villager || !o.alive() { continue; }
            let competes = o.brain.as_ref().map_or(false, |ob| gpos(ob, Mem::JobSite) == Some(p)) && o.vil.as_ref().map_or(false, |v| v.prof.held(t));
            if !competes { continue; }
            let (w, lo) = if xp(srv, winner, m) > xp(srv, id, m) { (winner, id) } else { (id, winner) };
            if lo == m.id { br.erase(Mem::JobSite); } else if let Some(ob) = srv.ents.get_mut(lo).and_then(|o| o.brain.as_mut()) { ob.erase(Mem::JobSite); }
            winner = w;
        }
        true
    }
}
/// LookAndFollowTradingPlayerSink: while a player trades within 4 blocks, the villager follows and looks at them.
#[derive(Clone, Debug)]
pub struct LookAndFollowTradingPlayerSink { pub speed: f32 }
impl LookAndFollowTradingPlayerSink {
    fn player(srv: &Server, m: &Mob) -> Option<i32> {
        let p = vil(m)?.trading?;
        let l = srv.liv(p)?;
        (m.alive() && !m.in_water && !m.hurt_marked && dist2(m.pos, l.pos) <= 16.0).then_some(p)
    }
    fn follow(&self, br: &mut Brain, p: i32) { br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::entity(p, self.speed, 2))); br.put(Mem::LookTarget, MemVal::Look(Tracker::Entity { id: p, eye: true })); }
}
impl Task for LookAndFollowTradingPlayerSink {
    fn name(&self) -> &'static str { "LookAndFollowTradingPlayerSink" }
    fn extra(&mut self, srv: &mut Server, m: &mut Mob, _: &mut Brain) -> bool { Self::player(srv, m).is_some() }
    fn still(&mut self, srv: &mut Server, m: &mut Mob, _: &mut Brain, _: i64) -> bool { Self::player(srv, m).is_some() }
    fn timed_out(&mut self, _: i64, _: i64) -> bool { false }
    fn start(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) { if let Some(p) = Self::player(srv, m) { self.follow(br, p); } }
    fn tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) { if let Some(p) = Self::player(srv, m) { self.follow(br, p); } }
    fn stop(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) { br.erase(Mem::WalkTarget); br.erase(Mem::LookTarget); }
}
/// GoToWantedItem.create(f, false, 4): a wanted item closer than 4, no pickup cooldown: walk to it and look at it.
#[derive(Clone, Debug)]
pub struct GoToWantedItem { pub speed: f32, pub i: i32 }
impl Trigger for GoToWantedItem {
    fn name(&self) -> &'static str { "GoToWantedItem" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::LookTarget, Registered), (Mem::WalkTarget, Absent), (Mem::NearestVisibleWantedItem, Present), (Mem::ItemPickupCooldownTicks, Registered)]) { return false; }
        let Some(MemVal::Item(id)) = br.get(Mem::NearestVisibleWantedItem).cloned() else { return false };
        let Some(e) = srv.s.fl.items.iter().find(|e| e.id == id && e.n > 0) else { return false };
        if br.has(Mem::ItemPickupCooldownTicks) || !(dist2(e.pos, m.pos) < (self.i * self.i) as f64) { return false; }
        br.put(Mem::LookTarget, MemVal::Look(Tracker::Item { id, eye: true }));
        br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget { target: Tracker::Item { id, eye: false }, speed: self.speed, close: 0 }));
        true
    }
}

/// AcquirePoi.JitteredLinearRetry.
#[derive(Clone, Copy, Debug)]
pub struct Retry { prev: i64, next: i64, delay: i32 }
impl Retry {
    fn new(srv: &mut Server, l: i64) -> Retry { let mut r = Retry { prev: 0, next: 0, delay: 0 }; r.mark(srv, l); r }
    fn mark(&mut self, srv: &mut Server, l: i64) { self.prev = l; let i = self.delay + srv.s.rt.random.next_int_b(40) + 40; self.delay = i.min(400); self.next = l + self.delay as i64; }
}
/// AcquirePoi.create(predicate, memory (absent first), memory2, onlyAdults, entity event): every 20..39 ticks the five closest POIs with a
/// free ticket (the ones failed recently skipped by their JitteredLinearRetry), paths to them together; the reached one is taken (a
/// ticket) and remembered, else each gets a retry marker.
#[derive(Clone, Debug)]
pub struct AcquirePoi { pub pred: PoiPred, pub outer: Mem, pub mem: Mem, pub adults: bool, pub event: Option<i8>, pub next: i64, pub retry: Vec<(P, Retry)> }
impl AcquirePoi { pub fn new(pred: PoiPred, outer: Mem, mem: Mem, adults: bool, event: Option<i8>) -> AcquirePoi { AcquirePoi { pred, outer, mem, adults, event, next: 0, retry: vec![] } } }
impl Trigger for AcquirePoi {
    fn name(&self) -> &'static str { "AcquirePoi" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, l: i64) -> bool {
        if self.outer != self.mem && !br.cond(&[(self.outer, Absent)]) { return false; }
        if !br.cond(&[(self.mem, Absent)]) { return false; }
        if self.adults && m.baby { return false; }
        if self.next == 0 { self.next = srv.game_time() + srv.s.rt.random.next_int_b(20) as i64; return false; }
        if srv.game_time() < self.next { return false; }
        self.next = l + 20 + srv.s.rt.random.next_int_b(20) as i64;
        self.retry.retain(|e| l - e.1.prev < 400);
        let pred = self.pred;
        let pf = move |t: PoiType| pred.test(t);
        // the filter's retry markers draw from Level.random while the POI manager is read: collect the candidates, then decide in order
        let cands: Vec<(PoiType, P)> = srv.s.rt.poi.find_all_closest_first_with_type(&pf, |_| true, m.cell(), 48, Occupancy::HasSpace);
        let mut set: Vec<(PoiType, P)> = vec![];
        for c in cands {
            let ok = match self.retry.iter().position(|e| e.0 == c.1) { None => true, Some(i) => { if l >= self.retry[i].1.next { let mut r = self.retry[i].1; r.mark(srv, l); self.retry[i].1 = r; true } else { false } } };
            if ok { set.push(c); }
        }
        set.truncate(5);
        let r = set.iter().map(|e| e.0.valid_range()).fold(1, i32::max);
        let ps: Vec<P> = set.iter().map(|e| e.1).collect();
        match srv.create_path_set(m, &ps, r) {
            Some(path) if path.reached => {
                let p = path.target;
                if srv.s.rt.poi.get_type(p).is_some() {
                    srv.s.rt.poi.take(&pf, |_, q| q == p, p, 1);
                    br.put(self.mem, gval(p));
                    if let Some(e) = self.event { srv.ents.ev.push(Ev::Status(m.id, e)); }
                    self.retry.clear();
                }
            }
            _ => for p in ps { if !self.retry.iter().any(|e| e.0 == p) { let r = Retry::new(srv, l); self.retry.push((p, r)); } },
        }
        true
    }
}
/// GoToPotentialJobSite(f): 1200 ticks of walking to POTENTIAL_JOB_SITE (while IDLE, WORK or PLAY); stopping releases and forgets it.
#[derive(Clone, Debug)]
pub struct GoToPotentialJobSite { pub speed: f32 }
impl Task for GoToPotentialJobSite {
    fn name(&self) -> &'static str { "GoToPotentialJobSite" }
    fn extra(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain) -> bool { br.active_non_core().map_or(true, |a| matches!(a, Act::Idle | Act::Work | Act::Play)) }
    fn still(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) -> bool { br.has(Mem::PotentialJobSite) }
    fn tick(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) { if let Some(p) = gpos(br, Mem::PotentialJobSite) { walk_look(br, Tracker::block(p), self.speed, 1); } }
    fn stop(&mut self, srv: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) {
        if let Some(p) = gpos(br, Mem::PotentialJobSite) { if srv.s.rt.poi.exists(p, &|_| true) { srv.s.rt.poi.release(p); } }
        br.erase(Mem::PotentialJobSite);
    }
}
/// YieldJobSite(f): an unemployed villager with a potential job site gives it to a nearby villager whose profession holds it (and who has
/// no job site and can reach it, or already has it).
#[derive(Clone, Debug)]
pub struct YieldJobSite { pub speed: f32 }
impl Trigger for YieldJobSite {
    fn name(&self) -> &'static str { "YieldJobSite" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::PotentialJobSite, Present), (Mem::JobSite, Absent), (Mem::NearestLivingEntities, Present), (Mem::WalkTarget, Registered), (Mem::LookTarget, Registered)]) { return false; }
        if m.baby || prof(m) != Prof::None { return false; }
        let Some(p) = gpos(br, Mem::PotentialJobSite) else { return false };
        let Some(t) = srv.s.rt.poi.get_type(p) else { return true };
        let list = match br.get(Mem::NearestLivingEntities) { Some(MemVal::Entities(v)) => v.clone(), _ => vec![] };
        for id in list {
            if id == m.id { continue; }
            let Some(o) = srv.ents.get(id) else { continue };
            if o.kind != Kind::Villager || !o.alive() { continue; }
            let Some(ob) = o.brain.as_ref() else { continue };
            if ob.has(Mem::PotentialJobSite) || !o.vil.as_ref().map_or(false, |v| v.prof.held(t)) { continue; }
            let wants = match gpos(ob, Mem::JobSite) {
                Some(j) => j == p,
                None => with_other(srv, id, |srv, o| srv.create_path(o, p, t.valid_range()).map_or(false, |pa| pa.reached)).unwrap_or(false),
            };
            if !wants { continue; }
            br.erase(Mem::WalkTarget); br.erase(Mem::LookTarget); br.erase(Mem::PotentialJobSite);
            if let Some(ob) = srv.ents.get_mut(id).and_then(|o| o.brain.as_mut()) {
                if !ob.has(Mem::JobSite) { walk_look(ob, Tracker::block(p), self.speed, 1); ob.put(Mem::PotentialJobSite, gval(p)); }
            }
            break;
        }
        true
    }
}
/// AssignProfessionFromJobSite: within 2 of the potential job site (or assignProfessionWhenSpawned) it becomes JOB_SITE (entity event 14);
/// an unemployed villager takes the profession of the POI and refreshes its brain.
#[derive(Clone, Debug)]
pub struct AssignProfessionFromJobSite;
impl Trigger for AssignProfessionFromJobSite {
    fn name(&self) -> &'static str { "AssignProfessionFromJobSite" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::PotentialJobSite, Present), (Mem::JobSite, Registered)]) { return false; }
        let Some(p) = gpos(br, Mem::PotentialJobSite) else { return false };
        if !closer_to_center(p, m.pos, 2.0) && !vil(m).map_or(false, |v| v.assign_when_spawned) { return false; }
        br.erase(Mem::PotentialJobSite);
        br.put(Mem::JobSite, gval(p));
        srv.ents.ev.push(Ev::Status(m.id, 14));
        if prof(m) != Prof::None { return true; }
        if let Some(np) = srv.s.rt.poi.get_type(p).and_then(Prof::of_poi) {
            if let Some(v) = m.vil.as_mut() { v.set_prof(np); }
            m.dirty.own = true;
            request_refresh(srv, m, br);
        }
        true
    }
}
/// ResetProfession: without a job site, a level-1 villager with no xp (not a nitwit) loses its profession and refreshes its brain.
#[derive(Clone, Debug)]
pub struct ResetProfession;
impl Trigger for ResetProfession {
    fn name(&self) -> &'static str { "ResetProfession" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::JobSite, Absent)]) { return false; }
        let Some(v) = m.vil.as_mut() else { return false };
        if v.prof == Prof::None || v.prof == Prof::Nitwit || v.xp != 0 || v.level > 1 { return false; }
        v.set_prof(Prof::None);
        m.dirty.own = true;
        request_refresh(srv, m, br);
        true
    }
}

// ---- work ----
/// WorkAtPoi (WorkAtComposter for the farmer): every 300 ticks, 1 in 2 (Level.random), within 1.73 of the job site: LAST_WORKED_AT_POI,
/// look at it, the work sound, useWorkstation (the farmer's bread and composting), then Villager.shouldRestock -> restock (trades.rs).
#[derive(Clone, Debug)]
pub struct WorkAtPoi { pub composter: bool, pub last_check: i64 }
impl Task for WorkAtPoi {
    fn name(&self) -> &'static str { if self.composter { "WorkAtComposter" } else { "WorkAtPoi" } }
    fn extra(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) -> bool {
        if srv.game_time() - self.last_check < 300 { return false; }
        if srv.s.rt.random.next_int_b(2) != 0 { return false; }
        self.last_check = srv.game_time();
        gpos(br, Mem::JobSite).map_or(false, |p| closer_to_center(p, m.pos, 1.73))
    }
    fn start(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, l: i64) {
        br.put(Mem::LastWorkedAtPoi, MemVal::Long(l));
        if let Some(p) = gpos(br, Mem::JobSite) { br.put(Mem::LookTarget, MemVal::Look(Tracker::block(p))); }
        if prof(m).poi().is_some() { m.voice(); }
        if self.composter { if let Some(p) = gpos(br, Mem::JobSite) { if srv.s.name(p[0], p[1], p[2]) == "composter" { make_bread(srv, m); compost_items(srv, m, p); } } }
        if srv.villager_should_restock(m) { srv.villager_restock(m); }
    }
    fn still(&mut self, _: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool { gpos(br, Mem::JobSite).map_or(false, |p| closer_to_center(p, m.pos, 1.73)) }
}
/// WorkAtComposter.makeBread: up to 3 bread from 3 wheat each while it holds at most 36 bread (what does not fit is dropped 0.5 up).
fn make_bread(srv: &mut Server, m: &mut Mob) {
    let Some(v) = m.vil.as_mut() else { return };
    if v.count("bread") > 36 { return; }
    let l = (v.count("wheat") / 3).min(3);
    if l == 0 { return; }
    v.remove_type("wheat", l * 3);
    let rest = v.add(Item::new("bread", l), srv.d.stack_size("bread"));
    if let Some(r) = rest { srv.spawn_at_item(m, r, 0.5); }
}
fn composter_level(srv: &Server, p: P) -> i32 { srv.s.blk(p[0], p[1], p[2]).and_then(|b| srv.d.prop_any(b, "level")).and_then(|s| s.parse().ok()).unwrap_or(0) }
fn set_composter(srv: &mut Server, p: P, lv: i32) {
    let Some(id) = srv.s.blk(p[0], p[1], p[2]) else { return };
    if let Some(st) = srv.d.state_of("composter", &[("level".to_string(), lv.to_string())]) { if st != id { crate::redstone::level_set(&mut srv.s, p, st, 3); } }
}
/// WorkAtComposter.compostItems: a full composter (8) is emptied first (ComposterBlock.extractProduce: a bone meal at the top within 0.7);
/// then from the last slot backwards the seeds above 10 of each kind, at most 20, go in one by one (ComposterBlock.insertItem: chance 0.3
/// on Level.random, sure on an empty composter) until it reaches 7; level event 1500.
fn compost_items(srv: &mut Server, m: &mut Mob, p: P) {
    let mut lv = composter_level(srv, p);
    if lv == 8 {
        let r = &mut srv.s.rt.random;
        let o = [(r.next_float() - 0.5) * 0.7, (r.next_float() - 0.5) * 0.7, (r.next_float() - 0.5) * 0.7];
        let at = [p[0] as f64 + 0.5 + o[0] as f64, p[1] as f64 + 1.01 + o[1] as f64, p[2] as f64 + 0.5 + o[2] as f64];
        let vel = [r.next_double() * 0.2 - 0.1, 0.2, r.next_double() * 0.2 - 0.1];
        crate::fluid::spawn(&mut srv.s, "bone_meal", 1, at, vel, 10);
        set_composter(srv, p, 0);
        lv = 0;
    }
    let start = lv;
    const ITEMS: [&str; 2] = ["wheat_seeds", "beetroot_seeds"];
    let mut i = 20u32;
    let mut is = [0u32; 2];
    'outer: for l in (0..8).rev() {
        if i == 0 { break; }
        let Some((id, n)) = m.vil.as_ref().and_then(|v| v.inv[l].as_ref()).map(|s| (s.id.clone(), s.n)) else { continue };
        let Some(k) = ITEMS.iter().position(|x| *x == id) else { continue };
        is[k] += n;
        let o = is[k] as i64;
        let q = (o - 10).min(i as i64).min(n as i64);
        if q <= 0 { continue; }
        i -= q as u32;
        for _ in 0..q {
            if lv < 7 {
                let f = 0.3f32;
                let ok = lv == 0 || srv.s.rt.random.next_double() < f as f64;
                if ok { lv += 1; set_composter(srv, p, lv); }
                if let Some(v) = m.vil.as_mut() { v.remove_at(l, 1); }
            }
            if lv == 7 { break 'outer; }
        }
    }
    srv.level_event(1500, p, if lv != start { 1 } else { 0 });
}
/// StrollAroundPoi(memory, f, i): within i of the POI, every 180 ticks a LandRandomPos (8, 6) walk target.
#[derive(Clone, Debug)]
pub struct StrollAroundPoi { pub mem: Mem, pub speed: f32, pub i: i32, pub next: i64 }
impl Trigger for StrollAroundPoi {
    fn name(&self) -> &'static str { "StrollAroundPoi" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, l: i64) -> bool {
        if !br.cond(&[(Mem::WalkTarget, Registered), (self.mem, Present)]) { return false; }
        let Some(p) = gpos(br, self.mem) else { return false };
        if !closer_to_center(p, m.pos, self.i as f64) { return false; }
        if l <= self.next { return true; }
        let v = land_random_pos(srv, m, 8, 6);
        br.set(Mem::WalkTarget, v.map(|v| MemVal::Walk(WalkTarget::vec(v, self.speed, 1))));
        self.next = l + 180;
        true
    }
}
/// StrollToPoi(memory, f, i, j): within j of the POI, every 80 ticks a walk target to it.
#[derive(Clone, Debug)]
pub struct StrollToPoi { pub mem: Mem, pub speed: f32, pub i: i32, pub j: i32, pub next: i64 }
impl Trigger for StrollToPoi {
    fn name(&self) -> &'static str { "StrollToPoi" }
    fn trigger(&mut self, _: &mut Server, m: &mut Mob, br: &mut Brain, l: i64) -> bool {
        if !br.cond(&[(Mem::WalkTarget, Registered), (self.mem, Present)]) { return false; }
        let Some(p) = gpos(br, self.mem) else { return false };
        if !closer_to_center(p, m.pos, self.j as f64) { return false; }
        if l <= self.next { return true; }
        br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::pos(p, self.speed, self.i)));
        self.next = l + 80;
        true
    }
}
/// StrollToPoiList(SECONDARY_JOB_SITE, f, i, j, JOB_SITE): a random secondary POI (Level.random) while within j of the job site, every 100 ticks.
#[derive(Clone, Debug)]
pub struct StrollToPoiList { pub speed: f32, pub i: i32, pub j: i32, pub next: i64 }
impl Trigger for StrollToPoiList {
    fn name(&self) -> &'static str { "StrollToPoiList" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, l: i64) -> bool {
        if !br.cond(&[(Mem::WalkTarget, Registered), (Mem::SecondaryJobSite, Present), (Mem::JobSite, Present)]) { return false; }
        let list = match br.get(Mem::SecondaryJobSite) { Some(MemVal::Globals(v)) => v.clone(), _ => return false };
        let Some(job) = gpos(br, Mem::JobSite) else { return false };
        if list.is_empty() { return false; }
        let g = list[srv.s.rt.random.next_int_b(list.len() as i32) as usize];
        if !closer_to_center(job, m.pos, self.j as f64) { return false; }
        if l > self.next { br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::pos(g.pos, self.speed, self.i))); self.next = l + 100; }
        true
    }
}
/// CropBlock.isMaxAge for the crops a villager knows (CropBlock subclasses).
fn crop_max(name: &str) -> Option<i32> { match name { "wheat" | "carrots" | "potatoes" => Some(7), "beetroots" => Some(3), "torchflower_crop" => Some(2), _ => None } }
fn crop_age(srv: &Server, p: P) -> Option<(i32, i32)> {
    let n = srv.s.name(p[0], p[1], p[2]);
    let max = crop_max(n)?;
    let a = srv.s.blk(p[0], p[1], p[2]).and_then(|b| srv.d.prop_any(b, "age")).and_then(|s| s.parse().ok()).unwrap_or(0);
    Some((a, max))
}
/// HarvestFarmland: the farmer, mobGriefing on: a random cell around it (Level.random) with a ripe crop or air over farmland; walks there,
/// harvests (Level.destroyBlock with drops) and replants from its seeds, then moves on to another; 200 ticks of work, 40 between runs.
#[derive(Clone, Debug, Default)]
pub struct HarvestFarmland { pub pos: Option<P>, pub next_ok: i64, pub worked: i32, pub valid: Vec<P> }
impl HarvestFarmland {
    fn valid_pos(srv: &Server, p: P) -> bool {
        crop_age(srv, p).map_or(false, |(a, max)| a >= max) || (srv.bf(p).air && srv.s.name(p[0], p[1] - 1, p[2]) == "farmland")
    }
    fn pick(&self, srv: &mut Server) -> Option<P> { if self.valid.is_empty() { None } else { Some(self.valid[srv.s.rt.random.next_int_b(self.valid.len() as i32) as usize]) } }
}
impl Task for HarvestFarmland {
    fn name(&self) -> &'static str { "HarvestFarmland" }
    fn extra(&mut self, srv: &mut Server, m: &mut Mob, _: &mut Brain) -> bool {
        if !srv.rule("mobGriefing") || prof(m) != Prof::Farmer { return false; }
        self.valid.clear();
        for i in -1..=1 { for j in -1..=1 { for k in -1..=1 {
            let p = containing([m.pos[0] + i as f64, m.pos[1] + j as f64, m.pos[2] + k as f64]);
            if Self::valid_pos(srv, p) { self.valid.push(p); }
        } } }
        self.pos = self.pick(srv);
        self.pos.is_some()
    }
    fn start(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, l: i64) {
        if l > self.next_ok { if let Some(p) = self.pos { br.put(Mem::LookTarget, MemVal::Look(Tracker::block(p))); br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::pos(p, 0.5, 1))); } }
    }
    fn stop(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, l: i64) { br.erase(Mem::LookTarget); br.erase(Mem::WalkTarget); self.worked = 0; self.next_ok = l + 40; }
    fn still(&mut self, _: &mut Server, _: &mut Mob, _: &mut Brain, _: i64) -> bool { self.worked < 200 }
    fn tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, l: i64) {
        if !self.pos.map_or(true, |p| closer_to_center(p, m.pos, 1.0)) { return; }
        if let Some(p) = self.pos { if l > self.next_ok {
            let crop = crop_age(srv, p);
            let air = srv.bf(p).air;
            let farmland = srv.s.name(p[0], p[1] - 1, p[2]) == "farmland";
            if crop.map_or(false, |(a, max)| a >= max) { crate::redstone::level_destroy(&mut srv.s, p, true); }
            if air && farmland && vil(m).map_or(false, |v| v.has_farm_seeds()) {
                for i in 0..8 {
                    let Some(id) = m.vil.as_ref().and_then(|v| v.inv[i].as_ref()).map(|s| s.id.clone()) else { continue };
                    let Some(block) = plantable(&id) else { continue };
                    let st = srv.d.bid(block);
                    crate::redstone::level_set(&mut srv.s, p, st, 3);
                    if let Some(v) = m.vil.as_mut() { v.remove_at(i, 1); }
                    break;
                }
            }
            if crop.map_or(false, |(a, max)| a < max) {
                self.valid.retain(|q| *q != p);
                self.pos = self.pick(srv);
                if let Some(q) = self.pos {
                    self.next_ok = l + 20;
                    br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::pos(q, 0.5, 1)));
                    br.put(Mem::LookTarget, MemVal::Look(Tracker::block(q)));
                }
            }
        } }
        self.worked += 1;
    }
}
/// UseBonemeal: every 10th tick and 160 ticks after the last session, with bone meal: a growing crop around it (reservoir sampling on
/// Level.random), held in the hand; at it, BoneMealItem.growCrop (CropBlock.performBonemeal: + Mth.nextInt(2, 5), torchflowers + 1) with
/// level event 1505, then the next crop 40 ticks later; 80 ticks of work.
#[derive(Clone, Debug, Default)]
pub struct UseBonemeal { pub next_cycle: i64, pub last_session: i64, pub worked: i32, pub crop: Option<P> }
impl UseBonemeal {
    fn pick(srv: &mut Server, m: &Mob) -> Option<P> {
        let c = m.cell();
        let mut out = None;
        let mut i = 0;
        for j in -1..=1 { for k in -1..=1 { for l in -1..=1 {
            let p = [c[0] + j, c[1] + k, c[2] + l];
            if crop_age(srv, p).map_or(false, |(a, max)| a < max) { i += 1; if srv.s.rt.random.next_int_b(i) == 0 { out = Some(p); } }
        } } }
        out
    }
    fn target(&self, br: &mut Brain) { if let Some(p) = self.crop { br.put(Mem::LookTarget, MemVal::Look(Tracker::block(p))); br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::pos(p, 0.5, 1))); } }
}
impl Task for UseBonemeal {
    fn name(&self) -> &'static str { "UseBonemeal" }
    fn extra(&mut self, srv: &mut Server, m: &mut Mob, _: &mut Brain) -> bool {
        if !(m.tick_count % 10 == 0 && (self.last_session == 0 || self.last_session + 160 <= m.tick_count as i64)) { return false; }
        if vil(m).map_or(0, |v| v.count("bone_meal")) == 0 { return false; }
        self.crop = Self::pick(srv, m);
        self.crop.is_some()
    }
    fn still(&mut self, _: &mut Server, _: &mut Mob, _: &mut Brain, _: i64) -> bool { self.worked < 80 && self.crop.is_some() }
    fn start(&mut self, _: &mut Server, m: &mut Mob, br: &mut Brain, l: i64) {
        self.target(br);
        m.equip[0] = Some(Item::new("bone_meal", 1)); m.dirty.equip = true;
        self.next_cycle = l; self.worked = 0;
    }
    fn stop(&mut self, _: &mut Server, m: &mut Mob, _: &mut Brain, _: i64) { m.equip[0] = None; m.dirty.equip = true; self.last_session = m.tick_count as i64; }
    fn tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, l: i64) {
        let Some(p) = self.crop else { return };
        if !(l >= self.next_cycle && closer_to_center(p, m.pos, 1.0)) { return; }
        let slot = m.vil.as_ref().and_then(|v| v.inv.iter().position(|s| s.as_ref().map_or(false, |i| i.id == "bone_meal")));
        if let Some(slot) = slot {
            if let Some((a, max)) = crop_age(srv, p).filter(|(a, max)| a < max) {
                let name = srv.s.name(p[0], p[1], p[2]).to_string();
                let inc = if name == "torchflower_crop" { 1 } else { crate::jrand::mth_next_int(&mut srv.s.rt.random, 2, 5) };
                let na = (a + inc).min(max);
                if let Some(b) = srv.s.blk(p[0], p[1], p[2]) {
                    let mut pr = srv.d.props_of_state(b);
                    for e in pr.iter_mut() { if e.0 == "age" { e.1 = na.to_string(); } }
                    if let Some(st) = srv.d.state_of(&name, &pr) { crate::redstone::level_set(&mut srv.s, p, st, 2); }
                }
                if let Some(v) = m.vil.as_mut() { v.remove_at(slot, 1); }
                srv.level_event(1505, p, 15);
                self.crop = Self::pick(srv, m);
                self.target(br);
                self.next_cycle = l + 40;
            }
        }
        self.worked += 1;
    }
}
/// ShowTradesToPlayer(400, 1600): a player interaction target within sqrt 17 of an adult: the villager looks at them; when the player's main
/// hand item changes to one an offer in stock costs (getCostA or getCostB, isSameItem), the offers' results are shown in the villager's
/// hand (drop chance 0), cycling every 40 ticks, and the look lasts 900 ticks; else the hand is cleared and the look lasts at most 40.
/// Stopping forgets the interaction target and clears the hand.
#[derive(Clone, Debug, Default)]
pub struct ShowTradesToPlayer { pub look_time: i32, pub player_item: Option<Option<Item>>, pub display: Vec<Item>, pub cycle: i32, pub index: usize }
impl ShowTradesToPlayer {
    fn ok(srv: &Server, m: &Mob, br: &Brain) -> bool {
        let Some(id) = br.get_entity(Mem::InteractionTarget) else { return false };
        let Some(l) = srv.liv(id) else { return false };
        l.player.is_some() && m.alive() && l.alive && !m.baby && dist2(m.pos, l.pos) <= 17.0
    }
    /// ShowTradesToPlayer.lookAtTarget.
    fn look(br: &mut Brain) -> Option<i32> {
        let id = br.get_entity(Mem::InteractionTarget)?;
        br.put(Mem::LookTarget, MemVal::Look(Tracker::Entity { id, eye: true }));
        Some(id)
    }
    /// ShowTradesToPlayer.displayAsHeldItem / clearHeldItem.
    fn hold(m: &mut Mob, it: Option<Item>) { let c = if it.is_some() { 0.0 } else { 0.085 }; if m.equip[0] != it { m.equip[0] = it; m.dirty.equip = true; } m.drop_chance[0] = c; }
    /// ShowTradesToPlayer.findItemsToDisplay with updateDisplayItems.
    fn find_items(&mut self, srv: &Server, m: &mut Mob, id: i32) {
        let stack = srv.liv(id).and_then(|l| l.player).and_then(|pi| { let p = &srv.players[pi]; p.inv.get(36 + p.held.min(8)).cloned().flatten() });
        let same = |a: &Option<Item>, b: &Option<Item>| a.as_ref().map(|x| &x.id) == b.as_ref().map(|x| &x.id);
        let mut bl = false;
        if self.player_item.as_ref().map_or(true, |p| !same(p, &stack)) { self.player_item = Some(stack.clone()); bl = true; self.display.clear(); }
        if bl && stack.is_some() {
            let d = srv.d.clone();
            if let Some(offers) = super::trades::get_offers(m) {
                for o in offers.iter() { if !o.out_of_stock() && (same(&stack, &Some(o.cost_a(&d))) || same(&stack, &o.cost_b())) { self.display.push(o.result.clone()); } }
            }
            if !self.display.is_empty() { self.look_time = 900; Self::hold(m, Some(self.display[0].clone())); }
        }
    }
}
impl Task for ShowTradesToPlayer {
    fn name(&self) -> &'static str { "ShowTradesToPlayer" }
    fn extra(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) -> bool { Self::ok(srv, m, br) }
    fn still(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool { Self::ok(srv, m, br) && self.look_time > 0 && br.has(Mem::InteractionTarget) }
    fn start(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) { Self::look(br); self.cycle = 0; self.index = 0; self.look_time = 40; }
    fn tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) {
        if let Some(id) = Self::look(br) { self.find_items(srv, m, id); }
        if !self.display.is_empty() {
            // displayCyclingItems
            if self.display.len() >= 2 { self.cycle += 1; if self.cycle >= 40 { self.index += 1; self.cycle = 0; if self.index > self.display.len() - 1 { self.index = 0; } Self::hold(m, Some(self.display[self.index].clone())); } }
        } else { Self::hold(m, None); self.look_time = self.look_time.min(40); }
        self.look_time -= 1;
    }
    fn stop(&mut self, _: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) { br.erase(Mem::InteractionTarget); Self::hold(m, None); self.player_item = None; }
}
/// SetLookAndInteract.create(PLAYER, 4): the nearest visible player within 4 becomes INTERACTION_TARGET and the look target.
#[derive(Clone, Debug)]
pub struct SetLookAndInteract { pub max: i32 }
impl Trigger for SetLookAndInteract {
    fn name(&self) -> &'static str { "SetLookAndInteract" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::LookTarget, Registered), (Mem::InteractionTarget, Absent), (Mem::NearestVisibleLivingEntities, Present)]) { return false; }
        let j = (self.max * self.max) as f64;
        let Some(id) = visible_find_closest(srv, m, br, &mut |_, m, l| dist2(l.pos, m.pos) <= j && l.player.is_some()) else { return false };
        br.put(Mem::InteractionTarget, MemVal::Entity(id));
        br.put(Mem::LookTarget, MemVal::Look(Tracker::Entity { id, eye: true }));
        true
    }
}
/// SetWalkTargetFromBlockMemory(memory, f, i, j, k): not stuck for over k ticks: farther than j (Manhattan) a DefaultRandomPos (15, 7)
/// towards it (after 1000 failures the POI is released and forgotten), farther than i the POI itself; stuck too long: released and forgotten.
#[derive(Clone, Debug)]
pub struct SetWalkTargetFromBlockMemory { pub mem: Mem, pub speed: f32, pub i: i32, pub j: i32, pub k: i32 }
impl Trigger for SetWalkTargetFromBlockMemory {
    fn name(&self) -> &'static str { "SetWalkTargetFromBlockMemory" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, l: i64) -> bool {
        if !br.cond(&[(Mem::CantReachWalkTargetSince, Registered), (Mem::WalkTarget, Absent), (self.mem, Present)]) { return false; }
        let Some(p) = gpos(br, self.mem) else { return false };
        let since = if let Some(MemVal::Long(s)) = br.get(Mem::CantReachWalkTargetSince) { Some(*s) } else { None };
        if since.map_or(true, |s| srv.game_time() - s <= self.k as i64) {
            let c = m.cell();
            if distm(p, c) > self.j {
                let mut tries = 0;
                loop {
                    let v = default_pos_towards(srv, m, 15, 7, bottom_center(p), (std::f64::consts::FRAC_PI_2 as f32) as f64);
                    if let Some(v) = v { if distm(containing(v), m.cell()) <= self.j { br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::vec(v, self.speed, self.i))); break; } }
                    tries += 1;
                    if tries == 1000 { srv.release_poi(m, br, self.mem); br.erase(self.mem); br.put(Mem::CantReachWalkTargetSince, MemVal::Long(l)); return true; }
                }
            } else if distm(p, c) > self.i { br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::pos(p, self.speed, self.i))); }
        } else {
            srv.release_poi(m, br, self.mem); br.erase(self.mem); br.put(Mem::CantReachWalkTargetSince, MemVal::Long(l));
        }
        true
    }
}
/// TradeWithVillager: with a visible villager as interaction target, within sqrt 5 they lock gazes, gossip and hand over food (half a stack:
/// the excess food to a farmer partner or one wanting more, wheat over 32 to a farmer, the partner's requested items it does not want).
#[derive(Clone, Debug)]
pub struct TradeWithVillager { pub trades: Vec<&'static str> }
impl TradeWithVillager {
    /// TradeWithVillager.throwHalfStack: the first slot of the set holding over half a stack (half of it) or over 24 (the rest above 24).
    fn throw_half(srv: &mut Server, m: &mut Mob, set: &[&str], to: [f64; 3]) {
        let mut thrown = None;
        if let Some(v) = m.vil.as_mut() {
            for i in 0..8 {
                let Some(s) = v.inv[i].as_ref() else { continue };
                if !set.contains(&s.id.as_str()) { continue; }
                let max = srv.d.stack_size(&s.id);
                let j = if s.n > max / 2 { s.n / 2 } else if s.n > 24 { s.n - 24 } else { continue };
                thrown = v.remove_at(i, j);
                break;
            }
        }
        if let Some(it) = thrown { srv.villager_throw(m, it, to, [0.3f32 as f64; 3], 0.3); }
    }
}
impl Task for TradeWithVillager {
    fn name(&self) -> &'static str { "TradeWithVillager" }
    fn extra(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) -> bool { target_valid(srv, m, br, Mem::InteractionTarget) }
    fn still(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool { target_valid(srv, m, br, Mem::InteractionTarget) }
    fn start(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) {
        let Some(o) = br.get_entity(Mem::InteractionTarget) else { return };
        lock_gaze(srv, m, br, o, 0.5, 2);
        let theirs = srv.ents.get(o).and_then(|x| x.vil.as_ref()).map_or(Prof::None, |v| v.prof).requested();
        let mine = prof(m).requested();
        self.trades = theirs.iter().copied().filter(|i| !mine.contains(i)).collect();
    }
    fn tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, l: i64) {
        let Some(o) = br.get_entity(Mem::InteractionTarget) else { return };
        let Some(ol) = srv.liv(o) else { return };
        if dist2(m.pos, ol.pos) > 5.0 { return; }
        lock_gaze(srv, m, br, o, 0.5, 2);
        srv.villager_gossip(m, br, o, l);
        let (o_prof, o_wants) = srv.ents.get(o).and_then(|x| x.vil.as_ref()).map_or((Prof::None, false), |v| (v.prof, v.wants_more_food()));
        let (excess, farmer) = (vil(m).map_or(false, |v| v.has_excess_food()), prof(m) == Prof::Farmer);
        if excess && (farmer || o_wants) { Self::throw_half(srv, m, &FOODS, ol.pos); }
        if o_prof == Prof::Farmer && vil(m).map_or(0, |v| v.count("wheat")) > 64 / 2 { Self::throw_half(srv, m, &["wheat"], ol.pos); }
        if !self.trades.is_empty() && vil(m).map_or(false, |v| self.trades.iter().any(|t| v.count(t) > 0)) { let t = self.trades.clone(); Self::throw_half(srv, m, &t, ol.pos); }
    }
    fn stop(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) { br.erase(Mem::InteractionTarget); }
}
/// VillagerMakeLove (350 ticks): two villagers that can breed lock gazes; after 275..324 ticks (the villager's random) both eat and digest
/// 12 food and, if a free bed is reachable (PoiManager.take of a HOME within 48 that a path reaches), a baby (age -24000, both parents 6000)
/// is born with that bed as its HOME (entity event 12); without a bed, angry particles (13). Hearts (12) 1 in 35 ticks while waiting.
#[derive(Clone, Debug)]
pub struct VillagerMakeLove { pub birth: i64 }
impl VillagerMakeLove {
    fn possible(srv: &Server, m: &mut Mob, br: &mut Brain) -> bool {
        let Some(o) = br.get_entity(Mem::BreedTarget) else { return false };
        if srv.liv(o).map_or(true, |l| l.kind != Some(Kind::Villager)) { return false; }
        target_valid(srv, m, br, Mem::BreedTarget) && can_breed(m) && srv.ents.get(o).map_or(false, can_breed)
    }
}
impl Task for VillagerMakeLove {
    fn name(&self) -> &'static str { "VillagerMakeLove" }
    fn extra(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) -> bool { Self::possible(srv, m, br) }
    fn still(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, l: i64) -> bool { l <= self.birth && Self::possible(srv, m, br) }
    fn start(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, l: i64) {
        let Some(o) = br.get_entity(Mem::BreedTarget) else { return };
        lock_gaze(srv, m, br, o, 0.5, 2);
        srv.ents.ev.push(Ev::Status(o, 18)); srv.ents.ev.push(Ev::Status(m.id, 18));
        let i = 275 + m.rng.next_int_b(50);
        self.birth = l + i as i64;
    }
    fn tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, l: i64) {
        let Some(o) = br.get_entity(Mem::BreedTarget) else { return };
        let Some(ol) = srv.liv(o) else { return };
        if dist2(m.pos, ol.pos) > 5.0 { return; }
        lock_gaze(srv, m, br, o, 0.5, 2);
        if l >= self.birth {
            if let Some(v) = m.vil.as_mut() { v.eat_and_digest(); }
            if let Some(v) = srv.ents.get_mut(o).and_then(|x| x.vil.as_mut()) { v.eat_and_digest(); }
            self.give_birth(srv, m, o);
        } else if m.rng.next_int_b(35) == 0 {
            srv.ents.ev.push(Ev::Status(o, 12)); srv.ents.ev.push(Ev::Status(m.id, 12));
        }
    }
    fn stop(&mut self, _: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) { br.erase(Mem::BreedTarget); }
}
impl VillagerMakeLove {
    /// VillagerMakeLove.tryToGiveBirth (takeVacantBed: the first free HOME in PoiManager order that a path reaches, one ticket taken).
    fn give_birth(&self, srv: &mut Server, m: &mut Mob, o: i32) {
        let home = |t: PoiType| t == PoiType::Home;
        let cands: Vec<P> = srv.s.rt.poi.get_in_range(&home, m.cell(), 48, Occupancy::HasSpace).map(|r| r.pos()).collect();
        let mut bed = None;
        for p in cands { if srv.create_path(m, p, PoiType::Home.valid_range()).map_or(false, |pa| pa.reached) { bed = srv.s.rt.poi.take(&home, |_, q| q == p, p, 1); break; } }
        let Some(bed) = bed else { srv.ents.ev.push(Ev::Status(o, 13)); srv.ents.ev.push(Ev::Status(m.id, 13)); return };
        let oty = srv.ents.get(o).and_then(|x| x.vil.as_ref()).map_or(super::VType::Plains, |v| v.ty);
        let mut c = srv.villager_offspring(m, oty);
        srv.ageable_set_age(m, 6000);
        let _ = with_other(srv, o, |srv, x| srv.ageable_set_age(x, 6000));
        srv.ageable_set_age(&mut c, -24000);
        c.pos = m.pos; c.old = m.pos; c.yaw = 0.0; c.pitch = 0.0;
        if let Some(b) = c.brain.as_mut() { b.put(Mem::Home, gval(bed)); }
        let id = srv.add_mob(c);
        srv.ents.ev.push(Ev::Status(id, 12));
    }
}

// ---- play, idle, meet, rest ----
/// InteractWith.of(type, 8, [canBreed, canBreed,] memory, f, 2): a visible entity of the type within 8 (and both able to breed) becomes
/// the memory, the look target and the walk target (its feet).
#[derive(Clone, Debug)]
pub struct InteractWith { pub want: Option<Kind>, pub max: i32, pub breed: bool, pub mem: Mem, pub speed: f32, pub close: i32 }
impl Trigger for InteractWith {
    fn name(&self) -> &'static str { "InteractWith" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(self.mem, Registered), (Mem::LookTarget, Registered), (Mem::WalkTarget, Absent), (Mem::NearestVisibleLivingEntities, Present)]) { return false; }
        let (want, breed) = (self.want, self.breed);
        let ok = move |srv: &Server, l: &Liv| want.is_some() && l.kind == want && (!breed || srv.ents.get(l.id).map_or(false, can_breed));
        if breed && !can_breed(m) { return false; }
        if visible_find_closest(srv, m, br, &mut |srv, _, l| ok(srv, l)).is_none() { return false; }
        let k = (self.max * self.max) as f64;
        if let Some(id) = visible_find_closest(srv, m, br, &mut |srv, m, l| dist2(l.pos, m.pos) <= k && ok(srv, l)) {
            br.put(self.mem, MemVal::Entity(id));
            br.put(Mem::LookTarget, MemVal::Look(Tracker::Entity { id, eye: true }));
            br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::entity(id, self.speed, self.close)));
        }
        true
    }
}
/// VillageBoundRandomStroll(f, i, j): in a village a LandRandomPos; outside, towards the section closest to a village within 2 sections
/// (DefaultRandomPos.getPosTowards), else a LandRandomPos; the walk target set or erased.
#[derive(Clone, Debug)]
pub struct VillageBoundRandomStroll { pub speed: f32, pub i: i32, pub j: i32 }
/// BehaviorUtils.findSectionClosestToVillage: SectionPos.cube (x fastest, then y, then z), the smallest sectionsToVillage under the own.
fn section_closest_to_village(srv: &mut Server, s: (i32, i32, i32), r: i32) -> (i32, i32, i32) {
    let j = srv.s.rt.poi.sections_to_village(s);
    let mut best: Option<((i32, i32, i32), i32)> = None;
    for z in -r..=r { for y in -r..=r { for x in -r..=r {
        let q = (s.0 + x, s.1 + y, s.2 + z);
        let d = srv.s.rt.poi.sections_to_village(q);
        if d < j && best.map_or(true, |b| d < b.1) { best = Some((q, d)); }
    } } }
    best.map_or(s, |b| b.0)
}
impl Trigger for VillageBoundRandomStroll {
    fn name(&self) -> &'static str { "VillageBoundRandomStroll" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::WalkTarget, Absent)]) { return false; }
        let c = m.cell();
        let v = if srv.s.rt.poi.is_village(c) { land_random_pos(srv, m, self.i, self.j) } else {
            let s = crate::poi::section_of(c);
            let s2 = section_closest_to_village(srv, s, 2);
            if s2 != s { default_pos_towards(srv, m, self.i, self.j, [(s2.0 * 16 + 8) as f64 + 0.5, (s2.1 * 16 + 8) as f64, (s2.2 * 16 + 8) as f64 + 0.5], (std::f64::consts::FRAC_PI_2 as f32) as f64) }
            else { land_random_pos(srv, m, self.i, self.j) }
        };
        br.set(Mem::WalkTarget, v.map(|v| MemVal::Walk(WalkTarget::vec(v, self.speed, 0))));
        true
    }
}
/// PlayTagWithOtherKids: 1 in 10 (Level.random): chased by a friend, run to a random village spot (LandRandomPos 20, 8, ten tries); else
/// chase the kid with the fewest chasers (1..5), or any kid.
#[derive(Clone, Debug)]
pub struct PlayTagWithOtherKids;
impl Trigger for PlayTagWithOtherKids {
    fn name(&self) -> &'static str { "PlayTagWithOtherKids" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::VisibleVillagerBabies, Present), (Mem::WalkTarget, Absent), (Mem::LookTarget, Registered), (Mem::InteractionTarget, Registered)]) { return false; }
        if srv.s.rt.random.next_int_b(10) != 0 { return false; }
        let list = match br.get(Mem::VisibleVillagerBabies) { Some(MemVal::Entities(v)) => v.clone(), _ => vec![] };
        let chasing = |srv: &Server, id: i32| srv.ents.get(id).and_then(|o| o.brain.as_ref()).and_then(|b| b.get_entity(Mem::InteractionTarget));
        if !list.iter().any(|&id| chasing(srv, id) == Some(m.id)) {
            // checkHowManyChasersEachFriendHas (a HashMap by entity: the sort is stable by count, ties in first-seen order here)
            let mut counts: Vec<(i32, i32)> = vec![];
            for &id in &list { if let Some(t) = chasing(srv, id) { match counts.iter_mut().find(|e| e.0 == t) { Some(e) => e.1 += 1, None => counts.push((t, 1)) } } }
            counts.sort_by_key(|e| e.1);
            let pick = counts.iter().find(|e| e.1 > 0 && e.1 <= 5).map(|e| e.0).or_else(|| list.first().copied());
            if let Some(k) = pick {
                br.put(Mem::InteractionTarget, MemVal::Entity(k));
                br.put(Mem::LookTarget, MemVal::Look(Tracker::Entity { id: k, eye: true }));
                br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::entity(k, 0.6, 1)));
            }
            return true;
        }
        for _ in 0..10 {
            if let Some(v) = land_random_pos(srv, m, 20, 8) { if srv.s.rt.poi.is_village(containing(v)) { br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::vec(v, 0.6, 0))); break; } }
        }
        true
    }
}
/// JumpOnBed(f): a baby walks to NEAREST_BED (100 ticks) and jumps on it 3..6 times (Level.random), 5 ticks apart.
#[derive(Clone, Debug)]
pub struct JumpOnBed { pub speed: f32, pub bed: Option<P>, pub time: i32, pub jumps: i32, pub cooldown: i32 }
impl JumpOnBed {
    fn on_or_over(srv: &Server, m: &Mob) -> bool { let c = m.cell(); is_bed(srv, c) || is_bed(srv, [c[0], c[1] - 1, c[2]]) }
    fn nearest(br: &Brain) -> Option<P> { if let Some(MemVal::Pos(p)) = br.get(Mem::NearestBed) { Some(*p) } else { None } }
}
impl Task for JumpOnBed {
    fn name(&self) -> &'static str { "JumpOnBed" }
    fn extra(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) -> bool { m.baby && (Self::on_or_over(srv, m) || Self::nearest(br).is_some()) }
    fn timed_out(&mut self, _: i64, _: i64) -> bool { false }
    fn start(&mut self, srv: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) {
        if let Some(p) = Self::nearest(br) {
            self.bed = Some(p); self.time = 100; self.jumps = 3 + srv.s.rt.random.next_int_b(4); self.cooldown = 0;
            br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::pos(p, self.speed, 0)));
        }
    }
    fn stop(&mut self, _: &mut Server, _: &mut Mob, _: &mut Brain, _: i64) { self.bed = None; self.time = 0; self.jumps = 0; self.cooldown = 0; }
    fn still(&mut self, srv: &mut Server, m: &mut Mob, _: &mut Brain, _: i64) -> bool {
        let over = Self::on_or_over(srv, m);
        m.baby && self.bed.map_or(false, |b| is_bed(srv, b)) && !(!over && self.time <= 0) && !(over && self.jumps <= 0)
    }
    fn tick(&mut self, srv: &mut Server, m: &mut Mob, _: &mut Brain, _: i64) {
        if !Self::on_or_over(srv, m) { self.time -= 1; }
        else if self.cooldown > 0 { self.cooldown -= 1; }
        else if is_bed(srv, m.cell()) { m.jump_ctl = true; self.jumps -= 1; self.cooldown = 5; }
    }
}
/// SetClosestHomeAsWalkTarget(f): with no home, every 20..39 ticks the closest bed within 48 (more than 2 away) and a batch of up to 4
/// uncached beds paths are tried together; the reached one becomes the walk target.
#[derive(Clone, Debug)]
pub struct SetClosestHomeAsWalkTarget { pub speed: f32, pub cache: Vec<(P, i64)>, pub next: i64 }
impl Trigger for SetClosestHomeAsWalkTarget {
    fn name(&self) -> &'static str { "SetClosestHomeAsWalkTarget" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::WalkTarget, Absent), (Mem::Home, Absent)]) { return false; }
        if srv.game_time() - self.next < 20 { return false; }
        let home = |t: PoiType| t == PoiType::Home;
        let c = m.cell();
        let Some(cl) = srv.s.rt.poi.find_closest(&home, c, 48, Occupancy::Any) else { return false };
        if crate::poi::dist_sqr(cl, c) <= 4.0 { return false; }
        let mut tried = 0;
        self.next = srv.game_time() + srv.s.rt.random.next_int_b(20) as i64;
        let nx = self.next;
        let cache = &mut self.cache;
        let set: Vec<(PoiType, P)> = srv.s.rt.poi.find_all_with_type(&home, |p| {
            if cache.iter().any(|e| e.0 == p) { return false; }
            tried += 1;
            if tried >= 5 { return false; }
            cache.push((p, nx + 40));
            true
        }, c, 48, Occupancy::Any).collect();
        let r = set.iter().map(|e| e.0.valid_range()).fold(1, i32::max);
        let ps: Vec<P> = set.iter().map(|e| e.1).collect();
        match srv.create_path_set(m, &ps, r) {
            Some(p) if p.reached => { if srv.s.rt.poi.get_type(p.target).is_some() { br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::pos(p.target, self.speed, 1))); } }
            _ => if tried < 5 { self.cache.retain(|e| e.1 >= nx); },
        }
        true
    }
}
/// InsideBrownianWalk(f): under a roof, a shuffled neighbour cell (Collections.shuffle's own random) under a roof that can be stood on
/// becomes the walk target.
#[derive(Clone, Debug)]
pub struct InsideBrownianWalk { pub speed: f32, pub rng: crate::jrand::JRandom }
impl Trigger for InsideBrownianWalk {
    fn name(&self) -> &'static str { "InsideBrownianWalk" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::WalkTarget, Absent)]) { return false; }
        let c = m.cell();
        if can_see_sky(srv, c) { return false; }
        let mut list = vec![];
        for z in -1..=1 { for y in -1..=1 { for x in -1..=1 { list.push([c[0] + x, c[1] + y, c[2] + z]); } } }
        crate::jrand::shuffle(&mut list, &mut self.rng);
        let free = !crate::serve::mob::collides(&srv.s, &m.bb());
        for p in list {
            if can_see_sky(srv, p) { continue; }
            let id = srv.s.blk(p[0], p[1], p[2]).unwrap_or(srv.d.air);
            let top = crate::fluid::coll(&srv.d, id).iter().any(|b| b[4] >= 1.0 && b[0] <= 0.0 && b[2] <= 0.0 && b[3] >= 1.0 && b[5] >= 1.0);
            if top && free { br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::pos(p, self.speed, 0))); break; }
        }
        true
    }
}
/// GoToClosestVillage(f, i): outside a village, five LandRandomPos (15, 7) tries scored by -sectionsToVillage; the first that is closer to
/// a village (or the last as close) becomes the walk target.
#[derive(Clone, Debug)]
pub struct GoToClosestVillage { pub speed: f32, pub close: i32 }
fn land_pos_scored(srv: &mut Server, m: &mut Mob, i: i32, j: i32) -> Option<[f64; 3]> {
    let mut best: Option<(f64, P)> = None;
    for _ in 0..10 {
        let d = goals::gen_dir(m, i, j); let mut p = goals::toward(m, d);
        if goals::outside(p) || !goals::stable(srv, p) { continue; }
        if srv.bf(p).solid { p[1] += 1; while p[1] < crate::tile::MINY + crate::tile::HEIGHT && srv.bf(p).solid { p[1] += 1; } }
        if srv.bf(p).fluid == 1 || goals::has_malus(srv, m, p) { continue; }
        let e = -(srv.s.rt.poi.sections_to_village(crate::poi::section_of(p)) as f64);
        if best.map_or(true, |b| e > b.0) { best = Some((e, p)); }
    }
    best.map(|b| bottom_center(b.1))
}
impl Trigger for GoToClosestVillage {
    fn name(&self) -> &'static str { "GoToClosestVillage" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::WalkTarget, Absent)]) { return false; }
        let c = m.cell();
        if srv.s.rt.poi.is_village(c) { return false; }
        let j = srv.s.rt.poi.sections_to_village(crate::poi::section_of(c));
        let mut out = None;
        for _ in 0..5 {
            if let Some(v) = land_pos_scored(srv, m, 15, 7) {
                let k = srv.s.rt.poi.sections_to_village(crate::poi::section_of(containing(v)));
                if k < j { out = Some(v); break; }
                if k == j { out = Some(v); }
            }
        }
        if let Some(v) = out { br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::vec(v, self.speed, self.close))); }
        true
    }
}
/// SleepInBed: the HOME bed within 2, free, not just woken (100 ticks): close the doors passed, then startSleeping; it lasts while REST
/// is active and the villager lies on it; stopping wakes it (40 ticks before it may sleep again).
#[derive(Clone, Debug)]
pub struct SleepInBed { pub next_ok: i64 }
impl Task for SleepInBed {
    fn name(&self) -> &'static str { "SleepInBed" }
    fn extra(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) -> bool {
        let Some(h) = gpos(br, Mem::Home) else { return false };
        if let Some(MemVal::Long(w)) = br.get(Mem::LastWoken) { let l = srv.game_time() - w; if l > 0 && l < 100 { return false; } }
        closer_to_center(h, m.pos, 2.0) && is_bed(srv, h) && !bed_occupied(srv, h)
    }
    fn still(&mut self, _: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        let Some(h) = gpos(br, Mem::Home) else { return false };
        br.is_active(Act::Rest) && m.pos[1] > h[1] as f64 + 0.4 && closer_to_center(h, m.pos, 1.14)
    }
    fn timed_out(&mut self, _: i64, _: i64) -> bool { false }
    fn start(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, l: i64) {
        if l <= self.next_ok { return; }
        if br.has(Mem::DoorsToClose) { close_doors(srv, m, br, None, None); }
        if let Some(h) = gpos(br, Mem::Home) { srv.start_sleeping(m, br, h); }
    }
    fn stop(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, l: i64) { if sleeping(m) { srv.stop_sleeping(m, br); self.next_ok = l + 40; } }
}
/// SocializeAtBell: 1 in 100 (Level.random) within 4 of the meeting point, a visible villager within sqrt 32 becomes the interaction target
/// (walk at 0.3).
#[derive(Clone, Debug)]
pub struct SocializeAtBell;
impl Trigger for SocializeAtBell {
    fn name(&self) -> &'static str { "SocializeAtBell" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::WalkTarget, Registered), (Mem::LookTarget, Registered), (Mem::MeetingPoint, Present), (Mem::NearestVisibleLivingEntities, Present), (Mem::InteractionTarget, Absent)]) { return false; }
        let Some(p) = gpos(br, Mem::MeetingPoint) else { return false };
        if srv.s.rt.random.next_int_b(100) != 0 || !closer_to_center(p, m.pos, 4.0) { return false; }
        if visible_find_closest(srv, m, br, &mut |_, _, l| is_villager(l)).is_none() { return false; }
        if let Some(id) = visible_find_closest(srv, m, br, &mut |_, m, l| is_villager(l) && dist2(l.pos, m.pos) <= 32.0) {
            br.put(Mem::InteractionTarget, MemVal::Entity(id));
            br.put(Mem::LookTarget, MemVal::Look(Tracker::Entity { id, eye: true }));
            br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::entity(id, 0.3, 1)));
        }
        true
    }
}
/// VillagerCalmDown: no hurt, no hostile and the attacker over 6 away: the panic memories go and the schedule's activity returns.
#[derive(Clone, Debug)]
pub struct VillagerCalmDown;
impl Trigger for VillagerCalmDown {
    fn name(&self) -> &'static str { "VillagerCalmDown" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::HurtBy, Registered), (Mem::HurtByEntity, Registered), (Mem::NearestHostile, Registered)]) { return false; }
        let near = br.get_entity(Mem::HurtByEntity).and_then(|id| srv.liv(id)).map_or(false, |l| dist2(l.pos, m.pos) <= 36.0);
        if !(br.has(Mem::HurtBy) || br.has(Mem::NearestHostile) || near) {
            br.erase(Mem::HurtBy); br.erase(Mem::HurtByEntity);
            br.update_activity_from_schedule(srv.day, srv.game_time());
        }
        true
    }
}

//! The Brain framework of vanilla 1.21.1 (docs/proposed/FABRIC-ENGINE-v1.md section 9, "8b. Brain framework"): the AI of the brain mobs
//! (villagers, piglins, hoglins, axolotls, frogs, goats, allays, wardens, sniffers, camels, armadillos, breezes) as vanilla runs it next to,
//! or instead of, the goal selectors of goals.rs. Each function names the vanilla class:method it follows:
//!   Brain (this file):          memories (ExpirableValue time-to-live, setMemory / setMemoryWithExpiry / eraseMemory / getMemory /
//!                               checkMemory, the empty-collection erase), forgetOutdatedMemories, tickSensors, the activities (core,
//!                               default, the active set, setActiveActivityIfPossible, setActiveActivityToFirstValid, requirements,
//!                               memories erased on exit, updateActivityFromSchedule), tick, stopAll, the behaviours by priority.
//!   behavior.rs:                BehaviorControl, Behavior, OneShot (+ the declarative BehaviorBuilder as a memory-condition list),
//!                               GateBehavior with OrderPolicy and RunningPolicy, ShufflingList, RunOne, DoNothing.
//!   behaviors.rs:               the shared behaviours (LookAtTargetSink, MoveToTargetSink, Swim, InteractWithDoor, SetWalkTargetFromLookTarget,
//!                               SetEntityLookTarget(Sometimes), RandomStroll, StayCloseToTarget, SetWalkTargetAwayFrom, CopyMemoryWithExpiry,
//!                               StopAttackingIfTargetInvalid, SetWalkTargetFromAttackTargetIfTargetOutOfReach, MeleeAttack, BackUpIfTooClose,
//!                               StartAttacking, UpdateActivityFromSchedule) and the random positions they use (LandRandomPos.getPosTowards /
//!                               getPosAway, DefaultRandomPos.getPosTowards).
//!   sensor.rs:                  Sensor (scan rate, the initial offset), the generic sensors, NearestVisibleLivingEntities, the target conditions.
//!   schedule.rs:                Activity, Schedule, ScheduleBuilder, Timeline, Keyframe and the four vanilla schedules.
//!
//! Design (how later units extend it without touching this core): the open sets of vanilla are Rust traits, the closed ones enums.
//! A behaviour is a `behavior::Task` (the abstract methods of Behavior: checkExtraStartConditions, start, tick, stop, canStillUse, timedOut)
//! or a `behavior::Trigger` (the lambda of a BehaviorBuilder OneShot); a sensor is a `sensor::SensorImpl` (doTick, requires, the scan rate).
//! A family unit (villagers ...) writes its behaviours and sensors as new types implementing those traits in its own files and builds its
//! brain with `Brain::new` + `add_activity*`, exactly as its Java `makeBrain` does. The vanilla registries that are fixed lists are complete
//! enums already: every MemoryModuleType of 1.21.1 (`Mem`, 106 types) and every Activity (`Act`, 26); a memory's value is one of the shapes in
//! `MemVal` (entities by id, positions, the walk target, the path ...). Family hooks that vanilla puts in the entity class (what runs after
//! the brain in customServerAiStep, wantsToPickUp) are function pointers on the Brain. While a brain ticks it is taken out of its mob (the
//! take/put of goals.rs): every behaviour and sensor gets `(&mut Server, &mut Mob, &mut Brain)`, and a behaviour being run is itself taken out
//! of the brain for the call, so none of them borrows another twice.
//!
//! Iteration orders: vanilla keeps the behaviours in a TreeMap by priority of HashMaps by Activity of LinkedHashSets. Activity.hashCode is
//! its name's String.hashCode, so the HashMap order is deterministic and modelled here (`java_hash_order`: bucket (h ^ h >>> 16) & (cap - 1),
//! insertion order inside a bucket, the capacity growing past 0.75). The active set is a HashSet<Activity>, same order. MemoryModuleType has
//! the identity hash (no order in vanilla): forgetOutdatedMemories walks the memories in registry order, which changes nothing (each
//! memory's expiry is independent).
pub mod behavior;
pub mod behaviors;
pub mod schedule;
pub mod sensor;
#[cfg(test)]
mod tests;

use super::path::Path;
use super::{Mob, Server};
pub use behavior::{Ctl, Status};
pub use schedule::{Act, Schedule};
pub use sensor::{NearestVisible, Sensor};

/// MemoryModuleType: every type of 1.21.1 in registry order.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
pub enum Mem {
    Dummy, Home, JobSite, PotentialJobSite, MeetingPoint, SecondaryJobSite, NearestLivingEntities, NearestVisibleLivingEntities, VisibleVillagerBabies, NearestPlayers, NearestVisiblePlayer, NearestVisibleAttackablePlayer, WalkTarget, LookTarget, AttackTarget, AttackCoolingDown, InteractionTarget, BreedTarget, RideTarget, Path, InteractableDoors, DoorsToClose, NearestBed, HurtBy, HurtByEntity, AvoidTarget, NearestHostile, NearestAttackable, HidingPlace, HeardBellTime, CantReachWalkTargetSince, GolemDetectedRecently, DangerDetectedRecently, LastSlept, LastWoken, LastWorkedAtPoi, NearestVisibleAdult, NearestVisibleWantedItem, NearestVisibleNemesis, PlayDeadTicks, TemptingPlayer, TemptationCooldownTicks, GazeCooldownTicks, IsTempted, LongJumpCooldownTicks, LongJumpMidJump, HasHuntingCooldown, RamCooldownTicks, RamTarget, IsInWater, IsPregnant, IsPanicking, UnreachableTongueTargets, AngryAt, UniversalAnger, AdmiringItem, TimeTryingToReachAdmireItem, DisableWalkToAdmireItem, AdmiringDisabled, HuntedRecently, CelebrateLocation, Dancing, NearestVisibleHuntableHoglin, NearestVisibleBabyHoglin, NearestTargetablePlayerNotWearingGold, NearbyAdultPiglins, NearestVisibleAdultPiglins, NearestVisibleAdultHoglins, NearestVisibleAdultPiglin, NearestVisibleZombified, VisibleAdultPiglinCount, VisibleAdultHoglinCount, NearestPlayerHoldingWantedItem, AteRecently, NearestRepellent, Pacified, RoarTarget, DisturbanceLocation, RecentProjectile, IsSniffing, IsEmerging, RoarSoundDelay, DigCooldown, RoarSoundCooldown, SniffCooldown, TouchCooldown, VibrationCooldown, SonicBoomCooldown, SonicBoomSoundCooldown, SonicBoomSoundDelay, LikedPlayer, LikedNoteblockPosition, LikedNoteblockCooldownTicks, ItemPickupCooldownTicks, SnifferExploredPositions, SnifferSniffingTarget, SnifferDigging, SnifferHappy, BreezeJumpCooldown, BreezeShoot, BreezeShootCharging, BreezeShootRecovering, BreezeShootCooldown, BreezeJumpInhaling, BreezeJumpTarget, BreezeLeavingWater
}
const MEM_NAMES: &[&str] = &[
    "dummy", "home", "job_site", "potential_job_site", "meeting_point", "secondary_job_site", "mobs", "visible_mobs", "visible_villager_babies", "nearest_players", "nearest_visible_player", "nearest_visible_targetable_player", "walk_target", "look_target", "attack_target", "attack_cooling_down", "interaction_target", "breed_target", "ride_target", "path", "interactable_doors", "doors_to_close", "nearest_bed", "hurt_by", "hurt_by_entity", "avoid_target", "nearest_hostile", "nearest_attackable", "hiding_place", "heard_bell_time", "cant_reach_walk_target_since", "golem_detected_recently", "danger_detected_recently", "last_slept", "last_woken", "last_worked_at_poi", "nearest_visible_adult", "nearest_visible_wanted_item", "nearest_visible_nemesis", "play_dead_ticks", "tempting_player", "temptation_cooldown_ticks", "gaze_cooldown_ticks", "is_tempted", "long_jump_cooling_down", "long_jump_mid_jump", "has_hunting_cooldown", "ram_cooldown_ticks", "ram_target", "is_in_water", "is_pregnant", "is_panicking", "unreachable_tongue_targets", "angry_at", "universal_anger", "admiring_item", "time_trying_to_reach_admire_item", "disable_walk_to_admire_item", "admiring_disabled", "hunted_recently", "celebrate_location", "dancing", "nearest_visible_huntable_hoglin", "nearest_visible_baby_hoglin", "nearest_targetable_player_not_wearing_gold", "nearby_adult_piglins", "nearest_visible_adult_piglins", "nearest_visible_adult_hoglins", "nearest_visible_adult_piglin", "nearest_visible_zombified", "visible_adult_piglin_count", "visible_adult_hoglin_count", "nearest_player_holding_wanted_item", "ate_recently", "nearest_repellent", "pacified", "roar_target", "disturbance_location", "recent_projectile", "is_sniffing", "is_emerging", "roar_sound_delay", "dig_cooldown", "roar_sound_cooldown", "sniff_cooldown", "touch_cooldown", "vibration_cooldown", "sonic_boom_cooldown", "sonic_boom_sound_cooldown", "sonic_boom_sound_delay", "liked_player", "liked_noteblock", "liked_noteblock_cooldown_ticks", "item_pickup_cooldown_ticks", "sniffer_explored_positions", "sniffer_sniffing_target", "sniffer_digging", "sniffer_happy", "breeze_jump_cooldown", "breeze_shoot", "breeze_shoot_charging", "breeze_shoot_recover", "breeze_shoot_cooldown", "breeze_jump_inhaling", "breeze_jump_target", "breeze_leaving_water",
];
impl Mem {
    pub const N: usize = MEM_NAMES.len();
    /// The registry name (BuiltInRegistries.MEMORY_MODULE_TYPE).
    pub fn name(self) -> &'static str { MEM_NAMES[self as usize] }
}

/// MemoryStatus.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MemSt { Present, Absent, Registered }

/// A GlobalPos (dimension 0 overworld, 1 nether, 2 end) and position.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub struct GPos { pub dim: u8, pub pos: [i32; 3] }

/// PositionTracker: BlockPosTracker (the cell and the centre, Vec3.atCenterOf or the given point) or EntityTracker (the entity, its eyes or its feet).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tracker { Block { pos: [i32; 3], center: [f64; 3] }, Entity { id: i32, eye: bool },
    /// An EntityTracker of an item entity (GoToWantedItem): its eyes are 0.2125 up.
    Item { id: u32, eye: bool } }
impl Tracker {
    /// new BlockPosTracker(BlockPos).
    pub fn block(p: [i32; 3]) -> Tracker { Tracker::Block { pos: p, center: [p[0] as f64 + 0.5, p[1] as f64 + 0.5, p[2] as f64 + 0.5] } }
    /// new BlockPosTracker(Vec3).
    pub fn point(v: [f64; 3]) -> Tracker { Tracker::Block { pos: containing(v), center: v } }
    /// currentPosition (an entity that is gone: None).
    pub fn position(&self, srv: &Server) -> Option<[f64; 3]> {
        match *self {
            Tracker::Block { center, .. } => Some(center),
            Tracker::Entity { id, eye } => srv.liv(id).map(|l| if eye { [l.pos[0], l.eye_y(), l.pos[2]] } else { l.pos }),
            Tracker::Item { id, eye } => srv.s.fl.items.iter().find(|e| e.id == id && e.n > 0).map(|e| if eye { [e.pos[0], e.pos[1] + 0.2125f32 as f64, e.pos[2]] } else { e.pos }),
        }
    }
    /// currentBlockPosition.
    pub fn block_pos(&self, srv: &Server) -> Option<[i32; 3]> {
        match *self { Tracker::Block { pos, .. } => Some(pos), Tracker::Entity { id, .. } => srv.liv(id).map(|l| containing(l.pos)), Tracker::Item { .. } => self.position(srv).map(containing) }
    }
    pub fn entity(&self) -> Option<i32> { match *self { Tracker::Entity { id, .. } => Some(id), _ => None } }
}
/// BlockPos.containing.
pub fn containing(v: [f64; 3]) -> [i32; 3] { [v[0].floor() as i32, v[1].floor() as i32, v[2].floor() as i32] }

/// WalkTarget: where to, the speed modifier, how close is close enough (Manhattan).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct WalkTarget { pub target: Tracker, pub speed: f32, pub close: i32 }
impl WalkTarget {
    /// new WalkTarget(BlockPos, f, i).
    pub fn pos(p: [i32; 3], speed: f32, close: i32) -> WalkTarget { WalkTarget { target: Tracker::block(p), speed, close } }
    /// new WalkTarget(Vec3, f, i): a BlockPosTracker of BlockPos.containing (its centre is the cell's centre).
    pub fn vec(v: [f64; 3], speed: f32, close: i32) -> WalkTarget { WalkTarget::pos(containing(v), speed, close) }
    /// new WalkTarget(Entity, f, i): an EntityTracker of the feet.
    pub fn entity(id: i32, speed: f32, close: i32) -> WalkTarget { WalkTarget { target: Tracker::Entity { id, eye: false }, speed, close } }
}

/// The value of a memory (the Java type of each MemoryModuleType maps to one shape; entities are held by id, item entities by their id).
#[derive(Clone, Debug)]
pub enum MemVal {
    Unit, Bool(bool), Int(i32), Long(i64), Entity(i32), Entities(Vec<i32>), Item(u32), Pos([i32; 3]), Global(GPos), Globals(Vec<GPos>),
    Uuid(u128), Uuids(Vec<u128>), Vec3([f64; 3]), Walk(WalkTarget), Look(Tracker), Path(Box<Path>), Visible(NearestVisible),
    /// DamageSource: the damage type and the causing entity.
    Damage { ty: &'static str, by: Option<i32> },
}
impl MemVal {
    /// Brain.isEmptyCollection.
    fn empty_collection(&self) -> bool { match self { MemVal::Entities(v) => v.is_empty(), MemVal::Globals(v) => v.is_empty(), MemVal::Uuids(v) => v.is_empty(), _ => false } }
    pub fn entity(&self) -> Option<i32> { if let MemVal::Entity(i) = self { Some(*i) } else { None } }
}

/// ExpirableValue: the value and its time to live (Long.MAX_VALUE: never expires).
#[derive(Clone, Debug)]
pub struct Exp { pub v: MemVal, pub ttl: i64 }
impl Exp {
    pub fn of(v: MemVal) -> Exp { Exp { v, ttl: i64::MAX } }
    pub fn can_expire(&self) -> bool { self.ttl != i64::MAX }
    /// ExpirableValue.tick.
    pub fn tick(&mut self) { if self.can_expire() { self.ttl -= 1; } }
    /// ExpirableValue.hasExpired.
    pub fn expired(&self) -> bool { self.ttl <= 0 }
}

/// The behaviours of one priority: per activity (in insertion order, `order` = the HashMap's iteration order) the LinkedHashSet of behaviours.
#[derive(Clone, Debug)]
pub struct Prio { pub prio: i32, pub acts: Vec<(Act, Vec<Ctl>)>, pub order: Vec<usize> }

/// Brain.
#[derive(Clone, Debug)]
pub struct Brain {
    /// The memories by `Mem` index: None = not registered (vanilla: no key), Some(None) = Optional.empty().
    pub mem: Vec<Option<Option<Exp>>>,
    /// The sensors in registration order (LinkedHashMap by SensorType).
    pub sensors: Vec<Sensor>,
    /// availableBehaviorsByPriority (TreeMap: ascending priority).
    pub prios: Vec<Prio>,
    pub schedule: Schedule,
    pub requirements: Vec<(Act, Vec<(Mem, MemSt)>)>,
    pub erase_on_stop: Vec<(Act, Vec<Mem>)>,
    pub core: Vec<Act>,
    /// activeActivities in insertion order (iterate with `active_order`).
    pub active: Vec<Act>,
    pub default: Act,
    pub last_schedule_update: i64,
    /// What the family's customServerAiStep runs after Brain.tick (GoatAi.updateActivity, VillagerGoalPackages' updateActivity ...).
    pub after_tick: Option<fn(&mut Server, &mut Mob, &mut Brain)>,
    /// Mob.wantsToPickUp (vanilla's default canHoldItem: true) for NearestItemSensor, given the item id.
    pub wants_item: Option<fn(&Server, &Mob, &str) -> bool>,
}

/// String.hashCode.
pub fn java_string_hash(s: &str) -> i32 { s.encode_utf16().fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(c as i32)) }
/// The iteration order of a java.util.HashMap / HashSet holding keys with these hash codes, given in insertion order: by bucket
/// ((h ^ h >>> 16) & (capacity - 1), the capacity 16 doubling while the size exceeds 0.75 of it), insertion order inside a bucket.
pub fn java_hash_order(hashes: &[i32]) -> Vec<usize> {
    let mut cap = 16usize;
    while hashes.len() > cap * 3 / 4 { cap *= 2; }
    let mut ix: Vec<usize> = (0..hashes.len()).collect();
    ix.sort_by_key(|&i| { let h = hashes[i] as u32; ((h ^ (h >> 16)) as usize) & (cap - 1) });
    ix
}

impl Brain {
    /// new Brain(memories, sensors, [], codec): the memories registered empty, each sensor created in order (its initial offset drawn), then
    /// the memories the sensors require.
    pub fn new(srv: &mut Server, mems: &[Mem], sensors: Vec<Box<dyn sensor::SensorImpl>>) -> Brain {
        let mut b = Brain { mem: vec![None; Mem::N], sensors: vec![], prios: vec![], schedule: Schedule::empty(), requirements: vec![], erase_on_stop: vec![],
            core: vec![], active: vec![], default: Act::Idle, last_schedule_update: -9999, after_tick: None, wants_item: None };
        for &m in mems { b.mem[m as usize] = Some(None); }
        for s in sensors { if !b.sensors.iter().any(|o| o.imp.name() == s.name()) { b.sensors.push(Sensor::new(srv, s)); } }
        let req: Vec<Mem> = b.sensors.iter().flat_map(|s| s.imp.requires()).collect();
        for m in req { b.mem[m as usize] = Some(None); }
        b
    }

    // ---- memories ----
    /// Brain.checkMemory.
    pub fn check(&self, m: Mem, st: MemSt) -> bool {
        match &self.mem[m as usize] { None => false, Some(o) => st == MemSt::Registered || (st == MemSt::Present && o.is_some()) || (st == MemSt::Absent && o.is_none()) }
    }
    /// The memory conditions of a Behavior's entryCondition or a BehaviorBuilder group, in order.
    pub fn cond(&self, c: &[(Mem, MemSt)]) -> bool { c.iter().all(|&(m, st)| self.check(m, st)) }
    /// Brain.hasMemoryValue.
    pub fn has(&self, m: Mem) -> bool { self.check(m, MemSt::Present) }
    /// Brain.getMemory (an unregistered memory: vanilla throws; here empty).
    pub fn get(&self, m: Mem) -> Option<&MemVal> { self.mem[m as usize].as_ref().and_then(|o| o.as_ref()).map(|e| &e.v) }
    pub fn get_mut(&mut self, m: Mem) -> Option<&mut MemVal> { self.mem[m as usize].as_mut().and_then(|o| o.as_mut()).map(|e| &mut e.v) }
    pub fn get_entity(&self, m: Mem) -> Option<i32> { self.get(m).and_then(|v| v.entity()) }
    /// Brain.getTimeUntilExpiry.
    pub fn ttl(&self, m: Mem) -> i64 { self.mem[m as usize].as_ref().and_then(|o| o.as_ref()).map_or(0, |e| e.ttl) }
    /// Brain.isMemoryValue for an entity memory.
    pub fn is_entity(&self, m: Mem, id: i32) -> bool { self.get_entity(m) == Some(id) }
    /// Brain.setMemoryInternal: only registered memories; an empty collection erases.
    fn set_internal(&mut self, m: Mem, v: Option<Exp>) {
        if self.mem[m as usize].is_none() { return; }
        if v.as_ref().map_or(false, |e| e.v.empty_collection()) { self.erase(m); } else { self.mem[m as usize] = Some(v); }
    }
    /// Brain.setMemory(type, Optional).
    pub fn set(&mut self, m: Mem, v: Option<MemVal>) { self.set_internal(m, v.map(Exp::of)); }
    /// Brain.setMemory(type, value).
    pub fn put(&mut self, m: Mem, v: MemVal) { self.set(m, Some(v)); }
    /// Brain.setMemoryWithExpiry.
    pub fn put_expiry(&mut self, m: Mem, v: MemVal, ttl: i64) { self.set_internal(m, Some(Exp { v, ttl })); }
    /// Brain.eraseMemory.
    pub fn erase(&mut self, m: Mem) { self.set(m, None); }
    /// Brain.clearMemories (LivingEntity.remove).
    pub fn clear(&mut self) { for o in self.mem.iter_mut().flatten() { *o = None; } }
    /// Brain.forgetOutdatedMemories: an expired value is erased (hasExpired before tick), every other one counts down.
    pub fn forget_outdated(&mut self) {
        for i in 0..Mem::N {
            let expired = match &self.mem[i] { Some(Some(e)) => e.expired(), _ => continue };
            if expired { self.mem[i] = Some(None); } else if let Some(Some(e)) = &mut self.mem[i] { e.tick(); }
        }
    }

    // ---- activities ----
    /// activeActivities in HashSet order.
    pub fn active_order(&self) -> Vec<Act> { let h: Vec<i32> = self.active.iter().map(|a| a.hash()).collect(); java_hash_order(&h).into_iter().map(|i| self.active[i]).collect() }
    pub fn is_active(&self, a: Act) -> bool { self.active.contains(&a) }
    pub fn set_core_activities(&mut self, v: &[Act]) { self.core = v.to_vec(); }
    pub fn set_default_activity(&mut self, a: Act) { self.default = a; }
    pub fn set_schedule(&mut self, s: Schedule) { self.schedule = s; }
    /// Brain.useDefaultActivity.
    pub fn use_default_activity(&mut self) { let d = self.default; self.set_active_activity(d); }
    /// Brain.getActiveNonCoreActivity.
    pub fn active_non_core(&self) -> Option<Act> { self.active_order().into_iter().find(|a| !self.core.contains(a)) }
    /// Brain.setActiveActivityIfPossible.
    pub fn set_active_activity_if_possible(&mut self, a: Act) { if self.requirements_met(a) { self.set_active_activity(a); } else { self.use_default_activity(); } }
    /// Brain.setActiveActivity: the memories of the activities left are erased, then the active set is the core activities plus `a`.
    fn set_active_activity(&mut self, a: Act) {
        if self.is_active(a) { return; }
        for o in self.active_order() {
            if o == a { continue; }
            let er = self.erase_on_stop.iter().find(|e| e.0 == o).map(|e| e.1.clone());
            for m in er.unwrap_or_default() { self.erase(m); }
        }
        self.active.clear();
        for c in self.core.clone() { if !self.active.contains(&c) { self.active.push(c); } }
        if !self.active.contains(&a) { self.active.push(a); }
    }
    /// Brain.updateActivityFromSchedule(dayTime, gameTime): at most every 21 ticks of game time.
    pub fn update_activity_from_schedule(&mut self, day: i64, game: i64) {
        if game - self.last_schedule_update > 20 {
            self.last_schedule_update = game;
            let a = self.schedule.activity_at((day % 24000) as i32);
            if !self.active.contains(&a) { self.set_active_activity_if_possible(a); }
        }
    }
    /// Brain.setActiveActivityToFirstValid.
    pub fn set_active_activity_to_first_valid(&mut self, v: &[Act]) { for &a in v { if self.requirements_met(a) { self.set_active_activity(a); break; } } }
    /// Brain.activityRequirementsAreMet: an activity never added has none and is never met.
    pub fn requirements_met(&self, a: Act) -> bool { match self.requirements.iter().find(|r| r.0 == a) { None => false, Some(r) => self.cond(&r.1) } }
    /// Brain.addActivity(activity, i, list): priorities i, i + 1 ... (createPriorityPairs).
    pub fn add_activity(&mut self, a: Act, first: i32, list: Vec<Ctl>) { let p = pairs(first, list); self.add_activity_full(a, p, vec![], vec![]); }
    /// Brain.addActivity(activity, pairs).
    pub fn add_activity_pairs(&mut self, a: Act, list: Vec<(i32, Ctl)>) { self.add_activity_full(a, list, vec![], vec![]); }
    /// Brain.addActivityWithConditions.
    pub fn add_activity_with_conditions(&mut self, a: Act, list: Vec<(i32, Ctl)>, req: Vec<(Mem, MemSt)>) { self.add_activity_full(a, list, req, vec![]); }
    /// Brain.addActivityAndRemoveMemoryWhenStopped: requires the memory present, erases it on exit.
    pub fn add_activity_and_remove_memory_when_stopped(&mut self, a: Act, first: i32, list: Vec<Ctl>, m: Mem) { let p = pairs(first, list); self.add_activity_full(a, p, vec![(m, MemSt::Present)], vec![m]); }
    /// Brain.addActivityAndRemoveMemoriesWhenStopped.
    pub fn add_activity_full(&mut self, a: Act, list: Vec<(i32, Ctl)>, req: Vec<(Mem, MemSt)>, erase: Vec<Mem>) {
        match self.requirements.iter_mut().find(|r| r.0 == a) { Some(r) => r.1 = req, None => self.requirements.push((a, req)) }
        if !erase.is_empty() { match self.erase_on_stop.iter_mut().find(|r| r.0 == a) { Some(r) => r.1 = erase, None => self.erase_on_stop.push((a, erase)) } }
        for (p, c) in list {
            let pi = match self.prios.binary_search_by_key(&p, |x| x.prio) { Ok(i) => i, Err(i) => { self.prios.insert(i, Prio { prio: p, acts: vec![], order: vec![] }); i } };
            let pr = &mut self.prios[pi];
            let ai = match pr.acts.iter().position(|x| x.0 == a) { Some(i) => i, None => { pr.acts.push((a, vec![])); let h: Vec<i32> = pr.acts.iter().map(|x| x.0.hash()).collect(); pr.order = java_hash_order(&h); pr.acts.len() - 1 } };
            pr.acts[ai].1.push(c);
        }
    }
    /// Brain.removeAllBehaviors.
    pub fn remove_all_behaviors(&mut self) { self.prios.clear(); }

    // ---- behaviours ----
    /// Every behaviour's address (priority index, activity index, behaviour index) in iteration order.
    fn addresses(&self) -> Vec<(usize, usize, usize)> {
        let mut v = vec![];
        for (pi, p) in self.prios.iter().enumerate() { for &ai in &p.order { for bi in 0..p.acts[ai].1.len() { v.push((pi, ai, bi)); } } }
        v
    }
    fn at(&mut self, a: (usize, usize, usize)) -> Option<&mut Ctl> { self.prios.get_mut(a.0)?.acts.get_mut(a.1)?.1.get_mut(a.2) }
    /// Brain.getRunningBehaviors: the debug names of the running ones.
    pub fn running(&self) -> Vec<String> {
        let mut out = vec![];
        for p in &self.prios { for &ai in &p.order { for c in &p.acts[ai].1 { if c.status() == Status::Running { out.push(c.name()); } } } }
        out
    }
}
fn pairs(first: i32, list: Vec<Ctl>) -> Vec<(i32, Ctl)> { list.into_iter().enumerate().map(|(i, c)| (first + i as i32, c)).collect() }

/// Runs `f` on the behaviour at `a` taken out of the brain (the take/put that lets it borrow the brain, the mob and the server).
fn with_ctl<R>(br: &mut Brain, a: (usize, usize, usize), f: impl FnOnce(&mut Ctl, &mut Brain) -> R) -> Option<R> {
    let mut c = std::mem::replace(br.at(a)?, Ctl::placeholder());
    let r = f(&mut c, br);
    if let Some(slot) = br.at(a) { *slot = c; }
    Some(r)
}

/// Brain.tick: forgetOutdatedMemories, tickSensors, startEachNonRunningBehavior, tickEachRunningBehavior.
pub fn tick(srv: &mut Server, m: &mut Mob, br: &mut Brain) {
    br.forget_outdated();
    // tickSensors (LinkedHashMap order)
    for i in 0..br.sensors.len() {
        let mut s = std::mem::replace(&mut br.sensors[i], Sensor::placeholder());
        s.tick(srv, m, br);
        br.sensors[i] = s;
    }
    let t = srv.game_time();
    // startEachNonRunningBehavior: every behaviour of an active activity that is stopped tries to start
    for pi in 0..br.prios.len() {
        for k in 0..br.prios[pi].order.len() {
            let ai = br.prios[pi].order[k];
            if !br.active.contains(&br.prios[pi].acts[ai].0) { continue; }
            for bi in 0..br.prios[pi].acts[ai].1.len() { with_ctl(br, (pi, ai, bi), |c, br| if c.status() == Status::Stopped { c.try_start(srv, m, br, t); }); }
        }
    }
    // tickEachRunningBehavior: the list of running behaviours is taken first (getRunningBehaviors), then each ticks or stops
    let running: Vec<_> = br.addresses().into_iter().filter(|&a| br.prios[a.0].acts[a.1].1[a.2].status() == Status::Running).collect();
    for a in running { with_ctl(br, a, |c, br| c.tick_or_stop(srv, m, br, t)); }
}
/// Brain.stopAll: every running behaviour stops (doStop) at the level's game time.
pub fn stop_all(srv: &mut Server, m: &mut Mob, br: &mut Brain) {
    let t = srv.game_time();
    let running: Vec<_> = br.addresses().into_iter().filter(|&a| br.prios[a.0].acts[a.1].1[a.2].status() == Status::Running).collect();
    for a in running { with_ctl(br, a, |c, br| c.do_stop(srv, m, br, t)); }
}
/// The brain part of a brain mob's customServerAiStep (Villager, Goat, Axolotl ...: getBrain().tick, then the family's activity update),
/// called by Mob.serverAiStep after the navigation and before the move, look and jump controls. The brain is taken out of the mob for it.
pub fn custom_server_ai_step(srv: &mut Server, m: &mut Mob) {
    let Some(mut br) = m.brain.take() else { return };
    tick(srv, m, &mut br);
    if let Some(f) = br.after_tick { f(srv, m, &mut br); }
    m.brain = Some(br);
}

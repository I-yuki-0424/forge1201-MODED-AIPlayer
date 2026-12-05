//! Piglin, PiglinBrute and their brains (unit U5): PiglinAi and PiglinBruteAi as vanilla 1.21.1 builds them.
//!   PiglinAi.makeBrain: CORE (LookAtTargetSink 45 / 90, MoveToTargetSink, InteractWithDoor, babyAvoidNemesis, avoidZombified,
//!     StopHoldingItemIfNoLongerAdmiring, StartAdmiringItemIfSeen(119), StartCelebratingIfTargetDead(300, wantsToDance),
//!     StopBeingAngryIfTargetDead); IDLE (look at a player holding a loved item 14, StartAttacking (adults), StartHuntingHoglin, avoidRepellent,
//!     babySometimesRideBabyHoglin, the idle look and movement RunOnes, SetLookAndInteract); ADMIRE_ITEM (GoToWantedItem 9,
//!     StopAdmiringIfItemTooFarAway 9, StopAdmiringIfTiredOfTryingToReachItem 200 / 200); FIGHT (StopAttackingIfTargetInvalid with
//!     isNearestValidAttackTarget, BackUpIfTooClose 5 / 0.75 with a crossbow, SetWalkTargetFromAttackTargetIfTargetOutOfReach 1.0,
//!     MeleeAttack 20, CrossbowAttack, RememberIfHoglinWasKilled, the zombified erase); CELEBRATE (GoToTargetLocation 2 / 1.0 or dancing 4 /
//!     0.6, the RunOne); AVOID (SetWalkTargetAwayFrom 12, wantsToStopFleeing); RIDE (Mount 0.8, DismountOrSkipMounting 8); updateActivity
//!     (ADMIRE_ITEM, FIGHT, AVOID, CELEBRATE, RIDE, IDLE; aggressive, dancing). PiglinSpecificSensor, the item sensor with wantsToPickup.
//!   The gold: wantsToPickup, pickUpItem (nuggets whole, else one; loved items admired in the off hand, food eaten, the rest equipped or
//!     kept in the inventory of 8), stopHoldingOffHandItem (bartering with the piglin_bartering table, thrown to the nearest visible
//!     player or a LandRandomPos 4 / 2), mobInteract (a player's gold ingot), wasHurtBy, maybeRetaliate, the anger broadcasts, the hoglin
//!     hunt (HUNTED_RECENTLY 30-120 s), angerNearbyPiglins (a player opening or breaking what piglins guard).
//!   Piglin: finalizeSpawn (baby 1 in 5 unless STRUCTURE, else a crossbow or golden sword 1 in 2; the golden armour 1 in 10 each),
//!     setBaby (speed +0.2, half size, eyes 0.97), the crossbow (CrossbowAttack's states, charge 25 ticks, 20-39 ticks delay).
//!   PiglinBrute / PiglinBruteAi: the golden axe, HOME, CORE / IDLE (StrollToPoi 2 / 100, StrollAroundPoi 5) / FIGHT, targets within 12.
//! Simplified: ANGRY_AT holds the entity id (vanilla a UUID); a crossbow shot is the skeleton's arrow at power 1.6 (CrossbowItem's
//! projectile vector is not ported); equipItemIfPossible compares weapons by damage and armour by defense only.
use super::super::items::Item;
use super::brain::behavior::{Ctl, Task, Trigger};
use super::brain::behaviors::{BackUpIfTooClose, InteractWithDoor, LookAtTargetSink, MeleeAttack, MoveToTargetSink, RandomStroll, SetEntityLookTarget, SetWalkTargetAwayFrom, Speed, StartAttacking, WalkFromLook, WalkToAttackTarget};
use super::brain::sensor::{self, SensorImpl};
use super::brain::{Act, Brain, GPos, Mem, MemSt, MemVal, Tracker, WalkTarget};
use super::nether::{get, st};
use super::villager::behaviors::{InteractWith, SetLookAndInteract, StrollAroundPoi, StrollToPoi};
use super::{dist2, Kind, Liv, Mob, Server};
use MemSt::{Absent, Present, Registered};

const MEMS: [Mem; 39] = [Mem::LookTarget, Mem::DoorsToClose, Mem::NearestLivingEntities, Mem::NearestVisibleLivingEntities, Mem::NearestVisiblePlayer, Mem::NearestVisibleAttackablePlayer,
    Mem::NearestVisibleAdultPiglins, Mem::NearbyAdultPiglins, Mem::NearestVisibleWantedItem, Mem::ItemPickupCooldownTicks, Mem::HurtBy, Mem::HurtByEntity, Mem::WalkTarget,
    Mem::CantReachWalkTargetSince, Mem::AttackTarget, Mem::AttackCoolingDown, Mem::InteractionTarget, Mem::Path, Mem::AngryAt, Mem::UniversalAnger, Mem::AvoidTarget, Mem::AdmiringItem,
    Mem::TimeTryingToReachAdmireItem, Mem::AdmiringDisabled, Mem::DisableWalkToAdmireItem, Mem::CelebrateLocation, Mem::Dancing, Mem::HuntedRecently, Mem::NearestVisibleBabyHoglin,
    Mem::NearestVisibleNemesis, Mem::NearestVisibleZombified, Mem::RideTarget, Mem::VisibleAdultPiglinCount, Mem::VisibleAdultHoglinCount, Mem::NearestVisibleHuntableHoglin,
    Mem::NearestTargetablePlayerNotWearingGold, Mem::NearestPlayerHoldingWantedItem, Mem::AteRecently, Mem::NearestRepellent];
const BRUTE_MEMS: [Mem; 19] = [Mem::LookTarget, Mem::DoorsToClose, Mem::NearestLivingEntities, Mem::NearestVisibleLivingEntities, Mem::NearestVisiblePlayer, Mem::NearestVisibleAttackablePlayer,
    Mem::NearestVisibleAdultPiglins, Mem::NearbyAdultPiglins, Mem::HurtBy, Mem::HurtByEntity, Mem::WalkTarget, Mem::CantReachWalkTargetSince, Mem::AttackTarget, Mem::AttackCoolingDown,
    Mem::InteractionTarget, Mem::Path, Mem::AngryAt, Mem::NearestVisibleNemesis, Mem::Home];

// ---- the item tags ----
/// ItemTags.PIGLIN_LOVED.
pub fn loved(id: &str) -> bool {
    matches!(id, "gold_block" | "gilded_blackstone" | "light_weighted_pressure_plate" | "gold_ingot" | "bell" | "clock" | "golden_carrot" | "glistering_melon_slice" | "golden_apple"
        | "enchanted_golden_apple" | "golden_helmet" | "golden_chestplate" | "golden_leggings" | "golden_boots" | "golden_horse_armor" | "golden_sword" | "golden_pickaxe"
        | "golden_shovel" | "golden_axe" | "golden_hoe" | "raw_gold" | "raw_gold_block" | "gold_ore" | "nether_gold_ore" | "deepslate_gold_ore")
}
/// ItemTags.PIGLIN_FOOD.
pub fn food(id: &str) -> bool { matches!(id, "cooked_porkchop" | "porkchop") }
/// ItemTags.PIGLIN_REPELLENTS.
pub fn repellent_item(id: &str) -> bool { matches!(id, "soul_torch" | "soul_lantern" | "soul_campfire") }
/// BlockTags.PIGLIN_REPELLENTS (a soul campfire only when lit).
pub fn repellent_block(srv: &Server, p: [i32; 3]) -> bool {
    let n = srv.s.name(p[0], p[1], p[2]);
    match n {
        "soul_fire" | "soul_torch" | "soul_wall_torch" | "soul_lantern" => true,
        "soul_campfire" => srv.s.blk(p[0], p[1], p[2]).and_then(|b| srv.d.prop_any(b, "lit")).as_deref() == Some("true"),
        _ => false,
    }
}
/// BlockTags.GUARDED_BY_PIGLINS (gold blocks, the gold ores, chests and barrels, shulker boxes).
pub fn guarded(n: &str) -> bool {
    matches!(n, "gold_block" | "barrel" | "chest" | "ender_chest" | "gilded_blackstone" | "trapped_chest" | "raw_gold_block" | "gold_ore" | "nether_gold_ore" | "deepslate_gold_ore")
        || n.ends_with("shulker_box")
}
/// PiglinAi.isWearingGold: a golden armour piece.
pub fn wearing_gold(srv: &Server, l: &Liv) -> bool {
    let gold = |s: &Option<Item>| s.as_ref().map_or(false, |i| matches!(i.id.as_str(), "golden_helmet" | "golden_chestplate" | "golden_leggings" | "golden_boots"));
    match l.player { Some(pi) => (5..9).any(|k| gold(&srv.players[pi].inv[k])), None => srv.ents.get(l.id).map_or(false, |m| m.equip[2..6].iter().any(gold)) }
}
/// PiglinAi.isPlayerHoldingLovedItem.
pub fn player_holding_loved(srv: &Server, l: &Liv) -> bool {
    let Some(pi) = l.player else { return false };
    let p = &srv.players[pi];
    p.held_item().as_ref().map_or(false, |i| loved(&i.id)) || p.inv[45].as_ref().map_or(false, |i| loved(&i.id))
}
fn offhand(m: &Mob) -> Option<&Item> { m.equip[1].as_ref() }
fn holding_crossbow(m: &Mob) -> bool { m.equip[0].as_ref().map_or(false, |i| i.id == "crossbow") || m.equip[1].as_ref().map_or(false, |i| i.id == "crossbow") }
fn not_holding_loved_offhand(m: &Mob) -> bool { offhand(m).map_or(true, |i| !loved(&i.id)) }
fn is_zombified(k: Option<Kind>) -> bool { matches!(k, Some(Kind::ZombifiedPiglin) | Some(Kind::Zoglin)) }
fn adult_piglin(l: &Liv) -> bool { l.kind.map_or(false, super::nether::piglin_like) && !l.baby }
fn can_hunt(m: &Mob) -> bool { m.kind == Kind::Piglin && !get(m, |n| n.cannot_hunt, false) }
fn sample(srv: &mut Server, a: i32, b: i32) -> i64 { srv.s.rt.random.next_int_between_inclusive(a, b) as i64 }

/// Piglin.setBaby's side for the piglin (DATA_BABY_ID is `baby`): the speed modifier and the baby dimensions.
pub fn piglin_set_baby(m: &mut Mob, b: bool) {
    m.a.speed.remove("baby");
    if b { m.a.speed.set("baby", super::attr::Op::MulBase, 0.2f32 as f64); }
    let (w, h, e) = Kind::Piglin.dims();
    if b { m.w = w * 0.5; m.h = h * 0.5; m.eye = 0.97; } else { m.w = w; m.h = h; m.eye = e; }
    m.dirty.own = true;
}

/// The brain of a piglin or a piglin brute (PiglinAi.makeBrain / PiglinBruteAi.makeBrain), the constructor's state (canPickUpLoot,
/// opening doors, the fire maluses).
pub fn init(srv: &mut Server, m: &mut Mob) {
    m.can_pick_up = true;
    m.own.break_doors = false;
    m.malus[super::blocks::Pt::DangerFire as usize] = Some(16.0); m.malus[super::blocks::Pt::DamageFire as usize] = Some(-1.0);
    let br = if m.kind == Kind::Piglin { piglin_brain(srv) } else { brute_brain(srv) };
    m.brain = Some(Box::new(br));
}
fn look_type(k: Option<Kind>, d: f32) -> Ctl {
    match k { Some(Kind::Piglin) => SetEntityLookTarget::new(|l| l.kind == Some(Kind::Piglin), d), Some(Kind::PiglinBrute) => SetEntityLookTarget::new(|l| l.kind == Some(Kind::PiglinBrute), d), _ => SetEntityLookTarget::new(|l| l.player.is_some(), d) }
}
fn idle_look(srv: &mut Server) -> Ctl {
    Ctl::run_one(srv, vec![], vec![(look_type(None, 8.0), 1), (look_type(Some(Kind::Piglin), 8.0), 1), (SetEntityLookTarget::new(|_| true, 8.0), 1), (Ctl::nothing(30, 60), 1)])
}
fn interact_piglin() -> Ctl { Ctl::shot(InteractWith { want: Some(Kind::Piglin), max: 8, breed: false, mem: Mem::InteractionTarget, speed: 0.6, close: 2 }) }
fn idle_move(srv: &mut Server) -> Ctl {
    let from_look = Ctl::shot(If { pred: |_, _, br| !br.has(Mem::NearestPlayerHoldingWantedItem), inner: Box::new(WalkFromLook { pred: |_| true, speed: Speed::Const(0.6), close: 3 }) });
    Ctl::run_one(srv, vec![], vec![(RandomStroll::new(0.6, true), 2), (interact_piglin(), 2), (from_look, 2), (Ctl::nothing(30, 60), 1)])
}
fn avoid_repellent() -> Ctl { Ctl::shot(SetWalkTargetAwayFrom { mem: Mem::NearestRepellent, speed: 1.0, dist: 8, rewrite: false }) }
fn start_attacking() -> Ctl { Ctl::shot(StartAttacking { pred: |_, m| !m.baby, find: |srv, m, br| find_target(srv, m, br) }) }
fn piglin_brain(srv: &mut Server) -> Brain {
    let sensors: Vec<Box<dyn SensorImpl>> = vec![Box::new(sensor::NearestLiving::default()), Box::new(sensor::Players), Box::new(Items), Box::new(sensor::HurtBy), Box::new(Specific)];
    let mut br = Brain::new(srv, &MEMS, sensors);
    br.add_activity(Act::Core, 0, vec![LookAtTargetSink::new(45, 90), MoveToTargetSink::new(150, 250), InteractWithDoor::new(),
        Ctl::shot(CopyIf { pred: |_, m, _| m.baby, from: Mem::NearestVisibleNemesis, to: Mem::AvoidTarget, min: 100, max: 140, ticker: None }),
        Ctl::shot(CopyIf { pred: |srv, m, br| near_zombified(srv, m, br), from: Mem::NearestVisibleZombified, to: Mem::AvoidTarget, min: 100, max: 140, ticker: None }),
        Ctl::shot(StopHolding), Ctl::shot(StartAdmiring), Ctl::shot(StartCelebrating), Ctl::shot(StopBeingAngry)]);
    let ride = Ctl::shot(CopyIf { pred: |_, m, _| m.baby, from: Mem::NearestVisibleBabyHoglin, to: Mem::RideTarget, min: 200, max: 600, ticker: Some((200, 800, 0)) });
    let (il, im) = (idle_look(srv), idle_move(srv));
    br.add_activity(Act::Idle, 10, vec![Ctl::shot(LookLoved { max: 14.0 }), start_attacking(), Ctl::shot(If { pred: |_, m, _| can_hunt(m), inner: Box::new(HuntHoglin) }), avoid_repellent(), ride, il, im,
        Ctl::shot(SetLookAndInteract { max: 4 })]);
    br.add_activity_and_remove_memory_when_stopped(Act::AdmireItem, 10, vec![Ctl::shot(GoToWanted { speed: 1.0, max: 9 }), Ctl::shot(StopAdmiringFar { max: 9 }), Ctl::shot(StopAdmiringTired { i: 200, j: 200 })], Mem::AdmiringItem);
    br.add_activity_and_remove_memory_when_stopped(Act::Fight, 10, vec![Ctl::shot(StopAttackingInvalid),
        Ctl::shot(If { pred: |_, m, _| holding_crossbow(m), inner: Box::new(BackUpIfTooClose { dist: 5, speed: 0.75 }) }),
        Ctl::shot(WalkToAttackTarget { speed: Speed::Const(1.0) }), Ctl::shot(MeleeAttack { cooldown: 20 }),
        Ctl::beh(vec![(Mem::LookTarget, Registered), (Mem::AttackTarget, Present)], 1200, 1200, CrossbowAttack), Ctl::shot(RememberHoglinKilled),
        Ctl::shot(EraseIf { pred: |srv, m, br| near_zombified(srv, m, br), mem: Mem::AttackTarget })], Mem::AttackTarget);
    let celebrate_ro = Ctl::run_one(srv, vec![], vec![(look_type(Some(Kind::Piglin), 8.0), 1), (RandomStroll::within(0.6, 2, 1), 1), (Ctl::nothing(10, 20), 1)]);
    br.add_activity_and_remove_memory_when_stopped(Act::Celebrate, 10, vec![avoid_repellent(), Ctl::shot(LookLoved { max: 14.0 }), start_attacking(),
        Ctl::shot(If { pred: |_, m, _| !get(m, |n| n.dancing, false), inner: Box::new(GoToLocation { close: 2, speed: 1.0 }) }),
        Ctl::shot(If { pred: |_, m, _| get(m, |n| n.dancing, false), inner: Box::new(GoToLocation { close: 4, speed: 0.6 }) }), celebrate_ro], Mem::CelebrateLocation);
    let (il, im) = (idle_look(srv), idle_move(srv));
    br.add_activity_and_remove_memory_when_stopped(Act::Avoid, 10, vec![Ctl::shot(SetWalkTargetAwayFrom { mem: Mem::AvoidTarget, speed: 1.0, dist: 12, rewrite: true }), il, im,
        Ctl::shot(EraseIf { pred: |srv, m, br| wants_to_stop_fleeing(srv, m, br), mem: Mem::AvoidTarget })], Mem::AvoidTarget);
    let gate = super::villager::behaviors::TriggerGate { list: {
        let mut l = super::brain::behavior::Shuffling::new(srv.ents.shuffle_rng());
        let lk = |c: Ctl| -> Box<dyn Trigger> { match c { Ctl::Shot(s) => s.trig, _ => Box::new(Pass) } };
        l.add(lk(look_type(None, 8.0)), 1); l.add(lk(look_type(Some(Kind::Piglin), 8.0)), 1); l.add(lk(SetEntityLookTarget::new(|_| true, 8.0)), 1); l.add(Box::new(Pass) as Box<dyn Trigger>, 1);
        l } };
    br.add_activity_and_remove_memory_when_stopped(Act::Ride, 10, vec![Ctl::shot(Mount { speed: 0.8 }), Ctl::shot(LookLoved { max: 8.0 }),
        Ctl::shot(If { pred: |srv, m, _| srv.vehicle_id(m.id).is_some(), inner: Box::new(gate) }), Ctl::shot(Dismount { max: 8 })], Mem::RideTarget);
    br.set_core_activities(&[Act::Core]);
    br.set_default_activity(Act::Idle);
    br.use_default_activity();
    br.after_tick = Some(update_activity);
    br
}
fn brute_brain(srv: &mut Server) -> Brain {
    let sensors: Vec<Box<dyn SensorImpl>> = vec![Box::new(sensor::NearestLiving::default()), Box::new(sensor::Players), Box::new(Items), Box::new(sensor::HurtBy), Box::new(BruteSpecific)];
    let mut br = Brain::new(srv, &BRUTE_MEMS, sensors);
    br.add_activity(Act::Core, 0, vec![LookAtTargetSink::new(45, 90), MoveToTargetSink::new(150, 250), InteractWithDoor::new(), Ctl::shot(StopBeingAngry)]);
    let look = Ctl::run_one(srv, vec![], vec![(look_type(None, 8.0), 1), (look_type(Some(Kind::Piglin), 8.0), 1), (look_type(Some(Kind::PiglinBrute), 8.0), 1), (SetEntityLookTarget::new(|_| true, 8.0), 1), (Ctl::nothing(30, 60), 1)]);
    let mv = Ctl::run_one(srv, vec![], vec![(RandomStroll::new(0.6, true), 2), (interact_piglin(), 2),
        (Ctl::shot(InteractWith { want: Some(Kind::PiglinBrute), max: 8, breed: false, mem: Mem::InteractionTarget, speed: 0.6, close: 2 }), 2),
        (Ctl::shot(StrollToPoi { mem: Mem::Home, speed: 0.6, i: 2, j: 100, next: 0 }), 2), (Ctl::shot(StrollAroundPoi { mem: Mem::Home, speed: 0.6, i: 5, next: 0 }), 2), (Ctl::nothing(30, 60), 1)]);
    br.add_activity(Act::Idle, 10, vec![Ctl::shot(StartAttacking { pred: |_, _| true, find: |srv, m, br| brute_target(srv, m, br) }), look, mv, Ctl::shot(SetLookAndInteract { max: 4 })]);
    br.add_activity_and_remove_memory_when_stopped(Act::Fight, 10, vec![Ctl::shot(StopAttackingInvalid), Ctl::shot(WalkToAttackTarget { speed: Speed::Const(1.0) }), Ctl::shot(MeleeAttack { cooldown: 20 })], Mem::AttackTarget);
    br.set_core_activities(&[Act::Core]);
    br.set_default_activity(Act::Idle);
    br.use_default_activity();
    br.after_tick = Some(|srv, m, br| {
        // PiglinBruteAi.updateActivity, maybePlayActivitySound (Level.random 0.0125)
        br.set_active_activity_to_first_valid(&[Act::Fight, Act::Idle]);
        m.aggressive = br.has(Mem::AttackTarget);
        let _ = srv.s.rt.random.next_float();
    });
    br
}
/// PiglinAi.updateActivity.
fn update_activity(srv: &mut Server, m: &mut Mob, br: &mut Brain) {
    let before = br.active_non_core();
    br.set_active_activity_to_first_valid(&[Act::AdmireItem, Act::Fight, Act::Avoid, Act::Celebrate, Act::Ride, Act::Idle]);
    // the activity sound (makeSound: the pitch draws)
    if before != br.active_non_core() { m.voice(); }
    m.aggressive = br.has(Mem::AttackTarget);
    if !br.has(Mem::RideTarget) && baby_riding_baby(srv, m) { srv.stop_riding(m.id); }
    if !br.has(Mem::CelebrateLocation) { br.erase(Mem::Dancing); }
    let d = br.has(Mem::Dancing);
    if get(m, |n| n.dancing, false) != d { st(m).dancing = d; m.dirty.own = true; }
}
fn baby_riding_baby(srv: &Server, m: &Mob) -> bool {
    if !m.baby { return false; }
    srv.vehicle_id(m.id).and_then(|v| srv.ents.get(v)).map_or(false, |v| matches!(v.kind, Kind::Piglin | Kind::Hoglin) && v.baby)
}

// ---- the AI's decisions ----
fn near_zombified(srv: &Server, m: &Mob, br: &Brain) -> bool { br.get_entity(Mem::NearestVisibleZombified).and_then(|z| srv.liv(z)).map_or(false, |l| dist2(l.pos, m.pos) < 36.0) }
/// PiglinAi.findNearestValidAttackTarget.
fn find_target(srv: &mut Server, m: &mut Mob, br: &mut Brain) -> Option<i32> {
    if near_zombified(srv, m, br) { return None; }
    if let Some(l) = br.get_entity(Mem::AngryAt).and_then(|a| srv.liv(a)) { if sensor::is_entity_attackable_ignoring_los(srv, m, br, &l) { return Some(l.id); } }
    if br.has(Mem::UniversalAnger) { if let Some(p) = br.get_entity(Mem::NearestVisibleAttackablePlayer) { return Some(p); } }
    if let Some(n) = br.get_entity(Mem::NearestVisibleNemesis) { return Some(n); }
    let p = br.get_entity(Mem::NearestTargetablePlayerNotWearingGold).and_then(|p| srv.liv(p))?;
    if sensor::is_entity_attackable(srv, m, br, &p) { Some(p.id) } else { None }
}
/// PiglinBruteAi.findNearestValidAttackTarget (the player within 12).
fn brute_target(srv: &mut Server, m: &mut Mob, br: &mut Brain) -> Option<i32> {
    if let Some(l) = br.get_entity(Mem::AngryAt).and_then(|a| srv.liv(a)) { if sensor::is_entity_attackable_ignoring_los(srv, m, br, &l) { return Some(l.id); } }
    if let Some(p) = br.get_entity(Mem::NearestVisibleAttackablePlayer).and_then(|p| srv.liv(p)) { if dist2(p.pos, m.pos) < 144.0 { return Some(p.id); } }
    br.get_entity(Mem::NearestVisibleNemesis)
}
fn wants_to_stop_fleeing(srv: &Server, m: &Mob, br: &Brain) -> bool {
    let Some(a) = br.get_entity(Mem::AvoidTarget) else { return true };
    let k = srv.liv(a).and_then(|l| l.kind);
    if k == Some(Kind::Hoglin) { return !hoglins_outnumber(br); }
    if is_zombified(k) { return !br.is_entity(Mem::NearestVisibleZombified, a); }
    let _ = m;
    false
}
fn count(br: &Brain, mm: Mem) -> i32 { if let Some(MemVal::Int(i)) = br.get(mm) { *i } else { 0 } }
fn hoglins_outnumber(br: &Brain) -> bool { count(br, Mem::VisibleAdultHoglinCount) > count(br, Mem::VisibleAdultPiglinCount) + 1 }
fn entities(br: &Brain, mm: Mem) -> Vec<i32> { if let Some(MemVal::Entities(v)) = br.get(mm) { v.clone() } else { vec![] } }
/// BehaviorUtils.getNearestTarget(mob, current, other): the closer of the two.
fn nearest_of(srv: &Server, m: &Mob, cur: Option<i32>, other: i32) -> i32 {
    match cur.and_then(|c| srv.liv(c)) { Some(c) => { let o = srv.liv(other).map_or(f64::MAX, |l| dist2(l.pos, m.pos)); if dist2(c.pos, m.pos) < o { c.id } else { other } } None => other }
}
/// BehaviorUtils.isOtherTargetMuchFurtherAwayThanCurrentAttackTarget.
fn much_further(srv: &Server, m: &Mob, br: &Brain, l: &Liv, d: f64) -> bool {
    let Some(t) = br.get_entity(Mem::AttackTarget).and_then(|t| srv.liv(t)) else { return false };
    let e = dist2(t.pos, m.pos); let f = dist2(l.pos, m.pos);
    f > e + d * d
}
/// Runs `f` on another piglin's brain (taken out of the list; the ticking mob's own brain is `own`).
fn with_brain(srv: &mut Server, me: &mut Mob, own: &mut Brain, id: i32, f: &mut dyn FnMut(&mut Server, &mut Mob, &mut Brain)) {
    if id == me.id { f(srv, me, own); return; }
    let Some(&i) = srv.ents.ix.get(&id) else { return };
    let Some(mut o) = srv.ents.mobs[i].take() else { return };
    if let Some(mut b) = o.brain.take() { f(srv, &mut o, &mut b); o.brain = Some(b); }
    srv.ents.mobs[i] = Some(o);
}
/// PiglinAi.setAngerTarget.
pub fn set_anger_target(srv: &mut Server, m: &mut Mob, br: &mut Brain, l: &Liv) {
    if !sensor::is_entity_attackable_ignoring_los(srv, m, br, l) { return; }
    br.erase(Mem::CantReachWalkTargetSince);
    br.put_expiry(Mem::AngryAt, MemVal::Entity(l.id), 600);
    if l.kind == Some(Kind::Hoglin) && can_hunt(m) { dont_hunt(srv, br); }
    if l.player.is_some() && srv.rule_on("universalAnger") { br.put_expiry(Mem::UniversalAnger, MemVal::Bool(true), 600); }
}
fn dont_hunt(srv: &mut Server, br: &mut Brain) { let t = sample(srv, 600, 2400); br.put_expiry(Mem::HuntedRecently, MemVal::Bool(true), t); }
/// PiglinAi.broadcastAngerTarget: the nearby adult piglins take the target if it is closer (a hoglin only for hunters and huntable ones).
fn broadcast_anger(srv: &mut Server, m: &mut Mob, br: &mut Brain, l: &Liv) {
    let huntable = l.kind != Some(Kind::Hoglin) || srv.ents.get(l.id).map_or(false, |h| !h.baby && !get(h, |n| n.cannot_be_hunted, false));
    for id in entities(br, Mem::NearbyAdultPiglins) {
        let l = *l;
        with_brain(srv, m, br, id, &mut |srv, o, ob| {
            if l.kind == Some(Kind::Hoglin) && !(can_hunt(o) && huntable) { return; }
            let cur = ob.get_entity(Mem::AngryAt);
            let n = nearest_of(srv, o, cur, l.id);
            if cur != Some(n) { if let Some(nl) = srv.liv(n) { set_anger_target(srv, o, ob, &nl); } }
        });
    }
}
/// PiglinAi.maybeRetaliate (also the brute's).
pub fn maybe_retaliate(srv: &mut Server, m: &mut Mob, br: &mut Brain, l: &Liv) {
    if br.is_active(Act::Avoid) || !sensor::is_entity_attackable_ignoring_los(srv, m, br, l) || much_further(srv, m, br, l, 4.0) { return; }
    if l.player.is_some() && srv.rule_on("universalAnger") {
        let t = br.get_entity(Mem::NearestVisibleAttackablePlayer).and_then(|p| srv.liv(p)).unwrap_or(*l);
        set_anger_target(srv, m, br, &t);
        for id in entities(br, Mem::NearbyAdultPiglins) {
            with_brain(srv, m, br, id, &mut |srv, o, ob| { if let Some(p) = ob.get_entity(Mem::NearestVisibleAttackablePlayer).and_then(|p| srv.liv(p)) { set_anger_target(srv, o, ob, &p); } });
        }
    } else { set_anger_target(srv, m, br, l); broadcast_anger(srv, m, br, l); }
}
/// PiglinAi.wasHurtBy.
pub fn was_hurt_by(srv: &mut Server, m: &mut Mob, br: &mut Brain, l: &Liv) {
    if l.kind.map_or(false, |k| k == Kind::Piglin) { return; }
    if offhand(m).is_some() { stop_holding_offhand(srv, m, br, false); }
    br.erase(Mem::CelebrateLocation); br.erase(Mem::Dancing); br.erase(Mem::AdmiringItem);
    if l.player.is_some() { br.put_expiry(Mem::AdmiringDisabled, MemVal::Bool(true), 400); }
    if let Some(a) = br.get_entity(Mem::AvoidTarget) { if srv.liv(a).map(|x| x.kind) != Some(l.kind) { br.erase(Mem::AvoidTarget); } }
    if m.baby {
        br.put_expiry(Mem::AvoidTarget, MemVal::Entity(l.id), 100);
        if sensor::is_entity_attackable_ignoring_los(srv, m, br, l) { broadcast_anger(srv, m, br, l); }
    } else if l.kind == Some(Kind::Hoglin) && hoglins_outnumber(br) {
        avoid_and_dont_hunt(srv, br, l.id);
        for id in entities(br, Mem::NearestVisibleAdultPiglins) {
            if srv.ents.get(id).map_or(true, |o| o.kind != Kind::Piglin) && id != m.id { continue; }
            let lid = l.id;
            with_brain(srv, m, br, id, &mut |srv, o, ob| {
                let t = nearest_of(srv, o, ob.get_entity(Mem::AvoidTarget), lid);
                let t = nearest_of(srv, o, ob.get_entity(Mem::AttackTarget), t);
                avoid_and_dont_hunt(srv, ob, t);
            });
        }
    } else { maybe_retaliate(srv, m, br, l); }
}
fn avoid_and_dont_hunt(srv: &mut Server, br: &mut Brain, t: i32) {
    br.erase(Mem::AngryAt); br.erase(Mem::AttackTarget); br.erase(Mem::WalkTarget);
    let d = sample(srv, 100, 400);
    br.put_expiry(Mem::AvoidTarget, MemVal::Entity(t), d);
    dont_hunt(srv, br);
}

// ---- the gold ----
/// PiglinAi.wantsToPickup (with Piglin.wantsToPickUp's mobGriefing and canPickUpLoot).
pub fn wants(srv: &Server, m: &Mob, br: &Brain, id: &str) -> bool {
    if m.kind == Kind::PiglinBrute { return false; }
    if !srv.rule("mobGriefing") || !m.can_pick_up { return false; }
    if m.baby && id == "leather" { return false; }
    if repellent_item(id) { return false; }
    if br.has(Mem::AdmiringDisabled) && br.has(Mem::AttackTarget) { return false; }
    if id == "gold_ingot" { return not_holding_loved_offhand(m); }
    let can_add = inv_can_add(srv, m, id);
    if id == "gold_nugget" { return can_add; }
    if food(id) { return !br.has(Mem::AteRecently) && can_add; }
    if !loved(id) { can_replace(m, id) } else { not_holding_loved_offhand(m) && can_add }
}
fn inv_can_add(srv: &Server, m: &Mob, id: &str) -> bool {
    let inv = get(m, |n| n.inv.clone(), vec![]);
    inv.len() < 8 || inv.iter().any(|i| i.id == id && i.n < srv.d.stack_size(id))
}
/// SimpleContainer.addItem: into the stacks of the item, then a new slot; the rest is returned.
fn inv_add(srv: &Server, m: &mut Mob, it: Item) -> Option<Item> {
    let max = srv.d.stack_size(&it.id);
    let mut left = it.n;
    let inv = &mut st(m).inv;
    for s in inv.iter_mut() { if left == 0 { break; } if s.id == it.id && s.c == it.c && s.n < max { let k = (max - s.n).min(left); s.n += k; left -= k; } }
    while left > 0 && inv.len() < 8 { let k = left.min(max); inv.push(it.with(k)); left -= k; }
    if left > 0 { Some(it.with(left)) } else { None }
}
/// The equipment slot of an item (Mob.getEquipmentSlotForItem).
fn slot_for(id: &str) -> usize {
    if id.ends_with("_boots") { 2 } else if id.ends_with("_leggings") { 3 } else if id.ends_with("_chestplate") || id == "elytra" { 4 }
    else if id.ends_with("_helmet") || id.ends_with("_head") || id.ends_with("_skull") || id == "carved_pumpkin" { 5 } else if id == "shield" { 1 } else { 0 }
}
/// Piglin.canReplaceCurrentItem with Mob's comparison (weapons by damage, armour by defense; an empty slot always).
fn can_replace(m: &Mob, id: &str) -> bool {
    let s = slot_for(id);
    let cur = m.equip[s].as_ref().map(|i| i.id.clone()).unwrap_or_default();
    let (a, b) = (loved(id) || id == "crossbow", !cur.is_empty() && (loved(&cur) || cur == "crossbow"));
    if a && !b { return true; }
    if !a && b { return false; }
    if !m.baby && id != "crossbow" && cur == "crossbow" { return false; }
    if cur.is_empty() { return true; }
    if s == 0 { return super::goals::weapon_damage(id) > super::goals::weapon_damage(&cur); }
    super::armor_of(id).0 > super::armor_of(&cur).0
}
/// Mob.equipItemIfPossible: the item in its slot when it may replace the current one (the old one dropped by its drop chance), the drop
/// guaranteed and the mob persistent (setItemSlotAndDropWhenKilled). The rest returns the item.
fn equip_if_possible(srv: &mut Server, m: &mut Mob, it: Item) -> Option<Item> {
    if !can_replace(m, &it.id) { return Some(it); }
    let s = slot_for(&it.id);
    if let Some(old) = m.equip[s].take() { let f = m.drop_chance[s]; if m.rng.next_float() - 0.1 < f { srv.spawn_at_item(m, old, 0.0); } }
    m.equip[s] = Some(it.with(1)); m.drop_chance[s] = 2.0; m.persistent = true; m.dirty.equip = true;
    None
}
fn put_in_inventory(srv: &mut Server, m: &mut Mob, it: Item) {
    let rest = inv_add(srv, m, it).unwrap_or_else(|| Item::new("air", 0));
    let at = super::goals::land_random_pos(srv, m, 4, 2).unwrap_or(m.pos);
    throw_toward(srv, m, vec![rest], at);
}
fn throw_toward(srv: &mut Server, m: &Mob, list: Vec<Item>, at: [f64; 3]) {
    if list.is_empty() { return; }
    srv.ents.ev.push(super::track::Ev::Swing(m.id));
    for it in list {
        // BehaviorUtils.throwItem: an ItemEntity even for an empty stack (its draws, then it is discarded)
        if it.n == 0 { let r = &mut srv.s.rt.random; let _ = r.next_double(); let _ = r.next_double(); let _ = r.next_double(); let _ = r.next_double(); let _ = r.next_double(); continue; }
        srv.villager_throw(m, it, [at[0], at[1] + 1.0, at[2]], [0.3f32 as f64; 3], 0.3);
    }
}
fn throw_items(srv: &mut Server, m: &mut Mob, br: &Brain, list: Vec<Item>) {
    let at = match br.get_entity(Mem::NearestVisiblePlayer).and_then(|p| srv.liv(p)) { Some(p) => p.pos, None => super::goals::land_random_pos(srv, m, 4, 2).unwrap_or(m.pos) };
    throw_toward(srv, m, list, at);
}
/// PiglinAi.getBarterResponseItems: the piglin_bartering table with THIS_ENTITY (on its random sequence, else the level's random).
pub fn barter_items(srv: &mut Server, m: &Mob) -> Vec<Item> {
    let d = srv.d.clone();
    let mut x = super::super::loot::Ctx::new(&d);
    x.origin = m.pos;
    x.this = Some(super::super::loot::EntInfo { ty: m.kind.name().into(), on_fire: m.on_fire(), mainhand: m.equip[0].clone() });
    let mut level = std::mem::replace(&mut srv.s.rt.random, crate::jrand::JRandom::new(0));
    let v = super::super::loot::roll("gameplay/piglin_bartering", &x, &mut srv.saved.seqs, &mut level);
    srv.s.rt.random = level;
    v
}
/// PiglinAi.stopHoldingOffHandItem.
pub fn stop_holding_offhand(srv: &mut Server, m: &mut Mob, br: &mut Brain, barter: bool) {
    let Some(it) = m.equip[1].take() else { return };
    m.dirty.equip = true;
    if !m.baby {
        let cur = it.id == "gold_ingot";
        if barter && cur { let l = barter_items(srv, m); throw_items(srv, m, br, l); }
        else if !cur { if let Some(r) = equip_if_possible(srv, m, it) { put_in_inventory(srv, m, r); } }
    } else if let Some(r) = equip_if_possible(srv, m, it) {
        let main = m.equip[0].take();
        if let Some(mi) = main { if loved(&mi.id) { put_in_inventory(srv, m, mi); } else { throw_items(srv, m, br, vec![mi]); } } else { throw_items(srv, m, br, vec![Item::new("air", 0)]); }
        m.equip[0] = Some(r); m.drop_chance[0] = 2.0; m.persistent = true;
    }
}
/// PiglinAi.cancelAdmiring.
pub fn cancel_admiring(srv: &mut Server, m: &mut Mob, br: &mut Brain) {
    if br.has(Mem::AdmiringItem) { if let Some(it) = m.equip[1].take() { srv.spawn_at_item(m, it, 0.0); m.dirty.equip = true; } }
}
/// PiglinAi.holdInOffhand (Piglin.holdInOffHand: a gold ingot is a guaranteed drop; anything else also makes the piglin persistent).
fn hold_in_offhand(srv: &mut Server, m: &mut Mob, it: Item) {
    if let Some(old) = m.equip[1].take() { srv.spawn_at_item(m, old, 0.0); }
    if it.id != "gold_ingot" { m.persistent = true; }
    m.equip[1] = Some(it); m.drop_chance[1] = 2.0; m.dirty.equip = true;
}
/// PiglinAi.pickUpItem for an item entity `id` holding `it`.
fn pick_up(srv: &mut Server, m: &mut Mob, br: &mut Brain, id: u32, it: Item) {
    br.erase(Mem::WalkTarget); m.nav.stop();
    let one = if it.id == "gold_nugget" { srv.take_item_entity(id, it.n); it } else { srv.take_item_entity(id, 1); it.with(1) };
    if loved(&one.id) { br.erase(Mem::TimeTryingToReachAdmireItem); hold_in_offhand(srv, m, one); br.put_expiry(Mem::AdmiringItem, MemVal::Bool(true), 119); }
    else if food(&one.id) && !br.has(Mem::AteRecently) { br.put_expiry(Mem::AteRecently, MemVal::Bool(true), 200); }
    else if let Some(r) = equip_if_possible(srv, m, one) { put_in_inventory(srv, m, r); }
}

impl Server {
    pub fn rule_on(&self, k: &str) -> bool { self.rules.get(k).map_or(false, |v| v == "true") }
    /// Piglin.finalizeSpawn's own part (before Mob's): the baby or weapon roll unless STRUCTURE, initMemories, the golden armour, the
    /// enchantment rolls.
    pub(super) fn piglin_finalize(&mut self, m: &mut Mob, reason: &str) {
        if reason != "structure" {
            if self.s.rt.random.next_float() < 0.2 { self.set_baby(m, true); piglin_set_baby(m, true); }
            else { let w = if (m.rng.next_float() as f64) < 0.5 { "crossbow" } else { "golden_sword" }; m.equip[0] = Some(Item::new(w, 1)); m.dirty.equip = true; }
        }
        let t = sample(self, 600, 2400);
        if let Some(b) = m.brain.as_mut() { b.put_expiry(Mem::HuntedRecently, MemVal::Bool(true), t); }
        if !m.baby {
            for (s, id) in [(5usize, "golden_helmet"), (4, "golden_chestplate"), (3, "golden_leggings"), (2, "golden_boots")] {
                if self.s.rt.random.next_float() < 0.1 { m.equip[s] = Some(Item::new(id, 1)); m.dirty.equip = true; }
            }
        }
        let (_, special) = self.local_difficulty();
        self.enchant_equipment(m, special);
    }
    /// PiglinBrute.finalizeSpawn's own part: HOME at its cell, the golden axe.
    pub(super) fn brute_finalize(&mut self, m: &mut Mob) {
        let c = m.cell();
        let dim = if self.s.fl.nether { 1 } else { 0 };
        if let Some(b) = m.brain.as_mut() { b.put(Mem::Home, MemVal::Global(GPos { dim, pos: c })); }
        m.equip[0] = Some(Item::new("golden_axe", 1)); m.dirty.equip = true;
    }
    /// Mob.aiStep's pickup for the piglin: the item entities meeting the box inflated (1, 0, 1), past their delay, that it wants.
    pub fn piglin_pickup(&mut self, m: &mut Mob) {
        if m.kind != Kind::Piglin || !m.can_pick_up || !m.alive() || !self.rule("mobGriefing") { return; }
        let Some(mut br) = m.brain.take() else { return };
        let b = m.bb();
        let q = [b[0] - 1.0, b[1], b[2] - 1.0, b[3] + 1.0, b[4], b[5] + 1.0];
        let ids: Vec<u32> = self.s.fl.items.iter().filter(|e| e.n > 0 && e.delay == 0 && super::meets(&super::bb_of(e.pos, 0.25, 0.25), &q)).map(|e| e.id).collect();
        for id in ids {
            let Some(e) = self.s.fl.items.iter().find(|e| e.id == id && e.n > 0) else { continue };
            let it = self.ent_items.get(&id).map_or_else(|| Item::new(&e.item, e.n), |t| t.with(e.n));
            if !wants(self, m, &br, &it.id) { continue; }
            pick_up(self, m, &mut br, id, it);
        }
        m.brain = Some(br);
    }
    /// Piglin.mobInteract -> PiglinAi.mobInteract: an adult that is not admiring takes one gold ingot into its off hand. True when used.
    pub fn piglin_interact(&mut self, pi: usize, m: &mut Mob, slot: usize) -> bool {
        let held = self.players[pi].inv[slot].as_ref().map(|i| i.id.clone()).unwrap_or_default();
        let Some(mut br) = m.brain.take() else { return false };
        let ok = !br.has(Mem::AdmiringDisabled) && !br.has(Mem::AdmiringItem) && !m.baby && held == "gold_ingot";
        if ok {
            let one = self.players[pi].inv[slot].as_ref().map(|i| i.with(1));
            if self.players[pi].gm != 1 { self.consume_hand(pi, slot, 1); }
            if let Some(it) = one { hold_in_offhand(self, m, it); }
            br.put_expiry(Mem::AdmiringItem, MemVal::Bool(true), 119);
            br.erase(Mem::WalkTarget); m.nav.stop();
        }
        m.brain = Some(br);
        ok
    }
    /// PiglinAi.angerNearbyPiglins(player, onlyIfSeen): the idle piglins within 16 of the player (seen, if asked) turn on them.
    pub fn anger_nearby_piglins(&mut self, pi: usize, only_seen: bool) {
        let b = self.player_liv(pi).bb();
        let q = [b[0] - 16.0, b[1] - 16.0, b[2] - 16.0, b[3] + 16.0, b[4] + 16.0, b[5] + 16.0];
        let pl = self.player_liv(pi);
        for l in self.entities_in(q, None) {
            if l.kind != Some(Kind::Piglin) { continue; }
            let Some(&i) = self.ents.ix.get(&l.id) else { continue };
            let Some(mut m) = self.ents.mobs[i].take() else { continue };
            if let Some(mut br) = m.brain.take() {
                if br.is_active(Act::Idle) && (!only_seen || (br.has(Mem::NearestVisibleLivingEntities) && sensor::visible_contains(self, &mut m, &mut br, pl.id))) {
                    let t = if self.rule_on("universalAnger") { br.get_entity(Mem::NearestVisibleAttackablePlayer).and_then(|p| self.liv(p)).unwrap_or(pl) } else { pl };
                    set_anger_target(self, &mut m, &mut br, &t);
                }
                m.brain = Some(br);
            }
            self.ents.mobs[i] = Some(m);
        }
    }
}

// ---- sensors ----
/// PiglinSpecificSensor.
#[derive(Clone, Debug)]
struct Specific;
impl SensorImpl for Specific {
    fn name(&self) -> &'static str { "piglin_specific_sensor" }
    fn requires(&self) -> Vec<Mem> { vec![Mem::NearestVisibleLivingEntities, Mem::NearestLivingEntities, Mem::NearestVisibleNemesis, Mem::NearestTargetablePlayerNotWearingGold,
        Mem::NearestPlayerHoldingWantedItem, Mem::NearestVisibleHuntableHoglin, Mem::NearestVisibleBabyHoglin, Mem::NearestVisibleAdultPiglins, Mem::NearbyAdultPiglins,
        Mem::VisibleAdultPiglinCount, Mem::VisibleAdultHoglinCount, Mem::NearestRepellent] }
    fn do_tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) {
        br.set(Mem::NearestRepellent, find_repellent(srv, m.cell(), |s, p| repellent_block(s, p)).map(MemVal::Pos));
        let (mut nemesis, mut huntable, mut baby_hoglin, mut baby_piglin, mut zombified, mut no_gold, mut holding) = (None, None, None, None, None, None, None);
        let mut hoglins = 0;
        let mut adults = vec![];
        for id in sensor::visible_find_all(srv, m, br, &mut |_, _, _| true) {
            let Some(l) = srv.liv(id) else { continue };
            match l.kind {
                Some(Kind::Hoglin) => {
                    if l.baby && baby_hoglin.is_none() { baby_hoglin = Some(id); }
                    else if !l.baby { hoglins += 1; if huntable.is_none() && srv.ents.get(id).map_or(false, |h| !get(h, |n| n.cannot_be_hunted, false)) { huntable = Some(id); } }
                }
                Some(Kind::PiglinBrute) => adults.push(id),
                Some(Kind::Piglin) => { if l.baby && baby_piglin.is_none() { baby_piglin = Some(id); } else if !l.baby { adults.push(id); } }
                None => {
                    if no_gold.is_none() && !wearing_gold(srv, &l) && srv.can_attack_liv(&l) { no_gold = Some(id); }
                    if holding.is_none() && !l.spectator && player_holding_loved(srv, &l) { holding = Some(id); }
                }
                k => {
                    if nemesis.is_none() && matches!(k, Some(Kind::WitherSkeleton) | Some(Kind::Wither)) { nemesis = Some(id); }
                    else if zombified.is_none() && is_zombified(k) { zombified = Some(id); }
                }
            }
        }
        let _ = baby_piglin;
        let nearby: Vec<i32> = entities(br, Mem::NearestLivingEntities).into_iter().filter(|id| srv.liv(*id).map_or(false, |l| adult_piglin(&l))).collect();
        let e = |v: Option<i32>| v.map(MemVal::Entity);
        br.set(Mem::NearestVisibleNemesis, e(nemesis)); br.set(Mem::NearestVisibleHuntableHoglin, e(huntable)); br.set(Mem::NearestVisibleBabyHoglin, e(baby_hoglin));
        br.set(Mem::NearestVisibleZombified, e(zombified)); br.set(Mem::NearestTargetablePlayerNotWearingGold, e(no_gold)); br.set(Mem::NearestPlayerHoldingWantedItem, e(holding));
        br.put(Mem::NearbyAdultPiglins, MemVal::Entities(nearby));
        let n = adults.len() as i32;
        br.put(Mem::NearestVisibleAdultPiglins, MemVal::Entities(adults));
        br.put(Mem::VisibleAdultPiglinCount, MemVal::Int(n)); br.put(Mem::VisibleAdultHoglinCount, MemVal::Int(hoglins));
    }
}
/// PiglinBruteSpecificSensor.
#[derive(Clone, Debug)]
struct BruteSpecific;
impl SensorImpl for BruteSpecific {
    fn name(&self) -> &'static str { "piglin_brute_specific_sensor" }
    fn requires(&self) -> Vec<Mem> { vec![Mem::NearestVisibleLivingEntities, Mem::NearestVisibleNemesis, Mem::NearbyAdultPiglins] }
    fn do_tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) {
        let nem = sensor::visible_find_closest(srv, m, br, &mut |_, _, l| matches!(l.kind, Some(Kind::WitherSkeleton) | Some(Kind::Wither)));
        let nearby: Vec<i32> = entities(br, Mem::NearestLivingEntities).into_iter().filter(|id| srv.liv(*id).map_or(false, |l| adult_piglin(&l))).collect();
        br.set(Mem::NearestVisibleNemesis, nem.map(MemVal::Entity));
        br.put(Mem::NearbyAdultPiglins, MemVal::Entities(nearby));
    }
}
/// BlockPos.findClosestMatch(pos, 8, 4, pred): the cells by growing Manhattan shells (BlockPos.withinManhattan order), the first match.
pub fn find_repellent(srv: &Server, c: [i32; 3], pred: impl Fn(&Server, [i32; 3]) -> bool) -> Option<[i32; 3]> {
    // withinManhattan(pos, 8, 4, 8): by distance d = |x| + |y| + |z| ascending; inside a shell x from -min(d, 8) up, y alternating
    // 0, +1, -1 ...; z = +-(d - |x| - |y|) (positive first)
    for d in 0..=20i32 {
        for x in -(d.min(8))..=d.min(8) {
            let ry = (d - x.abs()).min(4);
            let mut ys: Vec<i32> = vec![0];
            for k in 1..=ry { ys.push(k); ys.push(-k); }
            for y in ys {
                let rz = d - x.abs() - y.abs();
                if rz < 0 || rz > 8 { continue; }
                for z in if rz == 0 { vec![0] } else { vec![rz, -rz] } {
                    let p = [c[0] + x, c[1] + y, c[2] + z];
                    if pred(srv, p) { return Some(p); }
                }
            }
        }
    }
    None
}
/// NearestItemSensor with Piglin.wantsToPickUp (the brain's view of the piglin).
#[derive(Clone, Debug)]
struct Items;
impl SensorImpl for Items {
    fn name(&self) -> &'static str { "nearest_items" }
    fn requires(&self) -> Vec<Mem> { vec![Mem::NearestVisibleWantedItem] }
    fn do_tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) {
        let b = m.bb();
        let q = [b[0] - 32.0, b[1] - 16.0, b[2] - 32.0, b[3] + 32.0, b[4] + 16.0, b[5] + 32.0];
        let mut v: Vec<(u32, String, [f64; 3])> = srv.s.fl.items.iter().filter(|e| e.n > 0 && super::meets(&super::bb_of(e.pos, 0.25, 0.25), &q)).map(|e| (e.id, e.item.clone(), e.pos)).collect();
        v.sort_by(|a, c| dist2(a.2, m.pos).total_cmp(&dist2(c.2, m.pos)));
        let eye = [m.pos[0], m.eye_y(), m.pos[2]];
        let found = v.into_iter().find(|(_, it, p)| wants(srv, m, br, it) && dist2(*p, m.pos) < 1024.0 && {
            let e = [p[0], p[1] + 0.2125f32 as f64, p[2]];
            dist2(e, eye).sqrt() <= 128.0 && super::clip(&srv.s, eye, e).is_none()
        });
        br.set(Mem::NearestVisibleWantedItem, found.map(|f| MemVal::Item(f.0)));
    }
}

// ---- behaviours ----
/// BehaviorBuilder.triggerIf(predicate, inner).
#[derive(Clone, Debug)]
struct If { pred: fn(&Server, &Mob, &Brain) -> bool, inner: Box<dyn Trigger> }
impl Trigger for If {
    fn name(&self) -> &'static str { self.inner.name() }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) -> bool { (self.pred)(srv, m, br) && self.inner.trigger(srv, m, br, t) }
}
/// BehaviorBuilder.triggerIf(e -> true).
#[derive(Clone, Debug)]
struct Pass;
impl Trigger for Pass { fn name(&self) -> &'static str { "triggerIf" } fn trigger(&mut self, _: &mut Server, _: &mut Mob, _: &mut Brain, _: i64) -> bool { true } }
/// CopyMemoryWithExpiry with a predicate that reads the brain; `ticker`: SetEntityLookTargetSometimes.Ticker (min, max, ticks left).
#[derive(Clone, Debug)]
struct CopyIf { pred: fn(&Server, &Mob, &Brain) -> bool, from: Mem, to: Mem, min: i32, max: i32, ticker: Option<(i32, i32, i32)> }
impl Trigger for CopyIf {
    fn name(&self) -> &'static str { "CopyMemoryWithExpiry" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(self.from, Present), (self.to, Absent)]) { return false; }
        if !(self.pred)(srv, m, br) { return false; }
        if let Some((a, b, left)) = self.ticker.as_mut() {
            if *left == 0 { *left = srv.s.rt.random.next_int_between_inclusive(*a, *b); } else { *left -= 1; return false; }
        }
        let Some(v) = br.get(self.from).cloned() else { return false };
        let ttl = sample(srv, self.min, self.max);
        br.put_expiry(self.to, v, ttl);
        true
    }
}
/// EraseMemoryIf.
#[derive(Clone, Debug)]
struct EraseIf { pred: fn(&Server, &Mob, &Brain) -> bool, mem: Mem }
impl Trigger for EraseIf {
    fn name(&self) -> &'static str { "EraseMemoryIf" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.has(self.mem) || !(self.pred)(srv, m, br) { return false; }
        br.erase(self.mem); true
    }
}
/// SetEntityLookTarget.create(isPlayerHoldingLovedItem, max).
#[derive(Clone, Debug)]
struct LookLoved { max: f32 }
impl Trigger for LookLoved {
    fn name(&self) -> &'static str { "SetEntityLookTarget" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::LookTarget, Absent), (Mem::NearestVisibleLivingEntities, Present)]) { return false; }
        let k = (self.max * self.max) as f64;
        let Some(id) = sensor::visible_find_closest(srv, m, br, &mut |s, m, l| player_holding_loved(s, l) && dist2(l.pos, m.pos) <= k) else { return false };
        br.put(Mem::LookTarget, MemVal::Look(Tracker::Entity { id, eye: true }));
        true
    }
}
/// StopHoldingItemIfNoLongerAdmiring.
#[derive(Clone, Debug)]
struct StopHolding;
impl Trigger for StopHolding {
    fn name(&self) -> &'static str { "StopHoldingItemIfNoLongerAdmiring" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if br.has(Mem::AdmiringItem) || m.kind != Kind::Piglin { return false; }
        if offhand(m).map_or(true, |i| i.id == "shield") { return false; }
        stop_holding_offhand(srv, m, br, true); true
    }
}
/// StartAdmiringItemIfSeen(119).
#[derive(Clone, Debug)]
struct StartAdmiring;
impl Trigger for StartAdmiring {
    fn name(&self) -> &'static str { "StartAdmiringItemIfSeen" }
    fn trigger(&mut self, srv: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::NearestVisibleWantedItem, Present), (Mem::AdmiringItem, Absent), (Mem::AdmiringDisabled, Absent), (Mem::DisableWalkToAdmireItem, Absent)]) { return false; }
        let Some(MemVal::Item(id)) = br.get(Mem::NearestVisibleWantedItem).cloned() else { return false };
        let ok = srv.s.fl.items.iter().find(|e| e.id == id).map_or(false, |e| loved(&e.item));
        if ok { br.put_expiry(Mem::AdmiringItem, MemVal::Bool(true), 119); }
        ok
    }
}
/// StartCelebratingIfTargetDead(300, wantsToDance).
#[derive(Clone, Debug)]
struct StartCelebrating;
impl Trigger for StartCelebrating {
    fn name(&self) -> &'static str { "StartCelebratingIfTargetDead" }
    fn trigger(&mut self, srv: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::AttackTarget, Present), (Mem::CelebrateLocation, Absent)]) { return false; }
        let Some(l) = br.get_entity(Mem::AttackTarget).and_then(|t| srv.liv(t)) else { return false };
        if l.alive { return false; }
        // wantsToDance: a hoglin and RandomSource.create(gameTime).nextFloat() < 0.1
        if l.kind == Some(Kind::Hoglin) && crate::jrand::JRandom::new(srv.game_time()).next_float() < 0.1 { br.put_expiry(Mem::Dancing, MemVal::Bool(true), 300); }
        br.put_expiry(Mem::CelebrateLocation, MemVal::Pos(super::brain::containing(l.pos)), 300);
        if l.player.is_none() || srv.rule("forgiveDeadPlayers") { br.erase(Mem::AttackTarget); br.erase(Mem::AngryAt); }
        true
    }
}
/// StopBeingAngryIfTargetDead.
#[derive(Clone, Debug)]
struct StopBeingAngry;
impl Trigger for StopBeingAngry {
    fn name(&self) -> &'static str { "StopBeingAngryIfTargetDead" }
    fn trigger(&mut self, srv: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) -> bool {
        let Some(a) = br.get_entity(Mem::AngryAt) else { return false };
        if let Some(l) = srv.liv(a) { if !l.alive && (l.player.is_none() || srv.rule("forgiveDeadPlayers")) { br.erase(Mem::AngryAt); } }
        true
    }
}
/// StartHuntingHoglin.
#[derive(Clone, Debug)]
struct HuntHoglin;
impl Trigger for HuntHoglin {
    fn name(&self) -> &'static str { "StartHuntingHoglin" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::NearestVisibleHuntableHoglin, Present), (Mem::AngryAt, Absent), (Mem::HuntedRecently, Absent)]) { return false; }
        let adults = br.has(Mem::NearestVisibleAdultPiglins).then(|| entities(br, Mem::NearestVisibleAdultPiglins));
        if m.baby || adults.is_some() { return false; }
        let Some(h) = br.get_entity(Mem::NearestVisibleHuntableHoglin).and_then(|h| srv.liv(h)) else { return false };
        set_anger_target(srv, m, br, &h);
        dont_hunt(srv, br);
        broadcast_anger(srv, m, br, &h);
        true
    }
}
/// GoToWantedItem(isNotHoldingLovedItemInOffHand, f, true, i).
#[derive(Clone, Debug)]
struct GoToWanted { speed: f32, max: i32 }
impl Trigger for GoToWanted {
    fn name(&self) -> &'static str { "GoToWantedItem" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::NearestVisibleWantedItem, Present)]) || br.has(Mem::ItemPickupCooldownTicks) || !not_holding_loved_offhand(m) { return false; }
        let Some(MemVal::Item(id)) = br.get(Mem::NearestVisibleWantedItem).cloned() else { return false };
        let Some(p) = srv.s.fl.items.iter().find(|e| e.id == id).map(|e| e.pos) else { return false };
        if !(dist2(p, m.pos) < (self.max * self.max) as f64) { return false; }
        br.put(Mem::LookTarget, MemVal::Look(Tracker::Item { id, eye: true }));
        br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget { target: Tracker::Item { id, eye: false }, speed: self.speed, close: 0 }));
        true
    }
}
/// StopAdmiringIfItemTooFarAway(i).
#[derive(Clone, Debug)]
struct StopAdmiringFar { max: i32 }
impl Trigger for StopAdmiringFar {
    fn name(&self) -> &'static str { "StopAdmiringIfItemTooFarAway" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.has(Mem::AdmiringItem) || offhand(m).is_some() { return false; }
        let near = match br.get(Mem::NearestVisibleWantedItem) { Some(MemVal::Item(id)) => { let id = *id; srv.s.fl.items.iter().find(|e| e.id == id).map_or(false, |e| dist2(e.pos, m.pos) < (self.max * self.max) as f64) } _ => false };
        if near { return false; }
        br.erase(Mem::AdmiringItem); true
    }
}
/// StopAdmiringIfTiredOfTryingToReachItem(i, j).
#[derive(Clone, Debug)]
struct StopAdmiringTired { i: i32, j: i32 }
impl Trigger for StopAdmiringTired {
    fn name(&self) -> &'static str { "StopAdmiringIfTiredOfTryingToReachItem" }
    fn trigger(&mut self, _: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::AdmiringItem, Present), (Mem::NearestVisibleWantedItem, Present)]) || offhand(m).is_some() { return false; }
        match br.get(Mem::TimeTryingToReachAdmireItem) {
            Some(MemVal::Int(k)) => {
                let k = *k;
                if k > self.i { br.erase(Mem::AdmiringItem); br.erase(Mem::TimeTryingToReachAdmireItem); br.put_expiry(Mem::DisableWalkToAdmireItem, MemVal::Bool(true), self.j as i64); }
                else { br.put(Mem::TimeTryingToReachAdmireItem, MemVal::Int(k + 1)); }
            }
            _ => br.put(Mem::TimeTryingToReachAdmireItem, MemVal::Int(0)),
        }
        true
    }
}
/// StopAttackingIfTargetInvalid with isNearestValidAttackTarget (the piglin's or the brute's finder).
#[derive(Clone, Debug)]
struct StopAttackingInvalid;
impl Trigger for StopAttackingInvalid {
    fn name(&self) -> &'static str { "StopAttackingIfTargetInvalid" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::AttackTarget, Present), (Mem::CantReachWalkTargetSince, Registered)]) { return false; }
        let Some(id) = br.get_entity(Mem::AttackTarget) else { return false };
        let since = if let Some(MemVal::Long(l)) = br.get(Mem::CantReachWalkTargetSince) { Some(*l) } else { None };
        let ok = match srv.liv(id) {
            Some(l) => {
                let nearest = if m.kind == Kind::Piglin { find_target(srv, m, br) } else { brute_target(srv, m, br) };
                srv.can_attack_liv(&l) && !since.map_or(false, |s| srv.game_time() - s > 200) && l.alive && nearest == Some(id)
            }
            None => false,
        };
        if !ok { br.erase(Mem::AttackTarget); }
        true
    }
}
/// RememberIfHoglinWasKilled.
#[derive(Clone, Debug)]
struct RememberHoglinKilled;
impl Trigger for RememberHoglinKilled {
    fn name(&self) -> &'static str { "RememberIfHoglinWasKilled" }
    fn trigger(&mut self, srv: &mut Server, _: &mut Mob, br: &mut Brain, _: i64) -> bool {
        let Some(l) = br.get_entity(Mem::AttackTarget).and_then(|t| srv.liv(t)) else { return false };
        if l.kind == Some(Kind::Hoglin) && !l.alive { dont_hunt(srv, br); }
        true
    }
}
/// GoToTargetLocation.create(CELEBRATE_LOCATION, closeEnough, speed).
#[derive(Clone, Debug)]
struct GoToLocation { close: i32, speed: f32 }
impl Trigger for GoToLocation {
    fn name(&self) -> &'static str { "GoToTargetLocation" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::CelebrateLocation, Present), (Mem::AttackTarget, Absent), (Mem::WalkTarget, Absent)]) { return false; }
        let Some(MemVal::Pos(p)) = br.get(Mem::CelebrateLocation).cloned() else { return false };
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
/// Mount.create(speed).
#[derive(Clone, Debug)]
struct Mount { speed: f32 }
impl Trigger for Mount {
    fn name(&self) -> &'static str { "Mount" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        if !br.cond(&[(Mem::WalkTarget, Absent), (Mem::RideTarget, Present)]) || srv.vehicle_id(m.id).is_some() { return false; }
        let Some(r) = br.get_entity(Mem::RideTarget).and_then(|r| srv.liv(r)) else { return false };
        if dist2(r.pos, m.pos) < 1.0 {
            // Piglin.startRiding: a baby on a hoglin climbs to the top of up to three
            let mut v = r.id;
            if m.baby && r.kind == Some(Kind::Hoglin) { for _ in 0..2 { match srv.passengers_of(v).first() { Some(&p) => v = p, None => break } } }
            srv.start_riding(m.id, v, false);
        } else {
            br.put(Mem::LookTarget, MemVal::Look(Tracker::Entity { id: r.id, eye: true }));
            br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::entity(r.id, self.speed, 1)));
        }
        true
    }
}
/// DismountOrSkipMounting.create(i, wantsToStopRiding).
#[derive(Clone, Debug)]
struct Dismount { max: i32 }
impl Trigger for Dismount {
    fn name(&self) -> &'static str { "DismountOrSkipMounting" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool {
        let v = srv.vehicle_id(m.id).or_else(|| br.get_entity(Mem::RideTarget));
        let Some(v) = v else { return false };
        let ok = srv.liv(v).map_or(false, |l| l.alive && dist2(l.pos, m.pos) < (self.max * self.max) as f64);
        // wantsToStopRiding: not a baby mob, dead, either hurt recently, or a piglin that rides nothing
        let stop = match srv.ents.get(v) {
            Some(o) => !o.baby || !o.alive() || br.has(Mem::HurtBy) || o.brain.as_ref().map_or(false, |b| b.has(Mem::HurtBy)) || (o.kind == Kind::Piglin && srv.vehicle_id(o.id).is_none()),
            None => false,
        };
        if !ok || stop { srv.stop_riding(m.id); br.erase(Mem::RideTarget); return true; }
        false
    }
}
/// CrossbowAttack (a Behavior with timeout 1200): charge, hold, shoot.
#[derive(Clone, Debug)]
struct CrossbowAttack;
impl CrossbowAttack {
    fn ok(srv: &mut Server, m: &mut Mob, br: &Brain) -> bool {
        let Some(l) = br.get_entity(Mem::AttackTarget).and_then(|t| srv.liv(t)) else { return false };
        holding_crossbow(m) && srv.sees(m, &l) && dist2(m.pos, l.pos) < 225.0
    }
}
impl Task for CrossbowAttack {
    fn name(&self) -> &'static str { "CrossbowAttack" }
    fn extra(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) -> bool { CrossbowAttack::ok(srv, m, br) }
    fn still(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) -> bool { br.has(Mem::AttackTarget) && CrossbowAttack::ok(srv, m, br) }
    fn tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _: i64) {
        let Some(l) = br.get_entity(Mem::AttackTarget).and_then(|t| srv.liv(t)) else { return };
        br.put(Mem::LookTarget, MemVal::Look(Tracker::Entity { id: l.id, eye: true }));
        let n = super::nether::nv(m);
        match n.xbow_state {
            0 => { let s = st(m); s.xbow_state = 1; s.xbow_delay = 0; s.charging_xbow = true; m.dirty.own = true; }
            1 => {
                let s = st(m); s.xbow_delay += 1;
                if s.xbow_delay >= 25 { s.xbow_state = 2; s.xbow_charged = true; s.charging_xbow = false; m.dirty.own = true; let d = 20 + m.rng.next_int_b(20); st(m).xbow_delay = d; }
            }
            2 => { let s = st(m); s.xbow_delay -= 1; if s.xbow_delay == 0 { s.xbow_state = 3; } }
            _ => {
                // Piglin.performRangedAttack -> performCrossbowAttack(1.6): the shot, onCrossbowAttackPerformed
                srv.perform_ranged_attack(m, &l, 1.6);
                m.no_action = 0;
                let s = st(m); s.xbow_state = 0; s.xbow_charged = false;
            }
        }
    }
    fn stop(&mut self, _: &mut Server, m: &mut Mob, _: &mut Brain, _: i64) {
        if holding_crossbow(m) { let s = st(m); s.charging_xbow = false; s.xbow_charged = false; m.dirty.own = true; }
        let s = st(m); s.xbow_state = if s.xbow_state == 1 { 0 } else { s.xbow_state };
    }
}

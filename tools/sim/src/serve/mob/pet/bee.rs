//! Bee, BeehiveBlockEntity and BeehiveBlock (vanilla 1.21.1, unit U10):
//!   Bee: registerGoals in order (BeeAttackGoal 1.4, BeeEnterHiveGoal, BreedGoal, TemptGoal 1.25 with BEE_FOOD, BeePollinateGoal,
//!     FollowParentGoal 1.25, BeeLocateHiveGoal, BeeGoToHiveGoal, BeeGoToKnownFlowerGoal, BeeGrowCropGoal, BeeWanderGoal, FloatGoal;
//!     BeeHurtByOtherGoal (alerting bees that see the attacker), BeeBecomeAngryTargetGoal, ResetUniversalAngerTargetGoal(true)), the goals'
//!     constructor draws (travellingTicks: the level's random; remainingCooldownBeforeLocatingNewFlower: Mth.nextInt(random, 20, 60) after
//!     them), DATA_FLAGS_ID (2 rolling, 4 has stung, 8 has nectar), NeutralMob anger (20-39 s), doHurtTarget (sting: poison 10 s normal /
//!     18 s hard, hasStung, stopBeingAngry), tick (the nectar particles' draws, the roll), customServerAiStep (drowning after 20 ticks under
//!     water, the sting death draw from 1200 ticks, ticksWithoutNectarSinceExitingHive, updatePersistentAnger), aiStep (the cooldowns, rolling,
//!     the hive's validity every 20 ticks), wantsToEnterHive (night, rain, nectar or tired; no fire near the hive), pathfindRandomlyTowards
//!     (AirRandomPos), BeeLookControl, the Bee navigation (FlyingPathNavigation: fly.rs), FlyingMoveControl(20, true), the walk target value
//!     (air 10), jumpInLiquid (+0.01), the maluses, isFood (the flowers), breeding, the saved fields.
//!   BeehiveBlockEntity: the occupants (at most 3; Occupant.of keeps the bee and drops IGNORED_BEE_TAGS on release), addOccupant (the saved
//!     flower 1 in 2 from the level's random), serverTick (tickOccupants: ticksInHive past 2400 with nectar / 600 without, releaseOccupant at
//!     day and in the clear unless EMERGENCY, the front blocked; the flower 0.9, honey + 1 or 1 in 100 + 2 up to 5; the bee in front of the
//!     face; the work sound's draw), isFireNearby (setChanged's emergency release), emptyAllLivingFromHive (the player within 4: angry, or
//!     400 ticks out when sedated), CampfireBlock.isSmokeyPos.
//!   BeehiveBlock: useItemOn at honey 5 (shears: 3 honeycomb; glass bottle: a honey bottle; then without smoke angerNearbyBees and the
//!     emergency release, with smoke just the reset), playerDestroy (the release and angerNearbyBees unless Silk Touch).
//! Differences: the hive's occupants of a world's bee nests are not in the tile format
//! (a nest from the world starts empty); a creative player's hive item with its bees (playerWillDestroy) and explosions' release
//! (getDrops) are not modelled; the sting count of the target is not kept; BeeGrowCropGoal's pitcher crop is not a CropBlock (nothing, as
//! vanilla).
use super::super::goals::{self, Cond, Tgt, Want, G};
use super::super::path::Path;
use super::super::{Kind, Liv, Mob, Server, Src};
use super::{st, GP};
use std::collections::HashMap;

/// The bee's own state.
#[derive(Clone, Debug, Default)]
pub struct BeeSt {
    /// DATA_FLAGS_ID, rollAmount(O), timeSinceSting, ticksWithoutNectarSinceExitingHive, stayOutOfHiveCountdown, numCropsGrownSincePollination,
    /// remainingCooldownBeforeLocatingNewHive / Flower, savedFlowerPos, hivePos, underWaterTicks.
    pub flags: u8, pub roll: f32, pub roll_o: f32, pub since_sting: i32, pub no_nectar: i32, pub stay_out: i32, pub crops: i32,
    pub cd_hive: i32, pub cd_flower: i32, pub flower: Option<[i32; 3]>, pub hive: Option<[i32; 3]>, pub under_water: i32,
    /// BeePollinateGoal.pollinating (read by the navigation, the look control and wantsToEnterHive); BeeGoToHiveGoal.blacklistedTargets.
    pub pollinating: bool, pub blacklist: Vec<[i32; 3]>,
}
/// The hive (BeehiveBlockEntity): the stored bees (the bee, ticksInHive, minTicksInHive) and savedFlowerPos.
#[derive(Clone, Debug, Default)]
pub struct Hive { pub stored: Vec<(Box<Mob>, i32, i32)>, pub flower: Option<[i32; 3]> }
/// The hives by position.
pub type Hives = HashMap<[i32; 3], Hive>;
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Release { Honey, Released, Emergency }

pub const ROLL: u8 = 2; pub const STUNG: u8 = 4; pub const NECTAR: u8 = 8;
/// BlockTags.FLOWERS (the flower blocks; ItemTags.FLOWERS / BEE_FOOD are their items).
pub fn flower(id: &str) -> bool {
    super::bear::small_flower(id) || matches!(id, "sunflower" | "lilac" | "peony" | "rose_bush" | "pitcher_plant" | "flowering_azalea_leaves" | "flowering_azalea"
        | "mangrove_propagule" | "cherry_leaves" | "pink_petals" | "chorus_flower" | "spore_blossom")
}
pub const BEE_FOOD: &[&str] = &["dandelion", "poppy", "blue_orchid", "allium", "azure_bluet", "red_tulip", "orange_tulip", "white_tulip", "pink_tulip", "oxeye_daisy",
    "cornflower", "lily_of_the_valley", "wither_rose", "torchflower", "sunflower", "lilac", "peony", "rose_bush", "pitcher_plant", "flowering_azalea_leaves",
    "flowering_azalea", "mangrove_propagule", "cherry_leaves", "pink_petals", "chorus_flower", "spore_blossom"];
pub fn hive_block(n: &str) -> bool { n == "beehive" || n == "bee_nest" }
/// Level.isRaining.
pub fn raining(srv: &Server) -> bool { srv.s.rt.wx.is_raining() }
/// Level.isNight.
pub fn night(srv: &Server) -> bool { !srv.is_day() }

fn bs(m: &Mob) -> BeeSt { m.pet.as_ref().map(|p| p.bee.clone()).unwrap_or_default() }
fn bm(m: &mut Mob) -> &mut BeeSt { &mut st(m).bee }
pub fn flag(m: &Mob, f: u8) -> bool { m.pet.as_ref().map_or(false, |p| p.bee.flags & f != 0) }
fn set_flag(m: &mut Mob, f: u8, b: bool) { let p = bm(m); let n = if b { p.flags | f } else { p.flags & !f }; if n != p.flags { p.flags = n; m.dirty.own = true; } }
pub fn pollinating(m: &Mob) -> bool { m.pet.as_ref().map_or(false, |p| p.bee.pollinating) }
pub fn angry(m: &Mob) -> bool { m.own.anger_time > 0 }
pub fn hive_pos(m: &Mob) -> Option<[i32; 3]> { m.pet.as_ref().and_then(|p| p.bee.hive) }
pub fn flower_pos(m: &Mob) -> Option<[i32; 3]> { m.pet.as_ref().and_then(|p| p.bee.flower) }
/// Bee.setHasNectar (true resets ticksWithoutNectarSinceExitingHive).
pub fn set_nectar(m: &mut Mob, b: bool) { if b { bm(m).no_nectar = 0; } set_flag(m, NECTAR, b); }
/// Vec3i.closerThan(blockPosition, i).
fn closer(m: &Mob, p: [i32; 3], i: f64) -> bool { let c = m.cell(); let d = |k: usize| (p[k] - c[k]) as f64; d(0) * d(0) + d(1) * d(1) + d(2) * d(2) < i * i }
fn too_far(m: &Mob, p: [i32; 3]) -> bool { !closer(m, p, 32.0) }
fn manhattan(a: [i32; 3], b: [i32; 3]) -> i32 { (a[0] - b[0]).abs() + (a[1] - b[1]).abs() + (a[2] - b[2]).abs() }

/// The bee's goals (pet::GP::Bee).
#[derive(Clone, Debug)]
pub enum GB {
    /// BeeAttackGoal (MeleeAttackGoal 1.4 true while angry and not stung).
    Attack(Box<G>),
    EnterHive,
    /// BeeGoToHiveGoal: travellingTicks, ticksStuck, lastPath.
    GoToHive { travelling: i32, stuck: i32, last: Option<Path> },
    GoToFlower { travelling: i32 },
    /// BeePollinateGoal: successfulPollinatingTicks, lastSoundPlayedTick, hoverPos, pollinatingTicks.
    Pollinate { ok: i32, sound: i32, hover: Option<[f64; 3]>, ticks: i32 },
    GrowCrop, Wander, LocateHive,
    /// BeeHurtByOtherGoal (HurtByTargetGoal with setAlertOthers), BeeBecomeAngryTargetGoal (NearestAttackableTargetGoal<Player> 10, isAngryAt).
    HurtBy(Box<G>), Angry(Box<G>),
}
impl GB {
    pub fn flags(&self) -> u8 {
        use goals::{LOOK, MOVE, TARGET};
        match self { GB::Attack(_) => MOVE | LOOK, GB::GoToHive { .. } | GB::GoToFlower { .. } | GB::Pollinate { .. } | GB::Wander => MOVE, GB::HurtBy(_) | GB::Angry(_) => TARGET, _ => 0 }
    }
    pub fn every_tick(&self) -> bool { matches!(self, GB::Attack(_) | GB::Pollinate { .. }) }
}

/// Bee.registerGoals and the constructor (FlyingMoveControl(20, true), the maluses), then the field initialiser of the flower cooldown.
pub fn register(srv: &mut Server, m: &mut Mob) {
    use super::super::blocks::Pt;
    let fol = m.a.follow.value();
    let melee = G::Melee { speed: 1.4, unseen: true, path: None, pt: [0.0; 3], recalc: 0, attack: 0, last: i64::MIN / 2, raise: 0, zombie: false, spider: false, skeleton: false };
    let g = &mut m.goals;
    g.add(0, G::Pet(GP::Bee(GB::Attack(Box::new(melee)))));
    g.add(1, G::Pet(GP::Bee(GB::EnterHive)));
    g.add(2, G::Breed { speed: 1.0, partner: None, love: 0 });
    g.add(3, G::Tempt { speed: 1.25, items: BEE_FOOD, player: None, calm: 0, p: [0.0; 3], rot: [0.0; 2] });
    g.add(4, G::Pet(GP::Bee(GB::Pollinate { ok: 0, sound: 0, hover: None, ticks: 0 })));
    g.add(5, G::FollowParent { speed: 1.25, parent: None, recalc: 0 });
    g.add(5, G::Pet(GP::Bee(GB::LocateHive)));
    // BeeGoToHiveGoal / BeeGoToKnownFlowerGoal: travellingTicks = level.random.nextInt(10) (reset by start)
    let t1 = srv.s.rt.random.next_int_b(10);
    g.add(5, G::Pet(GP::Bee(GB::GoToHive { travelling: t1, stuck: 0, last: None })));
    let t2 = srv.s.rt.random.next_int_b(10);
    g.add(6, G::Pet(GP::Bee(GB::GoToFlower { travelling: t2 })));
    g.add(7, G::Pet(GP::Bee(GB::GrowCrop)));
    g.add(8, G::Pet(GP::Bee(GB::Wander)));
    g.add(9, G::Float);
    let tg = Tgt { must_see: true, unseen_memory: 60, ..Tgt::default() };
    m.targets.add(1, G::Pet(GP::Bee(GB::HurtBy(Box::new(G::HurtBy { t: tg.clone(), ts: 0, alert: false })))));
    m.targets.add(2, G::Pet(GP::Bee(GB::Angry(Box::new(G::Nearest { t: tg, want: Want::AngryPlayer, interval: goals::reduced(10), cond: Cond::combat(fol), target: None, spider: false })))));
    m.targets.add(3, G::Pet(GP::ResetAnger { ts: 0 }));
    for (t, v) in [(Pt::DangerFire, -1.0), (Pt::Water, -1.0), (Pt::WaterBorder, 16.0), (Pt::Cocoa, -1.0), (Pt::Fence, -1.0)] { m.malus[t as usize] = Some(v); }
    let c = 20 + m.rng.next_int_b(41);
    bm(m).cd_flower = c;
}

/// Bee.wantsToEnterHive.
fn wants_to_enter_hive(srv: &Server, m: &Mob) -> bool {
    let b = bs(m);
    if b.stay_out <= 0 && !b.pollinating && !flag(m, STUNG) && m.target.is_none() {
        let bl = b.no_nectar > 3600 || raining(srv) || night(srv) || flag(m, NECTAR);
        bl && !b.hive.map_or(false, |h| fire_nearby(srv, h))
    } else { false }
}
/// Bee.isHiveValid: a hive within 32 whose block entity is a beehive.
pub fn hive_valid(srv: &Server, m: &Mob) -> bool { match hive_pos(m) { Some(h) => !too_far(m, h) && hive_block(&srv.s.name(h[0], h[1], h[2])), None => false } }
/// Bee.isFlowerValid.
fn flower_valid(srv: &Server, p: [i32; 3]) -> bool { srv.s.blk(p[0], p[1], p[2]).is_some() && flower(&srv.s.name(p[0], p[1], p[2])) }
/// BeePollinateGoal.VALID_POLLINATION_BLOCKS.
fn pollinable(srv: &Server, p: [i32; 3]) -> bool {
    let Some(id) = srv.s.blk(p[0], p[1], p[2]) else { return false };
    if srv.d.prop_any(id, "waterlogged").as_deref() == Some("true") { return false; }
    let n = srv.d.block(id).name.as_str();
    if !flower(n) { return false; }
    n != "sunflower" || srv.d.prop_any(id, "half").as_deref() == Some("upper")
}
/// BeePollinateGoal.findNearestBlock(VALID_POLLINATION_BLOCKS, 5.0): the ring order of the loops.
pub fn find_flower(srv: &Server, m: &Mob) -> Option<[i32; 3]> {
    let b = m.cell();
    let d = 5.0f64;
    let step = |v: i32| if v > 0 { -v } else { 1 - v };
    let mut i = 0;
    while i as f64 <= d {
        let mut j = 0;
        while (j as f64) < d {
            let mut k = 0;
            while k <= j {
                let mut l = if k < j && k > -j { j } else { 0 };
                while l <= j {
                    let p = [b[0] + k, b[1] + i - 1, b[2] + l];
                    let q = |a: usize| (p[a] - b[a]) as f64;
                    if q(0) * q(0) + q(1) * q(1) + q(2) * q(2) < d * d && pollinable(srv, p) { return Some(p); }
                    l = step(l);
                }
                k = step(k);
            }
            j += 1;
        }
        i = step(i);
    }
    None
}

impl Server {
    /// Bee.pathfindRandomlyTowards.
    fn bee_path_randomly_towards(&mut self, m: &mut Mob, p: [i32; 3]) {
        let v = [p[0] as f64 + 0.5, p[1] as f64, p[2] as f64 + 0.5];
        let c = m.cell();
        let j = v[1] as i32 - c[1];
        let i = if j > 2 { 4 } else if j < -2 { -4 } else { 0 };
        let mm = manhattan(c, p);
        let (k, l) = if mm < 15 { (mm / 2, mm / 2) } else { (6, 8) };
        if let Some(w) = super::fly::air_pos_towards(self, m, k, l, i, v, (std::f64::consts::PI / 10.0) as f32 as f64) {
            m.nav.mult = 0.5;
            self.move_to_pos(m, w, 1.0);
        }
    }
}

pub fn can_use(srv: &mut Server, m: &mut Mob, g: &mut GB) -> bool {
    // BaseBeeGoal.canUse: canBeeUse() (with its draws and side effects) first, then !isAngry()
    let base = |m: &Mob| !angry(m);
    match g {
        GB::EnterHive | GB::GoToHive { .. } | GB::GoToFlower { .. } | GB::Pollinate { .. } | GB::GrowCrop | GB::LocateHive => bee_use(srv, m, g) && base(m),
        _ => bee_use(srv, m, g),
    }
}
fn bee_use(srv: &mut Server, m: &mut Mob, g: &mut GB) -> bool {
    match g {
        GB::Attack(x) => goals::goal_can_use(srv, m, x) && angry(m) && !flag(m, STUNG),
        GB::EnterHive => {
            let Some(h) = hive_pos(m) else { return false };
            if !wants_to_enter_hive(srv, m) { return false; }
            let c = [h[0] as f64 + 0.5, h[1] as f64 + 0.5, h[2] as f64 + 0.5];
            if !(super::super::dist2(c, m.pos) < 4.0) || !hive_block(&srv.s.name(h[0], h[1], h[2])) { return false; }
            if srv.ents.pet.hives.get(&h).map_or(0, |x| x.stored.len()) < 3 { return true; }
            bm(m).hive = None;
            false
        }
        GB::GoToHive { .. } => go_to_hive_ok(srv, m),
        GB::GoToFlower { .. } => go_to_flower_ok(srv, m),
        GB::Pollinate { .. } => {
            if bs(m).cd_flower > 0 || flag(m, NECTAR) || raining(srv) { return false; }
            match find_flower(srv, m) {
                Some(p) => { bm(m).flower = Some(p); srv.move_to_pos(m, [p[0] as f64 + 0.5, p[1] as f64 + 0.5, p[2] as f64 + 0.5], 1.2f32 as f64); true }
                None => { let c = 20 + m.rng.next_int_b(41); bm(m).cd_flower = c; false }
            }
        }
        GB::GrowCrop => grow_crop_ok(srv, m),
        GB::Wander => m.nav.is_done() && m.rng.next_int_b(10) == 0,
        GB::LocateHive => bs(m).cd_hive == 0 && hive_pos(m).is_none() && wants_to_enter_hive(srv, m),
        GB::HurtBy(x) => goals::goal_can_use(srv, m, x),
        GB::Angry(x) => angry(m) && !flag(m, STUNG) && goals::goal_can_use(srv, m, x),
    }
}
fn go_to_hive_ok(srv: &mut Server, m: &mut Mob) -> bool {
    let Some(h) = hive_pos(m) else { return false };
    wants_to_enter_hive(srv, m) && !reached(m, h) && hive_block(&srv.s.name(h[0], h[1], h[2]))
}
/// BeeGoToHiveGoal.hasReachedTarget.
fn reached(m: &Mob, p: [i32; 3]) -> bool { closer(m, p, 2.0) || m.nav.path.as_ref().map_or(false, |pa| pa.target == p && pa.reached && pa.is_done()) }
fn go_to_flower_ok(srv: &Server, m: &Mob) -> bool {
    let Some(f) = flower_pos(m) else { return false };
    bs(m).no_nectar > 2400 && flower_valid(srv, f) && !closer(m, f, 2.0)
}
fn grow_crop_ok(srv: &Server, m: &mut Mob) -> bool {
    if bs(m).crops >= 10 { return false; }
    if m.rng.next_float() < 0.3 { false } else { flag(m, NECTAR) && hive_valid(srv, m) }
}
pub fn can_continue(srv: &mut Server, m: &mut Mob, g: &mut GB) -> bool {
    match g {
        GB::Attack(x) => goals::goal_continue(srv, m, x) && angry(m) && !flag(m, STUNG),
        GB::EnterHive | GB::LocateHive => false,
        GB::GoToHive { .. } => go_to_hive_ok(srv, m) && !angry(m),
        GB::GoToFlower { .. } => go_to_flower_ok(srv, m) && !angry(m),
        GB::Pollinate { ok, .. } => {
            let go = if !bs(m).pollinating || flower_pos(m).is_none() || raining(srv) { false }
                else if *ok > 400 { m.rng.next_float() < 0.2 }
                else if m.tick_count % 20 == 0 && !flower_pos(m).map_or(false, |f| flower_valid(srv, f)) { bm(m).flower = None; false }
                else { true };
            go && !angry(m)
        }
        GB::GrowCrop => grow_crop_ok(srv, m) && !angry(m),
        GB::Wander => !m.nav.is_done(),
        GB::HurtBy(x) => angry(m) && goals::goal_continue(srv, m, x),
        GB::Angry(x) => {
            if angry(m) && !flag(m, STUNG) && m.target.is_some() { return goals::goal_continue(srv, m, x); }
            if let G::Nearest { t, .. } = &mut **x { t.target_mob = None; }
            false
        }
    }
}
pub fn start(srv: &mut Server, m: &mut Mob, g: &mut GB) {
    match g {
        GB::Attack(x) | GB::Angry(x) => goals::goal_start(srv, m, x),
        GB::HurtBy(x) => {
            goals::goal_start(srv, m, x);
            // HurtByTargetGoal.alertOthers with Bee's alertOther: the bees around that see the attacker take it
            let Some(who) = m.hurt_by.and_then(|h| srv.liv(h)) else { return };
            let d = m.a.follow.value();
            let c = m.pos;
            let b = [c[0] - d, c[1] - 10.0, c[2] - d, c[0] + 1.0 + d, c[1] + 1.0 + 10.0, c[2] + 1.0 + d];
            for l in srv.entities_in(b, Some(m.id)) {
                if l.kind != Some(Kind::Bee) { continue; }
                if srv.ents.get(l.id).map_or(true, |o| o.target.is_some()) { continue; }
                if !srv.sees(m, &who) { continue; }
                if let Some(o) = srv.ents.get_mut(l.id) { o.target = Some(who.id); }
            }
        }
        GB::EnterHive => { if let Some(h) = hive_pos(m) { srv.hive_add_occupant(h, m); } }
        GB::GoToHive { travelling, stuck, .. } => { *travelling = 0; *stuck = 0; }
        GB::GoToFlower { travelling } => *travelling = 0,
        GB::Pollinate { ok, sound, ticks, .. } => { *ok = 0; *ticks = 0; *sound = 0; bm(m).pollinating = true; bm(m).no_nectar = 0; }
        GB::Wander => {
            let Some(v) = wander_pos(srv, m) else { return };
            let p = srv.create_path(m, [v[0].floor() as i32, v[1].floor() as i32, v[2].floor() as i32], 1);
            srv.move_to_path(m, p, 1.0);
        }
        GB::LocateHive => {
            bm(m).cd_hive = 200;
            let c = m.cell();
            let mut list: Vec<[i32; 3]> = srv.s.rt.poi.get_in_range(&|t| t.is_bee_home(), c, 20, crate::poi::Occupancy::Any).map(|r| r.pos()).collect();
            list.retain(|p| srv.ents.pet.hives.get(p).map_or(0, |h| h.stored.len()) < 3 && hive_block(&srv.s.name(p[0], p[1], p[2])));
            list.sort_by(|a, b| crate::poi::dist_sqr(*a, c).total_cmp(&crate::poi::dist_sqr(*b, c)));
            if list.is_empty() { return; }
            let bl = bs(m).blacklist;
            if let Some(p) = list.iter().find(|p| !bl.contains(p)) { bm(m).hive = Some(*p); return; }
            bm(m).blacklist.clear();
            bm(m).hive = Some(list[0]);
        }
        GB::GrowCrop => {}
    }
}
pub fn stop(srv: &mut Server, m: &mut Mob, g: &mut GB) {
    match g {
        GB::Attack(x) | GB::HurtBy(x) | GB::Angry(x) => goals::goal_stop(srv, m, x),
        GB::GoToHive { travelling, stuck, .. } => { *travelling = 0; *stuck = 0; m.nav.stop(); m.nav.mult = 1.0; }
        GB::GoToFlower { travelling } => { *travelling = 0; m.nav.stop(); m.nav.mult = 1.0; }
        GB::Pollinate { ok, .. } => {
            if *ok > 400 { set_nectar(m, true); }
            bm(m).pollinating = false; m.nav.stop(); bm(m).cd_flower = 200;
        }
        _ => {}
    }
}
pub fn tick(srv: &mut Server, m: &mut Mob, g: &mut GB) {
    match g {
        GB::Attack(x) | GB::HurtBy(x) | GB::Angry(x) => goals::goal_tick(srv, m, x),
        GB::GoToHive { travelling, stuck, last } => {
            let Some(h) = hive_pos(m) else { return };
            *travelling += 1;
            let drop = |m: &mut Mob| { let b = bm(m); b.hive = None; b.cd_hive = 200; };
            let blacklist = |m: &mut Mob, h: [i32; 3]| { let b = bm(m); b.blacklist.push(h); while b.blacklist.len() > 3 { b.blacklist.remove(0); } };
            if *travelling > goals::reduced(600) { blacklist(m, h); drop(m); return; }
            if !m.nav.is_done() { return; }
            if !closer(m, h, 16.0) {
                if too_far(m, h) { drop(m); } else { srv.bee_path_randomly_towards(m, h); }
                return;
            }
            // pathfindDirectlyTowards: moveTo(x, y, z, 2, 1.0) with the multiplier 10
            m.nav.mult = 10.0;
            srv.move_to_reach(m, [h[0] as f64, h[1] as f64, h[2] as f64], 2, 1.0);
            let ok = m.nav.path.as_ref().map_or(false, |p| p.reached);
            if !ok { blacklist(m, h); drop(m); }
            else if last.as_ref().map_or(false, |l| m.nav.path.as_ref().map_or(false, |p| p.same_as(l))) {
                *stuck += 1;
                if *stuck > 60 { drop(m); *stuck = 0; }
            } else { *last = m.nav.path.clone(); }
        }
        GB::GoToFlower { travelling } => {
            let Some(f) = flower_pos(m) else { return };
            *travelling += 1;
            if *travelling > goals::reduced(600) { bm(m).flower = None; }
            else if m.nav.is_done() { if too_far(m, f) { bm(m).flower = None; } else { srv.bee_path_randomly_towards(m, f); } }
        }
        GB::Pollinate { ok, sound, hover, ticks } => {
            *ticks += 1;
            if *ticks > 600 { bm(m).flower = None; return; }
            let Some(f) = flower_pos(m) else { return };
            let v = [f[0] as f64 + 0.5, f[1] as f64 + 0.6f32 as f64, f[2] as f64 + 0.5];
            if super::super::dist2(v, m.pos).sqrt() > 1.0 { *hover = Some(v); goals::set_wanted(m, v, 0.35f32 as f64); return; }
            let hv = *hover.get_or_insert(v);
            let bl = super::super::dist2(m.pos, hv).sqrt() <= 0.1;
            let mut bl2 = true;
            if !bl && *ticks > 600 { bm(m).flower = None; return; }
            if bl {
                if m.rng.next_int_b(25) == 0 {
                    let a = (m.rng.next_float() * 2.0 - 1.0) * 0.33333334; let b = (m.rng.next_float() * 2.0 - 1.0) * 0.33333334;
                    *hover = Some([v[0] + a as f64, v[1], v[2] + b as f64]);
                    m.nav.stop();
                } else { bl2 = false; }
                goals::set_look_at(m, v, 10.0, 40.0);
            }
            if bl2 { if let Some(h) = *hover { goals::set_wanted(m, h, 0.35f32 as f64); } }
            *ok += 1;
            if m.rng.next_float() < 0.05 && *ok > *sound + 60 { *sound = *ok; }
        }
        GB::GrowCrop => { if m.rng.next_int_b(goals::reduced(30)) == 0 { for i in 1..=2 { grow_below(srv, m, i); } } }
        _ => {}
    }
}
/// BeeGrowCropGoal.tick for the block i below the bee (BEE_GROWABLES: crops, stems, sweet berries, cave vines).
fn grow_below(srv: &mut Server, m: &mut Mob, i: i32) {
    let c = m.cell();
    let p = [c[0], c[1] - i, c[2]];
    let Some(id) = srv.s.blk(p[0], p[1], p[2]) else { return };
    let name = srv.d.block(id).name.clone();
    let age: i32 = srv.d.prop_any(id, "age").and_then(|a| a.parse().ok()).unwrap_or(0);
    let set_age = |srv: &Server, a: i32| srv.d.state_of(&name, &[("age".to_string(), a.to_string())]);
    let next = match name.as_str() {
        "wheat" | "carrots" | "potatoes" => if age < 7 { set_age(srv, age + 1) } else { None },
        "beetroots" => if age < 3 { set_age(srv, age + 1) } else { None },
        "torchflower_crop" => if age < 1 { set_age(srv, age + 1) } else if age == 1 { srv.d.state_of("torchflower", &[]) } else { None },
        "melon_stem" | "pumpkin_stem" => if age < 7 { let mut pr = srv.d.props_of_state(id); for e in pr.iter_mut() { if e.0 == "age" { e.1 = (age + 1).to_string(); } } srv.d.state_of(&name, &pr) } else { None },
        "sweet_berry_bush" => if age < 3 { set_age(srv, age + 1) } else { None },
        "cave_vines" | "cave_vines_plant" => {
            // CaveVines.performBonemeal: berries on (flags 2); no crop counted
            let mut pr = srv.d.props_of_state(id); for e in pr.iter_mut() { if e.0 == "berries" { e.1 = "true".into(); } }
            if let Some(s2) = srv.d.state_of(&name, &pr) { crate::redstone::level_set(&mut srv.s, p, s2, 2); }
            None
        }
        _ => None,
    };
    if let Some(s2) = next {
        crate::redstone::level_set(&mut srv.s, p, s2, 3);
        bm(m).crops += 1;
    }
}
/// BeeWanderGoal.findPos: towards the hive when it is 22 or more away, else along the view (the old head rotation); HoverRandomPos, then
/// AirAndWaterRandomPos.
fn wander_pos(srv: &mut Server, m: &mut Mob) -> Option<[f64; 3]> {
    let v = match hive_pos(m) {
        Some(h) if hive_valid(srv, m) && !closer(m, h, 22.0) => {
            let d = [h[0] as f64 + 0.5 - m.pos[0], h[1] as f64 + 0.5 - m.pos[1], h[2] as f64 + 0.5 - m.pos[2]];
            let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            if l < 1.0E-4 { [0.0; 3] } else { [d[0] / l, d[1] / l, d[2] / l] }
        }
        _ => super::fly::view_vector(m.pitch_o, m.head_o),
    };
    let half = (std::f64::consts::PI / 2.0) as f32;
    super::fly::hover_pos(srv, m, 8, 7, v[0], v[2], half, 3, 1).or_else(|| super::fly::air_and_water_pos(srv, m, 8, 4, -2, v[0], v[2], half as f64))
}

/// CampfireBlock.isSmokeyPos: a lit campfire up to 5 below, or under the first block whose collision meets the virtual fence post.
pub fn smokey(srv: &Server, p: [i32; 3]) -> bool {
    let lit = |q: [i32; 3]| { let n = srv.s.name(q[0], q[1], q[2]); (n == "campfire" || n == "soul_campfire") && srv.s.blk(q[0], q[1], q[2]).and_then(|b| srv.d.prop_any(b, "lit")).as_deref() == Some("true") };
    for i in 1..=5 {
        let q = [p[0], p[1] - i, p[2]];
        if lit(q) { return true; }
        let id = srv.s.blk(q[0], q[1], q[2]).unwrap_or(srv.d.air);
        let post = [0.375, 0.0, 0.375, 0.625, 1.0, 0.625];
        if crate::fluid::coll(&srv.d, id).iter().any(|b| (0..3).all(|k| b[k] < post[k + 3] && b[k + 3] > post[k])) { return lit([q[0], q[1] - 1, q[2]]); }
    }
    false
}
/// BeehiveBlockEntity.isFireNearby: a fire block in the 3 x 3 x 3 around.
pub fn fire_nearby(srv: &Server, h: [i32; 3]) -> bool {
    for x in -1..=1 { for y in -1..=1 { for z in -1..=1 { if srv.s.name(h[0] + x, h[1] + y, h[2] + z) == "fire" { return true; } } } }
    false
}

impl Server {
    /// BeehiveBlockEntity.addOccupant (Bee.BeeEnterHiveGoal.start): the bee's data in, the hive's flower, the bee leaves the level; then
    /// setChanged's fire check.
    pub fn hive_add_occupant(&mut self, h: [i32; 3], m: &mut Mob) {
        let hv = self.ents.pet.hives.entry(h).or_default();
        if hv.stored.len() >= 3 { return; }
        let min = if flag(m, NECTAR) { 2400 } else { 600 };
        let mut c = m.clone(); c.nav.stop(); c.target = None;
        hv.stored.push((Box::new(c), 0, min));
        if let Some(f) = flower_pos(m) {
            let has = self.ents.pet.hives.get(&h).map_or(false, |x| x.flower.is_some());
            if !has || self.s.rt.random.next_bool() { if let Some(x) = self.ents.pet.hives.get_mut(&h) { x.flower = Some(f); } }
        }
        m.removed = true;
        self.hive_set_changed(h);
    }
    /// BeehiveBlockEntity.setChanged: a fire around releases every bee in an emergency.
    fn hive_set_changed(&mut self, h: [i32; 3]) { if fire_nearby(self, h) { self.hive_empty(h, None, Release::Emergency); } }
    /// BeehiveBlockEntity.serverTick: tickOccupants, then the work sound's draw.
    pub fn bee_hive_tick(&mut self, h: [i32; 3]) {
        if !hive_block(&self.s.name(h[0], h[1], h[2])) { self.ents.pet.hives.remove(&h); return; }
        let Some(mut hv) = self.ents.pet.hives.remove(&h) else { return };
        let (mut i, mut left) = (0, false);
        while i < hv.stored.len() {
            let t = hv.stored[i].1; hv.stored[i].1 += 1;
            if t > hv.stored[i].2 {
                let st = if flag(&hv.stored[i].0, NECTAR) { Release::Honey } else { Release::Released };
                let occ = hv.stored[i].clone();
                if self.release_occupant(h, &occ, st, hv.flower).is_some() { hv.stored.remove(i); left = true; continue; }
            }
            i += 1;
        }
        self.ents.pet.hives.insert(h, hv);
        // tickOccupants' setChanged: a fire around empties the hive
        if left { self.hive_set_changed(h); }
        let any = self.ents.pet.hives.get(&h).map_or(false, |x| !x.stored.is_empty());
        if any { let _ = self.s.rt.random.next_double(); }
    }
    /// BeehiveBlockEntity.releaseOccupant: the new bee's id when it left.
    fn release_occupant(&mut self, h: [i32; 3], occ: &(Box<Mob>, i32, i32), st: Release, flower: Option<[i32; 3]>) -> Option<i32> {
        if (night(self) || raining(self)) && st != Release::Emergency { return None; }
        let id = self.s.blk(h[0], h[1], h[2])?;
        let facing = self.d.prop_any(id, "facing").unwrap_or_else(|| "south".into());
        let dir = match facing.as_str() { "north" => [0, 0, -1], "south" => [0, 0, 1], "west" => [-1, 0, 0], _ => [1, 0, 0] };
        let front = [h[0] + dir[0], h[1], h[2] + dir[2]];
        let bl = !self.bf(front).empty;
        if bl && st != Release::Emergency { return None; }
        // Occupant.createEntity: a fresh bee loaded from the kept data (IGNORED_BEE_TAGS dropped), noGravity, the hive, setBeeReleaseData
        let old = &occ.0;
        let mut n = self.new_mob(Kind::Bee, old.pos, 0.0);
        n.hp = old.hp; n.a.max_health = old.a.max_health.clone(); n.persistent = old.persistent; n.fx = old.fx.clone();
        n.own.anger_time = old.own.anger_time; n.own.anger_target = old.own.anger_target; n.own.in_love = old.own.in_love; n.own.love_cause = old.own.love_cause;
        if old.own.age != 0 { self.set_age(&mut n, old.own.age); }
        { let ob = bs(old); let b = bm(&mut n); b.flags = ob.flags & (NECTAR | STUNG); b.flower = ob.flower; }
        st_mut(&mut n).no_gravity = true;
        bm(&mut n).hive = Some(h);
        let i = occ.1;
        let j = n.own.age;
        if j < 0 { let a = (j + i).min(0); self.set_age(&mut n, a); } else if j > 0 { let a = (j - i).max(0); self.set_age(&mut n, a); }
        n.own.in_love = (n.own.in_love - i).max(0);
        if let Some(f) = flower { if flower_pos(&n).is_none() && self.s.rt.random.next_float() < 0.9 { bm(&mut n).flower = Some(f); } }
        if st == Release::Honey {
            set_nectar(&mut n, false); bm(&mut n).crops = 0;
            let lvl: i32 = self.d.prop_any(id, "honey_level").and_then(|v| v.parse().ok()).unwrap_or(0);
            if lvl < 5 {
                let mut k = if self.s.rt.random.next_int_b(100) == 0 { 2 } else { 1 };
                if lvl + k > 5 { k -= 1; }
                self.set_props(h, &[("honey_level", (lvl + k).to_string())]);
            }
        }
        let d = if bl { 0.0 } else { 0.55 + (n.w / 2.0) as f64 };
        n.pos = [h[0] as f64 + 0.5 + d * dir[0] as f64, h[1] as f64 + 0.5 - (n.h / 2.0) as f64, h[2] as f64 + 0.5 + d * dir[2] as f64];
        n.old = n.pos;
        n.dirty.own = true;
        Some(self.add_mob(n))
    }
    /// BeehiveBlockEntity.emptyAllLivingFromHive: every bee out; with a player, the released bees within 4 of it take it as their target, or
    /// stay out 400 ticks when the hive is sedated.
    pub fn hive_empty(&mut self, h: [i32; 3], player: Option<usize>, st: Release) {
        let Some(mut hv) = self.ents.pet.hives.remove(&h) else { return };
        let mut out = vec![];
        let mut i = 0;
        while i < hv.stored.len() {
            let occ = hv.stored[i].clone();
            if let Some(id) = self.release_occupant(h, &occ, st, hv.flower) { out.push(id); hv.stored.remove(i); } else { i += 1; }
        }
        self.ents.pet.hives.insert(h, hv);
        let Some(pi) = player else { return };
        let (pp, eid) = (self.players[pi].pos, self.players[pi].eid);
        let sedated = smokey(self, h);
        for id in out {
            let Some(b) = self.ents.get_mut(id) else { continue };
            if super::super::dist2(pp, b.pos) <= 16.0 { if !sedated { b.target = Some(eid); } else { bm(b).stay_out = 400; } }
        }
    }
    /// BeehiveBlock.angerNearbyBees: the bees in the cell's box inflated by (8, 6, 8) without a target take a random player of that box.
    pub fn anger_nearby_bees(&mut self, h: [i32; 3]) {
        let b = [h[0] as f64 - 8.0, h[1] as f64 - 6.0, h[2] as f64 - 8.0, h[0] as f64 + 9.0, h[1] as f64 + 7.0, h[2] as f64 + 9.0];
        let all = self.entities_in(b, None);
        let bees: Vec<i32> = all.iter().filter(|l| l.kind == Some(Kind::Bee)).map(|l| l.id).collect();
        if bees.is_empty() { return; }
        let players: Vec<i32> = all.iter().filter(|l| l.player.is_some()).map(|l| l.id).collect();
        if players.is_empty() { return; }
        for id in bees {
            if self.ents.get(id).map_or(true, |o| o.target.is_some()) { continue; }
            let p = players[self.s.rt.random.next_int_b(players.len() as i32) as usize];
            if let Some(o) = self.ents.get_mut(id) { o.target = Some(p); }
        }
    }
    /// BeehiveBlock.useItemOn at honey level 5: shears drop three honeycomb, a glass bottle fills; then the bees (no smoke) or just the reset.
    /// True when the action was consumed.
    pub fn bee_hive_use_item(&mut self, pi: usize, slot: usize, c: [i32; 3]) -> bool {
        if !hive_block(&self.s.name(c[0], c[1], c[2])) { return false; }
        let lvl: i32 = self.s.blk(c[0], c[1], c[2]).and_then(|b| self.d.prop_any(b, "honey_level")).and_then(|v| v.parse().ok()).unwrap_or(0);
        if lvl < 5 { return false; }
        let held = self.players[pi].inv[slot].as_ref().map(|i| i.id.clone()).unwrap_or_default();
        match held.as_str() {
            "shears" => { self.pop(c, super::super::super::items::Item::new("honeycomb", 3)); super::hurt_hand(self, pi, slot, 1); }
            "glass_bottle" => self.fill_hand(pi, slot, "honey_bottle"),
            _ => return false,
        }
        if !smokey(self, c) {
            if self.ents.pet.hives.get(&c).map_or(false, |h| !h.stored.is_empty()) { self.anger_nearby_bees(c); }
            self.set_props(c, &[("honey_level", "0".into())]);
            self.hive_empty(c, Some(pi), Release::Emergency);
        } else { self.set_props(c, &[("honey_level", "0".into())]); }
        self.sync(pi);
        true
    }
    /// BeehiveBlock.playerDestroy (survival; the block is gone): unless the tool has Silk Touch, the bees out in an emergency, angry at the
    /// player, then angerNearbyBees. The hive's data leaves with the block.
    pub fn bee_hive_broken(&mut self, pi: usize, c: [i32; 3], name: &str, tool: &Option<super::super::super::items::Item>) {
        if !hive_block(name) { return; }
        if tool.as_ref().map_or(0, |t| t.level("silk_touch")) == 0 {
            self.hive_empty(c, Some(pi), Release::Emergency);
            self.anger_nearby_bees(c);
        }
        self.ents.pet.hives.remove(&c);
    }
    /// Bee.doHurtTarget: a sting of the attack damage (whole), poison by difficulty, hasStung, stopBeingAngry.
    pub fn bee_hurt_target(&mut self, m: &mut Mob, t: &Liv) -> bool {
        let src = Src { ty: "sting", attacker: Some(m.id), direct: Some(m.id), pos: Some(m.pos), direct_vel: None };
        let f = (m.a.damage.value() as i32) as f32;
        let bl = match t.player { Some(pi) => self.player_hurt(pi, f, src), None => self.hurt_mob_id(t.id, f, src) };
        if bl {
            let i = match self.difficulty { 2 => 10, 3 => 18, _ => 0 };
            if i > 0 {
                let inst = crate::serve::effect::Inst::new(crate::serve::effect::Eff::Poison, i * 20, 0);
                match t.player { Some(pi) => { self.player_add_effect(pi, inst); } None => { if let Some(&ix) = self.ents.ix.get(&t.id) { if let Some(mut o) = self.ents.mobs[ix].take() { self.mob_add_effect(&mut o, inst); self.ents.mobs[ix] = Some(o); } } } }
            }
            set_flag(m, STUNG, true);
            m.stop_being_angry();
        }
        bl
    }
    /// Bee.tick after Entity.tick: the nectar particles (the bee's random for the count, the level's for the place), updateRollAmount.
    pub fn bee_tick(&mut self, m: &mut Mob) {
        if flag(m, NECTAR) && bs(m).crops < 10 && m.rng.next_float() < 0.05 {
            let mut i = 0;
            while i < m.rng.next_int_b(2) + 1 { let _ = self.s.rt.random.next_double(); let _ = self.s.rt.random.next_double(); i += 1; }
        }
        let rolling = flag(m, ROLL);
        let b = bm(m); b.roll_o = b.roll;
        b.roll = if rolling { (b.roll + 0.2).min(1.0) } else { (b.roll - 0.24).max(0.0) };
    }
    /// Bee.customServerAiStep (Animal's is not called).
    pub fn bee_custom_step(&mut self, m: &mut Mob) {
        let stung = flag(m, STUNG);
        if m.in_water { bm(m).under_water += 1; } else { bm(m).under_water = 0; }
        if bs(m).under_water > 20 { self.mob_hurt(m, 1.0, Src::env("drown")); }
        if stung {
            bm(m).since_sting += 1;
            let t = bs(m).since_sting;
            if t % 5 == 0 && m.rng.next_int_b((1200 - t).clamp(1, 1200)) == 0 { let h = m.hp; self.mob_hurt(m, h, Src::env("generic")); }
        }
        if !flag(m, NECTAR) { bm(m).no_nectar += 1; }
        let before = m.own.anger_time;
        self.update_persistent_anger(m, false);
        if m.own.anger_time != before { m.dirty.own = true; }
    }
    /// Bee.aiStep after LivingEntity.aiStep.
    pub fn bee_ai_step(&mut self, m: &mut Mob) {
        let b = bm(m);
        if b.stay_out > 0 { b.stay_out -= 1; }
        if b.cd_hive > 0 { b.cd_hive -= 1; }
        if b.cd_flower > 0 { b.cd_flower -= 1; }
        let bl = angry(m) && !flag(m, STUNG) && m.target.and_then(|t| self.liv(t)).map_or(false, |t| super::super::dist2(t.pos, m.pos) < 4.0);
        set_flag(m, ROLL, bl);
        if m.tick_count % 20 == 0 && !hive_valid(self, m) { bm(m).hive = None; }
    }
}
fn st_mut(m: &mut Mob) -> &mut super::Pet { st(m) }

/// Bee.getWalkTargetValue: 10 in air, else 0.
pub fn walk_target(srv: &Server, p: [i32; 3]) -> f32 { if srv.bf(p).air { 10.0 } else { 0.0 } }
/// BeeLookControl: no tick while angry; the pitch is kept while pollinating (resetXRotOnTick false).
pub fn look_skip(m: &Mob) -> bool { m.kind == Kind::Bee && angry(m) }
pub fn keeps_pitch(m: &Mob) -> bool { m.kind == Kind::Bee && pollinating(m) }
/// The bee's entity data (Bee: DATA_FLAGS_ID 17, DATA_REMAINING_ANGER_TIME 18).
pub fn meta(m: &Mob, all: bool, out: &mut Vec<crate::json::J>) {
    use crate::json::J;
    let e = |k: i64, t: &str, v: J| J::Arr(vec![J::n(k as f64), J::st(t), v]);
    let f = bs(m).flags;
    if f != 0 || !all { out.push(e(17, "byte", J::n(f as f64))); }
    if m.own.anger_time != 0 || !all { out.push(e(18, "int", J::n(m.own.anger_time as f64))); }
}
/// Bee.readAdditionalSaveData (hive_pos and flower_pos as int arrays).
pub fn read(m: &mut Mob, t: &crate::nbt::N) {
    let pos = |k: &str| match t.get(k) { Some(crate::nbt::N::Ints(v)) if v.len() == 3 => Some([v[0], v[1], v[2]]), _ => None };
    let int = |k: &str| t.get(k).map_or(0, |v| v.int() as i32);
    let (h, f) = (pos("hive_pos"), pos("flower_pos"));
    let b = bm(m); b.hive = h; b.flower = f;
    set_nectar(m, int("HasNectar") != 0); set_flag(m, STUNG, int("HasStung") != 0);
    let b = bm(m); b.no_nectar = int("TicksSincePollination"); b.stay_out = int("CannotEnterHiveTicks"); b.crops = int("CropsGrownSincePollination");
    m.own.anger_time = int("AngerTime");
}

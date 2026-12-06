//! The goals and controls of the mobs: GoalSelector (WrappedGoal, the locked flags MOVE, LOOK, JUMP, TARGET, tick and tickRunningGoals),
//! the goals of the modelled types (FloatGoal, MeleeAttackGoal + ZombieAttackGoal + Spider's, NearestAttackableTargetGoal with TargetGoal and
//! TargetingConditions, HurtByTargetGoal with alertOthers, LookAtPlayerGoal, RandomLookAroundGoal, RandomStrollGoal and
//! WaterAvoidingRandomStrollGoal with DefaultRandomPos / LandRandomPos / RandomPos, PanicGoal, TemptGoal, FollowParentGoal, EatBlockGoal,
//! LeapAtTargetGoal, SwellGoal, RangedBowAttackGoal, RestrictSunGoal, FleeSunGoal, MoveThroughVillageGoal (no villages: never),
//! RemoveBlockGoal for turtle eggs, the iron golem's MoveBackToVillageGoal, GolemRandomStrollInVillageGoal, OfferFlowerGoal and
//! DefendVillageTargetGoal), LookControl, MoveControl, JumpControl, and the navigation (PathNavigation, GroundPathNavigation,
//! WallClimberNavigation).
use super::blocks::Pt;
use super::path::{find_path, path_type_static, Path};
use super::{atan2, rotate_if_necessary, wrap, Kind, Liv, Mob, Server, DEG};
use crate::jrand::{mth_cos, mth_sin};

pub const MOVE: u8 = 1;
pub const LOOK: u8 = 2;
pub const JUMP: u8 = 4;
pub const TARGET: u8 = 8;

/// TargetingConditions.
#[derive(Clone, Copy, Debug)]
pub struct Cond { pub combat: bool, pub range: f64, pub los: bool, pub test_invisible: bool, pub not_riding_only: bool }
impl Cond {
    pub fn combat(range: f64) -> Cond { Cond { combat: true, range, los: true, test_invisible: true, not_riding_only: false } }
    pub fn non_combat(range: f64) -> Cond { Cond { combat: false, range, los: true, test_invisible: true, not_riding_only: false } }
}
/// TargetGoal's state.
#[derive(Clone, Debug, Default)]
pub struct Tgt { pub must_see: bool, pub must_reach: bool, pub reach_cache: i32, pub reach_cache_time: i32, pub unseen: i32, pub target_mob: Option<i32>, pub unseen_memory: i32 }
/// What a target goal looks for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Want { Player, Golem, Villager, Turtle,
    /// IronGolem's NearestAttackableTargetGoal<Player> with the selector isAngryAt, and its <Mob> one with `instanceof Enemy && !Creeper`.
    AngryPlayer, Enemy,
    /// Ghast's NearestAttackableTargetGoal<Player> with |y - ghast y| <= 4 (nether.rs).
    GhastPlayer,
    /// Any of these kinds (the illagers' AbstractVillager targets: mob/illager/).
    Kinds(&'static [Kind]),
    /// Every Enemy (the snow golem's target: mob/illager/).
    Monster }

#[derive(Clone, Debug)]
pub enum G {
    None, Float,
    /// MeleeAttackGoal (speed, follow unseen, path, pathed target, recalc, next attack, last canUse check) + ZombieAttackGoal's raiseArmTicks.
    Melee { speed: f64, unseen: bool, path: Option<Path>, pt: [f64; 3], recalc: i32, attack: i32, last: i64, raise: i32, zombie: bool, spider: bool, skeleton: bool },
    LookAt { dist: f32, prob: f32, at: Option<i32>, time: i32 },
    RandomLook { rx: f64, rz: f64, time: i32 },
    Stroll { speed: f64, interval: i32, prob: f32, want: [f64; 3], force: bool },
    HurtBy { t: Tgt, ts: i32, alert: bool },
    Nearest { t: Tgt, want: Want, interval: i32, cond: Cond, target: Option<i32>, spider: bool },
    Village, TurtleEgg { next_start: i32 },
    Swell { target: Option<i32> },
    RestrictSun, FleeSun { want: [f64; 3] },
    Bow { speed: f64, interval: i32, radius_sqr: f32, attack: i32, see: i32, cw: bool, back: bool, strafe: i32 },
    Leap { target: Option<i32>, yd: f32 },
    Panic { speed: f64, pos: [f64; 3] },
    Tempt { speed: f64, items: &'static [&'static str], player: Option<i32>, calm: i32, p: [f64; 3], rot: [f64; 2] },
    /// BreedGoal (mob/breed.rs): speed, the partner, loveTime.
    Breed { speed: f64, partner: Option<i32>, love: i32 }, FollowParent { speed: f64, parent: Option<i32>, recalc: i32 },
    /// The goals of unit U2's kinds (mob/horse/): flags, every-tick and the calls are theirs.
    Horse(super::horse::HG),
    EatBlock { tick: i32 },
    /// MoveTowardsTargetGoal (speed, within, its own target, the wanted position).
    MoveTowards { speed: f64, within: f32, target: Option<i32>, want: [f64; 3] },
    /// ResetUniversalAngerTargetGoal (alertOthersOfSameType false: the golem's) with lastHurtByPlayerTimestamp.
    ResetAnger { ts: i32 },
    /// MoveBackToVillageGoal and GolemRandomStrollInVillageGoal (RandomStrollGoals: speed, the wanted position; mob/golem.rs).
    MoveBack { speed: f64, want: [f64; 3] }, VillageStroll { speed: f64, want: [f64; 3] },
    /// OfferFlowerGoal: the villager, where it was last seen (its eyes), the ticks left.
    OfferFlower { villager: Option<i32>, at: [f64; 3], tick: i32 },
    /// DefendVillageTargetGoal: potentialTarget (never cleared); `gone`: that player object died or left (vanilla keeps the dead object).
    DefendVillage { t: Tgt, potential: Option<i32>, gone: bool },
    /// The zombie / skeleton / witch family's goals (undead.rs).
    U1(super::undead::G1),
    /// The cave family's goals (cave.rs).
    Cave(super::cave::GC),
    /// The water family's goals (water/).
    Water(super::water::GW),
    /// The nether family's goals (nether.rs).
    Neth(super::nether::GN),
    /// The raiders' and the vex's goals (mob/illager/goals.rs).
    Ill(super::illager::IG),
    /// The pet family's goals (pet/).
    Pet(super::pet::GP),
    /// The amphibians' goals (amphib/: the turtle's).
    Amph(super::amphib::GA),
    /// The shulker's goals (shulker.rs).
    End(super::shulker::GE),
    /// The wandering trader's goals (mob/trader.rs).
    Wt(super::trader::GT),
    /// The bosses' goals (boss/: the wither's).
    Boss(super::boss::GB),
}
/// WrappedGoal.
#[derive(Clone, Debug)]
pub struct W { pub prio: i32, pub g: G, pub running: bool, pub flags: u8 }
/// GoalSelector: the goals in insertion order, the goal holding each flag.
#[derive(Clone, Debug, Default)]
pub struct Sel { pub list: Vec<W>, pub locked: [Option<usize>; 4], /** GoalSelector.disabledFlags (leash.rs) */ pub off: u8 }
impl Sel {
    pub fn add(&mut self, prio: i32, g: G) { let flags = flags_of(&g); self.list.push(W { prio, g, running: false, flags }); }
}
fn flags_of(g: &G) -> u8 {
    match g {
        G::Float => JUMP, G::Melee { .. } | G::Bow { .. } | G::Tempt { .. } | G::Breed { .. } => MOVE | LOOK, G::Horse(h) => h.flags(), G::LookAt { .. } => LOOK, G::RandomLook { .. } => MOVE | LOOK,
        G::Stroll { .. } | G::Swell { .. } | G::FleeSun { .. } | G::Panic { .. } | G::Village | G::FollowParent { .. } | G::MoveTowards { .. } | G::MoveBack { .. } | G::VillageStroll { .. } => MOVE,
        G::OfferFlower { .. } => MOVE | LOOK, G::DefendVillage { .. } => TARGET,
        G::TurtleEgg { .. } => MOVE | JUMP, G::EatBlock { .. } => MOVE | LOOK | JUMP, G::Leap { .. } => JUMP | MOVE,
        G::HurtBy { .. } | G::Nearest { .. } => TARGET, G::RestrictSun | G::None | G::ResetAnger { .. } => 0,
        G::U1(x) => x.flags(),
        G::Cave(x) => x.flags(),
        G::Water(x) => x.flags(),
        G::Neth(x) => x.flags(),
        G::Ill(x) => x.flags(),
        G::Pet(x) => x.flags(),
        G::Amph(x) => x.flags(),
        G::End(x) => x.flags(),
        G::Wt(x) => x.flags(),
        G::Boss(x) => x.flags(),
    }
}
pub(super) fn flags_of_pub(g: &G) -> u8 { flags_of(g) }
pub(super) fn every_tick_pub(g: &G) -> bool { every_tick(g) }
/// Goal.requiresUpdateEveryTick.
fn every_tick(g: &G) -> bool { matches!(g, G::Float | G::Melee { .. } | G::RandomLook { .. } | G::Swell { .. } | G::Bow { .. } | G::TurtleEgg { .. }) || matches!(g, G::U1(x) if x.every_tick()) || matches!(g, G::Horse(h) if h.every_tick()) || matches!(g, G::Cave(x) if x.every_tick()) || matches!(g, G::Water(x) if x.every_tick()) || matches!(g, G::Neth(x) if x.every_tick()) || matches!(g, G::Ill(x) if x.every_tick()) || matches!(g, G::Pet(x) if x.every_tick()) || matches!(g, G::Amph(x) if x.every_tick()) || matches!(g, G::End(x) if x.every_tick()) || matches!(g, G::Boss(x) if x.every_tick()) }
/// Goal.reducedTickDelay.
pub fn reduced(i: i32) -> i32 { (i + 1).div_euclid(2) }

/// LookControl state.
#[derive(Clone, Copy, Debug, Default)]
pub struct Look { pub y_max: f32, pub x_max: f32, pub cooldown: i32, pub wanted: [f64; 3] }
/// MoveControl state (operation: 0 WAIT, 1 MOVE_TO, 2 STRAFE, 3 JUMPING).
#[derive(Clone, Copy, Debug, Default)]
pub struct Move { pub op: u8, pub wanted: [f64; 3], pub speed: f64, pub sf: f32, pub sr: f32 }

const COW_FOOD: &[&str] = &["wheat"];
const PIG_FOOD: &[&str] = &["carrot", "potato", "beetroot"];
const STICK: &[&str] = &["carrot_on_a_stick"];
const CHICKEN_FOOD: &[&str] = &["wheat_seeds", "melon_seeds", "pumpkin_seeds", "beetroot_seeds", "torchflower_seeds", "pitcher_pod"];

/// Mob.registerGoals of each type (and AbstractSkeleton's constructor, which adds the melee goal until it holds a bow).
pub fn register(srv: &mut Server, m: &mut Mob) {
    let g = &mut m.goals; let t = &mut m.targets;
    let melee = |speed: f64, unseen: bool, zombie: bool, spider: bool, skeleton: bool| G::Melee { speed, unseen, path: None, pt: [0.0; 3], recalc: 0, attack: 0, last: i64::MIN / 2, raise: 0, zombie, spider, skeleton };
    let look = |d: f32| G::LookAt { dist: d, prob: 0.02, at: None, time: 0 };
    let rl = || G::RandomLook { rx: 0.0, rz: 0.0, time: 0 };
    let stroll = |s: f64| G::Stroll { speed: s, interval: 120, prob: 0.001, want: [0.0; 3], force: false };
    let tg = |see: bool| Tgt { must_see: see, unseen_memory: 60, ..Tgt::default() };
    let near = |want: Want, see: bool, follow: f64, spider: bool| G::Nearest { t: tg(see), want, interval: reduced(10), cond: Cond::combat(follow), target: None, spider };
    let hurt = |alert: bool| G::HurtBy { t: tg(true), ts: 0, alert };
    let tempt = |speed: f64, items: &'static [&'static str]| G::Tempt { speed, items, player: None, calm: 0, p: [0.0; 3], rot: [0.0; 2] };
    let fol = m.a.follow.value();
    match m.kind {
        Kind::Zombie => {
            g.add(4, G::TurtleEgg { next_start: 0 }); g.add(8, look(8.0)); g.add(8, rl());
            g.add(2, melee(1.0, false, true, false, false)); g.add(6, super::illager::goals::zombie_village_goal()); g.add(7, stroll(1.0));
            t.add(1, hurt(true)); t.add(2, near(Want::Player, true, fol, false)); t.add(3, near(Want::Villager, false, fol, false)); t.add(3, near(Want::Golem, true, fol, false));
            t.add(5, G::Nearest { t: tg(true), want: Want::Turtle, interval: reduced(10), cond: Cond::combat(fol), target: None, spider: false });
        }
        Kind::Skeleton => {
            g.add(2, G::RestrictSun); g.add(3, G::FleeSun { want: [0.0; 3] }); g.add(5, stroll(1.0)); g.add(6, look(8.0)); g.add(6, rl());
            t.add(1, hurt(false)); t.add(2, near(Want::Player, true, fol, false)); t.add(3, near(Want::Golem, true, fol, false));
            t.add(3, G::Nearest { t: tg(true), want: Want::Turtle, interval: reduced(10), cond: Cond::combat(fol), target: None, spider: false });
            // AbstractSkeleton's constructor: reassessWeaponGoal (no bow yet: the melee goal at 4)
            g.add(4, melee(1.2, false, false, false, true));
        }
        Kind::Creeper => {
            g.add(1, G::Float); g.add(2, G::Swell { target: None });
            // Creeper's AvoidEntityGoal<Ocelot> and <Cat> (6, 1.0, 1.2) (pet/)
            g.add(3, G::Pet(super::pet::avoid(super::pet::PW::Ocelot, 6.0, 1.0, 1.2))); g.add(3, G::Pet(super::pet::avoid(super::pet::PW::Cat, 6.0, 1.0, 1.2)));
            g.add(4, melee(1.0, false, false, false, false)); g.add(5, stroll(0.8)); g.add(6, look(8.0)); g.add(6, rl());
            t.add(1, near(Want::Player, true, fol, false)); t.add(2, hurt(false));
        }
        Kind::Spider | Kind::CaveSpider => {
            g.add(1, G::Float); g.add(3, G::Leap { target: None, yd: 0.4 }); g.add(4, melee(1.0, true, false, true, false)); g.add(5, stroll(0.8)); g.add(6, look(8.0)); g.add(6, rl());
            t.add(1, hurt(false)); t.add(2, near(Want::Player, true, fol, true)); t.add(3, near(Want::Golem, true, fol, true));
        }
        Kind::Cow => { g.add(0, G::Float); g.add(1, G::Panic { speed: 2.0, pos: [0.0; 3] }); g.add(2, G::Breed { speed: 1.0, partner: None, love: 0 }); g.add(3, tempt(1.25, COW_FOOD)); g.add(4, G::FollowParent { speed: 1.25, parent: None, recalc: 0 }); g.add(5, stroll(1.0)); g.add(6, look(6.0)); g.add(7, rl()); }
        Kind::Pig => { g.add(0, G::Float); g.add(1, G::Panic { speed: 1.25, pos: [0.0; 3] }); g.add(3, G::Breed { speed: 1.0, partner: None, love: 0 }); g.add(4, tempt(1.2, STICK)); g.add(4, tempt(1.2, PIG_FOOD)); g.add(5, G::FollowParent { speed: 1.1, parent: None, recalc: 0 }); g.add(6, stroll(1.0)); g.add(7, look(6.0)); g.add(8, rl()); }
        Kind::Chicken => { g.add(0, G::Float); g.add(1, G::Panic { speed: 1.4, pos: [0.0; 3] }); g.add(2, G::Breed { speed: 1.0, partner: None, love: 0 }); g.add(3, tempt(1.0, CHICKEN_FOOD)); g.add(4, G::FollowParent { speed: 1.1, parent: None, recalc: 0 }); g.add(5, stroll(1.0)); g.add(6, look(6.0)); g.add(7, rl()); m.malus[Pt::Water as usize] = Some(0.0); }
        // IronGolem.registerGoals
        Kind::IronGolem => {
            g.add(1, melee(1.0, true, false, false, false));
            g.add(2, G::MoveTowards { speed: 0.9, within: 32.0, target: None, want: [0.0; 3] });
            g.add(2, G::MoveBack { speed: 0.6, want: [0.0; 3] });
            g.add(4, G::VillageStroll { speed: 0.6, want: [0.0; 3] });
            g.add(5, G::OfferFlower { villager: None, at: [0.0; 3], tick: 0 });
            g.add(7, look(6.0)); g.add(8, rl());
            // DefendVillageTargetGoal: TargetGoal(golem, mustSee false, mustReach true)
            t.add(1, G::DefendVillage { t: Tgt { must_reach: true, ..tg(false) }, potential: None, gone: false });
            t.add(2, hurt(false));
            t.add(3, G::Nearest { t: tg(true), want: Want::AngryPlayer, interval: reduced(10), cond: Cond::combat(fol), target: None, spider: false });
            t.add(3, G::Nearest { t: tg(false), want: Want::Enemy, interval: reduced(5), cond: Cond::combat(fol), target: None, spider: false });
            t.add(4, G::ResetAnger { ts: 0 });
        }
        // Villager: no goals (registerGoals is empty); the brain is made here (LivingEntity's constructor -> Villager.makeBrain)
        Kind::Villager => srv.villager_init(m),
        Kind::Sheep => { g.add(0, G::Float); g.add(1, G::Panic { speed: 1.25, pos: [0.0; 3] }); g.add(2, G::Breed { speed: 1.0, partner: None, love: 0 }); g.add(3, tempt(1.1, COW_FOOD)); g.add(4, G::FollowParent { speed: 1.1, parent: None, recalc: 0 }); g.add(5, G::EatBlock { tick: 0 }); g.add(6, stroll(1.0)); g.add(7, look(6.0)); g.add(8, rl()); }
        k if super::undead::mine(k) => super::undead::register(srv, m),
        // AbstractHorse.registerGoals and its kinds', Camel's brain (mob/horse/)
        k if k.family() == super::Fam::Horse => super::horse::register(srv, m),
        k if super::cave::mine(k) => super::cave::register(srv, m),
        k if super::water::mine(k) => super::water::register(srv, m),
        k if super::nether::mine(k) => super::nether::register(srv, m),
        // the illagers, the ravager and the vex (mob/illager/)
        k if super::illager::mine(k) => super::illager::register(srv, m),
        k if super::pet::mine(k) => super::pet::register(srv, m),
        k if super::amphib::mine(k) && k != Kind::Tadpole => super::amphib::register(srv, m),
        Kind::Shulker => super::shulker::register(srv, m),
        // the wandering trader (mob/trader.rs)
        Kind::WanderingTrader => Server::trader_goals(m),
        k if super::boss::mine(k) => super::boss::register(srv, m),
        // the kinds of the family units (Kind::implemented false: never made yet)
        _ => {}
    }
    if m.kind == Kind::Chicken { m.own.egg_time = m.rng.next_int_b(6000) + 6000; }
    let _ = srv;
}
/// AbstractSkeleton.reassessWeaponGoal: the bow goal (interval 40, 20 on hard) when holding a bow, else the melee goal, at priority 4.
pub fn reassess_weapon(srv: &mut Server, m: &mut Mob) {
    let mut bow = None; let mut melee = None;
    let mut i = 0;
    while i < m.goals.list.len() {
        let is = matches!(m.goals.list[i].g, G::Bow { .. }) || matches!(m.goals.list[i].g, G::Melee { skeleton: true, .. });
        if is {
            if m.goals.list[i].running { stop(srv, m, false, i); }
            let w = m.goals.list.remove(i);
            for l in m.goals.locked.iter_mut() { if let Some(k) = *l { if k == i { *l = None; } else if k > i { *l = Some(k - 1); } } }
            if matches!(w.g, G::Bow { .. }) { bow = Some(w) } else { melee = Some(w) }
        } else { i += 1; }
    }
    if m.holding_bow() {
        let interval = super::undead::bow_interval(m.kind, srv.difficulty);
        let mut w = bow.unwrap_or(W { prio: 4, g: G::Bow { speed: 1.0, interval: 20, radius_sqr: 15.0 * 15.0, attack: -1, see: 0, cw: false, back: false, strafe: -1 }, running: false, flags: MOVE | LOOK });
        if let G::Bow { interval: iv, .. } = &mut w.g { *iv = interval; }
        w.running = false;
        m.goals.list.push(w);
    } else {
        let mut w = melee.unwrap_or(W { prio: 4, g: G::Melee { speed: 1.2, unseen: false, path: None, pt: [0.0; 3], recalc: 0, attack: 0, last: i64::MIN / 2, raise: 0, zombie: false, spider: false, skeleton: true }, running: false, flags: MOVE | LOOK });
        w.running = false;
        m.goals.list.push(w);
    }
}

fn sel<'a>(m: &'a mut Mob, tg: bool) -> &'a mut Sel { if tg { &mut m.targets } else { &mut m.goals } }
fn flag_ix(f: u8) -> usize { match f { MOVE => 0, LOOK => 1, JUMP => 2, _ => 3 } }

/// GoalSelector.tick: stop what can no longer continue, free their flags, start what can be used and outranks the flags' holders, tick.
pub fn select(srv: &mut Server, m: &mut Mob, tg: bool) {
    let n = sel(m, tg).list.len();
    for i in 0..n {
        if i >= sel(m, tg).list.len() { break; }
        if sel(m, tg).list[i].running && (sel(m, tg).list[i].flags & sel(m, tg).off != 0 || !can_continue(srv, m, tg, i)) { stop(srv, m, tg, i); }
    }
    { let s = sel(m, tg); for k in 0..4 { if let Some(i) = s.locked[k] { if !s.list.get(i).map_or(false, |w| w.running) { s.locked[k] = None; } } } }
    let n = sel(m, tg).list.len();
    for i in 0..n {
        if i >= sel(m, tg).list.len() { break; }
        let (running, flags, prio) = { let w = &sel(m, tg).list[i]; (w.running, w.flags, w.prio) };
        if running || flags & sel(m, tg).off != 0 { continue; }
        let replaceable = (0..4).all(|k| { let f = 1u8 << k; if flags & f == 0 { return true; } match sel(m, tg).locked[flag_ix(f)] { Some(j) => prio < sel(m, tg).list[j].prio, None => prio < i32::MAX } });
        if !replaceable || !can_use(srv, m, tg, i) { continue; }
        for k in 0..4 {
            let f = 1u8 << k; if flags & f == 0 { continue; }
            if let Some(j) = sel(m, tg).locked[flag_ix(f)] { stop(srv, m, tg, j); }
            sel(m, tg).locked[flag_ix(f)] = Some(i);
        }
        if !sel(m, tg).list[i].running { sel(m, tg).list[i].running = true; start(srv, m, tg, i); }
    }
    tick_running(srv, m, tg, true);
}
/// GoalSelector.tickRunningGoals.
pub fn tick_running(srv: &mut Server, m: &mut Mob, tg: bool, all: bool) {
    let n = sel(m, tg).list.len();
    for i in 0..n {
        if i >= sel(m, tg).list.len() { break; }
        let w = &sel(m, tg).list[i];
        if w.running && (all || every_tick(&w.g)) { tick(srv, m, tg, i); }
    }
}
fn take(m: &mut Mob, tg: bool, i: usize) -> G { std::mem::replace(&mut sel(m, tg).list[i].g, G::None) }
fn put(m: &mut Mob, tg: bool, i: usize, g: G) { if let Some(w) = sel(m, tg).list.get_mut(i) { w.g = g; } }
fn stop(srv: &mut Server, m: &mut Mob, tg: bool, i: usize) {
    if !sel(m, tg).list[i].running { return; }
    sel(m, tg).list[i].running = false;
    let mut g = take(m, tg, i);
    goal_stop(srv, m, &mut g);
    put(m, tg, i, g);
}
fn start(srv: &mut Server, m: &mut Mob, tg: bool, i: usize) { let mut g = take(m, tg, i); goal_start(srv, m, &mut g); put(m, tg, i, g); }
fn tick(srv: &mut Server, m: &mut Mob, tg: bool, i: usize) { let mut g = take(m, tg, i); goal_tick(srv, m, &mut g); put(m, tg, i, g); }
fn can_use(srv: &mut Server, m: &mut Mob, tg: bool, i: usize) -> bool { let mut g = take(m, tg, i); let r = goal_can_use(srv, m, &mut g); put(m, tg, i, g); r }
fn can_continue(srv: &mut Server, m: &mut Mob, tg: bool, i: usize) -> bool { let mut g = take(m, tg, i); let r = goal_continue(srv, m, &mut g); put(m, tg, i, g); r }

fn dist2(a: [f64; 3], b: [f64; 3]) -> f64 { (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2) }

pub(super) fn goal_can_use(srv: &mut Server, m: &mut Mob, g: &mut G) -> bool {
    match g {
        G::None => false,
        G::Float => m.in_water && m.fh_water > m.fluid_jump_threshold() || m.in_lava(),
        G::Melee { last, path, .. } => {
            let l = srv.game_time();
            if l - *last < 20 { return false; }
            *last = l;
            let Some(t) = m.target.and_then(|t| srv.liv(t)) else { return false };
            if !t.alive { return false; }
            *path = srv.create_path_entity(m, &t, 0);
            path.is_some() || m.in_melee_range(&t)
        }
        G::LookAt { dist, prob, at, .. } => {
            if m.rng.next_float() >= *prob { return false; }
            if m.target.is_some() { *at = m.target; }
            let c = Cond { not_riding_only: true, ..Cond::non_combat(*dist as f64) };
            let eye = [m.pos[0], m.eye_y(), m.pos[2]];
            *at = srv.nearest_player(m, &c, eye);
            at.is_some()
        }
        G::RandomLook { .. } => m.rng.next_float() < 0.02,
        G::Stroll { interval, prob, want, force, .. } => {
            if !*force {
                if m.no_action >= 100 { return false; }
                if m.rng.next_int_b(reduced(*interval)) != 0 { return false; }
            }
            let p = if m.in_water { land_random_pos(srv, m, 15, 7).or_else(|| default_random_pos(srv, m, 10, 7)) }
                else if m.rng.next_float() >= *prob { land_random_pos(srv, m, 10, 7) } else { default_random_pos(srv, m, 10, 7) };
            match p { Some(p) => { *want = p; *force = false; true } None => false }
        }
        G::HurtBy { t, ts, .. } => {
            let Some(a) = m.hurt_by else { return false };
            if m.hurt_by_ts == *ts { return false; }
            let Some(l) = srv.liv(a) else { return false };
            if super::undead::ignores_damage_from(m.kind, l.kind) || super::illager::ignores_damage_from(m.kind, l.kind) { return false; }
            let c = Cond { los: false, test_invisible: false, ..Cond::combat(-1.0) };
            can_attack(srv, m, t, &l, &c)
        }
        G::Nearest { t, want, interval, cond, target, spider } => {
            if *spider && srv.light_magic(m) >= 0.5 { return false; }
            if *interval > 0 && m.rng.next_int_b(*interval) != 0 { return false; }
            let eye = [m.pos[0], m.eye_y(), m.pos[2]];
            *target = match want {
                Want::Player => srv.nearest_player(m, cond, eye),
                Want::AngryPlayer => srv.nearest_player_where(m, cond, eye, &super::golem::is_angry_at),
                Want::GhastPlayer => srv.nearest_player_where(m, cond, eye, &|_, me, l| (l.pos[1] - me.pos[1]).abs() <= 4.0),
                Want::Golem => srv.nearest_mob(m, cond, eye, &|k| k == Kind::IronGolem),
                Want::Enemy => srv.nearest_mob(m, cond, eye, &|k| k.monster() && k != Kind::Creeper),
                Want::Villager => srv.nearest_mob(m, cond, eye, &|k| k == Kind::Villager),
                Want::Kinds(ks) => srv.nearest_mob(m, cond, eye, &|k| ks.contains(&k)),
                Want::Monster => srv.nearest_mob(m, cond, eye, &|k| k.monster()),
                _ => None,   // turtles are not modelled
            };
            let _ = t;
            target.is_some()
        }
        G::Village => false,
        G::TurtleEgg { next_start } => {
            if !srv.rule("mobGriefing") { return false; }
            if *next_start > 0 { *next_start -= 1; return false; }
            // MoveToBlockGoal.findNearestBlock over 24 x 3 for a turtle egg: none in the worlds modelled (there is no turtle)
            *next_start = reduced(200 + m.rng.next_int_b(200));
            false
        }
        G::Swell { .. } => m.own.swell_dir > 0 || m.target.and_then(|t| srv.liv(t)).map_or(false, |t| dist2(m.pos, t.pos) < 9.0),
        G::RestrictSun => srv.is_day() && m.equip[5].is_none(),
        G::FleeSun { want } => {
            if m.target.is_some() || !srv.is_day() || !m.on_fire() { return false; }
            if crate::ticking::sky_light(&mut srv.s, m.cell()) < 15 { return false; }
            if m.equip[5].is_some() { return false; }
            let c = m.cell();
            for _ in 0..10 {
                let p = [c[0] + m.rng.next_int_b(20) - 10, c[1] + m.rng.next_int_b(6) - 3, c[2] + m.rng.next_int_b(20) - 10];
                if crate::ticking::sky_light(&mut srv.s, p) < 15 && walk_target(srv, m, p) < 0.0 { *want = [p[0] as f64 + 0.5, p[1] as f64, p[2] as f64 + 0.5]; return true; }
            }
            false
        }
        G::Bow { .. } => m.target.is_some() && m.holding_bow(),
        G::Leap { target, .. } => {
            *target = m.target;
            let Some(t) = m.target.and_then(|t| srv.liv(t)) else { return false };
            let d = dist2(m.pos, t.pos);
            if d < 4.0 || d > 16.0 { return false; }
            m.ground && m.rng.next_int_b(reduced(5)) == 0
        }
        G::Panic { pos, .. } => {
            if !last_damage_source(srv, m).map_or(false, |t| super::Src::env(t).panic()) { return false; }
            // TurtlePanicGoal.canUse: water within 7 first (amphib/)
            if m.kind == Kind::Turtle {
                if let Some(p) = super::amphib::turtle_water(srv, m) { *pos = [p[0] as f64, p[1] as f64, p[2] as f64]; return true; }
            } else if m.on_fire() {
                if let Some(p) = look_for_water(srv, m) { *pos = [p[0] as f64, p[1] as f64, p[2] as f64]; return true; }
            }
            match default_random_pos(srv, m, 5, 4) { Some(p) => { *pos = p; true } None => false }
        }
        G::Tempt { items, player, calm, .. } => {
            if *calm > 0 { *calm -= 1; return false; }
            *player = tempt_player(srv, m, items);
            player.is_some()
        }
        G::Breed { partner, .. } => super::breed::breed_can_use(srv, m, partner),
        G::Horse(h) => h.can_use(srv, m),
        G::FollowParent { parent, .. } => {
            if m.own.age >= 0 { return false; }
            let b = m.bb();
            let list: Vec<Liv> = srv.entities_in([b[0] - 8.0, b[1] - 4.0, b[2] - 8.0, b[3] + 8.0, b[4] + 4.0, b[5] + 8.0], Some(m.id)).into_iter().filter(|l| l.kind == Some(m.kind)).collect();
            let mut best: Option<(f64, i32)> = None;
            for l in list { if srv.ents.get(l.id).map_or(false, |o| o.own.age >= 0) { let e = dist2(m.pos, l.pos); if best.map_or(true, |b| !(e > b.0)) { best = Some((e, l.id)); } } }
            match best { None => false, Some((d, _)) if d < 9.0 => false, Some((_, id)) => { *parent = Some(id); true } }
        }
        G::MoveTowards { within, target, want, .. } => {
            *target = m.target;
            let Some(t) = target.and_then(|t| srv.liv(t)) else { return false };
            if dist2(t.pos, m.pos) > (*within * *within) as f64 { return false; }
            match super::golem::default_random_pos_towards(srv, m, 16, 7, t.pos, std::f32::consts::FRAC_PI_2 as f64) { Some(p) => { *want = p; true } None => false }
        }
        G::ResetAnger { ts } => {
            srv.rule("universalAnger") && m.hurt_by.and_then(|h| srv.liv(h)).map_or(false, |l| l.player.is_some()) && m.hurt_by_ts > *ts
        }
        // MoveBackToVillageGoal.canUse: not in a village, then RandomStrollGoal.canUse (interval 10, no noActionTime check)
        G::MoveBack { want, .. } => {
            let c = m.cell();
            if srv.s.rt.poi.is_village(c) || m.rng.next_int_b(reduced(10)) != 0 { return false; }
            match super::golem::move_back_position(srv, m) { Some(p) => { *want = p; true } None => false }
        }
        // GolemRandomStrollInVillageGoal: RandomStrollGoal.canUse (interval 240, no noActionTime check)
        G::VillageStroll { want, .. } => {
            if m.rng.next_int_b(reduced(240)) != 0 { return false; }
            match super::golem::village_stroll_position(srv, m) { Some(p) => { *want = p; true } None => false }
        }
        // OfferFlowerGoal.canUse
        G::OfferFlower { villager, at, .. } => {
            if !srv.is_day() || m.rng.next_int_b(8000) != 0 { return false; }
            *villager = super::golem::flower_villager(srv, m);
            if let Some(l) = villager.and_then(|v| srv.liv(v)) { *at = [l.pos[0], l.eye_y(), l.pos[2]]; }
            villager.is_some()
        }
        // DefendVillageTargetGoal.canUse
        G::DefendVillage { potential, gone, .. } => {
            note_gone(srv, *potential, gone);
            if let Some(p) = super::golem::defend_village_scan(srv, m) { *potential = Some(p); *gone = false; }
            match *potential {
                None => false,
                Some(p) => *gone || srv.liv(p).map_or(true, |l| !l.spectator && !l.creative),
            }
        }
        G::U1(x) => super::undead::can_use(srv, m, x),
        G::Cave(x) => super::cave::can_use(srv, m, x),
        G::Water(x) => super::water::can_use(srv, m, x),
        G::Neth(x) => super::nether::can_use(srv, m, x),
        G::Wt(x) => srv.trader_goal_can_use(m, x),
        G::Ill(x) => super::illager::goals::can_use(srv, m, x),
        G::Pet(x) => super::pet::can_use(srv, m, x),
        G::Amph(x) => super::amphib::can_use(srv, m, x),
        G::End(x) => super::shulker::can_use(srv, m, x),
        G::Boss(x) => super::boss::can_use(srv, m, x),
        G::EatBlock { .. } => {
            if m.rng.next_int_b(if m.baby { 50 } else { 1000 }) != 0 { return false; }
            let c = m.cell();
            srv.s.name(c[0], c[1], c[2]) == "short_grass" || srv.s.name(c[0], c[1] - 1, c[2]) == "grass_block"
        }
    }
}
pub(super) fn goal_continue(srv: &mut Server, m: &mut Mob, g: &mut G) -> bool {
    match g {
        G::Melee { unseen, spider, .. } => {
            if *spider { let f = srv.light_magic(m); if f >= 0.5 && m.rng.next_int_b(100) == 0 { m.target = None; return false; } }
            let Some(t) = m.target.and_then(|t| srv.liv(t)) else { return false };
            if !t.alive { return false; }
            if !*unseen { return !m.nav.is_done(); }
            !(t.player.is_some() && (t.spectator || t.creative))
        }
        G::LookAt { dist, at, time, .. } => {
            let Some(l) = at.and_then(|a| srv.liv(a)) else { return false };
            if !l.alive { return false; }
            !(dist2(m.pos, l.pos) > (*dist * *dist) as f64) && *time > 0
        }
        G::RandomLook { time, .. } => *time >= 0,
        G::Breed { partner, love, .. } => super::breed::breed_continue(srv, m, *partner, *love),
        G::Horse(h) => h.can_continue(srv, m),
        G::Stroll { .. } | G::FleeSun { .. } | G::Panic { .. } | G::MoveBack { .. } | G::VillageStroll { .. } => !m.nav.is_done(),
        G::OfferFlower { tick, .. } => *tick > 0,
        G::DefendVillage { t, potential, gone } => { note_gone(srv, *potential, gone); target_continue(srv, m, t) }
        G::HurtBy { t, .. } | G::Nearest { t, .. } => target_continue(srv, m, t),
        G::FollowParent { parent, .. } => {
            if m.own.age >= 0 { return false; }
            let Some(p) = parent.and_then(|p| srv.liv(p)) else { return false };
            if !p.alive { return false; }
            let d = dist2(m.pos, p.pos);
            !(d < 9.0) && !(d > 256.0)
        }
        G::EatBlock { tick } => *tick > 0,
        G::MoveTowards { within, target, .. } => {
            let Some(t) = target.and_then(|t| srv.liv(t)) else { return false };
            !m.nav.is_done() && t.alive && dist2(t.pos, m.pos) < (*within * *within) as f64
        }
        G::Leap { .. } => !m.ground,
        G::Bow { .. } => (goal_can_use(srv, m, g) || !m.nav.is_done()) && m.holding_bow(),
        G::U1(x) => super::undead::can_continue(srv, m, x),
        G::Cave(x) => super::cave::can_continue(srv, m, x),
        G::Water(x) => super::water::can_continue(srv, m, x),
        G::Neth(x) => super::nether::can_continue(srv, m, x),
        G::Wt(x) => srv.trader_goal_can_use(m, x),
        G::Ill(x) => super::illager::goals::can_continue(srv, m, x),
        G::Pet(x) => super::pet::can_continue(srv, m, x),
        G::Amph(x) => super::amphib::can_continue(srv, m, x),
        G::End(x) => super::shulker::can_continue(srv, m, x),
        G::Boss(x) => super::boss::can_continue(srv, m, x),
        _ => goal_can_use(srv, m, g),
    }
}
pub(super) fn goal_start(srv: &mut Server, m: &mut Mob, g: &mut G) {
    match g {
        G::Melee { speed, path, recalc, attack, raise, skeleton, .. } => {
            let p = path.take();
            srv.move_to_path(m, p, *speed);
            set_aggressive(m, true);
            *recalc = 0; *attack = 0; *raise = 0;
            if *skeleton { set_aggressive(m, true); }
        }
        G::LookAt { time, .. } => *time = reduced(40 + m.rng.next_int_b(40)),
        G::RandomLook { rx, rz, time } => { let d = std::f64::consts::TAU * m.rng.next_double(); *rx = d.cos(); *rz = d.sin(); *time = 20 + m.rng.next_int_b(20); }
        G::Stroll { want, speed, .. } | G::MoveBack { want, speed } | G::VillageStroll { want, speed } => { let w = *want; srv.move_to_pos(m, w, *speed); }
        // OfferFlowerGoal.start: adjustedTickDelay(400) of a goal that does not tick every tick
        G::OfferFlower { tick, .. } => { *tick = reduced(400); super::golem::offer_flower(srv, m, true); }
        // DefendVillageTargetGoal.start (a dead player object as the target is no target here)
        G::DefendVillage { t, potential, gone } => { m.target = if *gone { None } else { *potential }; t.reach_cache = 0; t.reach_cache_time = 0; t.unseen = 0; }
        G::HurtBy { t, ts, alert } => {
            let old = m.target; m.target = m.hurt_by; super::undead::on_set_target(srv, m, old); t.target_mob = m.target; *ts = m.hurt_by_ts; t.unseen_memory = 300;
            if *alert { alert_others(srv, m); }
            t.reach_cache = 0; t.reach_cache_time = 0; t.unseen = 0;
        }
        G::Nearest { t, target, .. } => { let old = m.target; m.target = *target; super::undead::on_set_target(srv, m, old); t.reach_cache = 0; t.reach_cache_time = 0; t.unseen = 0; }
        G::Swell { target } => { m.nav.stop(); *target = m.target; }
        G::RestrictSun => m.nav.avoid_sun = true,
        G::FleeSun { want } => { let w = *want; srv.move_to_pos(m, w, 1.0); }
        G::Panic { pos, speed } => { let (w, sp) = (*pos, *speed); srv.move_to_pos(m, w, sp); }
        G::Bow { .. } => set_aggressive(m, true),
        G::Leap { target, yd } => {
            if let Some(t) = target.and_then(|t| srv.liv(t)) {
                let v = m.vel;
                let mut w = [t.pos[0] - m.pos[0], 0.0, t.pos[2] - m.pos[2]];
                let l2 = w[0] * w[0] + w[2] * w[2];
                if l2 > 1.0E-7 { let l = l2.sqrt(); w = [w[0] / l * 0.4 + v[0] * 0.2, 0.0, w[2] / l * 0.4 + v[2] * 0.2]; }
                m.vel = [w[0], *yd as f64, w[2]];
            }
        }
        G::Tempt { player, p, .. } => { if let Some(l) = player.and_then(|q| srv.liv(q)) { *p = l.pos; } }
        G::FollowParent { recalc, .. } => *recalc = 0,
        G::Horse(h) => h.start(srv, m),
        G::EatBlock { tick } => { *tick = reduced(40); srv.ents.ev.push(super::track::Ev::Status(m.id, 10)); m.nav.stop(); }
        G::MoveTowards { speed, want, .. } => { let (w, sp) = (*want, *speed); srv.move_to_pos(m, w, sp); }
        G::ResetAnger { ts } => { *ts = m.hurt_by_ts; m.forget_and_refresh_anger(); }
        G::U1(x) => super::undead::start(srv, m, x),
        G::Cave(x) => super::cave::start(srv, m, x),
        G::Water(x) => super::water::start(srv, m, x),
        G::Neth(x) => super::nether::start(srv, m, x),
        G::Ill(x) => super::illager::goals::start(srv, m, x),
        G::Pet(x) => super::pet::start(srv, m, x),
        G::Amph(x) => super::amphib::start(srv, m, x),
        G::End(x) => super::shulker::start(srv, m, x),
        G::Boss(x) => super::boss::start(srv, m, x),
        _ => {}
    }
}
pub(super) fn goal_stop(srv: &mut Server, m: &mut Mob, g: &mut G) {
    match g {
        G::Melee { zombie, skeleton, .. } => {
            if let Some(t) = m.target.and_then(|t| srv.liv(t)) { if t.spectator || t.creative { m.target = None; } }
            set_aggressive(m, false);
            m.nav.stop();
            if *zombie || *skeleton { set_aggressive(m, false); }
        }
        G::LookAt { at, .. } => *at = None,
        G::Stroll { .. } | G::MoveBack { .. } | G::VillageStroll { .. } => m.nav.stop(),
        G::HurtBy { t, .. } | G::Nearest { t, .. } | G::DefendVillage { t, .. } => { m.target = None; t.target_mob = None; }
        G::OfferFlower { villager, .. } => { super::golem::offer_flower(srv, m, false); *villager = None; }
        G::Swell { target } => *target = None,
        G::RestrictSun => m.nav.avoid_sun = false,
        G::Bow { see, attack, .. } => { set_aggressive(m, false); *see = 0; *attack = -1; if m.using.is_some() { m.using = None; m.using_ticks = 0; m.dirty.living_flags = true; } }
        G::Tempt { player, calm, .. } => { *player = None; m.nav.stop(); *calm = reduced(100); }
        G::EatBlock { tick } => *tick = 0,
        G::MoveTowards { target, .. } => *target = None,
        G::U1(x) => super::undead::stop(srv, m, x),
        G::Ill(x) => super::illager::goals::stop(srv, m, x),
        G::Breed { partner, love, .. } => { *partner = None; *love = 0; }
        G::Horse(h) => h.stop(srv, m),
        G::Cave(x) => super::cave::stop(srv, m, x),
        G::Water(x) => super::water::stop(srv, m, x),
        G::Neth(x) => super::nether::stop(srv, m, x),
        G::Pet(x) => super::pet::stop(srv, m, x),
        G::Amph(x) => super::amphib::stop(srv, m, x),
        G::End(x) => super::shulker::stop(srv, m, x),
        G::Wt(x) => srv.trader_goal_stop(m, x),
        G::Boss(x) => super::boss::stop(srv, m, x),
        _ => {}
    }
}
pub(super) fn goal_tick(srv: &mut Server, m: &mut Mob, g: &mut G) {
    match g {
        // OfferFlowerGoal.tick
        G::OfferFlower { villager, at, tick } => {
            if let Some(l) = villager.and_then(|v| srv.liv(v)) { *at = [l.pos[0], l.eye_y(), l.pos[2]]; }
            set_look_at(m, *at, 30.0, 30.0);
            *tick -= 1;
        }
        G::Float => { if m.rng.next_float() < 0.8 { m.jump_ctl = true; } }
        G::U1(x) => super::undead::tick(srv, m, x),
        G::Ill(x) => super::illager::goals::tick(srv, m, x),
        G::Breed { speed, partner, love } => super::breed::breed_tick(srv, m, *speed, partner, love),
        G::Horse(h) => h.tick(srv, m),
        G::Cave(x) => super::cave::tick(srv, m, x),
        G::Water(x) => super::water::tick(srv, m, x),
        G::Neth(x) => super::nether::tick(srv, m, x),
        G::Pet(x) => super::pet::tick(srv, m, x),
        G::Amph(x) => super::amphib::tick(srv, m, x),
        G::End(x) => super::shulker::tick(srv, m, x),
        G::Wt(x) => srv.trader_goal_tick(m, x),
        G::Boss(x) => super::boss::tick(srv, m, x),
        G::Melee { speed, unseen, pt, recalc, attack, raise, zombie, .. } => {
            let Some(t) = m.target.and_then(|t| srv.liv(t)) else { return };
            set_look_at_entity(m, &t, 30.0, 30.0);
            *recalc = (*recalc - 1).max(0);
            if (*unseen || srv.sees(m, &t)) && *recalc <= 0 && (*pt == [0.0; 3] || dist2(t.pos, *pt) >= 1.0 || m.rng.next_float() < 0.05) {
                *pt = t.pos;
                *recalc = 4 + m.rng.next_int_b(7);
                let d = dist2(m.pos, t.pos);
                if d > 1024.0 { *recalc += 10; } else if d > 256.0 { *recalc += 5; }
                if !srv.move_to_entity(m, &t, *speed) { *recalc += 15; }
                *recalc = *recalc;  // adjustedTickDelay: the goal ticks every tick, so unchanged
            }
            *attack = (*attack - 1).max(0);
            if *attack <= 0 && m.in_melee_range(&t) && srv.sees(m, &t) {
                *attack = 20;
                swing(srv, m);
                srv.do_hurt_target(m, &t);
            }
            if *zombie {
                *raise += 1;
                set_aggressive(m, *raise >= 5 && *attack < 20 / 2);
            }
        }
        G::LookAt { at, time, .. } => {
            if let Some(l) = at.and_then(|a| srv.liv(a)) { if l.alive { set_look_at(m, [l.pos[0], l.eye_y(), l.pos[2]], 10.0, 40.0); *time -= 1; } }
        }
        G::RandomLook { rx, rz, time } => { *time -= 1; let w = [m.pos[0] + *rx, m.eye_y(), m.pos[2] + *rz]; set_look_at(m, w, 10.0, 40.0); }
        G::Swell { target } => {
            let d = match target.and_then(|t| srv.liv(t)) {
                None => -1,
                Some(t) if dist2(m.pos, t.pos) > 49.0 => -1,
                Some(t) => if srv.sees(m, &t) { 1 } else { -1 },
            };
            srv.set_swell_dir(m, d);
        }
        G::Bow { speed, interval, radius_sqr, attack, see, cw, back, strafe } => {
            let Some(t) = m.target.and_then(|t| srv.liv(t)) else { return };
            let d = dist2(m.pos, t.pos);
            let bl = srv.sees(m, &t);
            let bl2 = *see > 0;
            if bl != bl2 { *see = 0; }
            if bl { *see += 1; } else { *see -= 1; }
            if !(d > *radius_sqr as f64) && *see >= 20 { m.nav.stop(); *strafe += 1; }
            else { srv.move_to_entity(m, &t, *speed); *strafe = -1; }
            if *strafe >= 20 {
                if (m.rng.next_float() as f64) < 0.3 { *cw = !*cw; }
                if (m.rng.next_float() as f64) < 0.3 { *back = !*back; }
                *strafe = 0;
            }
            if *strafe > -1 {
                if d > (*radius_sqr * 0.75) as f64 { *back = false; } else if d < (*radius_sqr * 0.25) as f64 { *back = true; }
                m.mv = Move { op: 2, sf: if *back { -0.5 } else { 0.5 }, sr: if *cw { 0.5 } else { -0.5 }, speed: 0.25, ..m.mv };
                mob_look_at(m, &t, 30.0, 30.0);
            } else { set_look_at_entity(m, &t, 30.0, 30.0); }
            if m.using.is_some() {
                if !bl && *see < -60 { m.using = None; m.using_ticks = 0; m.dirty.living_flags = true; }
                else if bl {
                    let i = m.using_ticks;
                    if i >= 20 {
                        m.using = None; m.using_ticks = 0; m.dirty.living_flags = true;
                        let f = (i as f32) / 20.0; let p = ((f * f + f * 2.0) / 3.0).min(1.0);
                        srv.perform_ranged_attack(m, &t, p);
                        *attack = *interval;
                    }
                }
            } else {
                *attack -= 1;
                if *attack <= 0 && *see >= -60 { m.using = Some(72000); m.using_ticks = 0; m.dirty.living_flags = true; }
            }
        }
        G::Tempt { speed, player, .. } => {
            let Some(l) = player.and_then(|p| srv.liv(p)) else { return };
            set_look_at(m, [l.pos[0], l.eye_y(), l.pos[2]], 75.0 + 20.0, 40.0);
            if dist2(m.pos, l.pos) < 6.25 { m.nav.stop(); } else { srv.move_to_entity(m, &l, *speed); }
        }
        G::FollowParent { speed, parent, recalc } => {
            *recalc -= 1;
            if *recalc <= 0 { *recalc = reduced(10); if let Some(p) = parent.and_then(|p| srv.liv(p)) { srv.move_to_entity(m, &p, *speed); } }
        }
        G::EatBlock { tick } => {
            *tick = (*tick - 1).max(0);
            if *tick == reduced(4) {
                let c = m.cell();
                if srv.s.name(c[0], c[1], c[2]) == "short_grass" {
                    if srv.rule("mobGriefing") { crate::redstone::level_destroy(&mut srv.s, c, false); }
                    sheep_ate(srv, m);
                } else if srv.s.name(c[0], c[1] - 1, c[2]) == "grass_block" {
                    if srv.rule("mobGriefing") { let dirt = srv.d.bid("dirt"); crate::redstone::level_set(&mut srv.s, [c[0], c[1] - 1, c[2]], dirt, 2); }
                    sheep_ate(srv, m);
                }
            }
        }
        _ => {}
    }
}
/// DefendVillageTargetGoal's potentialTarget is a player object: once it is seen dead or gone, the respawned player is another one.
fn note_gone(srv: &Server, potential: Option<i32>, gone: &mut bool) {
    if potential.map_or(false, |p| !srv.liv(p).map_or(false, |l| l.alive)) { *gone = true; }
}
/// Sheep.ate: the wool grows back; a lamb grows (ageUp 60).
fn sheep_ate(srv: &mut Server, m: &mut Mob) { if m.own.sheared { m.own.sheared = false; m.dirty.own = true; } if m.baby { srv.age_up(m, 60, false); } }
/// Mob.setAggressive (DATA_MOB_FLAGS_ID bit 2).
fn set_aggressive(m: &mut Mob, b: bool) { if m.aggressive != b { m.aggressive = b; m.dirty.mob_flags = true; } }
/// LivingEntity.swing(MAIN_HAND): the animation to everyone around.
pub fn swing(srv: &mut Server, m: &mut Mob) {
    if !m.swinging || m.swing_time >= 3 || m.swing_time < 0 { m.swing_time = -1; m.swinging = true; srv.ents.ev.push(super::track::Ev::Swing(m.id)); }
}
/// TargetGoal.canContinueToUse.
pub(super) fn target_continue(srv: &mut Server, m: &mut Mob, t: &mut Tgt) -> bool {
    let Some(id) = m.target.or(t.target_mob) else { return false };
    let Some(l) = srv.liv(id) else { return false };
    if !l.enemy_ok() || (l.player.is_some() && srv.difficulty == 0) { return false; }
    let d = m.a.follow.value();
    if dist2(m.pos, l.pos) > d * d { return false; }
    if t.must_see {
        if srv.sees(m, &l) { t.unseen = 0; } else { t.unseen += 1; if t.unseen > reduced(t.unseen_memory) { return false; } }
    }
    m.target = Some(id);
    true
}
/// TargetGoal.canAttack.
pub(super) fn can_attack(srv: &mut Server, m: &mut Mob, t: &mut Tgt, l: &Liv, c: &Cond) -> bool {
    if !srv.cond_test(m, c, l) { return false; }
    if t.must_reach {
        t.reach_cache_time -= 1;
        if t.reach_cache_time <= 0 { t.reach_cache = 0; }
        if t.reach_cache == 0 {
            t.reach_cache_time = reduced(10 + m.rng.next_int_b(5));
            let ok = srv.create_path_entity(m, l, 0).and_then(|p| p.end().copied()).map_or(false, |n| { let (i, j) = (n.x - l.pos[0].floor() as i32, n.z - l.pos[2].floor() as i32); ((i * i + j * j) as f64) <= 2.25 });
            t.reach_cache = if ok { 1 } else { 2 };
        }
        if t.reach_cache == 2 { return false; }
    }
    true
}
/// HurtByTargetGoal.alertOthers: mobs of the same type within the follow range (10 up and down) without a target take the attacker.
fn alert_others(srv: &mut Server, m: &mut Mob) {
    let d = m.a.follow.value();
    let c = [m.pos[0].floor(), m.pos[1].floor(), m.pos[2].floor()];
    let b = [c[0] - d, c[1] - 10.0, c[2] - d, c[0] + 1.0 + d, c[1] + 1.0 + 10.0, c[2] + 1.0 + d];
    let who = m.hurt_by;
    for l in srv.entities_in(b, Some(m.id)) {
        if !super::undead::alert_class(m.kind, l.kind) { continue; }
        if let Some(o) = srv.ents.get_mut(l.id) { if o.target.is_none() { o.target = who; } }
    }
}
/// TemptGoal's nearest player holding the food (within 10, line of sight ignored).
fn tempt_player(srv: &mut Server, m: &mut Mob, items: &[&str]) -> Option<i32> {
    let c = Cond { los: false, ..Cond::non_combat(10.0) };
    let mut best: Option<(f64, i32)> = None;
    for pi in 0..srv.players.len() {
        let p = &srv.players[pi];
        let holds = |s: &super::super::items::Slot| s.as_ref().map_or(false, |i| items.contains(&i.id.as_str()));
        if !(holds(p.held_item()) || holds(&p.inv[45])) { continue; }
        let l = srv.player_liv(pi);
        if !srv.cond_test(m, &c, &l) { continue; }
        let d = dist2(l.pos, m.pos);
        if best.map_or(true, |b| d < b.0) { best = Some((d, l.id)); }
    }
    best.map(|b| b.1)
}
/// LivingEntity.getLastDamageSource: forgotten 40 ticks after the hit (unit DT12: PanicGoal.shouldPanic ends then).
pub(super) fn last_damage_source(srv: &Server, m: &mut Mob) -> Option<&'static str> {
    if srv.game_time() - m.last_damage_stamp > 40 { m.last_damage = None; }
    m.last_damage
}
/// PanicGoal.lookForWater: the closest water cell within 5 sideways and 1 up or down (BlockPos.findClosestMatch), when not inside a block.
fn look_for_water(srv: &Server, m: &Mob) -> Option<[i32; 3]> {
    let c = m.cell();
    if !srv.bf(c).empty { return None; }
    // BlockPos.withinManhattan order: by Manhattan distance, then the generator's order
    let mut cands: Vec<[i32; 3]> = vec![];
    for dy in -1..=1 { for dx in -5..=5 { for dz in -5..=5 { cands.push([dx, dy, dz]); } } }
    cands.sort_by_key(|d| d[0].abs() + d[1].abs() + d[2].abs());
    cands.into_iter().map(|d| [c[0] + d[0], c[1] + d[1], c[2] + d[2]]).find(|p| srv.bf(*p).fluid == 1)
}

// ---- the random positions (RandomPos, DefaultRandomPos, LandRandomPos, GoalUtils) ----
/// PathfinderMob.getWalkTargetValue: monsters prefer the dark (0.5 - the light's magic value), animals grass (10) or the light.
pub fn walk_target(srv: &mut Server, m: &Mob, p: [i32; 3]) -> f32 {
    if let Some(v) = super::cave::walk_target(srv, m, p) { return v; }
    if let Some(v) = super::water::walk_target(srv, m, p) { return v; }
    if let Some(v) = super::nether::walk_target(srv, m, p) { return v; }
    if let Some(v) = super::amphib::walk_target(srv, m, p) { return v; }
    if let Some(v) = super::pet::walk_target(srv, m, p) { return v; }
    if m.kind == Kind::IronGolem || m.kind == Kind::Villager { return 0.0; }   // PathfinderMob's default
    if matches!(m.kind, Kind::Warden | Kind::Allay) { return 0.0; }   // Warden.getWalkTargetValue, the allay's PathfinderMob default (mob/boss/)
    if m.kind.monster() { return -(super::light_magic_at(srv, p) - 0.5); }
    if srv.s.name(p[0], p[1] - 1, p[2]) == "grass_block" { 10.0 } else { super::light_magic_at(srv, p) - 0.5 }
}
pub(super) fn gen_dir(m: &mut Mob, i: i32, j: i32) -> [i32; 3] { let k = m.rng.next_int_b(2 * i + 1) - i; let l = m.rng.next_int_b(2 * j + 1) - j; let n = m.rng.next_int_b(2 * i + 1) - i; [k, l, n] }
pub(super) fn toward(m: &Mob, d: [i32; 3]) -> [i32; 3] { [(d[0] as f64 + m.pos[0]).floor() as i32, (d[1] as f64 + m.pos[1]).floor() as i32, (d[2] as f64 + m.pos[2]).floor() as i32] }
pub(super) fn outside(p: [i32; 3]) -> bool { p[1] < crate::tile::MINY || p[1] > crate::tile::MINY + crate::tile::HEIGHT }
/// PathNavigation.isStableDestination: the block below renders solid.
pub(super) fn stable(srv: &Server, p: [i32; 3]) -> bool { srv.bf([p[0], p[1] - 1, p[2]]).solid_render }
/// The mob's navigation's isStableDestination (AmphibiousPathNavigation's: amphib/).
pub(super) fn stable_for(srv: &Server, m: &Mob, p: [i32; 3]) -> bool { super::amphib::stable(srv, m, p).unwrap_or_else(|| stable(srv, p)) }
pub(super) fn has_malus(srv: &Server, m: &Mob, p: [i32; 3]) -> bool { let t = path_type_static(&srv.s, &srv.ents.table, p); m.malus[t as usize].unwrap_or(t.malus()) != 0.0 }
pub(super) fn pick(srv: &mut Server, m: &mut Mob, cands: &mut dyn FnMut(&mut Server, &mut Mob) -> Option<[i32; 3]>) -> Option<[f64; 3]> {
    let mut best: Option<(f32, [i32; 3])> = None;
    for _ in 0..10 {
        if let Some(p) = cands(srv, m) { let e = walk_target(srv, m, p); if best.map_or(true, |b| e > b.0) { best = Some((e, p)); } }
    }
    best.map(|b| [b.1[0] as f64 + 0.5, b.1[1] as f64, b.1[2] as f64 + 0.5])
}
/// DefaultRandomPos.getPos.
pub fn default_random_pos(srv: &mut Server, m: &mut Mob, i: i32, j: i32) -> Option<[f64; 3]> {
    pick(srv, m, &mut |srv: &mut Server, m: &mut Mob| { let d = gen_dir(m, i, j); let p = toward(m, d); if !outside(p) && stable_for(srv, m, p) && !has_malus(srv, m, p) { Some(p) } else { None } })
}
/// LandRandomPos.getPos: the cell moved up out of solid blocks, not water, no malus.
pub fn land_random_pos(srv: &mut Server, m: &mut Mob, i: i32, j: i32) -> Option<[f64; 3]> {
    pick(srv, m, &mut |srv: &mut Server, m: &mut Mob| {
        let d = gen_dir(m, i, j); let mut p = toward(m, d);
        if outside(p) || !stable_for(srv, m, p) { return None; }
        p = move_up_out_of_solid(srv, m, p)?;
        Some(p)
    })
}
/// LandRandomPos.movePosUpOutOfSolid: up out of solid blocks, then neither water nor a malus.
pub(super) fn move_up_out_of_solid(srv: &Server, m: &Mob, mut p: [i32; 3]) -> Option<[i32; 3]> {
    if srv.bf(p).solid { p[1] += 1; while p[1] < crate::tile::MINY + crate::tile::HEIGHT && srv.bf(p).solid { p[1] += 1; } }
    if srv.bf(p).fluid == 1 || has_malus(srv, m, p) { None } else { Some(p) }
}

// ---- controls ----
/// LookControl.setLookAt(x, y, z, yMax, xMax).
pub fn set_look_at(m: &mut Mob, w: [f64; 3], y: f32, x: f32) { m.look = Look { y_max: y, x_max: x, cooldown: 2, wanted: w }; }
fn set_look_at_entity(m: &mut Mob, t: &Liv, y: f32, x: f32) { set_look_at(m, [t.pos[0], t.eye_y(), t.pos[2]], y, x); }
/// Mob.lookAt(entity, yMax, xMax): the body's yaw and pitch turn directly.
pub(crate) fn mob_look_at(m: &mut Mob, t: &Liv, f: f32, g: f32) {
    let d = t.pos[0] - m.pos[0]; let e = t.pos[2] - m.pos[2];
    let h = t.eye_y() - m.eye_y();
    let i = (d * d + e * e).sqrt();
    let j = crate::deg::to_deg(atan2(e, d)) - 90.0;
    let k = -(crate::deg::to_deg(atan2(h, i)));
    let rl = |a: f32, b: f32, h: f32| a + wrap(b - a).clamp(-h, h);
    m.pitch = rl(m.pitch, k, g); m.yaw = rl(m.yaw, j, f);
}
/// LookControl.tick (+ clampHeadRotationToBody while navigating).
pub fn look_control(_srv: &mut Server, m: &mut Mob) {
    // PhantomLookControl.tick does nothing
    if m.kind == Kind::Phantom { return; }
    if _srv.amph_look_control(m) || _srv.water_look_control(m) { return; }
    // BeeLookControl (pet/bee.rs)
    if super::pet::bee::look_skip(m) { return; }
    if !super::pet::bee::keeps_pitch(m) { m.pitch = 0.0; }
    if m.look.cooldown > 0 {
        m.look.cooldown -= 1;
        let (d, f) = (m.look.wanted[0] - m.pos[0], m.look.wanted[2] - m.pos[2]);
        let e = m.look.wanted[1] - m.eye_y();
        if f.abs() > 1.0E-5f32 as f64 || d.abs() > 1.0E-5f32 as f64 {
            let y = crate::deg::to_deg(atan2(f, d)) - 90.0;
            m.head = rot_towards(m.head, y, m.look.y_max);
        }
        let g = (d * d + f * f).sqrt();
        if e.abs() > 1.0E-5f32 as f64 || g.abs() > 1.0E-5f32 as f64 {
            let x = -(crate::deg::to_deg(atan2(e, g)));
            m.pitch = rot_towards(m.pitch, x, m.look.x_max);
        }
    } else { m.head = rot_towards(m.head, m.body, 10.0); }
    if !m.nav.is_done() { m.head = rotate_if_necessary(m.head, m.body, super::pet::max_head_y_rot(m)); }
}
fn rot_towards(f: f32, g: f32, h: f32) -> f32 { let i = wrap(g - f); f + i.clamp(-h, h) }
/// MoveControl.tick.
pub fn move_control(srv: &mut Server, m: &mut Mob) {
    if super::undead::drowned_move_control(srv, m) { return; }
    if super::slime::move_control(m) || super::phantom::move_control(m) { return; }
    if srv.amph_move_control(m) || srv.water_move_control(m) { return; }
    if super::nether::move_control(srv, m) { return; }
    if super::pet::move_control(srv, m) { return; }
    if super::boss::move_control(m) { return; }
    match m.mv.op {
        2 => {
            let f = m.a.speed.value() as f32;
            let g = m.mv.speed as f32 * f;
            let (mut h, mut i) = (m.mv.sf, m.mv.sr);
            let mut j = (h * h + i * i).sqrt();
            if j < 1.0 { j = 1.0; }
            j = g / j; h *= j; i *= j;
            let (k, l) = (mth_sin(m.yaw * DEG), mth_cos(m.yaw * DEG));
            let (mm, n) = (h * l - i * k, i * l + h * k);
            let p = [(m.pos[0] + mm as f64).floor() as i32, m.pos[1].floor() as i32, (m.pos[2] + n as f64).floor() as i32];
            if path_type_static(&srv.s, &srv.ents.table, p) != Pt::Walkable { m.mv.sf = 1.0; m.mv.sr = 0.0; }
            m.speed = g; m.zza = m.mv.sf; m.xxa = m.mv.sr;
            m.mv.op = 0;
        }
        1 => {
            m.mv.op = 0;
            let (d, e, o) = (m.mv.wanted[0] - m.pos[0], m.mv.wanted[2] - m.pos[2], m.mv.wanted[1] - m.pos[1]);
            let p = d * d + o * o + e * e;
            if p < 2.5000003E-7f32 as f64 { m.zza = 0.0; return; }
            let n = crate::deg::to_deg(atan2(e, d)) - 90.0;
            m.yaw = rotlerp(m.yaw, n, 90.0);
            let sp = (m.mv.speed * m.a.speed.value()) as f32;
            m.speed = sp; m.zza = sp;
            let c = m.cell();
            let b = srv.bf(c);
            let top = if b.empty { 0.0 } else { b.top };
            if o > m.a.step.value() as f32 as f64 && d * d + e * e < (m.w.max(1.0)) as f64 || !b.empty && m.pos[1] < top + c[1] as f64 && !b.doors && !b.fences {
                m.jump_ctl = true; m.mv.op = 3;
            }
        }
        3 => { let sp = (m.mv.speed * m.a.speed.value()) as f32; m.speed = sp; m.zza = sp; if m.ground { m.mv.op = 0; } }
        _ => m.zza = 0.0,
    }
}
/// MoveControl.rotlerp (kept within 0..360).
fn rotlerp(f: f32, g: f32, h: f32) -> f32 { let i = wrap(g - f).clamp(-h, h); let mut j = f + i; if j < 0.0 { j += 360.0; } else if j > 360.0 { j -= 360.0; } j }
/// MoveControl.setWantedPosition.
pub fn set_wanted(m: &mut Mob, w: [f64; 3], mut speed: f64) {
    if m.kind == Kind::Rabbit { speed = super::pet::rabbit::wanted_speed(m, speed); }   // RabbitMoveControl.setWantedPosition (unit DT12)
    m.mv.wanted = w; m.mv.speed = speed; if m.mv.op != 3 { m.mv.op = 1; } }

// ---- navigation ----
impl Server {
    /// GroundPathNavigation.createPath(BlockPos): a target in air goes down to the ground below (or up out of the void), a target inside
    /// solid blocks goes up out of them; then PathNavigation.createPath (8 blocks of region margin).
    pub fn create_path(&mut self, m: &mut Mob, mut p: [i32; 3], reach: i32) -> Option<Path> {
        if matches!(m.kind, Kind::Spider | Kind::CaveSpider) { m.nav_spider = Some(p); }
        if super::navtrace::on() && (super::amphib::amph_nav(m.kind) != 0 || super::water::mine(m.kind) || super::pet::fly::flies(m.kind)) { super::navtrace::create_path(self, m, p, reach); }
        if let Some(r) = self.amph_create_path(m, p, reach) { return r; }
        if let Some(r) = self.water_create_path(m, p, reach) { return r; }
        if let Some(r) = self.fly_create_path(m, p, reach) { return r; }
        if self.s.blk(p[0], p[1], p[2]).is_none() { return None; }
        let air = |srv: &Server, q: [i32; 3]| srv.bf(q).air;
        let miny = crate::tile::MINY; let maxy = miny + crate::tile::HEIGHT;
        if air(self, p) {
            let mut q = [p[0], p[1] - 1, p[2]];
            while q[1] > miny && air(self, q) { q[1] -= 1; }
            if q[1] > miny { return self.create_path_raw(m, [q[0], q[1] + 1, q[2]], reach); }
            while q[1] < maxy && air(self, q) { q[1] += 1; }
            p = q;
        }
        if !self.bf(p).solid { return self.create_path_raw(m, p, reach); }
        let mut q = [p[0], p[1] + 1, p[2]];
        while q[1] < maxy && self.bf(q).solid { q[1] += 1; }
        self.create_path_raw(m, q, reach)
    }
    /// PathNavigation.createPath(Set, 8, false, reach, FOLLOW_RANGE).
    fn create_path_raw(&mut self, m: &mut Mob, p: [i32; 3], reach: i32) -> Option<Path> {
        if super::navtrace::on() && !(super::amphib::amph_nav(m.kind) != 0 || super::water::mine(m.kind) || super::pet::fly::flies(m.kind)) { super::navtrace::create_path(self, m, p, reach); }
        if m.pos[1] < crate::tile::MINY as f64 { return None; }
        if !(m.ground || m.in_water || m.in_lava()) { return None; }
        if let Some(cur) = &m.nav.path { if !cur.is_done() && m.nav.target_pos == Some(p) { return Some(cur.clone()); } }
        let f = m.a.follow.value() as f32;
        let who = m.path_who(self.difficulty);
        let path = find_path(&self.s, &self.ents.table, &who, p, f, reach, m.nav.max_visited, m.nav.mult);
        if let Some(pa) = &path { m.nav.target_pos = Some(pa.target); m.nav.reach = reach; m.nav.timeout_node = [0; 3]; m.nav.timeout_timer = 0; m.nav.timeout_limit = 0.0; m.nav.stuck = false; }
        path
    }
    /// PathNavigation.createPath(Set<BlockPos>, reach) (AcquirePoi.findPathToPois): no ground snapping, the targets searched together.
    pub fn create_path_set(&mut self, m: &mut Mob, set: &[[i32; 3]], reach: i32) -> Option<Path> {
        if set.is_empty() || m.pos[1] < crate::tile::MINY as f64 { return None; }
        if !(m.ground || m.in_water || m.in_lava()) { return None; }
        if let Some(cur) = &m.nav.path { if !cur.is_done() && m.nav.target_pos.map_or(false, |t| set.contains(&t)) { return Some(cur.clone()); } }
        let f = m.a.follow.value() as f32;
        let who = m.path_who(self.difficulty);
        let path = super::path::find_path_multi(&self.s, &self.ents.table, &who, set, f, reach, m.nav.max_visited, m.nav.mult);
        if let Some(pa) = &path { m.nav.target_pos = Some(pa.target); m.nav.reach = reach; m.nav.timeout_node = [0; 3]; m.nav.timeout_timer = 0; m.nav.timeout_limit = 0.0; m.nav.stuck = false; }
        path
    }
    pub fn create_path_entity(&mut self, m: &mut Mob, t: &Liv, reach: i32) -> Option<Path> { self.create_path(m, [t.pos[0].floor() as i32, t.pos[1].floor() as i32, t.pos[2].floor() as i32], reach) }
    /// PathNavigation.moveTo(path, speed).
    pub fn move_to_path(&mut self, m: &mut Mob, path: Option<Path>, speed: f64) -> bool {
        let some = path.is_some();
        let r = self.move_to_path_inner(m, path, speed);
        if some { super::navtrace::move_to(self, m, r); }
        r
    }
    fn move_to_path_inner(&mut self, m: &mut Mob, path: Option<Path>, speed: f64) -> bool {
        let Some(path) = path else { m.nav.path = None; return false };
        if !m.nav.path.as_ref().map_or(false, |c| path.same_as(c)) { m.nav.path = Some(path); }
        if m.nav.is_done() { return false; }
        self.trim_path(m);
        if m.nav.path.as_ref().map_or(0, |p| p.nodes.len()) == 0 { return false; }
        m.nav.speed = speed;
        m.nav.last_stuck_check = m.nav.tick;
        m.nav.last_stuck_pos = self.temp_pos(m);
        true
    }
    pub fn move_to_pos(&mut self, m: &mut Mob, w: [f64; 3], speed: f64) -> bool {
        let p = self.create_path(m, [w[0].floor() as i32, w[1].floor() as i32, w[2].floor() as i32], 1);
        self.move_to_path(m, p, speed)
    }
    /// PathNavigation.moveTo(entity, speed) (WallClimberNavigation keeps the position when there is no path).
    pub fn move_to_entity(&mut self, m: &mut Mob, t: &Liv, speed: f64) -> bool {
        let p = self.create_path_entity(m, t, 1);
        if matches!(m.kind, Kind::Spider | Kind::CaveSpider) && p.is_none() { m.nav_spider = Some([t.pos[0].floor() as i32, t.pos[1].floor() as i32, t.pos[2].floor() as i32]); m.nav.speed = speed; return true; }
        p.is_some() && self.move_to_path(m, p, speed)
    }
    /// GroundPathNavigation.getTempMobPos: the feet + 0.5 floored.
    fn temp_pos(&self, m: &Mob) -> [f64; 3] { if super::pet::fly::flies(m.kind) { return m.pos; } [m.pos[0], (m.pos[1] + 0.5).floor(), m.pos[2]] }
    /// PathNavigation.trimPath (cauldrons lift the node) and GroundPathNavigation's avoidSun truncation.
    fn trim_path(&mut self, m: &mut Mob) {
        let Some(path) = m.nav.path.as_mut() else { return };
        for i in 0..path.nodes.len() {
            let n = path.nodes[i];
            if self.bf(n.pos()).cauldron {
                path.nodes[i].y += 1;
                if i + 1 < path.nodes.len() && n.y >= path.nodes[i + 1].y { let mut nx = path.nodes[i + 1]; nx.y = n.y + 1; path.nodes[i + 1] = nx; }
            }
        }
        if m.nav.avoid_sun {
            let c = [m.pos[0].floor() as i32, (m.pos[1] + 0.5).floor() as i32, m.pos[2].floor() as i32];
            if crate::ticking::sky_light(&mut self.s, c) >= 15 { return; }
            let Some(path) = m.nav.path.as_mut() else { return };
            let nodes: Vec<[i32; 3]> = path.nodes.iter().map(|n| n.pos()).collect();
            for (i, p) in nodes.iter().enumerate() { if crate::ticking::sky_light(&mut self.s, *p) >= 15 { if let Some(pa) = m.nav.path.as_mut() { pa.nodes.truncate(i); } return; } }
        }
    }
    /// PathNavigation.tick (WallClimberNavigation's for spiders).
    pub fn nav_tick(&mut self, m: &mut Mob) {
        if self.amph_nav_tick(m) || self.water_nav_tick(m) || self.boss_nav_tick(m) || self.fly_nav_tick(m) { return; }
        if matches!(m.kind, Kind::Spider | Kind::CaveSpider) && m.nav.is_done() {
            if let Some(p) = m.nav_spider {
                let w = m.w as f64;
                let close = |q: [i32; 3]| dist2([q[0] as f64 + 0.5, q[1] as f64 + 0.5, q[2] as f64 + 0.5], m.pos) < w * w;
                if !close(p) && (!(m.pos[1] > p[1] as f64) || !close([p[0], m.pos[1].floor() as i32, p[2]])) { set_wanted(m, [p[0] as f64, p[1] as f64, p[2] as f64], m.nav.speed); }
                else { m.nav_spider = None; }
            }
            return;
        }
        m.nav.tick += 1;
        if m.nav.delayed { self.recompute_path(m); }
        if m.nav.is_done() { return; }
        if m.ground || m.in_water || m.in_lava() { self.follow_path(m); }
        else if let Some(path) = &m.nav.path {
            if !path.is_done() {
                let v = self.temp_pos(m); let n = path.entity_pos_at(m.w, path.next);
                if v[1] > n[1] && !m.ground && v[0].floor() == n[0].floor() && v[2].floor() == n[2].floor() { if let Some(p) = m.nav.path.as_mut() { p.next += 1; } }
            }
        }
        if m.nav.is_done() { return; }
        let Some(path) = &m.nav.path else { return };
        let v = path.entity_pos_at(m.w, path.next);
        let c = [v[0].floor() as i32, v[1].floor() as i32, v[2].floor() as i32];
        let gy = if self.bf([c[0], c[1] - 1, c[2]]).air { v[1] } else { super::path::floor_level(&self.s, &self.ents.table, c) };
        let sp = m.nav.speed;
        set_wanted(m, [v[0], gy, v[2]], sp);
    }
    /// PathNavigation.recomputePath (at most every 20 ticks).
    fn recompute_path(&mut self, m: &mut Mob) {
        if self.game_time() - m.nav.time_last_recompute > 20 {
            if let Some(t) = m.nav.target_pos { m.nav.path = None; let r = m.nav.reach; m.nav.path = self.create_path(m, t, r); m.nav.time_last_recompute = self.game_time(); m.nav.delayed = false; }
        } else { m.nav.delayed = true; }
    }
    /// PathNavigation.followThePath and doStuckDetection.
    fn follow_path(&mut self, m: &mut Mob) {
        let v = self.temp_pos(m);
        m.nav.max_dist_wp = if m.w > 0.75 { m.w / 2.0 } else { 0.75 - m.w / 2.0 };
        let Some(path) = m.nav.path.clone() else { return };
        let np = path.next_pos();
        let d = (m.pos[0] - (np[0] as f64 + 0.5)).abs(); let e = (m.pos[1] - np[1] as f64).abs(); let f = (m.pos[2] - (np[2] as f64 + 0.5)).abs();
        let w = m.nav.max_dist_wp as f64;
        let close = d < w && f < w && e < 1.0;
        let ty = path.nodes[path.next].ty;
        let can_cut = ty != Pt::DangerFire && ty != Pt::DangerOther && ty != Pt::WalkableDoor;
        if close || can_cut && self.target_next_in_direction(m, &path, v) { if let Some(p) = m.nav.path.as_mut() { p.next += 1; } }
        // doStuckDetection
        if m.nav.tick - m.nav.last_stuck_check > 100 {
            let sp = m.speed;
            let f = if sp >= 1.0 { sp } else { sp * sp };
            let g = f * 100.0 * 0.25;
            if dist2(v, m.nav.last_stuck_pos) < (g * g) as f64 { m.nav.stuck = true; m.nav.path = None; } else { m.nav.stuck = false; }
            m.nav.last_stuck_check = m.nav.tick; m.nav.last_stuck_pos = v;
        }
        if let Some(path) = &m.nav.path {
            if !path.is_done() {
                let n = path.next_pos();
                let l = self.game_time();
                if n == m.nav.timeout_node { m.nav.timeout_timer += l - m.nav.last_timeout_check; }
                else {
                    m.nav.timeout_node = n;
                    let d = dist2(v, [n[0] as f64 + 0.5, n[1] as f64, n[2] as f64 + 0.5]).sqrt();
                    m.nav.timeout_limit = if m.speed > 0.0 { d / m.speed as f64 * 20.0 } else { 0.0 };
                }
                if m.nav.timeout_limit > 0.0 && (m.nav.timeout_timer as f64) > m.nav.timeout_limit * 3.0 { m.nav.timeout_node = [0; 3]; m.nav.timeout_timer = 0; m.nav.timeout_limit = 0.0; m.nav.stuck = false; m.nav.path = None; }
                m.nav.last_timeout_check = l;
            }
        }
    }
    /// PathNavigation.shouldTargetNextNodeInDirection (canMoveDirectly is false for ground navigation).
    fn target_next_in_direction(&self, m: &Mob, path: &Path, v: [f64; 3]) -> bool {
        if path.next + 1 >= path.nodes.len() { return false; }
        let n = path.next_pos();
        let a = [n[0] as f64 + 0.5, n[1] as f64, n[2] as f64 + 0.5];
        if !(dist2(v, a) < 4.0) { return false; }
        let n2 = path.nodes[path.next + 1].pos();
        let b = [n2[0] as f64 + 0.5, n2[1] as f64, n2[2] as f64 + 0.5];
        let s = [a[0] - v[0], a[1] - v[1], a[2] - v[2]];
        let t = [b[0] - v[0], b[1] - v[1], b[2] - v[2]];
        let (d, e) = (s[0] * s[0] + s[1] * s[1] + s[2] * s[2], t[0] * t[0] + t[1] * t[1] + t[2] * t[2]);
        if !(e < d) && !(d < 0.5) { return false; }
        let norm = |x: [f64; 3]| { let l = (x[0] * x[0] + x[1] * x[1] + x[2] * x[2]).sqrt(); if l < 1.0E-4 { [0.0; 3] } else { [x[0] / l, x[1] / l, x[2] / l] } };
        let (s, t) = (norm(s), norm(t));
        let _ = m;
        t[0] * s[0] + t[1] * s[1] + t[2] * s[2] < 0.0
    }
    /// Mob.doHurtTarget (Zombie's fire spreading, Creeper's no-op): the attack damage on the target, the attack knockback.
    pub fn do_hurt_target(&mut self, m: &mut Mob, t: &Liv) -> bool {
        if m.kind == Kind::Creeper { return true; }
        if m.kind == Kind::IronGolem { return self.golem_hurt_target(m, t); }
        if m.kind == Kind::Rabbit { return self.rabbit_hurt_target(m, t); }
        if m.kind == Kind::Bee { return self.bee_hurt_target(m, t); }
        // Panda.doHurtTarget (pet/panda.rs)
        super::pet::panda::did_bite(m);
        if let Some(r) = self.neth_hurt_target(m, t) { return r; }
        // Ravager.doHurtTarget: attackTick, event 4 (mob/illager/)
        if m.kind == Kind::Ravager { self.ill_hurt_target(m); }
        // Warden.doHurtTarget: event 4, the impact sound's pitch (mob/boss/warden.rs)
        if m.kind == Kind::Warden { self.warden_hurt_target_pre(m); }
        let weapon = m.equip[0].as_ref().map(|i| weapon_damage(&i.id)).unwrap_or(0.0);
        // EnchantmentHelper.modifyDamage of the weapon against the target (mob/enchant.rs)
        let f = (m.a.damage.value() + weapon) as f32 + super::enchant::damage_bonus(m.equip[0].as_ref(), Some(t.kind.map_or("player", |k| k.name())), false);
        let src = super::Src { ty: "mob_attack", attacker: Some(m.id), direct: Some(m.id), pos: Some(m.pos), direct_vel: None };
        let bl = match t.player { Some(pi) => self.player_hurt(pi, f, src), None => self.hurt_mob_id(t.id, f, src) };
        if bl {
            let g = m.a.attack_kb.value() as f32 + super::enchant::knockback_bonus(m.equip[0].as_ref(), false);
            if g > 0.0 {
                let (s, c) = (mth_sin(m.yaw * DEG) as f64, -(mth_cos(m.yaw * DEG) as f64));
                match t.player { Some(pi) => self.player_knockback(pi, (g * 0.5) as f64, s, c), None => if let Some(o) = self.ents.get_mut(t.id) { super::knockback(o, (g * 0.5) as f64, s, c); } }
                m.vel = [m.vel[0] * 0.6, m.vel[1], m.vel[2] * 0.6];
            }
            // EnchantmentHelper.doPostAttackEffects: the victim's thorns first (enchant_more.rs), then fire aspect (a player: serve/burn.rs)
            self.thorns_vs_mob(t.id, m);
            let ft = super::enchant::fire_aspect_ticks(m.equip[0].as_ref());
            if ft > 0 { if let Some(pi) = t.player { self.ignite_player(pi, ft); } else if let Some(o) = self.ents.get_mut(t.id) { if o.fire < ft { o.fire = ft; o.dirty.flags = true; } } }
            m.last_hurt_mob = Some(t.id);
            self.u1_killed(m, t);
            if super::undead::zombie_like(m.kind) {
                let (eff, _) = self.local_difficulty();
                if m.equip[0].is_none() && m.on_fire() && m.rng.next_float() < eff * 0.3 {
                    let secs = 2 * eff as i32;
                    if let Some(pi) = t.player { self.ignite_player(pi, secs * 20); } else if let Some(o) = self.ents.get_mut(t.id) { if o.fire < secs * 20 { o.fire = secs * 20; o.dirty.flags = true; } }
                }
            }
            self.u1_hurt_target(m, t);
            self.cave_hurt_target(m, t);
        }
        bl
    }
    /// Hurting a mob that is in the list (not the one ticking).
    pub fn hurt_mob_id(&mut self, id: i32, f: f32, src: super::Src) -> bool {
        let Some(&i) = self.ents.ix.get(&id) else { return false };
        let Some(mut o) = self.ents.mobs[i].take() else { return false };
        let r = self.mob_hurt(&mut o, f, src);
        self.ents.mobs[i] = Some(o);
        r
    }
}
/// The attack damage modifiers of the weapons a mob may hold (Item attribute modifiers: the tool's damage minus the base 1).
pub fn weapon_damage(id: &str) -> f64 {
    match id {
        "wooden_sword" | "golden_sword" => 3.0, "stone_sword" => 4.0, "iron_sword" => 5.0, "diamond_sword" => 6.0, "netherite_sword" => 7.0,
        "wooden_axe" | "golden_axe" => 6.0, "stone_axe" | "iron_axe" | "diamond_axe" => 8.0, "netherite_axe" => 9.0,
        "wooden_pickaxe" | "golden_pickaxe" => 1.0, "stone_pickaxe" => 2.0, "iron_pickaxe" => 3.0, "diamond_pickaxe" => 4.0, "netherite_pickaxe" => 5.0,
        "wooden_shovel" | "golden_shovel" => 1.5, "stone_shovel" => 2.5, "iron_shovel" => 3.5, "diamond_shovel" => 4.5, "netherite_shovel" => 5.5,
        "trident" => 8.0, "mace" => 5.0, _ => 0.0,
    }
}

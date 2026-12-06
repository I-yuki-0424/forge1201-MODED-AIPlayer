//! The amphibians of vanilla 1.21.1 (unit U8, docs/proposed/fabric-engine/unit-U8.md), the water family's leftovers of unit U6:
//!   AmphibiousPathNavigation / AmphibiousNodeEvaluator (path.rs `Who.amph`): prepare's maluses (WATER 0 kept, WALKABLE 6 and WATER_BORDER 4
//!     during the search), getPathType's WATER_BORDER (a water cell with a BLOCKED side), getFloorLevel at half a block in water, findAcceptedNode
//!     taking WATER as is, getNeighbors' water cells above and below, getStart in water; the navigation: canUpdatePath always, getTempMobPos
//!     at half the height, getGroundY the node's y, canMoveDirectly only in a liquid, isStableDestination (the block below is not air;
//!     TurtlePathNavigation: water while travelling); FrogNodeEvaluator (prefersShallowSwimming, FROG_PREFER_JUMP_TO below = OPEN, its start
//!     at minY) and FrogPathNavigation.canCutCorner (not WATER_BORDER).
//!   Turtle: registerGoals (TurtlePanicGoal with lookForWater 7, TurtleBreedGoal (the egg instead of a child), TurtleLayEggGoal, TemptGoal
//!     with seagrass, TurtleGoToWaterGoal, TurtleGoHomeGoal, TurtleTravelGoal, LookAtPlayerGoal, TurtleRandomStrollGoal), the synched home /
//!     travel positions and flags, TurtleMoveControl, travel in water, aiStep's egg-laying event, ageBoundaryReached's scute, the walk
//!     target, canFallInLove, finalizeSpawn's home, checkTurtleSpawnRules, the save data.
//!   Axolotl (axolotl.rs), Frog and Tadpole (frog.rs).
//! Not here: TurtleEggBlock's hatching and trampling, the game events (no vibration system), sounds.
pub mod axolotl;
pub mod frog;
pub mod frog_jump;
pub use frog_jump::discard_friction;
#[cfg(test)]
mod tests;

use super::blocks::{Pt, Table};
use super::goals::{self, reduced, G};
use super::path::{find_path, Path, Who};
use super::{Kind, Mob, Server};
use crate::json::J;
use crate::sim::Sim;

/// The family state an amphibian carries.
#[derive(Clone, Debug, Default)]
pub struct Amph {
    /// Turtle: HOME_POS, TRAVEL_POS, HAS_EGG, LAYING_EGG, GOING_HOME, TRAVELLING, layEggCounter.
    pub home: [i32; 3], pub travel: [i32; 3], pub has_egg: bool, pub laying: bool, pub going_home: bool, pub travelling: bool, pub lay_counter: i32,
    /// Axolotl: DATA_VARIANT, DATA_PLAYING_DEAD, FROM_BUCKET; the air supply when the tick began.
    pub variant: i32, pub playing_dead: bool, pub from_bucket: bool, pub air0: i32,
    /// Frog: DATA_VARIANT_ID (0 temperate, 1 warm, 2 cold), DATA_TONGUE_TARGET_ID, DATA_POSE (0 standing, 6 long jumping, 8 croaking, 9 using tongue).
    pub frog_variant: i32, pub tongue: Option<i32>, pub pose: u8,
    /// Frog: Entity.discardFriction while long jumping (unit DT12, frog_jump.rs).
    pub discard_friction: bool,
    /// Tadpole.age.
    pub age: i32,
}

/// The family's goals (goals.rs `G::Amph`): the turtle's.
#[derive(Clone, Debug)]
pub enum GA {
    /// MoveToBlockGoal and its kinds: speed, range, vertical range, verticalSearchStart, nextStartTick, tryTicks, maxStayTicks, blockPos, reachedTarget.
    LayEgg { b: MoveTo }, GoToWater { b: MoveTo },
    GoHome { speed: f64, stuck: bool, close_ticks: i32 },
    Travel { speed: f64, stuck: bool },
    /// TurtleRandomStrollGoal (RandomStrollGoal speed, interval 100).
    Stroll { speed: f64, interval: i32, want: [f64; 3], force: bool },
}
#[derive(Clone, Debug, Default)]
pub struct MoveTo { pub speed: f64, pub range: i32, pub vert: i32, pub vstart: i32, pub next_start: i32, pub try_ticks: i32, pub max_stay: i32, pub pos: [i32; 3], pub reached: bool }
impl GA {
    pub fn flags(&self) -> u8 {
        use goals::{JUMP, MOVE};
        match self { GA::LayEgg { .. } | GA::GoToWater { .. } => MOVE | JUMP, GA::GoHome { .. } | GA::Travel { .. } | GA::Stroll { .. } => MOVE }
    }
    pub fn every_tick(&self) -> bool { matches!(self, GA::LayEgg { .. } | GA::GoToWater { .. }) }
}

/// The kinds this unit runs.
pub fn mine(k: Kind) -> bool { matches!(k, Kind::Axolotl | Kind::Turtle | Kind::Frog | Kind::Tadpole) }
/// The kinds on AmphibiousPathNavigation: 1 (Turtle, Axolotl), 2 (Frog: FrogNodeEvaluator).
pub fn amph_nav(k: Kind) -> u8 { match k { Kind::Turtle | Kind::Axolotl => 1, Kind::Frog => 2, _ => 0 } }
pub(super) fn st(m: &mut Mob) -> &mut Amph { m.amph.get_or_insert_with(Box::default) }
pub(super) fn av(m: &Mob) -> Amph { m.amph.as_deref().cloned().unwrap_or_default() }
pub fn get<T>(m: &Mob, f: impl Fn(&Amph) -> T, dflt: T) -> T { m.amph.as_deref().map_or(dflt, f) }
/// BlockTags.SAND (TurtleEggBlock.isSand).
pub fn is_sand(n: &str) -> bool { matches!(n, "sand" | "red_sand" | "suspicious_sand") }
/// TurtleEggBlock.onSand: sand below.
pub fn on_sand(srv: &Server, p: [i32; 3]) -> bool { is_sand(srv.s.name(p[0], p[1] - 1, p[2])) }
/// BlockPos.closerToCenterThan(position, d).
pub fn closer_to_center(p: [i32; 3], v: [f64; 3], d: f64) -> bool { super::dist2([p[0] as f64 + 0.5, p[1] as f64 + 0.5, p[2] as f64 + 0.5], v) < d * d }
/// Vec3.atBottomCenterOf.
fn bottom_center(p: [i32; 3]) -> [f64; 3] { [p[0] as f64 + 0.5, p[1] as f64, p[2] as f64 + 0.5] }

/// BlockPos.withinManhattan(pos, i, j, k): by depth (|x| + |y| + |z|), x ascending, y ascending, z positive then mirrored.
pub fn within_manhattan(c: [i32; 3], i: i32, j: i32, k: i32) -> Vec<[i32; 3]> {
    let mut out = vec![];
    for depth in 0..=i + j + k {
        let mx = i.min(depth);
        for x in -mx..=mx {
            let my = j.min(depth - x.abs());
            for y in -my..=my {
                let z = depth - x.abs() - y.abs();
                if z <= k { out.push([c[0] + x, c[1] + y, c[2] + z]); if z != 0 { out.push([c[0] + x, c[1] + y, c[2] - z]); } }
            }
        }
    }
    out
}
/// BlockPos.findClosestMatch(pos, i, j, pred): withinManhattan(pos, i, j, i).
pub fn find_closest(c: [i32; 3], i: i32, j: i32, mut pred: impl FnMut([i32; 3]) -> bool) -> Option<[i32; 3]> { within_manhattan(c, i, j, i).into_iter().find(|p| pred(*p)) }
/// TurtlePanicGoal's lookForWater(level, mob, 7): nothing when the mob's cell has a collision shape.
pub fn turtle_water(srv: &Server, m: &Mob) -> Option<[i32; 3]> {
    let c = m.cell();
    if !srv.bf(c).empty { return None; }
    find_closest(c, 7, 1, |p| srv.bf(p).fluid == 1)
}

// ---- AmphibiousNodeEvaluator (path.rs calls these) ----
/// AmphibiousNodeEvaluator.getPathType: water with a BLOCKED neighbour (getPathTypeFromState) is WATER_BORDER; FrogNodeEvaluator: OPEN over a
/// FROG_PREFER_JUMP_TO block; else WalkNodeEvaluator.getPathTypeStatic.
pub fn path_type(s: &Sim, t: &Table, p: [i32; 3], mode: u8) -> Pt {
    let raw = |q: [i32; 3]| t.get(s.blk(q[0], q[1], q[2]).unwrap_or(s.d.air)).pt;
    if mode == 2 && prefer_jump_to(s.name(p[0], p[1] - 1, p[2])) { return Pt::Open; }
    if raw(p) == Pt::Water {
        for d in [[0, -1, 0], [0, 1, 0], [0, 0, -1], [0, 0, 1], [-1, 0, 0], [1, 0, 0]] { if raw([p[0] + d[0], p[1] + d[1], p[2] + d[2]]) == Pt::Blocked { return Pt::WaterBorder; } }
        return Pt::Water;
    }
    super::path::path_type_static(s, t, p)
}
/// BlockTags.FROG_PREFER_JUMP_TO.
pub fn prefer_jump_to(n: &str) -> bool { n == "lily_pad" || n == "big_dripleaf" }
/// AmphibiousNodeEvaluator.prepare: WATER 0 (the mob keeps it), WALKABLE 6 and WATER_BORDER 4 while the search runs.
pub fn prepare(k: Kind, w: &mut Who) {
    w.amph = amph_nav(k);
    if w.amph == 0 { return; }
    w.malus[Pt::Water as usize] = Some(0.0); w.malus[Pt::Walkable as usize] = Some(6.0); w.malus[Pt::WaterBorder as usize] = Some(4.0);
}
/// AmphibiousPathNavigation.isStableDestination (TurtlePathNavigation: water while travelling). None: not ours.
pub fn stable(srv: &Server, m: &Mob, p: [i32; 3]) -> Option<bool> {
    if amph_nav(m.kind) == 0 { return None; }
    if m.kind == Kind::Turtle && get(m, |a| a.travelling, false) { return Some(srv.s.name(p[0], p[1], p[2]) == "water"); }
    Some(!srv.bf([p[0], p[1] - 1, p[2]]).air)
}
/// PathfinderMob.getWalkTargetValue of the family: Turtle (water unless going home, sand: 10, else the light cost), Axolotl 0. None: not ours.
pub fn walk_target(srv: &mut Server, m: &Mob, p: [i32; 3]) -> Option<f32> {
    match m.kind {
        Kind::Turtle => Some(if !get(m, |a| a.going_home, false) && srv.bf(p).fluid == 1 || on_sand(srv, p) { 10.0 } else { super::light_magic_at(srv, p) - 0.5 }),
        Kind::Axolotl => Some(0.0),
        _ => None,
    }
}
/// The ambient sound interval (Turtle 200; Animal's 120 for the others).
pub fn ambient_interval(k: Kind) -> Option<i32> { match k { Kind::Turtle => Some(200), Kind::Axolotl | Kind::Frog => Some(120), _ => None } }
/// Axolotl.removeWhenFarAway: not from a bucket.
pub fn remove_when_far(m: &Mob) -> bool { !(m.kind == Kind::Axolotl && get(m, |a| a.from_bucket, false)) }
/// Axolotl.requiresCustomPersistence.
pub fn custom_persistence(m: &Mob) -> bool { m.kind == Kind::Axolotl && get(m, |a| a.from_bucket, false) }
/// Animal.canFallInLove with Turtle's (no egg).
pub fn can_fall_in_love(m: &Mob) -> bool { !(m.kind == Kind::Turtle && get(m, |a| a.has_egg, false)) }
/// ItemTags.TURTLE_FOOD / AXOLOTL_FOOD / FROG_FOOD.
pub fn is_food(k: Kind, id: &str) -> Option<bool> {
    match k { Kind::Turtle => Some(id == "seagrass"), Kind::Axolotl => Some(id == "tropical_fish_bucket"), Kind::Frog | Kind::Tadpole => Some(id == "slime_ball"), _ => None }
}

/// The constructors and registerGoals of the family.
pub fn register(srv: &mut Server, m: &mut Mob) {
    m.amph = Some(Box::default());
    match m.kind {
        Kind::Turtle => {
            m.malus[Pt::Water as usize] = Some(0.0); m.malus[Pt::DoorIronClosed as usize] = Some(-1.0); m.malus[Pt::DoorWoodClosed as usize] = Some(-1.0); m.malus[Pt::DoorOpen as usize] = Some(-1.0);
            let mt = |speed: f64, range: i32, vstart: i32| MoveTo { speed, range, vert: 1, vstart, ..MoveTo::default() };
            let water_speed = if m.baby { 2.0 } else { 1.0 };
            let g = &mut m.goals;
            g.add(0, G::Panic { speed: 1.2, pos: [0.0; 3] });
            g.add(1, G::Breed { speed: 1.0, partner: None, love: 0 });
            g.add(1, G::Amph(GA::LayEgg { b: mt(1.0, 16, 0) }));
            g.add(2, G::Tempt { speed: 1.1, items: &["seagrass"], player: None, calm: 0, p: [0.0; 3], rot: [0.0; 2] });
            g.add(3, G::Amph(GA::GoToWater { b: mt(water_speed, 24, -1) }));
            g.add(4, G::Amph(GA::GoHome { speed: 1.0, stuck: false, close_ticks: 0 }));
            g.add(7, G::Amph(GA::Travel { speed: 1.0, stuck: false }));
            g.add(8, G::LookAt { dist: 8.0, prob: 0.02, at: None, time: 0 });
            g.add(9, G::Amph(GA::Stroll { speed: 1.0, interval: 100, want: [0.0; 3], force: false }));
        }
        Kind::Axolotl => axolotl::init(srv, m),
        Kind::Frog => frog::frog_init(srv, m),
        Kind::Tadpole => frog::tadpole_init(srv, m),
        _ => {}
    }
}

// ---- the turtle's goals (goals.rs dispatches G::Amph here) ----
/// MoveToBlockGoal.findNearestBlock: rings outwards from verticalSearchStart, the first valid cell within the restriction (none here).
fn find_nearest_block(srv: &Server, m: &Mob, b: &MoveTo, valid: &dyn Fn(&Server, [i32; 3]) -> bool) -> Option<[i32; 3]> {
    let c = m.cell();
    let mut k = b.vstart;
    while k <= b.vert {
        for l in 0..b.range {
            let mut mm = 0;
            while mm <= l {
                let mut n = if mm < l && mm > -l { l } else { 0 };
                while n <= l {
                    let p = [c[0] + mm, c[1] + k - 1, c[2] + n];
                    if valid(srv, p) { return Some(p); }
                    n = if n > 0 { -n } else { 1 - n };
                }
                mm = if mm > 0 { -mm } else { 1 - mm };
            }
        }
        k = if k > 0 { -k } else { 1 - k };
    }
    None
}
fn egg_target(srv: &Server, p: [i32; 3]) -> bool { srv.bf([p[0], p[1] + 1, p[2]]).air && is_sand(srv.s.name(p[0], p[1], p[2])) }
fn water_target(srv: &Server, p: [i32; 3]) -> bool { srv.s.name(p[0], p[1], p[2]) == "water" }
/// MoveToBlockGoal.canUse.
fn move_to_can_use(srv: &Server, m: &mut Mob, b: &mut MoveTo, valid: &dyn Fn(&Server, [i32; 3]) -> bool) -> bool {
    if b.next_start > 0 { b.next_start -= 1; return false; }
    b.next_start = reduced(200 + m.rng.next_int_b(200));
    match find_nearest_block(srv, m, b, valid) { Some(p) => { b.pos = p; true } None => false }
}
fn home_near(m: &Mob, d: f64) -> bool { closer_to_center(get(m, |a| a.home, [0; 3]), m.pos, d) }
pub fn can_use(srv: &mut Server, m: &mut Mob, g: &mut GA) -> bool {
    let a = av(m);
    match g {
        GA::LayEgg { b } => a.has_egg && home_near(m, 9.0) && move_to_can_use(srv, m, b, &egg_target),
        GA::GoToWater { b } => {
            if m.baby && !m.in_water { return move_to_can_use(srv, m, b, &water_target); }
            !a.going_home && !m.in_water && !a.has_egg && move_to_can_use(srv, m, b, &water_target)
        }
        GA::GoHome { .. } => {
            if m.baby { return false; }
            if a.has_egg { return true; }
            m.rng.next_int_b(reduced(700)) == 0 && !home_near(m, 64.0)
        }
        GA::Travel { .. } => !a.going_home && !a.has_egg && m.in_water,
        GA::Stroll { interval, want, force, .. } => {
            if m.in_water || a.going_home || a.has_egg { return false; }
            if !srv.passengers_of(m.id).is_empty() { return false; }
            if !*force { if m.no_action >= 100 { return false; } if m.rng.next_int_b(reduced(*interval)) != 0 { return false; } }
            match goals::default_random_pos(srv, m, 10, 7) { Some(p) => { *want = p; *force = false; true } None => false }
        }
    }
}
pub fn can_continue(srv: &mut Server, m: &mut Mob, g: &mut GA) -> bool {
    let a = av(m);
    match g {
        GA::LayEgg { b } => b.try_ticks >= -b.max_stay && b.try_ticks <= 1200 && egg_target(srv, b.pos) && a.has_egg && home_near(m, 9.0),
        GA::GoToWater { b } => !m.in_water && b.try_ticks <= 1200 && water_target(srv, b.pos),
        GA::GoHome { stuck, close_ticks, .. } => !home_near(m, 7.0) && !*stuck && *close_ticks <= reduced(600),
        GA::Travel { stuck, .. } => !m.nav.is_done() && !*stuck && !a.going_home && m.own.in_love <= 0 && !a.has_egg,
        GA::Stroll { .. } => !m.nav.is_done() && srv.passengers_of(m.id).is_empty(),
    }
}
pub fn start(srv: &mut Server, m: &mut Mob, g: &mut GA) {
    match g {
        GA::LayEgg { b } | GA::GoToWater { b } => {
            let p = b.pos;
            srv.move_to_pos(m, [p[0] as f64 + 0.5, (p[1] + 1) as f64, p[2] as f64 + 0.5], b.speed);
            b.try_ticks = 0;
            let x = m.rng.next_int_b(1200) + 1200;
            b.max_stay = m.rng.next_int_b(x) + 1200;
        }
        GA::GoHome { stuck, close_ticks, .. } => { set_flag(m, |a| &mut a.going_home, true); *stuck = false; *close_ticks = 0; }
        GA::Travel { stuck, .. } => {
            let r = &mut m.rng;
            let k = r.next_int_b(1025) - 512;
            let mut l = r.next_int_b(9) - 4;
            let n = r.next_int_b(1025) - 512;
            if l as f64 + m.pos[1] > (super::undead::SEA - 1) as f64 { l = 0; }
            let p = [(k as f64 + m.pos[0]).floor() as i32, (l as f64 + m.pos[1]).floor() as i32, (n as f64 + m.pos[2]).floor() as i32];
            if get(m, |a| a.travel, [0; 3]) != p { st(m).travel = p; m.dirty.own = true; }
            set_flag(m, |a| &mut a.travelling, true);
            *stuck = false;
        }
        GA::Stroll { want, speed, .. } => { let (w, s) = (*want, *speed); srv.move_to_pos(m, w, s); }
    }
}
pub fn stop(_srv: &mut Server, m: &mut Mob, g: &mut GA) {
    match g {
        GA::GoHome { .. } => set_flag(m, |a| &mut a.going_home, false),
        GA::Travel { .. } => set_flag(m, |a| &mut a.travelling, false),
        GA::Stroll { .. } => m.nav.stop(),
        _ => {}
    }
}
pub fn tick(srv: &mut Server, m: &mut Mob, g: &mut GA) {
    match g {
        GA::LayEgg { b } => {
            move_to_tick(srv, m, b, 40);
            let c = m.cell();
            if !m.in_water && b.reached {
                let cnt = get(m, |a| a.lay_counter, 0);
                if cnt < 1 { set_laying(m, true); }
                else if cnt > 200 {
                    let _pitch = srv.s.rt.random.next_float();
                    let n = m.rng.next_int_b(4) + 1;
                    let above = [b.pos[0], b.pos[1] + 1, b.pos[2]];
                    let props = vec![("eggs".to_string(), n.to_string()), ("hatch".to_string(), "0".to_string())];
                    if let Some(s) = srv.d.state_of("turtle_egg", &props) { crate::redstone::level_set(&mut srv.s, above, s, 3); }
                    set_flag(m, |a| &mut a.has_egg, false);
                    set_laying(m, false);
                    m.own.in_love = 600;
                }
                if get(m, |a| a.laying, false) { st(m).lay_counter += 1; }
            }
            let _ = c;
        }
        GA::GoToWater { b } => move_to_tick(srv, m, b, 160),
        GA::GoHome { speed, stuck, close_ticks } => {
            let home = get(m, |a| a.home, [0; 3]);
            let near = closer_to_center(home, m.pos, 16.0);
            if near { *close_ticks += 1; }
            if m.nav.is_done() {
                let v = bottom_center(home);
                let mut w = pos_towards(srv, m, 16, 3, v, (std::f64::consts::PI / 10.0) as f32 as f64);
                if w.is_none() { w = pos_towards(srv, m, 8, 7, v, (std::f64::consts::PI / 2.0) as f32 as f64); }
                if let Some(p) = w { if !near && srv.s.name(p[0].floor() as i32, p[1].floor() as i32, p[2].floor() as i32) != "water" { w = pos_towards(srv, m, 16, 5, v, (std::f64::consts::PI / 2.0) as f32 as f64); } }
                match w { None => { *stuck = true; } Some(p) => { let s = *speed; srv.move_to_pos(m, p, s); } }
            }
        }
        GA::Travel { speed, stuck } => {
            if m.nav.is_done() {
                let v = bottom_center(get(m, |a| a.travel, [0; 3]));
                let mut w = pos_towards(srv, m, 16, 3, v, (std::f64::consts::PI / 10.0) as f32 as f64);
                if w.is_none() { w = pos_towards(srv, m, 8, 7, v, (std::f64::consts::PI / 2.0) as f32 as f64); }
                // hasChunksAt(x - 34 .. x + 34): every chunk of the simulated world is loaded
                match w { None => { *stuck = true; } Some(p) => { let s = *speed; srv.move_to_pos(m, p, s); } }
            }
        }
        GA::Stroll { .. } => {}
    }
}
/// MoveToBlockGoal.tick: the target is the cell above, accepted within 1.0, the path recalculated every `every` try ticks.
fn move_to_tick(srv: &mut Server, m: &mut Mob, b: &mut MoveTo, every: i32) {
    let t = [b.pos[0], b.pos[1] + 1, b.pos[2]];
    if !closer_to_center(t, m.pos, 1.0) {
        b.reached = false;
        b.try_ticks += 1;
        if b.try_ticks % every == 0 { srv.move_to_pos(m, [t[0] as f64 + 0.5, t[1] as f64, t[2] as f64 + 0.5], b.speed); }
    } else { b.reached = true; b.try_ticks -= 1; }
}
/// DefaultRandomPos.getPosTowards with the amphibious stable destination.
fn pos_towards(srv: &mut Server, m: &mut Mob, i: i32, j: i32, to: [f64; 3], d: f64) -> Option<[f64; 3]> { super::golem::default_random_pos_towards(srv, m, i, j, to, d) }
fn set_flag(m: &mut Mob, f: impl Fn(&mut Amph) -> &mut bool, v: bool) { let a = st(m); let r = f(a); if *r != v { *r = v; m.dirty.own = true; } }
/// Turtle.setLayingEgg: the counter to 1 or 0.
fn set_laying(m: &mut Mob, v: bool) { st(m).lay_counter = if v { 1 } else { 0 }; set_flag(m, |a| &mut a.laying, v); }
fn rotlerp(f: f32, g: f32, h: f32) -> f32 { let i = super::wrap(g - f).clamp(-h, h); let mut j = f + i; if j < 0.0 { j += 360.0; } else if j > 360.0 { j -= 360.0; } j }

impl Server {
    // ---- AmphibiousPathNavigation ----
    /// PathNavigation.createPath(Set.of(pos), 8, false, reach) for the amphibious navigation (canUpdatePath is always true). None: not ours.
    pub fn amph_create_path(&mut self, m: &mut Mob, p: [i32; 3], reach: i32) -> Option<Option<Path>> {
        let f = m.a.follow.value() as f32;
        self.amph_create_path_f(m, p, reach, f)
    }
    /// PathNavigation.createPath(Set, 8, false, reach, f) for the amphibious navigation (unit DT12: f = 8 for LongJumpToRandomPos).
    pub fn amph_create_path_f(&mut self, m: &mut Mob, p: [i32; 3], reach: i32, f: f32) -> Option<Option<Path>> {
        if amph_nav(m.kind) == 0 { return None; }
        if m.pos[1] < crate::tile::MINY as f64 { return Some(None); }
        if let Some(cur) = &m.nav.path { if !cur.is_done() && m.nav.target_pos == Some(p) { return Some(Some(cur.clone())); } }
        let who = m.path_who(self.difficulty);
        let path = find_path(&self.s, &self.ents.table, &who, p, f, reach, m.nav.max_visited, m.nav.mult);
        if let Some(pa) = &path { m.nav.target_pos = Some(pa.target); m.nav.reach = reach; m.nav.timeout_node = [0; 3]; m.nav.timeout_timer = 0; m.nav.timeout_limit = 0.0; m.nav.stuck = false; }
        Some(path)
    }
    /// PathNavigation.tick for the amphibious navigation (followThePath every tick, the wanted y the node's own). False: not ours.
    pub fn amph_nav_tick(&mut self, m: &mut Mob) -> bool {
        if amph_nav(m.kind) == 0 { return false; }
        m.nav.tick += 1;
        if m.nav.delayed { self.water_recompute(m); }
        if m.nav.is_done() { return true; }
        self.water_follow_path(m);
        if m.nav.is_done() { return true; }
        let Some(path) = &m.nav.path else { return true };
        let v = path.entity_pos_at(m.w, path.next);
        let sp = m.nav.speed;
        goals::set_wanted(m, v, sp);
        true
    }
    /// The family's MoveControl.tick. True when it handled the tick.
    pub fn amph_move_control(&mut self, m: &mut Mob) -> bool {
        use super::water::swim::smooth_swimming_move_control as smooth;
        match m.kind {
            Kind::Turtle => { self.turtle_move_control(m); true }
            Kind::Axolotl => { if !get(m, |a| a.playing_dead, false) { smooth(m, 85, 10, 0.1, 0.5, false); } true }
            Kind::Frog | Kind::Tadpole => { smooth(m, 85, 10, 0.02, 0.1, true); true }
            _ => false,
        }
    }
    /// The family's LookControl.tick (AxolotlLookControl: SmoothSwimmingLookControl(20) unless playing dead; Tadpole's (10)).
    pub fn amph_look_control(&mut self, m: &mut Mob) -> bool {
        use super::water::swim::smooth_swimming_look_control as smooth;
        match m.kind {
            Kind::Axolotl => { if !get(m, |a| a.playing_dead, false) { smooth(m, 20); } true }
            Kind::Tadpole => { smooth(m, 10); true }
            _ => false,
        }
    }
    /// Turtle.TurtleMoveControl.tick with updateSpeed.
    fn turtle_move_control(&mut self, m: &mut Mob) {
        let home = get(m, |a| a.home, [0; 3]);
        if m.in_water {
            m.vel[1] += 0.005;
            if !closer_to_center(home, m.pos, 16.0) { m.speed = (m.speed / 2.0).max(0.08); }
            if m.baby { m.speed = (m.speed / 3.0).max(0.06); }
        } else if m.ground { m.speed = (m.speed / 2.0).max(0.06); }
        if m.mv.op == 1 && !m.nav.is_done() {
            let (d, mut e, f) = (m.mv.wanted[0] - m.pos[0], m.mv.wanted[1] - m.pos[1], m.mv.wanted[2] - m.pos[2]);
            let g = (d * d + e * e + f * f).sqrt();
            if g < 1.0E-5f32 as f64 { m.speed = 0.0; }
            else {
                e /= g;
                let h = crate::deg::to_deg(super::atan2(f, d)) - 90.0;
                m.yaw = rotlerp(m.yaw, h, 90.0); m.body = m.yaw;
                let i = (m.mv.speed * m.a.speed.value()) as f32;
                m.speed += 0.125 * (i - m.speed);
                m.vel[1] += m.speed as f64 * e * 0.1;
            }
        } else { m.speed = 0.0; }
    }
    /// The family's finalizeSpawn before Mob's (Turtle's home, Axolotl's variant and group, Frog's variant and memories). True: stop (an
    /// axolotl from a bucket returns before Mob.finalizeSpawn).
    pub fn amph_finalize_pre(&mut self, m: &mut Mob, reason: &str, group: &mut Option<super::spawn::Group>) -> bool {
        match m.kind {
            Kind::Turtle => {
                let c = m.cell();
                if get(m, |a| a.home, [0; 3]) != c || get(m, |a| a.travel, [0; 3]) != [0; 3] { m.dirty.own = true; }
                st(m).home = c; st(m).travel = [0; 3];
                self.ageable_spawn(m, group);
                false
            }
            Kind::Axolotl => self.axolotl_finalize(m, reason, group),
            Kind::Frog => { self.frog_finalize(m); self.ageable_spawn(m, group); false }
            _ => false,
        }
    }
    /// The types' tick before Mob.tick (the axolotl's air before baseTick).
    pub fn amph_tick_pre(&mut self, m: &mut Mob) { if m.kind == Kind::Axolotl { st(m).air0 = m.air; } }
    /// After baseTick: Axolotl.handleAirSupply (dry out 2 every 20 ticks without water, rain or a bubble column; 6000 in water).
    pub fn amph_base_tick_post(&mut self, m: &mut Mob) {
        if m.kind != Kind::Axolotl { return; }
        let i = get(m, |a| a.air0, 6000);
        if m.alive() && !(m.in_water || self.bf(m.cell()).bubble) {
            m.air = i - 1;
            if m.air == -20 { m.air = 0; self.mob_hurt(m, 2.0, super::Src::env("dry_out")); }
        } else { m.air = 6000; }
    }
    /// After LivingEntity.aiStep: Turtle's egg-laying level event every 5 counter ticks on sand, Tadpole's age.
    pub fn amph_ai_step_post(&mut self, m: &mut Mob) {
        match m.kind {
            Kind::Turtle => {
                let a = av(m);
                if m.alive() && a.laying && a.lay_counter >= 1 && a.lay_counter % 5 == 0 {
                    let c = m.cell();
                    if on_sand(self, c) {
                        let below = self.s.blk(c[0], c[1] - 1, c[2]).unwrap_or(self.d.air) as i32;
                        self.level_event(2001, c, below);
                    }
                }
            }
            Kind::Tadpole => { let a = get(m, |a| a.age, 0) + 1; self.tadpole_set_age(m, a); }
            _ => {}
        }
    }
    /// The family's travel in water (Turtle: 0.1 and the sink; Axolotl and Frog: getSpeed). True when it handled it.
    pub fn amph_travel(&mut self, m: &mut Mob, input: [f64; 3]) -> bool {
        if !m.in_water || !matches!(m.kind, Kind::Turtle | Kind::Axolotl | Kind::Frog) { return false; }
        let f = if m.kind == Kind::Turtle { 0.1 } else { m.speed };
        self.move_relative(m, f, input);
        let v = m.vel; self.do_move(m, v);
        m.vel = [m.vel[0] * 0.9, m.vel[1] * 0.9, m.vel[2] * 0.9];
        if m.kind == Kind::Turtle {
            let a = av(m);
            if m.target.is_none() && (!a.going_home || !closer_to_center(a.home, m.pos, 20.0)) { m.vel[1] += -0.005; }
        }
        true
    }
    /// Turtle.ageBoundaryReached: an adult drops a scute (doMobLoot).
    pub fn amph_age_boundary(&mut self, m: &Mob) {
        if m.kind == Kind::Turtle && !m.baby && self.rule("doMobLoot") { self.spawn_at_item(m, crate::serve::items::Item::new("turtle_scute", 1), 0.0); }
    }
    /// Animal.spawnChildFromBreeding / BreedGoal.breed overridden: TurtleBreedGoal.breed (an egg, both 6000, out of love, an orb of 1 + nextInt(7)
    /// on the animal's random), Frog.spawnChildFromBreeding (IS_PREGNANT, no child). True when the kind handled it.
    pub fn amph_breed(&mut self, m: &mut Mob, o: &mut Mob) -> bool {
        match m.kind {
            Kind::Turtle => {
                set_flag(m, |a| &mut a.has_egg, true);
                self.set_age(m, 6000); self.set_age(o, 6000);
                m.own.in_love = 0; o.own.in_love = 0;
                if self.rule("doMobLoot") { let n = m.rng.next_int_b(7) + 1; self.add_orb(m.pos, n); }   // new ExperienceOrb, no merge (unit DT12)
                true
            }
            Kind::Frog => {
                self.set_age(m, 6000); self.set_age(o, 6000);
                m.own.in_love = 0; o.own.in_love = 0;
                self.ents.ev.push(super::track::Ev::Status(m.id, 18));
                if self.rule("doMobLoot") { let n = m.rng.next_int_b(7) + 1; self.add_orb(m.pos, n); }   // Animal.finalizeSpawnChildFromBreeding: new ExperienceOrb (unit DT12)
                if let Some(br) = m.brain.as_mut() { br.put(super::brain::Mem::IsPregnant, super::brain::MemVal::Unit); }
                true
            }
            _ => false,
        }
    }
    /// ItemStack use of the animals' food (Axolotl.usePlayerItem: a tropical fish bucket leaves a water bucket).
    pub fn amph_use_item(&mut self, pi: usize, k: Kind, slot: usize) {
        let held = self.players[pi].inv[slot].as_ref().map(|i| i.id.clone()).unwrap_or_default();
        if k == Kind::Axolotl && held == "tropical_fish_bucket" { self.amph_fill_hand(pi, slot, crate::serve::items::Item::new("water_bucket", 1)); }
        else { self.consume_hand(pi, slot, 1); }
    }
    /// ItemUtils.createFilledResult(hand, player, result, false).
    pub(super) fn amph_fill_hand(&mut self, pi: usize, slot: usize, result: crate::serve::items::Item) {
        let d = self.d.clone();
        if !self.players[pi].creative() {
            let Some(it) = self.players[pi].inv[slot].clone() else { return };
            if it.n <= 1 { self.players[pi].inv[slot] = Some(result); return; }
            self.players[pi].inv[slot] = Some(it.with(it.n - 1));
        }
        if let Some(l) = self.players[pi].add(result, &d) { self.throw(pi, l); }
    }
    /// The family's entity data (pairing: what is not at its default; afterwards the dirty values).
    pub fn amph_meta(&self, m: &Mob, all: bool) -> Vec<J> {
        let e = |k: i64, t: &str, v: J| J::Arr(vec![J::n(k as f64), J::st(t), v]);
        let pos = |p: [i32; 3]| J::o(vec![("x", J::n(p[0] as f64)), ("y", J::n(p[1] as f64)), ("z", J::n(p[2] as f64))]);
        let mut out = vec![];
        let a = av(m);
        if m.kind == Kind::Tadpole { return out; }
        let b = |out: &mut Vec<J>, k: i64, v: bool| if v || !all { out.push(e(k, "boolean", J::Bool(v))); };
        // AgeableMob.DATA_BABY_ID 16
        b(&mut out, 16, m.baby && m.kind != Kind::Frog);
        match m.kind {
            Kind::Turtle => {
                if a.home != [0; 3] || !all { out.push(e(17, "block_pos", pos(a.home))); }
                b(&mut out, 18, a.has_egg); b(&mut out, 19, a.laying);
                if a.travel != [0; 3] || !all { out.push(e(20, "block_pos", pos(a.travel))); }
                b(&mut out, 21, a.going_home); b(&mut out, 22, a.travelling);
            }
            Kind::Axolotl => {
                if a.variant != 0 || !all { out.push(e(17, "int", J::n(a.variant as f64))); }
                b(&mut out, 18, a.playing_dead); b(&mut out, 19, a.from_bucket);
            }
            Kind::Frog => {
                if a.frog_variant != 0 || !all { out.push(e(17, "frog_variant", J::n(a.frog_variant as f64))); }
                if a.tongue.is_some() || !all { out.push(e(18, "optional_unsigned_int", a.tongue.map_or(J::Null, |t| J::n(t as f64)))); }
                if a.pose != 0 || !all { out.push(e(6, "pose", J::n(a.pose as f64))); }
            }
            _ => {}
        }
        out
    }
    /// The family's readAdditionalSaveData.
    pub fn amph_read(&mut self, m: &mut Mob, t: &crate::nbt::N) {
        let int = |k: &str| t.get(k).map(|v| v.int() as i32);
        match m.kind {
            Kind::Turtle => {
                let a = st(m);
                a.home = [int("HomePosX").unwrap_or(0), int("HomePosY").unwrap_or(0), int("HomePosZ").unwrap_or(0)];
                a.has_egg = int("HasEgg").unwrap_or(0) != 0;
                a.travel = [int("TravelPosX").unwrap_or(0), int("TravelPosY").unwrap_or(0), int("TravelPosZ").unwrap_or(0)];
            }
            Kind::Axolotl => { let v = int("Variant").unwrap_or(0); st(m).variant = if (0..5).contains(&v) { v } else { 0 }; st(m).from_bucket = int("FromBucket").unwrap_or(0) != 0; }
            Kind::Frog => {
                let v = t.get("variant").map(|v| v.str().to_string()).unwrap_or_default();
                if let Some(i) = ["minecraft:temperate", "minecraft:warm", "minecraft:cold"].iter().position(|x| *x == v) { st(m).frog_variant = i as i32; }
            }
            Kind::Tadpole => { let a = int("Age").unwrap_or(0); self.tadpole_set_age(m, a); }
            _ => {}
        }
        m.dirty.own = true;
    }
    /// The family's mobInteract before Animal's: Bucketable.bucketMobPickup (Axolotl, Tadpole), the tadpole's feeding. True when used.
    pub fn amph_interact(&mut self, pi: usize, target: i32, slot: usize) -> bool {
        let Some(kind) = self.ents.get(target).map(|m| m.kind) else { return false };
        if !matches!(kind, Kind::Axolotl | Kind::Tadpole) { return false; }
        let held = self.players[pi].inv[slot].as_ref().map(|i| i.id.clone()).unwrap_or_default();
        let Some(&ix) = self.ents.ix.get(&target) else { return false };
        let Some(mut m) = self.ents.mobs[ix].take() else { return false };
        let mut used = false;
        if kind == Kind::Tadpole && held == "slime_ball" {
            self.consume_hand(pi, slot, 1);
            let a = get(&m, |a| a.age, 0);
            let left = (24000 - a).max(0);
            self.tadpole_set_age(&mut m, a + super::breed::speed_up_seconds(left) * 20);
            used = true;
        } else if held == "water_bucket" && m.alive() {
            let mut it = crate::serve::items::Item::new(if kind == Kind::Axolotl { "axolotl_bucket" } else { "tadpole_bucket" }, 1);
            let a = av(&m);
            let mut tag = format!("Health:{}f", super::water::fmt_f(m.hp));
            if kind == Kind::Axolotl {
                tag = format!("Variant:{},Age:{},{}", a.variant, m.own.age, tag);
                let cd = m.brain.as_ref().filter(|b| b.has(super::brain::Mem::HasHuntingCooldown)).map(|b| b.ttl(super::brain::Mem::HasHuntingCooldown));
                if let Some(c) = cd { tag = format!("{},HuntingCooldown:{}L", tag, c); }
            } else { tag = format!("Age:{},{}", a.age, tag); }
            it.c.extra.push(("bucket_entity_data".into(), format!("{{{}}}", tag)));
            self.amph_fill_hand(pi, slot, it);
            m.removed = true;
            used = true;
        }
        self.ents.mobs[ix] = Some(m);
        if used { self.sync(pi); }
        used
    }
    /// MobBucketItem.use for the axolotl and tadpole buckets (the water placed, the mob spawned with BUCKET, loadFromBucketTag). True when the
    /// item was one of them.
    pub fn amph_bucket_use(&mut self, pi: usize, slot: usize, it: &crate::serve::items::Item) -> bool {
        let kind = match it.id.as_str() { "axolotl_bucket" => Kind::Axolotl, "tadpole_bucket" => Kind::Tadpole, _ => return false };
        let p = &self.players[pi];
        let (eye, yaw, pitch, creative) = (p.eye(), p.yaw, p.pitch, p.creative());
        let Some(u) = crate::fluid::use_bucket(&mut self.s, eye, yaw, pitch, "water_bucket") else { return true };
        let Some(&c) = u.cells.first() else { return true };
        let y = super::wrap(self.s.rt.random.next_float() * 360.0);
        let mut m = self.new_mob(kind, [c[0] as f64 + 0.5, c[1] as f64, c[2] as f64 + 0.5], y);
        m.head = y; m.body = y;
        let mut g = None;
        self.finalize_spawn(&mut m, "bucket", &mut g);
        let data = it.c.extra.iter().find(|e| e.0 == "bucket_entity_data").map(|e| e.1.clone()).unwrap_or_default();
        if let Some(h) = super::water::snbt_num(&data, "Health") { m.set_hp(h as f32); }
        if kind == Kind::Axolotl {
            let v = super::water::snbt_num(&data, "Variant").unwrap_or(0.0) as i32;
            st(&mut m).variant = if (0..5).contains(&v) { v } else { 0 };
            if let Some(a) = super::water::snbt_num(&data, "Age") { self.set_age(&mut m, a as i32); }
            if let Some(c) = super::water::snbt_num(&data, "HuntingCooldown") { if let Some(br) = m.brain.as_mut() { br.put_expiry(super::brain::Mem::HasHuntingCooldown, super::brain::MemVal::Bool(true), c as i64); } }
            st(&mut m).from_bucket = true;
        } else if let Some(a) = super::water::snbt_num(&data, "Age") { self.tadpole_set_age(&mut m, a as i32); }
        m.dirty.own = true;
        if !m.removed { self.add_mob(m); }
        if !creative { self.players[pi].inv[slot] = Some(crate::serve::items::Item::new("bucket", 1)); }
        self.sync(pi);
        true
    }
}
/// The family's spawn rules: Turtle.checkTurtleSpawnRules, Axolotl.checkAxolotlSpawnRules, Frog.checkFrogSpawnRules. None: not ours.
pub fn spawn_rules(srv: &mut Server, kind: Kind, p: [i32; 3], _reason: &str) -> Option<bool> {
    let bright = |srv: &mut Server| { srv.s.rt.day = srv.day; crate::ticking::raw_brightness(&mut srv.s, p, 0) > 8 };
    let below = srv.s.name(p[0], p[1] - 1, p[2]).to_string();
    match kind {
        Kind::Turtle => Some(p[1] < super::undead::SEA + 4 && is_sand(&below) && bright(srv)),
        // BlockTags.AXOLOTLS_SPAWNABLE_ON
        Kind::Axolotl => Some(below == "clay"),
        // BlockTags.FROGS_SPAWNABLE_ON
        Kind::Frog => Some(matches!(below.as_str(), "grass_block" | "mud" | "mangrove_roots" | "muddy_mangrove_roots") && bright(srv)),
        _ => None,
    }
}

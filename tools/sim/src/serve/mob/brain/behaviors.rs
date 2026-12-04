//! The behaviours most brain families share (world/entity/ai/behavior), each a `Task` (a Behavior subclass) or a `Trigger` (a
//! BehaviorBuilder OneShot) with the memory conditions in the Java's group order, and the random positions they use (RandomPos,
//! LandRandomPos, DefaultRandomPos; no mob here has a home restriction, so GoalUtils.mobRestricted is false and draws nothing).
//! GoToTargetLocation and GoToWantedItem are left to the units that need them.
use super::behavior::{Ctl, Task, Trigger};
use super::sensor::{visible_contains, visible_find_closest};
use super::{containing, Brain, MemVal, Mem, MemSt, Tracker, WalkTarget};
use crate::serve::mob::goals::{self, land_random_pos, walk_target};
use crate::serve::mob::path::{path_type_static, Path};
use crate::serve::mob::{atan2, rotate_if_necessary, Liv, Mob, Server};

use MemSt::{Absent, Present, Registered};

fn dist2(a: [f64; 3], b: [f64; 3]) -> f64 { (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2) }
fn walk(br: &Brain) -> Option<WalkTarget> { if let Some(MemVal::Walk(w)) = br.get(Mem::WalkTarget) { Some(*w) } else { None } }
fn look(br: &Brain) -> Option<Tracker> { if let Some(MemVal::Look(t)) = br.get(Mem::LookTarget) { Some(*t) } else { None } }
/// LivingEntity.canAttack: not a player on peaceful, canBeSeenAsEnemy.
pub fn can_attack(srv: &Server, l: &Liv) -> bool { !(l.player.is_some() && srv.difficulty == 0) && l.enemy_ok() }
/// PositionTracker.isVisibleBy: a living entity alive and in the brain's NearestVisibleLivingEntities, a block always.
pub fn tracker_visible(srv: &Server, m: &mut Mob, br: &mut Brain, t: &Tracker) -> bool {
    match *t {
        Tracker::Block { .. } | Tracker::Item { .. } => true,
        Tracker::Entity { id, .. } => { if !srv.liv(id).map_or(false, |l| l.alive) { return false; } visible_contains(srv, m, br, id) }
    }
}
/// LookControl.setLookAt(Vec3): Mob.getHeadRotSpeed 10, getMaxHeadXRot 40 (families with other values set them on the look control).
fn look_at(m: &mut Mob, p: [f64; 3]) { goals::set_look_at(m, p, 10.0, 40.0); }
/// Mob.isHolding(projectile weapon the mob can fire): vanilla Mob.canFireProjectileWeapon is false; families that shoot set
/// a ranged brain family replaces this (none yet).
fn holding_usable_projectile(m: &Mob) -> bool { m.kind == crate::serve::mob::Kind::Piglin && (m.equip[0].as_ref().map_or(false, |i| i.id == "crossbow") || m.equip[1].as_ref().map_or(false, |i| i.id == "crossbow")) }
/// BehaviorUtils.isWithinAttackRange (without a usable projectile weapon: Mob.isWithinMeleeAttackRange).
pub fn within_attack_range(m: &Mob, t: &Liv, i: i32) -> bool { if holding_usable_projectile(m) { let j = (15 - i) as f64; return dist2(m.pos, t.pos) < j * j; } m.in_melee_range(t) }

// ---- random positions ----
/// RandomPos.generateRandomDirectionWithinRadians with the mob's random.
fn dir_within_radians(m: &mut Mob, i: i32, j: i32, k: i32, d: f64, e: f64, f: f64) -> Option<[i32; 3]> {
    let g = atan2(e, d) - (std::f64::consts::FRAC_PI_2 as f32) as f64;
    let h = g + (2.0f32 * m.rng.next_float() - 1.0f32) as f64 * f;
    let l = m.rng.next_double().sqrt() * (2.0f64.sqrt() as f32) as f64 * i as f64;
    let mm = -l * h.sin();
    let n = l * h.cos();
    if mm.abs() > i as f64 || n.abs() > i as f64 { return None; }
    let o = m.rng.next_int_b(2 * j + 1) - j + k;
    Some(containing([mm, o as f64, n]))
}
/// RandomPos.generateRandomPosTowardDirection (no restriction: the offset from the mob's position).
fn toward(m: &Mob, d: [i32; 3]) -> [i32; 3] { containing([d[0] as f64 + m.pos[0], d[1] as f64 + m.pos[1], d[2] as f64 + m.pos[2]]) }
fn outside(p: [i32; 3]) -> bool { p[1] < crate::tile::MINY || p[1] > crate::tile::MINY + crate::tile::HEIGHT }
/// GoalUtils.isNotStable: GroundPathNavigation.isStableDestination (the block below renders solid).
fn not_stable(srv: &Server, p: [i32; 3]) -> bool { !srv.bf([p[0], p[1] - 1, p[2]]).solid_render }
/// GoalUtils.hasMalus.
fn has_malus(srv: &Server, m: &Mob, p: [i32; 3]) -> bool { let t = path_type_static(&srv.s, &srv.ents.table, p); m.malus[t as usize].unwrap_or(t.malus()) != 0.0 }
/// RandomPos.generateRandomPos: ten tries, the best walk target value (the first of equals), at the bottom centre.
fn generate(srv: &mut Server, m: &mut Mob, f: &mut dyn FnMut(&mut Server, &mut Mob) -> Option<[i32; 3]>) -> Option<[f64; 3]> {
    let mut best: Option<(f64, [i32; 3])> = None;
    for _ in 0..10 { if let Some(p) = f(srv, m) { let e = walk_target(srv, m, p) as f64; if best.map_or(true, |b| e > b.0) { best = Some((e, p)); } } }
    best.map(|b| [b.1[0] as f64 + 0.5, b.1[1] as f64, b.1[2] as f64 + 0.5])
}
/// LandRandomPos.getPosInDirection: the direction within pi/2, outside / unstable refused, moved up out of solid blocks, not water, no malus.
fn land_in_direction(srv: &mut Server, m: &mut Mob, i: i32, j: i32, v: [f64; 3]) -> Option<[f64; 3]> {
    generate(srv, m, &mut |srv: &mut Server, m: &mut Mob| {
        let d = dir_within_radians(m, i, j, 0, v[0], v[2], (std::f64::consts::FRAC_PI_2 as f32) as f64)?;
        let mut p = toward(m, d);
        if outside(p) || not_stable(srv, p) { return None; }
        if srv.bf(p).solid { p[1] += 1; while p[1] < crate::tile::MINY + crate::tile::HEIGHT && srv.bf(p).solid { p[1] += 1; } }
        if srv.bf(p).fluid == 1 || has_malus(srv, m, p) { None } else { Some(p) }
    })
}
/// LandRandomPos.getPosTowards.
pub fn land_pos_towards(srv: &mut Server, m: &mut Mob, i: i32, j: i32, to: [f64; 3]) -> Option<[f64; 3]> { let v = [to[0] - m.pos[0], to[1] - m.pos[1], to[2] - m.pos[2]]; land_in_direction(srv, m, i, j, v) }
/// LandRandomPos.getPosAway.
pub fn land_pos_away(srv: &mut Server, m: &mut Mob, i: i32, j: i32, from: [f64; 3]) -> Option<[f64; 3]> { let v = [m.pos[0] - from[0], m.pos[1] - from[1], m.pos[2] - from[2]]; land_in_direction(srv, m, i, j, v) }
/// DefaultRandomPos.getPosTowards(mob, i, j, vec3, d).
pub fn default_pos_towards(srv: &mut Server, m: &mut Mob, i: i32, j: i32, to: [f64; 3], f: f64) -> Option<[f64; 3]> {
    let v = [to[0] - m.pos[0], to[1] - m.pos[1], to[2] - m.pos[2]];
    generate(srv, m, &mut |srv: &mut Server, m: &mut Mob| {
        let d = dir_within_radians(m, i, j, 0, v[0], v[2], f)?;
        let p = toward(m, d);
        if outside(p) || not_stable(srv, p) || has_malus(srv, m, p) { None } else { Some(p) }
    })
}

// ---- Behavior subclasses ----
/// LookAtTargetSink(min, max): looks at LOOK_TARGET while it is visible, erases it when done.
#[derive(Clone, Debug)]
pub struct LookAtTargetSink;
impl LookAtTargetSink { pub fn new(min: i32, max: i32) -> Ctl { Ctl::beh(vec![(Mem::LookTarget, Present)], min, max, LookAtTargetSink) } }
impl Task for LookAtTargetSink {
    fn name(&self) -> &'static str { "LookAtTargetSink" }
    fn still(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _t: i64) -> bool { match look(br) { Some(t) => tracker_visible(srv, m, br, &t), None => false } }
    fn stop(&mut self, _srv: &mut Server, _m: &mut Mob, br: &mut Brain, _t: i64) { br.erase(Mem::LookTarget); }
    fn tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _t: i64) { if let Some(p) = look(br).and_then(|t| t.position(srv)) { look_at(m, p); } }
}

/// MoveToTargetSink(min, max) (default 150, 250): paths to WALK_TARGET through the mob's navigation, CANT_REACH_WALK_TARGET_SINCE when it
/// cannot, a 0..39 tick cooldown after getting stuck.
#[derive(Clone, Debug, Default)]
pub struct MoveToTargetSink { pub cooldown: i32, pub path: Option<Path>, pub last: Option<[i32; 3]>, pub speed: f32 }
impl MoveToTargetSink {
    pub fn new(min: i32, max: i32) -> Ctl { Ctl::beh(vec![(Mem::CantReachWalkTargetSince, Registered), (Mem::Path, Absent), (Mem::WalkTarget, Present)], min, max, MoveToTargetSink::default()) }
    /// reachedTarget: the target's cell within closeEnoughDist (Manhattan) of the mob's cell (an entity that is gone counts as reached).
    fn reached(srv: &Server, m: &Mob, w: &WalkTarget) -> bool { let c = m.cell(); w.target.block_pos(srv).map_or(true, |p| (p[0] - c[0]).abs() + (p[1] - c[1]).abs() + (p[2] - c[2]).abs() <= w.close) }
    /// tryComputePath.
    fn try_compute(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, w: &WalkTarget, t: i64) -> bool {
        let bp = w.target.block_pos(srv).unwrap_or(m.cell());
        self.path = srv.create_path(m, bp, 0);
        self.speed = w.speed;
        if Self::reached(srv, m, w) { br.erase(Mem::CantReachWalkTargetSince); return false; }
        let can = self.path.as_ref().map_or(false, |p| p.reached);
        if can { br.erase(Mem::CantReachWalkTargetSince); } else if !br.has(Mem::CantReachWalkTargetSince) { br.put(Mem::CantReachWalkTargetSince, MemVal::Long(t)); }
        if self.path.is_some() { return true; }
        let v = default_pos_towards(srv, m, 10, 7, [bp[0] as f64 + 0.5, bp[1] as f64, bp[2] as f64 + 0.5], (std::f64::consts::FRAC_PI_2 as f32) as f64);
        if let Some(v) = v { self.path = srv.create_path(m, containing(v), 0); return self.path.is_some(); }
        false
    }
}
fn path_mem(p: &Option<Path>) -> Option<MemVal> { p.as_ref().map(|p| MemVal::Path(Box::new(p.clone()))) }
fn same_path(a: &Option<Path>, b: &Option<Path>) -> bool { match (a, b) { (None, None) => true, (Some(x), Some(y)) => x.same_as(y), _ => false } }
impl Task for MoveToTargetSink {
    fn name(&self) -> &'static str { "MoveToTargetSink" }
    fn extra(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain) -> bool {
        if self.cooldown > 0 { self.cooldown -= 1; return false; }
        let Some(w) = walk(br) else { return false };
        let bl = Self::reached(srv, m, &w);
        if !bl && self.try_compute(srv, m, br, &w, srv.game_time()) { self.last = w.target.block_pos(srv); return true; }
        br.erase(Mem::WalkTarget);
        if bl { br.erase(Mem::CantReachWalkTargetSince); }
        false
    }
    fn still(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _t: i64) -> bool {
        if self.path.is_none() || self.last.is_none() { return false; }
        let w = walk(br);
        let spect = w.and_then(|w| w.target.entity()).and_then(|id| srv.liv(id)).map_or(false, |l| l.spectator);
        !m.nav.is_done() && w.map_or(false, |w| !Self::reached(srv, m, &w)) && !spect
    }
    fn stop(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _t: i64) {
        if let Some(w) = walk(br) { if !Self::reached(srv, m, &w) && m.nav.stuck { self.cooldown = srv.s.rt.random.next_int_b(40); } }
        m.nav.stop();
        br.erase(Mem::WalkTarget);
        br.erase(Mem::Path);
        self.path = None;
    }
    fn start(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _t: i64) {
        br.set(Mem::Path, path_mem(&self.path));
        srv.move_to_path(m, self.path.clone(), self.speed as f64);
    }
    fn tick(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, t: i64) {
        // the navigation's path is the same object as PATH in vanilla: a new one replaces it, the same one keeps its progress
        let np = m.nav.path.clone();
        if !same_path(&self.path, &np) { self.path = np.clone(); br.set(Mem::Path, path_mem(&np)); }
        else if let (Some(MemVal::Path(p)), Some(n)) = (br.get_mut(Mem::Path), np.as_ref()) { p.next = n.next; }
        if np.is_some() {
            if let (Some(last), Some(w)) = (self.last, walk(br)) {
                let cur = w.target.block_pos(srv).unwrap_or(last);
                let d = ((cur[0] - last[0]) as f64).powi(2) + ((cur[1] - last[1]) as f64).powi(2) + ((cur[2] - last[2]) as f64).powi(2);
                if d > 4.0 && self.try_compute(srv, m, br, &w, srv.game_time()) { self.last = w.target.block_pos(srv); self.start(srv, m, br, t); }
            }
        }
    }
}

/// Swim(chance): while in water above the jump threshold or in lava, jumps when the mob's random says so.
#[derive(Clone, Debug)]
pub struct Swim { pub chance: f32 }
impl Swim {
    pub fn new(chance: f32) -> Ctl { Ctl::beh(vec![], 60, 60, Swim { chance }) }
    /// Swim.shouldSwim.
    pub fn should(m: &Mob) -> bool { m.in_water && m.fh_water > m.fluid_jump_threshold() || m.in_lava() }
}
impl Task for Swim {
    fn name(&self) -> &'static str { "Swim" }
    fn extra(&mut self, _: &mut Server, m: &mut Mob, _: &mut Brain) -> bool { Swim::should(m) }
    fn still(&mut self, _: &mut Server, m: &mut Mob, _: &mut Brain, _t: i64) -> bool { Swim::should(m) }
    fn tick(&mut self, _: &mut Server, m: &mut Mob, _: &mut Brain, _t: i64) { if m.rng.next_float() < self.chance { m.jump_ctl = true; } }
}

// ---- OneShots (BehaviorBuilder) ----
/// The speed of a walk target: `create(float f, ...)` or `create(Function<LivingEntity, Float>, ...)`.
#[derive(Clone, Copy, Debug)]
pub enum Speed { Const(f32), Of(fn(&Mob) -> f32) }
impl Speed { pub fn at(&self, m: &Mob) -> f32 { match *self { Speed::Const(f) => f, Speed::Of(g) => g(m) } } }

/// SetWalkTargetFromLookTarget.create(predicate, speed, closeEnough).
#[derive(Clone, Debug)]
pub struct WalkFromLook { pub pred: fn(&Mob) -> bool, pub speed: Speed, pub close: i32 }
impl WalkFromLook { pub fn new(speed: f32, close: i32) -> Ctl { Ctl::shot(WalkFromLook { pred: |_| true, speed: Speed::Const(speed), close }) } }
impl Trigger for WalkFromLook {
    fn name(&self) -> &'static str { "SetWalkTargetFromLookTarget" }
    fn trigger(&mut self, _srv: &mut Server, m: &mut Mob, br: &mut Brain, _t: i64) -> bool {
        if !br.cond(&[(Mem::WalkTarget, Absent), (Mem::LookTarget, Present)]) { return false; }
        let Some(lt) = look(br) else { return false };
        if !(self.pred)(m) { return false; }
        br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget { target: lt, speed: self.speed.at(m), close: self.close }));
        true
    }
}

/// SetEntityLookTarget.create(predicate, maxDist): the nearest visible entity within maxDist that passes the predicate becomes LOOK_TARGET (eyes).
#[derive(Clone, Debug)]
pub struct SetEntityLookTarget { pub pred: fn(&Liv) -> bool, pub max: f32 }
impl SetEntityLookTarget { pub fn new(pred: fn(&Liv) -> bool, max: f32) -> Ctl { Ctl::shot(SetEntityLookTarget { pred, max }) } }
fn look_candidate(srv: &Server, m: &mut Mob, br: &mut Brain, pred: fn(&Liv) -> bool, max: f32) -> Option<i32> {
    let g = max * max;
    visible_find_closest(srv, m, br, &mut |_, m, l| pred(l) && dist2(l.pos, m.pos) <= g as f64)
}
impl Trigger for SetEntityLookTarget {
    fn name(&self) -> &'static str { "SetEntityLookTarget" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _t: i64) -> bool {
        if !br.cond(&[(Mem::LookTarget, Absent), (Mem::NearestVisibleLivingEntities, Present)]) { return false; }
        match look_candidate(srv, m, br, self.pred, self.max) { None => false, Some(id) => { br.put(Mem::LookTarget, MemVal::Look(Tracker::Entity { id, eye: true })); true } }
    }
}
/// SetEntityLookTargetSometimes.create(maxDist, UniformInt interval, predicate) with its Ticker (the level's random).
#[derive(Clone, Debug)]
pub struct SetEntityLookTargetSometimes { pub pred: fn(&Liv) -> bool, pub max: f32, pub min_i: i32, pub max_i: i32, pub until: i32 }
impl SetEntityLookTargetSometimes {
    pub fn new(pred: fn(&Liv) -> bool, max: f32, min_i: i32, max_i: i32) -> Ctl { assert!(min_i > 1, "Ticker: interval min must be over 1"); Ctl::shot(SetEntityLookTargetSometimes { pred, max, min_i, max_i, until: 0 }) }
}
impl Trigger for SetEntityLookTargetSometimes {
    fn name(&self) -> &'static str { "SetEntityLookTargetSometimes" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _t: i64) -> bool {
        if !br.cond(&[(Mem::LookTarget, Absent), (Mem::NearestVisibleLivingEntities, Present)]) { return false; }
        let Some(id) = look_candidate(srv, m, br, self.pred, self.max) else { return false };
        // Ticker.tickDownAndCheck
        let ok = if self.until == 0 { self.until = srv.s.rt.random.next_int_between_inclusive(self.min_i, self.max_i) - 1; false } else { self.until -= 1; self.until == 0 };
        if !ok { return false; }
        br.put(Mem::LookTarget, MemVal::Look(Tracker::Entity { id, eye: true }));
        true
    }
}

/// RandomStroll.stroll(speed, mayStrollInWater) and stroll(speed, i, j): LandRandomPos.getPos, WALK_TARGET set or erased.
#[derive(Clone, Debug)]
pub struct RandomStroll { pub speed: f32, pub i: i32, pub j: i32, pub in_water: bool }
impl RandomStroll {
    pub fn new(speed: f32, in_water: bool) -> Ctl { Ctl::shot(RandomStroll { speed, i: 10, j: 7, in_water }) }
    pub fn within(speed: f32, i: i32, j: i32) -> Ctl { Ctl::shot(RandomStroll { speed, i, j, in_water: true }) }
}
impl Trigger for RandomStroll {
    fn name(&self) -> &'static str { "RandomStroll" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _t: i64) -> bool {
        if !br.cond(&[(Mem::WalkTarget, Absent)]) { return false; }
        if !self.in_water && (m.in_water || srv.bf(m.cell()).bubble) { return false; }
        let p = land_random_pos(srv, m, self.i, self.j);
        br.set(Mem::WalkTarget, p.map(|v| MemVal::Walk(WalkTarget::vec(v, self.speed, 0))));
        true
    }
}

/// StayCloseToTarget.create(target, predicate, closeEnough, tooFar, speed).
#[derive(Clone, Debug)]
pub struct StayCloseToTarget { pub target: fn(&Server, &Mob, &Brain) -> Option<Tracker>, pub pred: fn(&Mob) -> bool, pub close: i32, pub far: i32, pub speed: f32 }
impl Trigger for StayCloseToTarget {
    fn name(&self) -> &'static str { "StayCloseToTarget" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _t: i64) -> bool {
        if !br.cond(&[(Mem::LookTarget, Registered), (Mem::WalkTarget, Registered)]) { return false; }
        let Some(t) = (self.target)(srv, m, br) else { return false };
        if !(self.pred)(m) { return false; }
        let Some(p) = t.position(srv) else { return false };
        if dist2(m.pos, p) < (self.far as f64) * (self.far as f64) { return false; }
        br.put(Mem::LookTarget, MemVal::Look(t));
        br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget { target: t, speed: self.speed, close: self.close }));
        true
    }
}

/// SetWalkTargetAwayFrom.pos / entity(memory, speed, desiredDistance, rewriteWalkTarget).
#[derive(Clone, Debug)]
pub struct SetWalkTargetAwayFrom { pub mem: Mem, pub speed: f32, pub dist: i32, pub rewrite: bool }
impl Trigger for SetWalkTargetAwayFrom {
    fn name(&self) -> &'static str { "SetWalkTargetAwayFrom" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _t: i64) -> bool {
        if !br.cond(&[(Mem::WalkTarget, Registered), (self.mem, Present)]) { return false; }
        let cur = walk(br);
        if cur.is_some() && !self.rewrite { return false; }
        let v = m.pos;
        // Vec3.atBottomCenterOf for a position memory, Entity.position for an entity
        let from = match br.get(self.mem) {
            Some(MemVal::Pos(p)) => [p[0] as f64 + 0.5, p[1] as f64, p[2] as f64 + 0.5],
            Some(MemVal::Entity(id)) => match srv.liv(*id) { Some(l) => l.pos, None => return false },
            _ => return false,
        };
        if !(dist2(v, from) < (self.dist as f64) * (self.dist as f64)) { return false; }
        if let Some(w) = cur { if w.speed == self.speed {
            if let Some(c) = w.target.position(srv) { let a = [c[0] - v[0], c[1] - v[1], c[2] - v[2]]; let b = [from[0] - v[0], from[1] - v[1], from[2] - v[2]]; if a[0] * b[0] + a[1] * b[1] + a[2] * b[2] < 0.0 { return false; } }
        } }
        for _ in 0..10 { if let Some(p) = land_pos_away(srv, m, 16, 7, from) { br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::vec(p, self.speed, 0))); break; } }
        true
    }
}

/// CopyMemoryWithExpiry.create(predicate, from, to, UniformInt ttl): the time to live from the level's random.
#[derive(Clone, Debug)]
pub struct CopyMemoryWithExpiry { pub pred: fn(&Mob) -> bool, pub from: Mem, pub to: Mem, pub min: i32, pub max: i32 }
impl Trigger for CopyMemoryWithExpiry {
    fn name(&self) -> &'static str { "CopyMemoryWithExpiry" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _t: i64) -> bool {
        if !br.cond(&[(self.from, Present), (self.to, Absent)]) { return false; }
        if !(self.pred)(m) { return false; }
        let Some(v) = br.get(self.from).cloned() else { return false };
        let ttl = srv.s.rt.random.next_int_between_inclusive(self.min, self.max) as i64;
        br.put_expiry(self.to, v, ttl);
        true
    }
}

/// StopAttackingIfTargetInvalid.create(invalid, onStop, canGrowTiredOfTryingToReachTarget): ATTACK_TARGET erased when it cannot be attacked,
/// the walk target has been unreachable for over 200 ticks, it is dead or gone, or the predicate says so.
#[derive(Clone, Debug)]
pub struct StopAttackingIfTargetInvalid { pub invalid: fn(&Server, &Mob, &Liv) -> bool, pub on_stop: fn(&mut Server, &mut Mob, &mut Brain, i32), pub tired: bool }
impl StopAttackingIfTargetInvalid { pub fn new() -> Ctl { Ctl::shot(StopAttackingIfTargetInvalid { invalid: |_, _, _| false, on_stop: |_, _, _, _| {}, tired: true }) } }
impl Trigger for StopAttackingIfTargetInvalid {
    fn name(&self) -> &'static str { "StopAttackingIfTargetInvalid" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _t: i64) -> bool {
        if !br.cond(&[(Mem::AttackTarget, Present), (Mem::CantReachWalkTargetSince, Registered)]) { return false; }
        let Some(id) = br.get_entity(Mem::AttackTarget) else { return false };
        let since = if let Some(MemVal::Long(l)) = br.get(Mem::CantReachWalkTargetSince) { Some(*l) } else { None };
        let ok = match srv.liv(id) {
            Some(l) => can_attack(srv, &l) && (!self.tired || !since.map_or(false, |s| srv.game_time() - s > 200)) && l.alive && !(self.invalid)(srv, m, &l),
            None => false,
        };
        if !ok { (self.on_stop)(srv, m, br, id); br.erase(Mem::AttackTarget); }
        true
    }
}

/// SetWalkTargetFromAttackTargetIfTargetOutOfReach.create(speed): within attack range and visible, the walk target goes; else the mob looks
/// at the target's eyes and walks to it.
#[derive(Clone, Debug)]
pub struct WalkToAttackTarget { pub speed: Speed }
impl Trigger for WalkToAttackTarget {
    fn name(&self) -> &'static str { "SetWalkTargetFromAttackTargetIfTargetOutOfReach" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _t: i64) -> bool {
        if !br.cond(&[(Mem::WalkTarget, Registered), (Mem::LookTarget, Registered), (Mem::AttackTarget, Present), (Mem::NearestVisibleLivingEntities, Registered)]) { return false; }
        let Some(id) = br.get_entity(Mem::AttackTarget) else { return false };
        let near = br.has(Mem::NearestVisibleLivingEntities) && visible_contains(srv, m, br, id) && srv.liv(id).map_or(false, |l| within_attack_range(m, &l, 1));
        if near { br.erase(Mem::WalkTarget); }
        else {
            br.put(Mem::LookTarget, MemVal::Look(Tracker::Entity { id, eye: true }));
            let s = self.speed.at(m);
            br.put(Mem::WalkTarget, MemVal::Walk(WalkTarget::entity(id, s, 0)));
        }
        true
    }
}

/// MeleeAttack.create(cooldown): in melee range and visible, the mob looks, swings, hits and cools down.
#[derive(Clone, Debug)]
pub struct MeleeAttack { pub cooldown: i32 }
impl Trigger for MeleeAttack {
    fn name(&self) -> &'static str { "MeleeAttack" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _t: i64) -> bool {
        if !br.cond(&[(Mem::LookTarget, Registered), (Mem::AttackTarget, Present), (Mem::AttackCoolingDown, Absent), (Mem::NearestVisibleLivingEntities, Present)]) { return false; }
        let Some(id) = br.get_entity(Mem::AttackTarget) else { return false };
        let Some(l) = srv.liv(id) else { return false };
        if holding_usable_projectile(m) || !m.in_melee_range(&l) || !visible_contains(srv, m, br, id) { return false; }
        br.put(Mem::LookTarget, MemVal::Look(Tracker::Entity { id, eye: true }));
        goals::swing(srv, m);
        srv.do_hurt_target(m, &l);
        br.put_expiry(Mem::AttackCoolingDown, MemVal::Bool(true), self.cooldown as i64);
        true
    }
}

/// BackUpIfTooClose.create(distance, strafeSpeed): closer than `dist` and visible, the mob strafes backwards facing its head.
#[derive(Clone, Debug)]
pub struct BackUpIfTooClose { pub dist: i32, pub speed: f32 }
impl Trigger for BackUpIfTooClose {
    fn name(&self) -> &'static str { "BackUpIfTooClose" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _t: i64) -> bool {
        if !br.cond(&[(Mem::WalkTarget, Absent), (Mem::LookTarget, Registered), (Mem::AttackTarget, Present), (Mem::NearestVisibleLivingEntities, Present)]) { return false; }
        let Some(id) = br.get_entity(Mem::AttackTarget) else { return false };
        let Some(l) = srv.liv(id) else { return false };
        if !(dist2(l.pos, m.pos) < (self.dist as f64) * (self.dist as f64)) || !visible_contains(srv, m, br, id) { return false; }
        br.put(Mem::LookTarget, MemVal::Look(Tracker::Entity { id, eye: true }));
        // MoveControl.strafe(-f, 0)
        m.mv.op = 2; m.mv.sf = -self.speed; m.mv.sr = 0.0; m.mv.speed = 0.25;
        m.yaw = rotate_if_necessary(m.yaw, m.head, 0.0);
        true
    }
}

/// StartAttacking.create(predicate, targetFinder): a target the mob can attack becomes ATTACK_TARGET, CANT_REACH_WALK_TARGET_SINCE goes.
#[derive(Clone, Debug)]
pub struct StartAttacking { pub pred: fn(&Server, &Mob) -> bool, pub find: fn(&mut Server, &mut Mob, &mut Brain) -> Option<i32> }
impl Trigger for StartAttacking {
    fn name(&self) -> &'static str { "StartAttacking" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _t: i64) -> bool {
        if !br.cond(&[(Mem::AttackTarget, Absent), (Mem::CantReachWalkTargetSince, Registered)]) { return false; }
        if !(self.pred)(srv, m) { return false; }
        let Some(id) = (self.find)(srv, m, br) else { return false };
        let Some(l) = srv.liv(id) else { return false };
        if !can_attack(srv, &l) { return false; }
        br.put(Mem::AttackTarget, MemVal::Entity(id));
        br.erase(Mem::CantReachWalkTargetSince);
        true
    }
}

/// UpdateActivityFromSchedule.create: Brain.updateActivityFromSchedule(dayTime, gameTime), always true.
#[derive(Clone, Debug)]
pub struct UpdateActivityFromSchedule;
impl UpdateActivityFromSchedule { pub fn new() -> Ctl { Ctl::shot(UpdateActivityFromSchedule) } }
impl Trigger for UpdateActivityFromSchedule {
    fn name(&self) -> &'static str { "UpdateActivityFromSchedule" }
    fn trigger(&mut self, srv: &mut Server, _m: &mut Mob, br: &mut Brain, _t: i64) -> bool { br.update_activity_from_schedule(srv.day, srv.game_time()); true }
}

/// InteractWithDoor.create: along PATH, opens the wooden doors of the previous and next node and closes the ones it opened or passed once it
/// is 3 blocks past them (unless another mob of its type is coming through within 2). The doors to close are kept in insertion order
/// (vanilla: a HashSet<GlobalPos>, whose order follows the dimension key's identity hash). Opening and closing is the door's use
/// (redstone::use_block: the state cycled with flags 10 and the other half's shape update), without its sound and game event.
#[derive(Clone, Debug, Default)]
pub struct InteractWithDoor { pub last_node: Option<[i32; 3]>, pub count: i32 }
fn is_mob_door(srv: &Server, p: [i32; 3]) -> bool { let n = srv.s.name(p[0], p[1], p[2]); n.ends_with("_door") && n != "iron_door" && !n.contains("copper") }
fn door_open(srv: &Server, p: [i32; 3]) -> bool { srv.prop(p, "open") == "true" }
fn set_open(srv: &mut Server, p: [i32; 3], open: bool) { if door_open(srv, p) != open { crate::redstone::use_block(&mut srv.s, p); } }
impl InteractWithDoor { pub fn new() -> Ctl { Ctl::shot(InteractWithDoor::default()) } }
/// The path PATH stands for: the navigation's own while it is the same (vanilla shares the object, so its progress is live).
fn live_path(m: &Mob, br: &Brain) -> Option<Path> {
    let Some(MemVal::Path(p)) = br.get(Mem::Path) else { return None };
    match &m.nav.path { Some(n) if n.same_as(p) => Some(n.clone()), _ => Some((**p).clone()) }
}
impl Trigger for InteractWithDoor {
    fn name(&self) -> &'static str { "InteractWithDoor" }
    fn trigger(&mut self, srv: &mut Server, m: &mut Mob, br: &mut Brain, _t: i64) -> bool {
        if !br.cond(&[(Mem::Path, Present), (Mem::DoorsToClose, Registered), (Mem::NearestLivingEntities, Registered)]) { return false; }
        let Some(path) = live_path(m, br) else { return false };
        if path.next == 0 || path.is_done() { return false; }
        let next = path.nodes[path.next].pos();
        if self.last_node == Some(next) { self.count = 20; } else { self.count -= 1; if self.count > 0 { return false; } }
        self.last_node = Some(next);
        let prev = path.nodes[path.next - 1].pos();
        if is_mob_door(srv, prev) { set_open(srv, prev, true); remember_door(br, prev); }
        if is_mob_door(srv, next) && !door_open(srv, next) { set_open(srv, next, true); remember_door(br, next); }
        if br.has(Mem::DoorsToClose) { close_doors(srv, m, br, Some(prev), Some(next)); }
        true
    }
}
/// InteractWithDoor.rememberDoorToClose.
fn remember_door(br: &mut Brain, p: [i32; 3]) {
    let g = super::GPos { dim: 0, pos: p };
    match br.get_mut(Mem::DoorsToClose) { Some(MemVal::Globals(v)) => { if !v.contains(&g) { v.push(g); } } _ => br.put(Mem::DoorsToClose, MemVal::Globals(vec![g])) }
}
/// InteractWithDoor.closeDoorsThatIHaveOpenedOrPassedThrough.
pub fn close_doors(srv: &mut Server, m: &Mob, br: &mut Brain, a: Option<[i32; 3]>, b: Option<[i32; 3]>) {
    let set = match br.get(Mem::DoorsToClose) { Some(MemVal::Globals(v)) => v.clone(), _ => return };
    let near: Vec<i32> = match br.get(Mem::NearestLivingEntities) { Some(MemVal::Entities(v)) => v.clone(), _ => vec![] };
    let has_near = br.has(Mem::NearestLivingEntities);
    let mut keep = vec![];
    for g in set {
        let p = g.pos;
        if a == Some(p) || b == Some(p) { keep.push(g); continue; }
        let c = [p[0] as f64 + 0.5, p[1] as f64 + 0.5, p[2] as f64 + 0.5];
        if g.dim != 0 || !(dist2(c, m.pos) < 9.0) { continue; }
        if !is_mob_door(srv, p) || !door_open(srv, p) { continue; }
        // areOtherMobsComingThroughDoor: the same type within 2 of the door's centre with the door as its previous or next node
        let coming = has_near && near.iter().any(|&id| srv.ents.get(id).map_or(false, |o| o.kind == m.kind && dist2(c, o.pos) < 4.0 && o.brain.as_ref().map_or(false, |ob| {
            match ob.get(Mem::Path) { Some(MemVal::Path(op)) if !op.is_done() && op.next > 0 => op.nodes[op.next - 1].pos() == p || op.nodes[op.next].pos() == p, _ => false }
        })));
        if !coming { set_open(srv, p, false); }
    }
    if let Some(MemVal::Globals(v)) = br.get_mut(Mem::DoorsToClose) { *v = keep; }
}

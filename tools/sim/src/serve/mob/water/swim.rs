//! Movement in water as vanilla 1.21.1 runs it (unit U6):
//!   SwimNodeEvaluator (getStart from the box, the six sides then the four horizontal diagonals when both sides have a malus >= 0,
//!     findAcceptedNode with the WATER malus and the +8 for a cell without fluid, getPathTypeOfMob over the box: BREACH / BLOCKED / WATER with
//!     BlockState.isPathfindable(WATER), the per-search cache) under PathFinder (the same A* as the ground search: path.rs).
//!   WaterBoundPathNavigation: canUpdatePath (allowBreaching for dolphins, or in a liquid), getTempMobPos at half the height, getGroundY the
//!     node's own y, canMoveDirectly by a COLLIDER clip to half the height of the next node, isStableDestination (the cell does not render
//!     solid); PathNavigation's createPath (no ground snap), tick, followThePath, shouldTargetNextNodeInDirection, doStuckDetection,
//!     recomputePath. Drowned.updateSwimming switches between its waterNavigation and groundNavigation (two navigations, each keeping its path).
//!   BehaviorUtils.getRandomSwimmablePos, DefaultRandomPos.getPos / getPosTowards / getPosAway with the water navigation's stable test and
//!     the mob's restriction (GoalUtils.mobRestricted / isRestricted, RandomPos.generateRandomPosTowardDirection).
//!   The move controls: AbstractFish.FishMoveControl, Guardian.GuardianMoveControl, SmoothSwimmingMoveControl; SmoothSwimmingLookControl.
//! Not modelled: AmphibiousPathNavigation / AmphibiousNodeEvaluator (axolotls, turtles, frogs: not implemented here), the BREACH type can
//! never occur in 1.21.1 (air is not pathfindable for WATER) and is kept only as the check; isPathfindable(WATER) is approximated by "water
//! and not a fence, wall, door or gate".
use super::super::blocks::{Pt, PT_N};
use super::super::path::{Node, Path};
use super::super::{atan2, clip, wrap, Kind, Liv, Mob, Server, DEG};
use super::NavK;
use crate::jrand::{mth_cos, mth_sin};
use std::collections::HashMap;

/// BlockState.isPathfindable(WATER) for the facts the server keeps.
pub fn pathfindable_water(b: super::super::blocks::Bf) -> bool { b.fluid == 1 && !(b.fences || b.walls || b.doors || b.gate) }

#[derive(Clone, Copy)]
struct SN { x: i32, y: i32, z: i32, heap: i32, g: f32, h: f32, f: f32, came: Option<usize>, closed: bool, walked: f32, cost: f32, ty: Pt }
impl SN {
    fn dist(&self, o: &SN) -> f32 { let (a, b, c) = ((o.x - self.x) as f32, (o.y - self.y) as f32, (o.z - self.z) as f32); (a * a + b * b + c * c).sqrt() }
    fn dist_p(&self, p: [i32; 3]) -> f32 { let (a, b, c) = ((p[0] - self.x) as f32, (p[1] - self.y) as f32, (p[2] - self.z) as f32); (a * a + b * b + c * c).sqrt() }
    fn manhattan(&self, p: [i32; 3]) -> f32 { (p[0] - self.x).abs() as f32 + (p[1] - self.y).abs() as f32 + (p[2] - self.z).abs() as f32 }
}
/// One SwimNodeEvaluator search.
struct Swim<'a> {
    srv: &'a Server, malus: [Option<f32>; PT_N], breach: bool, ew: i32, eh: i32, ed: i32,
    nodes: Vec<SN>, ix: HashMap<[i32; 3], usize>, heap: Vec<usize>, cache: HashMap<[i32; 3], Pt>,
}
impl<'a> Swim<'a> {
    fn node(&mut self, x: i32, y: i32, z: i32) -> usize {
        if let Some(&i) = self.ix.get(&[x, y, z]) { return i; }
        self.nodes.push(SN { x, y, z, heap: -1, g: 0.0, h: 0.0, f: 0.0, came: None, closed: false, walked: 0.0, cost: 0.0, ty: Pt::Blocked });
        let i = self.nodes.len() - 1; self.ix.insert([x, y, z], i); i
    }
    fn malus(&self, t: Pt) -> f32 { self.malus[t as usize].unwrap_or(t.malus()) }
    fn up(&mut self, mut i: usize) {
        let n = self.heap[i]; let f = self.nodes[n].f;
        while i > 0 { let j = (i - 1) >> 1; let m = self.heap[j]; if !(f < self.nodes[m].f) { break; } self.heap[i] = m; self.nodes[m].heap = i as i32; i = j; }
        self.heap[i] = n; self.nodes[n].heap = i as i32;
    }
    fn down(&mut self, mut i: usize) {
        let n = self.heap[i]; let f = self.nodes[n].f; let size = self.heap.len();
        loop {
            let j = 1 + (i << 1); let k = j + 1;
            if j >= size { break; }
            let a = self.heap[j]; let g = self.nodes[a].f;
            let (b, h) = if k >= size { (usize::MAX, f32::INFINITY) } else { (self.heap[k], self.nodes[self.heap[k]].f) };
            if g < h { if !(g < f) { break; } self.heap[i] = a; self.nodes[a].heap = i as i32; i = j; }
            else { if !(h < f) { break; } self.heap[i] = b; self.nodes[b].heap = i as i32; i = k; }
        }
        self.heap[i] = n; self.nodes[n].heap = i as i32;
    }
    fn insert(&mut self, n: usize) { self.heap.push(n); let i = self.heap.len() - 1; self.nodes[n].heap = i as i32; self.up(i); }
    fn pop(&mut self) -> usize {
        let n = self.heap[0];
        let last = self.heap.pop().unwrap_or(n);
        if !self.heap.is_empty() { self.heap[0] = last; self.down(0); }
        self.nodes[n].heap = -1;
        n
    }
    fn change_cost(&mut self, n: usize, f: f32) { let g = self.nodes[n].f; self.nodes[n].f = f; let i = self.nodes[n].heap as usize; if f < g { self.up(i) } else { self.down(i) } }
    /// SwimNodeEvaluator.getPathTypeOfMob.
    fn type_of_mob(&self, i: i32, j: i32, k: i32) -> Pt {
        for l in i..i + self.ew { for m in j..j + self.eh { for n in k..k + self.ed {
            let b = self.srv.bf([l, m, n]);
            if b.fluid == 0 && pathfindable_water(b) && b.air { return Pt::Breach; }
            if b.fluid != 1 { return Pt::Blocked; }
        } } }
        if pathfindable_water(self.srv.bf([i + self.ew - 1, j + self.eh - 1, k + self.ed - 1])) { Pt::Water } else { Pt::Blocked }
    }
    fn cached(&mut self, i: i32, j: i32, k: i32) -> Pt {
        if let Some(&t) = self.cache.get(&[i, j, k]) { return t; }
        let t = self.type_of_mob(i, j, k); self.cache.insert([i, j, k], t); t
    }
    /// SwimNodeEvaluator.findAcceptedNode.
    fn accepted(&mut self, i: i32, j: i32, k: i32) -> Option<usize> {
        let t = self.cached(i, j, k);
        if !(self.breach && t == Pt::Breach || t == Pt::Water) { return None; }
        let f = self.malus(t);
        if !(f >= 0.0) { return None; }
        let n = self.node(i, j, k);
        self.nodes[n].ty = t;
        self.nodes[n].cost = self.nodes[n].cost.max(f);
        if self.srv.bf([i, j, k]).fluid == 0 { self.nodes[n].cost += 8.0; }
        Some(n)
    }
    /// SwimNodeEvaluator.getNeighbors: Direction.values() (down, up, north, south, west, east), then each horizontal direction (north, east,
    /// south, west) with its clockwise neighbour.
    fn neighbors(&mut self, n: usize, out: &mut Vec<usize>) {
        out.clear();
        let (x, y, z) = (self.nodes[n].x, self.nodes[n].y, self.nodes[n].z);
        const DIRS: [[i32; 3]; 6] = [[0, -1, 0], [0, 1, 0], [0, 0, -1], [0, 0, 1], [-1, 0, 0], [1, 0, 0]];
        let mut map: [Option<usize>; 6] = [None; 6];
        for (d, s) in DIRS.iter().enumerate() {
            let a = self.accepted(x + s[0], y + s[1], z + s[2]);
            map[d] = a;
            if let Some(a) = a { if !self.nodes[a].closed { out.push(a); } }
        }
        // north (2), east (5), south (3), west (4) and their clockwise
        for (d2, d3) in [(2usize, 5usize), (5, 3), (3, 4), (4, 2)] {
            let has = |o: Option<usize>, s: &Swim| o.map_or(false, |o| s.nodes[o].cost >= 0.0);
            if has(map[d2], self) && has(map[d3], self) {
                let (a, b) = (DIRS[d2], DIRS[d3]);
                if let Some(c) = self.accepted(x + a[0] + b[0], y, z + a[2] + b[2]) { if !self.nodes[c].closed { out.push(c); } }
            }
        }
    }
}

/// PathFinder.findPath with a SwimNodeEvaluator for one target.
pub fn find_swim_path(srv: &Server, m: &Mob, target: [i32; 3], reach: i32) -> Option<Path> {
    let breach = m.kind == Kind::Dolphin;
    let mut sr = Swim { srv, malus: m.malus, breach, ew: (m.w + 1.0).floor() as i32, eh: (m.h + 1.0).floor() as i32, ed: (m.w + 1.0).floor() as i32,
        nodes: vec![], ix: HashMap::new(), heap: vec![], cache: HashMap::new() };
    let r = m.w as f64 / 2.0;
    // SwimNodeEvaluator.getStart: the box's minimum corner, half a block up
    let start = sr.node((m.pos[0] - r).floor() as i32, (m.pos[1] + 0.5).floor() as i32, (m.pos[2] - r).floor() as i32);
    sr.node(target[0], target[1], target[2]);
    let f = m.a.follow.value() as f32;
    let mut best = (f32::MAX, start);
    let h0 = { let g = sr.nodes[start].dist_p(target); if g < best.0 { best = (g, start); } g };
    sr.nodes[start].g = 0.0; sr.nodes[start].h = h0; sr.nodes[start].f = h0;
    sr.insert(start);
    let k = (m.nav.max_visited as f32 * m.nav.mult) as i32;
    let mut j = 0;
    let mut reached = false;
    let mut nb = Vec::with_capacity(16);
    while !sr.heap.is_empty() {
        j += 1;
        if j >= k { break; }
        let n = sr.pop();
        sr.nodes[n].closed = true;
        if sr.nodes[n].manhattan(target) <= reach as f32 { reached = true; break; }
        if !(sr.nodes[n].dist(&sr.nodes[start]) >= f) {
            sr.neighbors(n, &mut nb);
            for &q in nb.iter() {
                let h = sr.nodes[n].dist(&sr.nodes[q]);
                sr.nodes[q].walked = sr.nodes[n].walked + h;
                let g = sr.nodes[n].g + h + sr.nodes[q].cost;
                if sr.nodes[q].walked < f && (sr.nodes[q].heap < 0 || g < sr.nodes[q].g) {
                    sr.nodes[q].came = Some(n);
                    sr.nodes[q].g = g;
                    let hh = sr.nodes[q].dist_p(target);
                    if hh < best.0 { best = (hh, q); }
                    sr.nodes[q].h = hh * 1.5;
                    if sr.nodes[q].heap >= 0 { let ff = sr.nodes[q].g + sr.nodes[q].h; sr.change_cost(q, ff); }
                    else { sr.nodes[q].f = sr.nodes[q].g + sr.nodes[q].h; sr.insert(q); }
                }
            }
        }
    }
    let mut list = vec![];
    let mut c = Some(best.1);
    while let Some(i) = c { let s = sr.nodes[i]; list.push(Node::at(s.x, s.y, s.z, s.ty, s.cost)); c = s.came; }
    list.reverse();
    let d = list.last().map_or(f32::MAX, |n| n.pos().iter().zip(target.iter()).map(|(a, b)| (a - b).abs() as f32).sum());
    Some(Path { nodes: list, next: 0, target, dist_to_target: d, reached })
}

impl Server {
    /// The navigation the mob uses now (Drowned: whichever updateSwimming chose).
    pub fn water_nav_kind(&self, m: &Mob) -> Option<NavK> { m.wat.as_ref().map(|w| w.navk).filter(|k| *k == NavK::Water) }
    /// WaterBoundPathNavigation.canUpdatePath.
    fn water_can_update(&self, m: &Mob) -> bool { m.kind == Kind::Dolphin || m.in_water || m.in_lava() }
    /// PathNavigation.createPath(Set.of(pos), 8, false, reach) for the water navigation: no ground snap. None: not a water navigation.
    pub fn water_create_path(&mut self, m: &mut Mob, p: [i32; 3], reach: i32) -> Option<Option<Path>> {
        self.water_nav_kind(m)?;
        if m.pos[1] < crate::tile::MINY as f64 || !self.water_can_update(m) { return Some(None); }
        if let Some(cur) = &m.nav.path { if !cur.is_done() && m.nav.target_pos == Some(p) { return Some(Some(cur.clone())); } }
        let path = find_swim_path(self, m, p, reach);
        if let Some(pa) = &path { m.nav.target_pos = Some(pa.target); m.nav.reach = reach; m.nav.timeout_node = [0; 3]; m.nav.timeout_timer = 0; m.nav.timeout_limit = 0.0; m.nav.stuck = false; }
        Some(path)
    }
    /// WaterBoundPathNavigation.getTempMobPos: the middle of the box's height.
    fn water_temp_pos(m: &Mob) -> [f64; 3] { [m.pos[0], m.pos[1] + m.h as f64 * 0.5, m.pos[2]] }
    /// PathNavigation.tick for the water navigation. False: not a water navigation (the ground one runs).
    pub fn water_nav_tick(&mut self, m: &mut Mob) -> bool {
        if self.water_nav_kind(m).is_none() { return false; }
        m.nav.tick += 1;
        if m.nav.delayed { self.water_recompute(m); }
        if m.nav.is_done() { return true; }
        if self.water_can_update(m) { self.water_follow_path(m); }
        else if let Some(path) = &m.nav.path {
            if !path.is_done() {
                let v = Self::water_temp_pos(m); let n = path.entity_pos_at(m.w, path.next);
                if v[1] > n[1] && !m.ground && v[0].floor() == n[0].floor() && v[2].floor() == n[2].floor() { if let Some(p) = m.nav.path.as_mut() { p.next += 1; } }
            }
        }
        if m.nav.is_done() { return true; }
        let Some(path) = &m.nav.path else { return true };
        let v = path.entity_pos_at(m.w, path.next);
        let sp = m.nav.speed;
        super::super::goals::set_wanted(m, v, sp);
        true
    }
    pub(crate) fn water_recompute(&mut self, m: &mut Mob) {
        if self.game_time() - m.nav.time_last_recompute > 20 {
            if let Some(t) = m.nav.target_pos { m.nav.path = None; let r = m.nav.reach; m.nav.path = self.create_path(m, t, r); m.nav.time_last_recompute = self.game_time(); m.nav.delayed = false; }
        } else { m.nav.delayed = true; }
    }
    /// PathNavigation.followThePath (with WaterBoundPathNavigation.canMoveDirectly) and doStuckDetection.
    pub(crate) fn water_follow_path(&mut self, m: &mut Mob) {
        let v = Self::water_temp_pos(m);
        m.nav.max_dist_wp = if m.w > 0.75 { m.w / 2.0 } else { 0.75 - m.w / 2.0 };
        let Some(path) = m.nav.path.clone() else { return };
        let np = path.next_pos();
        let d = (m.pos[0] - (np[0] as f64 + 0.5)).abs(); let e = (m.pos[1] - np[1] as f64).abs(); let f = (m.pos[2] - (np[2] as f64 + 0.5)).abs();
        let w = m.nav.max_dist_wp as f64;
        let close = d < w && f < w && e < 1.0;
        let ty = path.nodes[path.next].ty;
        let can_cut = ty != Pt::DangerFire && ty != Pt::DangerOther && ty != Pt::WalkableDoor && !(m.kind == Kind::Frog && ty == Pt::WaterBorder);
        if close || can_cut && self.water_next_in_direction(m, &path, v) { if let Some(p) = m.nav.path.as_mut() { p.next += 1; } }
        if m.nav.tick - m.nav.last_stuck_check > 100 {
            let sp = m.speed;
            let f = if sp >= 1.0 { sp } else { sp * sp };
            let g = f * 100.0 * 0.25;
            if d2(v, m.nav.last_stuck_pos) < (g * g) as f64 { m.nav.stuck = true; m.nav.path = None; } else { m.nav.stuck = false; }
            m.nav.last_stuck_check = m.nav.tick; m.nav.last_stuck_pos = v;
        }
        if let Some(path) = &m.nav.path {
            if !path.is_done() {
                let n = path.next_pos();
                let l = self.game_time();
                if n == m.nav.timeout_node { m.nav.timeout_timer += l - m.nav.last_timeout_check; }
                else {
                    m.nav.timeout_node = n;
                    let d = d2(v, [n[0] as f64 + 0.5, n[1] as f64, n[2] as f64 + 0.5]).sqrt();
                    m.nav.timeout_limit = if m.speed > 0.0 { d / m.speed as f64 * 20.0 } else { 0.0 };
                }
                if m.nav.timeout_limit > 0.0 && (m.nav.timeout_timer as f64) > m.nav.timeout_limit * 3.0 { m.nav.timeout_node = [0; 3]; m.nav.timeout_timer = 0; m.nav.timeout_limit = 0.0; m.nav.stuck = false; m.nav.path = None; }
                m.nav.last_timeout_check = l;
            }
        }
    }
    /// PathNavigation.shouldTargetNextNodeInDirection with canMoveDirectly = isClearForMovementBetween (COLLIDER, Fluid.NONE).
    fn water_next_in_direction(&self, m: &Mob, path: &Path, v: [f64; 3]) -> bool {
        if path.next + 1 >= path.nodes.len() { return false; }
        let n = path.next_pos();
        let a = [n[0] as f64 + 0.5, n[1] as f64, n[2] as f64 + 0.5];
        if !(d2(v, a) < 4.0) { return false; }
        let ne = path.entity_pos_at(m.w, path.next);
        // AmphibiousPathNavigation.canMoveDirectly: only in a liquid
        if super::super::amphib::amph_nav(m.kind) > 0 && !(m.in_water || m.in_lava()) {} else
        if clip(&self.s, v, [ne[0], ne[1] + m.h as f64 * 0.5, ne[2]]).is_none() { return true; }
        let n2 = path.nodes[path.next + 1].pos();
        let b = [n2[0] as f64 + 0.5, n2[1] as f64, n2[2] as f64 + 0.5];
        let s = [a[0] - v[0], a[1] - v[1], a[2] - v[2]];
        let t = [b[0] - v[0], b[1] - v[1], b[2] - v[2]];
        let (d, e) = (s[0] * s[0] + s[1] * s[1] + s[2] * s[2], t[0] * t[0] + t[1] * t[1] + t[2] * t[2]);
        if !(e < d) && !(d < 0.5) { return false; }
        let (s, t) = (norm(s), norm(t));
        t[0] * s[0] + t[1] * s[1] + t[2] * s[2] < 0.0
    }
    /// Drowned.updateSwimming: the water navigation while in water and wanting to swim, else the ground one (each keeps its own path).
    pub fn water_drowned_switch(&mut self, m: &mut Mob, swim: bool) {
        let want = if swim { NavK::Water } else { NavK::Ground };
        let Some(w) = m.wat.as_mut() else { return };
        if w.navk == want { return; }
        w.navk = want;
        let other = w.alt.take().map(|b| *b).unwrap_or_else(|| super::super::path::Nav::new(m.a.follow.base));
        let old = std::mem::replace(&mut m.nav, other);
        if let Some(w) = m.wat.as_mut() { w.alt = Some(Box::new(old)); }
    }

    // ---- random positions for the water navigation ----
    /// WaterBoundPathNavigation.isStableDestination: the cell itself does not render solid.
    fn water_stable(&self, p: [i32; 3]) -> bool { !self.bf(p).solid_render }
    /// DefaultRandomPos.getPos / getPosTowards / getPosAway for a mob with the water navigation. `dir`: the vector toward (or away from) the
    /// target and the spread in radians.
    pub fn water_random_pos(&mut self, m: &mut Mob, i: i32, j: i32, dir: Option<([f64; 3], f64)>) -> Option<[f64; 3]> {
        let restricted = super::restricted(m, i);
        super::super::goals::pick(self, m, &mut |srv: &mut Server, m: &mut Mob| {
            let d = match dir {
                None => super::super::goals::gen_dir(m, i, j),
                Some((v, a)) => super::super::golem::random_direction_within_radians(&mut m.rng, i, j, 0, v[0], v[2], a)?,
            };
            let p = toward_restricted(m, i, d);
            if super::super::goals::outside(p) || restricted && !super::within_restriction(m, p) || !srv.water_stable(p) || super::super::goals::has_malus(srv, m, p) { None } else { Some(p) }
        })
    }
    /// BehaviorUtils.getRandomSwimmablePos: DefaultRandomPos.getPos again (up to 10 more times) while the cell is not pathfindable in water.
    pub fn random_swimmable_pos(&mut self, m: &mut Mob, i: i32, j: i32) -> Option<[f64; 3]> {
        let mut v = self.water_random_pos(m, i, j, None);
        let mut k = 0;
        while let Some(p) = v {
            let c = [p[0].floor() as i32, p[1].floor() as i32, p[2].floor() as i32];
            if pathfindable_water(self.bf(c)) { break; }
            let go = k < 10; k += 1;
            if !go { break; }
            v = self.water_random_pos(m, i, j, None);
        }
        v
    }

    // ---- the controls ----
    /// The family's MoveControl.tick. True when it handled the tick.
    pub fn water_move_control(&mut self, m: &mut Mob) -> bool {
        match m.kind {
            Kind::Cod | Kind::Salmon | Kind::Pufferfish | Kind::TropicalFish => { fish_move_control(m); true }
            Kind::Guardian | Kind::ElderGuardian => { guardian_move_control(m); true }
            Kind::Dolphin => { smooth_swimming_move_control(m, 85, 10, 0.02, 0.1, true); true }
            _ => false,
        }
    }
    /// The family's LookControl.tick (SmoothSwimmingLookControl for dolphins). True when it handled the tick.
    pub fn water_look_control(&mut self, m: &mut Mob) -> bool {
        match m.kind {
            Kind::Dolphin => { smooth_swimming_look_control(m, 10); true }
            _ => false,
        }
    }
}
fn d2(a: [f64; 3], b: [f64; 3]) -> f64 { (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2) }
fn norm(x: [f64; 3]) -> [f64; 3] { let l = (x[0] * x[0] + x[1] * x[1] + x[2] * x[2]).sqrt(); if l < 1.0E-4 { [0.0; 3] } else { [x[0] / l, x[1] / l, x[2] / l] } }
/// RandomPos.generateRandomPosTowardDirection: a restricted mob shifts the direction toward its restriction centre (nextInt(i / 2) per axis).
fn toward_restricted(m: &mut Mob, i: i32, d: [i32; 3]) -> [i32; 3] {
    let (mut k, mut l) = (d[0], d[2]);
    if let Some((c, _)) = m.wat.as_ref().and_then(|w| w.restrict) {
        if i > 1 {
            if m.pos[0] > c[0] as f64 { k -= m.rng.next_int_b(i / 2); } else { k += m.rng.next_int_b(i / 2); }
            if m.pos[2] > c[2] as f64 { l -= m.rng.next_int_b(i / 2); } else { l += m.rng.next_int_b(i / 2); }
        }
    }
    [(k as f64 + m.pos[0]).floor() as i32, (d[1] as f64 + m.pos[1]).floor() as i32, (l as f64 + m.pos[2]).floor() as i32]
}
/// MoveControl.rotlerp.
fn rotlerp(f: f32, g: f32, h: f32) -> f32 { let i = wrap(g - f).clamp(-h, h); let mut j = f + i; if j < 0.0 { j += 360.0; } else if j > 360.0 { j -= 360.0; } j }
fn lerp(t: f32, a: f32, b: f32) -> f32 { a + t * (b - a) }
fn yaw_to(d: f64, f: f64) -> f32 { crate::deg::to_deg(atan2(f, d)) - 90.0 }
/// AbstractFish.FishMoveControl.tick.
pub fn fish_move_control(m: &mut Mob) {
    if m.eye_water { m.vel[1] += 0.005; }
    if m.mv.op == 1 && !m.nav.is_done() {
        let f = (m.mv.speed * m.a.speed.value()) as f32;
        m.speed = lerp(0.125, m.speed, f); m.zza = m.speed;                  // Mob.setSpeed sets zza too (unit DT12)
        let (d, e, g) = (m.mv.wanted[0] - m.pos[0], m.mv.wanted[1] - m.pos[1], m.mv.wanted[2] - m.pos[2]);
        if e != 0.0 { let h = (d * d + e * e + g * g).sqrt(); m.vel[1] += m.speed as f64 * (e / h) * 0.1; }
        if d != 0.0 || g != 0.0 { let i = yaw_to(d, g); m.yaw = rotlerp(m.yaw, i, 90.0); m.body = m.yaw; }
    } else { m.speed = 0.0; m.zza = 0.0; }
}
/// Guardian.GuardianMoveControl.tick (the moving flag DATA_ID_MOVING).
pub fn guardian_move_control(m: &mut Mob) {
    if m.mv.op == 1 && !m.nav.is_done() {
        let v = [m.mv.wanted[0] - m.pos[0], m.mv.wanted[1] - m.pos[1], m.mv.wanted[2] - m.pos[2]];
        let d = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        let (e, f, g) = (v[0] / d, v[1] / d, v[2] / d);
        let h = yaw_to(v[0], v[2]);
        m.yaw = rotlerp(m.yaw, h, 90.0); m.body = m.yaw;
        let i = (m.mv.speed * m.a.speed.value()) as f32;
        let j = lerp(0.125, m.speed, i);
        m.speed = j; m.zza = j;                                              // Mob.setSpeed (unit DT12)
        let t = (m.tick_count + m.id) as f64;
        let k = (t * 0.5).sin() * 0.05;
        let l = ((m.yaw * (std::f32::consts::PI / 180.0)) as f64).cos();
        let mm = ((m.yaw * (std::f32::consts::PI / 180.0)) as f64).sin();
        let n = (t * 0.75).sin() * 0.05;
        m.vel = [m.vel[0] + k * l, m.vel[1] + n * (mm + l) * 0.25 + j as f64 * f * 0.1, m.vel[2] + k * mm];
        let (o, p, q) = (m.pos[0] + e * 2.0, m.eye_y() + f / d, m.pos[2] + g * 2.0);
        let (mut r, mut s, mut tt) = (m.look.wanted[0], m.look.wanted[1], m.look.wanted[2]);
        if !(m.look.cooldown > 0) { r = o; s = p; tt = q; }
        let ld = |a: f64, b: f64| a + 0.125 * (b - a);
        super::super::goals::set_look_at(m, [ld(r, o), ld(s, p), ld(tt, q)], 10.0, 40.0);
        super::set_moving(m, true);
    } else { m.speed = 0.0; m.zza = 0.0; super::set_moving(m, false); }
}
/// SmoothSwimmingMoveControl.tick.
pub fn smooth_swimming_move_control(m: &mut Mob, max_x: i32, max_y: i32, in_water: f32, outside: f32, gravity: bool) {
    if gravity && m.in_water { m.vel[1] += 0.005; }
    if m.mv.op == 1 && !m.nav.is_done() {
        let (d, e, f) = (m.mv.wanted[0] - m.pos[0], m.mv.wanted[1] - m.pos[1], m.mv.wanted[2] - m.pos[2]);
        let g = d * d + e * e + f * f;
        if g < 2.5000003E-7f32 as f64 { m.zza = 0.0; return; }
        let h = yaw_to(d, f);
        m.yaw = rotlerp(m.yaw, h, max_y as f32); m.body = m.yaw; m.head = m.yaw;
        let i = (m.mv.speed * m.a.speed.value()) as f32;
        if m.in_water {
            m.speed = i * in_water;
            let j = (d * d + f * f).sqrt();
            if e.abs() > 1.0E-5f32 as f64 || j.abs() > 1.0E-5f32 as f64 {
                let mut k = -(crate::deg::to_deg(atan2(e, j)));
                k = wrap(k).clamp(-(max_x as f32), max_x as f32);
                m.pitch = rotlerp(m.pitch, k, 5.0);
            }
            let (k, l) = (mth_cos(m.pitch * DEG), mth_sin(m.pitch * DEG));
            m.zza = k * i; m.yya = -l * i;
        } else {
            let mm = wrap(m.yaw - h).abs();
            let n = 1.0 - ((mm - 10.0) / 50.0).clamp(0.0, 1.0);
            m.speed = i * outside * n;
        }
    } else { m.speed = 0.0; m.xxa = 0.0; m.yya = 0.0; m.zza = 0.0; }
}
/// SmoothSwimmingLookControl.tick (LookControl.getYRotD / getXRotD and rotateTowards).
pub fn smooth_swimming_look_control(m: &mut Mob, max_from_center: i32) {
    let rt = |f: f32, g: f32, h: f32| f + wrap(g - f).clamp(-h, h);
    if m.look.cooldown > 0 {
        m.look.cooldown -= 1;
        let (d, f) = (m.look.wanted[0] - m.pos[0], m.look.wanted[2] - m.pos[2]);
        if f.abs() > 1.0E-5f32 as f64 || d.abs() > 1.0E-5f32 as f64 { let y = yaw_to(d, f); m.head = rt(m.head, y + 20.0, m.look.y_max); }
        let e = m.look.wanted[1] - m.eye_y();
        let g = (d * d + f * f).sqrt();
        if e.abs() > 1.0E-5f32 as f64 || g.abs() > 1.0E-5f32 as f64 { let x = -(crate::deg::to_deg(atan2(e, g))); m.pitch = rt(m.pitch, x + 10.0, m.look.x_max); }
    } else {
        if m.nav.is_done() { m.pitch = rt(m.pitch, 0.0, 5.0); }
        m.head = rt(m.head, m.body, m.look.y_max);
    }
    let f = wrap(m.head - m.body);
    if f < -(max_from_center as f32) { m.body -= 4.0; } else if f > max_from_center as f32 { m.body += 4.0; }
}
/// LivingEntity.hasLineOfSight (uncached: Guardian's attack goal asks it directly): eye to eye, within 128, COLLIDER.
pub fn line_of_sight(srv: &Server, m: &Mob, t: &Liv) -> bool {
    let a = [m.pos[0], m.eye_y(), m.pos[2]]; let b = [t.pos[0], t.eye_y(), t.pos[2]];
    d2(a, b).sqrt() <= 128.0 && clip(&srv.s, a, b).is_none()
}

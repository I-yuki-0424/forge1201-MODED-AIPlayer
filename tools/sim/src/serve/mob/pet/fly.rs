//! Flying movement as vanilla 1.21.1 runs it for bees, parrots and allays (unit U10):
//!   FlyNodeEvaluator: getStart (floor(y + 0.5), or above the water for a floating mob in it; iteratePathfindingStartNodeCandidatePositions:
//!     the four box corners, or for a mob smaller than 1 ten random cells of the box inflated to 1.1, BlockPos.randomBetweenClosed with the
//!     mob's random drawn lazily), getNeighbors (the six sides, then the twelve edge and eight corner diagonals with their hasMalus
//!     conditions), findAcceptedNode (the malus, +1 for WALKABLE: once per acceptance, as vanilla), getPathType (an OPEN cell takes FIRE /
//!     DAMAGE / COCOA / FENCE from below, WALKABLE over anything else that is not open or water), getPathTypeOfMob over the box with
//!     WalkNodeEvaluator's door / rail rules, under PathFinder (the A* of path.rs, with the multiplier of setMaxVisitedNodesMultiplier).
//!   FlyingPathNavigation: createPath without the ground snap and without the ground requirement (canUpdatePath: not a passenger), tick
//!     (followThePath with the mob's own position, canMoveDirectly by a COLLIDER clip to half the height of the next node), getTempMobPos;
//!     Bee's navigation (no tick while pollinating, isStableDestination: the block below is not air).
//!   FlyingMoveControl(maxTurn, hoversInPlace) with Entity.noGravity.
//!   HoverRandomPos.getPos, AirAndWaterRandomPos.getPos, AirRandomPos.getPosTowards (RandomPos.moveUpToAboveSolid / moveUpOutOfSolid).
//! Differences: isClearForMovementBetween clips blocks only (Fluid.ANY would also stop at fluids); a node's hash is its position (as path.rs).
use super::super::blocks::{Pt, PT_N};
use super::super::goals::{self, set_wanted};
use super::super::path::{Node, Path};
use super::super::{atan2, clip, wrap, Kind, Mob, Server};
use std::collections::HashMap;

/// The kinds with a FlyingPathNavigation.
pub fn flies(k: Kind) -> bool { matches!(k, Kind::Bee | Kind::Parrot | Kind::Allay) }
/// PathNavigation.canFloat of the flying kinds (Bee: setCanFloat(false)).
fn can_float(k: Kind) -> bool { k != Kind::Bee }

#[derive(Clone, Copy)]
struct FN { x: i32, y: i32, z: i32, heap: i32, g: f32, h: f32, f: f32, came: Option<usize>, closed: bool, walked: f32, cost: f32, ty: Pt }
impl FN {
    fn dist(&self, o: &FN) -> f32 { let (a, b, c) = ((o.x - self.x) as f32, (o.y - self.y) as f32, (o.z - self.z) as f32); (a * a + b * b + c * c).sqrt() }
    fn dist_p(&self, p: [i32; 3]) -> f32 { let (a, b, c) = ((p[0] - self.x) as f32, (p[1] - self.y) as f32, (p[2] - self.z) as f32); (a * a + b * b + c * c).sqrt() }
    fn manhattan(&self, p: [i32; 3]) -> f32 { (p[0] - self.x).abs() as f32 + (p[1] - self.y).abs() as f32 + (p[2] - self.z).abs() as f32 }
}
struct Fly<'a> {
    srv: &'a Server, malus: [Option<f32>; PT_N], ew: i32, eh: i32, ed: i32, mob_cell: [i32; 3], open_doors: bool,
    nodes: Vec<FN>, ix: HashMap<[i32; 3], usize>, heap: Vec<usize>, cache: HashMap<[i32; 3], Pt>,
}
impl<'a> Fly<'a> {
    fn malus(&self, t: Pt) -> f32 { self.malus[t as usize].unwrap_or(t.malus()) }
    fn node(&mut self, x: i32, y: i32, z: i32) -> usize {
        if let Some(&i) = self.ix.get(&[x, y, z]) { return i; }
        self.nodes.push(FN { x, y, z, heap: -1, g: 0.0, h: 0.0, f: 0.0, came: None, closed: false, walked: 0.0, cost: 0.0, ty: Pt::Blocked });
        let i = self.nodes.len() - 1; self.ix.insert([x, y, z], i); i
    }
    fn up(&mut self, mut i: usize) {
        let n = self.heap[i]; let f = self.nodes[n].f;
        while i > 0 { let p = (i - 1) >> 1; let q = self.heap[p]; if !(f < self.nodes[q].f) { break; } self.heap[i] = q; self.nodes[q].heap = i as i32; i = p; }
        self.heap[i] = n; self.nodes[n].heap = i as i32;
    }
    fn down(&mut self, mut i: usize) {
        let n = self.heap[i]; let f = self.nodes[n].f; let len = self.heap.len();
        loop {
            let j = 1 + (i << 1); let k = j + 1;
            if j >= len { break; }
            let a = self.heap[j]; let b = if k >= len { None } else { Some(self.heap[k]) };
            let fa = self.nodes[a].f; let fb = b.map_or(f32::INFINITY, |b| self.nodes[b].f);
            if fa < fb { if !(fa < f) { break; } self.heap[i] = a; self.nodes[a].heap = i as i32; i = j; }
            else { let Some(b) = b else { break }; if !(fb < f) { break; } self.heap[i] = b; self.nodes[b].heap = i as i32; i = k; }
        }
        self.heap[i] = n; self.nodes[n].heap = i as i32;
    }
    fn insert(&mut self, n: usize) { self.heap.push(n); let i = self.heap.len() - 1; self.nodes[n].heap = i as i32; self.up(i); }
    fn pop(&mut self) -> usize {
        let n = self.heap[0];
        let last = self.heap.pop().unwrap_or(n);
        if !self.heap.is_empty() { self.heap[0] = last; self.nodes[last].heap = 0; self.down(0); }
        self.nodes[n].heap = -1; n
    }
    fn change_cost(&mut self, n: usize, f: f32) { let g = self.nodes[n].f; self.nodes[n].f = f; let i = self.nodes[n].heap as usize; if f < g { self.up(i) } else { self.down(i) } }
    fn st(&self, p: [i32; 3]) -> Pt { self.srv.bf(p).pt }
    /// FlyNodeEvaluator.getPathType.
    fn path_type(&self, x: i32, y: i32, z: i32) -> Pt {
        let mut t = self.st([x, y, z]);
        if t == Pt::Open && y >= crate::tile::MINY + 1 {
            let b = [x, y - 1, z];
            t = match self.st(b) {
                Pt::DamageFire | Pt::Lava => Pt::DamageFire,
                Pt::DamageOther => Pt::DamageOther,
                Pt::Cocoa => Pt::Cocoa,
                Pt::Fence => if b != self.mob_cell { Pt::Fence } else { Pt::Open },
                Pt::Walkable | Pt::Open | Pt::Water => Pt::Open,
                _ => Pt::Walkable,
            };
        }
        if t == Pt::Walkable || t == Pt::Open { t = self.neighbours(x, y, z, t); }
        t
    }
    /// WalkNodeEvaluator.checkNeighbourBlocks.
    fn neighbours(&self, x: i32, y: i32, z: i32, t: Pt) -> Pt {
        for l in -1..=1 { for m in -1..=1 { for n in -1..=1 {
            if l == 0 && n == 0 { continue; }
            match self.st([x + l, y + m, z + n]) {
                Pt::DamageOther => return Pt::DangerOther,
                Pt::DamageFire | Pt::Lava => return Pt::DangerFire,
                Pt::Water => return Pt::WaterBorder,
                Pt::DamageCautious => return Pt::DamageCautious,
                _ => {}
            }
        } } }
        t
    }
    /// getCachedPathType = WalkNodeEvaluator.getPathTypeOfMob with the fly path types (canPassDoors true for every flying kind).
    fn by_mob(&mut self, x: i32, y: i32, z: i32) -> Pt {
        if let Some(&t) = self.cache.get(&[x, y, z]) { return t; }
        let mut set = 0u32;
        let mc = self.mob_cell;
        for l in 0..self.ew { for m in 0..self.eh { for n in 0..self.ed {
            let mut t = self.path_type(x + l, y + m, z + n);
            if t == Pt::DoorWoodClosed && self.open_doors { t = Pt::WalkableDoor; }
            if t == Pt::Rail && self.path_type(mc[0], mc[1], mc[2]) != Pt::Rail && self.path_type(mc[0], mc[1] - 1, mc[2]) != Pt::Rail { t = Pt::UnpassableRail; }
            set |= 1 << t as u32;
        } } }
        let has = |t: Pt| set >> t as u32 & 1 != 0;
        let out = if has(Pt::Fence) { Pt::Fence } else if has(Pt::UnpassableRail) { Pt::UnpassableRail } else {
            let mut best = Pt::Blocked; let mut neg = None;
            for i in 0..PT_N as u8 {
                if set >> i & 1 == 0 { continue; }
                let t = Pt::from_u8(i);
                if self.malus(t) < 0.0 { neg = Some(t); break; }
                if self.malus(t) >= self.malus(best) { best = t; }
            }
            match neg { Some(t) => t, None => if self.ew <= 1 && best != Pt::Open && self.malus(best) == 0.0 && self.path_type(x, y, z) == Pt::Open { Pt::Open } else { best } }
        };
        self.cache.insert([x, y, z], out);
        out
    }
    /// FlyNodeEvaluator.findAcceptedNode.
    fn accepted(&mut self, x: i32, y: i32, z: i32) -> Option<usize> {
        let t = self.by_mob(x, y, z);
        let f = self.malus(t);
        if f < 0.0 { return None; }
        let n = self.node(x, y, z);
        self.nodes[n].ty = t;
        self.nodes[n].cost = self.nodes[n].cost.max(f);
        if t == Pt::Walkable { self.nodes[n].cost += 1.0; }
        Some(n)
    }
    fn open(&self, n: Option<usize>) -> bool { n.map_or(false, |n| !self.nodes[n].closed) }
    fn hm(&self, n: Option<usize>) -> bool { n.map_or(false, |n| self.nodes[n].cost >= 0.0) }
    /// FlyNodeEvaluator.getNeighbors.
    fn neighbors(&mut self, n: usize, out: &mut Vec<usize>) {
        out.clear();
        let (x, y, z) = (self.nodes[n].x, self.nodes[n].y, self.nodes[n].z);
        let push = |me: &Fly, o: Option<usize>, ok: bool, out: &mut Vec<usize>| { if me.open(o) && ok { if let Some(o) = o { out.push(o); } } };
        let n2 = self.accepted(x, y, z + 1); push(self, n2, true, out);
        let n3 = self.accepted(x - 1, y, z); push(self, n3, true, out);
        let n4 = self.accepted(x + 1, y, z); push(self, n4, true, out);
        let n5 = self.accepted(x, y, z - 1); push(self, n5, true, out);
        let n6 = self.accepted(x, y + 1, z); push(self, n6, true, out);
        let n7 = self.accepted(x, y - 1, z); push(self, n7, true, out);
        let n8 = self.accepted(x, y + 1, z + 1); let c = self.hm(n2) && self.hm(n6); push(self, n8, c, out);
        let n9 = self.accepted(x - 1, y + 1, z); let c = self.hm(n3) && self.hm(n6); push(self, n9, c, out);
        let n10 = self.accepted(x + 1, y + 1, z); let c = self.hm(n4) && self.hm(n6); push(self, n10, c, out);
        let n11 = self.accepted(x, y + 1, z - 1); let c = self.hm(n5) && self.hm(n6); push(self, n11, c, out);
        let n12 = self.accepted(x, y - 1, z + 1); let c = self.hm(n2) && self.hm(n7); push(self, n12, c, out);
        let n13 = self.accepted(x - 1, y - 1, z); let c = self.hm(n3) && self.hm(n7); push(self, n13, c, out);
        let n14 = self.accepted(x + 1, y - 1, z); let c = self.hm(n4) && self.hm(n7); push(self, n14, c, out);
        let n15 = self.accepted(x, y - 1, z - 1); let c = self.hm(n5) && self.hm(n7); push(self, n15, c, out);
        let n16 = self.accepted(x + 1, y, z - 1); let c = self.hm(n5) && self.hm(n4); push(self, n16, c, out);
        let n17 = self.accepted(x + 1, y, z + 1); let c = self.hm(n2) && self.hm(n4); push(self, n17, c, out);
        let n18 = self.accepted(x - 1, y, z - 1); let c = self.hm(n5) && self.hm(n3); push(self, n18, c, out);
        let n19 = self.accepted(x - 1, y, z + 1); let c = self.hm(n2) && self.hm(n3); push(self, n19, c, out);
        let all = |me: &Fly, v: &[Option<usize>]| v.iter().all(|o| me.hm(*o));
        let n20 = self.accepted(x + 1, y + 1, z - 1); let c = all(self, &[n16, n5, n4, n6, n11, n10]); push(self, n20, c, out);
        let n21 = self.accepted(x + 1, y + 1, z + 1); let c = all(self, &[n17, n2, n4, n6, n8, n10]); push(self, n21, c, out);
        let n22 = self.accepted(x - 1, y + 1, z - 1); let c = all(self, &[n18, n5, n3, n6, n11, n9]); push(self, n22, c, out);
        let n23 = self.accepted(x - 1, y + 1, z + 1); let c = all(self, &[n19, n2, n3, n6, n8, n9]); push(self, n23, c, out);
        let n24 = self.accepted(x + 1, y - 1, z - 1); let c = all(self, &[n16, n5, n4, n7, n15, n14]); push(self, n24, c, out);
        let n25 = self.accepted(x + 1, y - 1, z + 1); let c = all(self, &[n17, n2, n4, n7, n12, n14]); push(self, n25, c, out);
        let n26 = self.accepted(x - 1, y - 1, z - 1); let c = all(self, &[n18, n5, n3, n7, n15, n13]); push(self, n26, c, out);
        let n27 = self.accepted(x - 1, y - 1, z + 1); let c = all(self, &[n19, n2, n3, n7, n12, n13]); push(self, n27, c, out);
    }
}

/// FlyNodeEvaluator.getStart's cell (the candidates drawn from the mob's random), then PathFinder.findPath to one target.
pub fn find_fly_path(srv: &Server, m: &mut Mob, target: [i32; 3], reach: i32) -> Option<Path> {
    let mob_cell = m.cell();
    let mut sr = Fly { srv, malus: m.malus, ew: (m.w + 1.0).floor() as i32, eh: (m.h + 1.0).floor() as i32, ed: (m.w + 1.0).floor() as i32, mob_cell, open_doors: false,
        nodes: vec![], ix: HashMap::new(), heap: vec![], cache: HashMap::new() };
    let i = if can_float(m.kind) && m.in_water {
        let mut i = m.pos[1].floor() as i32;
        while srv.s.name(m.pos[0].floor() as i32, i, m.pos[2].floor() as i32) == "water" { i += 1; }
        i
    } else { (m.pos[1] + 0.5).floor() as i32 };
    let mut at = [m.pos[0].floor() as i32, i, m.pos[2].floor() as i32];
    let can_start = |sr: &mut Fly, p: [i32; 3]| { let t = sr.by_mob(p[0], p[1], p[2]); sr.malus(t) >= 0.0 };
    if !can_start(&mut sr, at) {
        let b = m.bb();
        let (xs, ys, zs) = (b[3] - b[0], b[4] - b[1], b[5] - b[2]);
        if (xs + ys + zs) / 3.0 >= 1.0 {
            for (x, z) in [(b[0], b[2]), (b[0], b[5]), (b[3], b[2]), (b[3], b[5])] {
                let p = [x.floor() as i32, m.pos[1].floor() as i32, z.floor() as i32];
                if can_start(&mut sr, p) { at = p; break; }
            }
        } else {
            let d = (1.1f32 as f64 - zs).max(0.0); let e = (1.1f32 as f64 - xs).max(0.0); let f = (1.1f32 as f64 - ys).max(0.0);
            let lo = [(b[0] - e).floor() as i32, (b[1] - f).floor() as i32, (b[2] - d).floor() as i32];
            let hi = [(b[3] + e).floor() as i32, (b[4] + f).floor() as i32, (b[5] + d).floor() as i32];
            let span = [hi[0] - lo[0] + 1, hi[1] - lo[1] + 1, hi[2] - lo[2] + 1];
            for _ in 0..10 {
                let p = [lo[0] + m.rng.next_int_b(span[0]), lo[1] + m.rng.next_int_b(span[1]), lo[2] + m.rng.next_int_b(span[2])];
                if can_start(&mut sr, p) { at = p; break; }
            }
        }
    }
    let start = sr.node(at[0], at[1], at[2]);
    let t = sr.by_mob(at[0], at[1], at[2]);
    sr.nodes[start].ty = t; sr.nodes[start].cost = sr.malus(t);
    sr.node(target[0], target[1], target[2]);
    let f = m.a.follow.value() as f32;
    let mut best = (sr.nodes[start].dist_p(target), start);
    let h0 = best.0;
    sr.nodes[start].g = 0.0; sr.nodes[start].h = h0; sr.nodes[start].f = h0;
    sr.insert(start);
    let k = (m.nav.max_visited as f32 * m.nav.mult) as i32;
    let mut j = 0;
    let mut reached = false;
    let mut nb = Vec::with_capacity(32);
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

fn d2(a: [f64; 3], b: [f64; 3]) -> f64 { (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2) }
fn norm(x: [f64; 3]) -> [f64; 3] { let l = (x[0] * x[0] + x[1] * x[1] + x[2] * x[2]).sqrt(); if l < 1.0E-4 { [0.0; 3] } else { [x[0] / l, x[1] / l, x[2] / l] } }

impl Server {
    /// PathNavigation.createPath(Set.of(pos), 8, false, reach) for a flying navigation (no ground snap; canUpdatePath holds). None: not a
    /// flying navigation.
    pub fn fly_create_path(&mut self, m: &mut Mob, p: [i32; 3], reach: i32) -> Option<Option<Path>> {
        if !flies(m.kind) { return None; }
        if m.pos[1] < crate::tile::MINY as f64 || self.s.blk(p[0], p[1], p[2]).is_none() { return Some(None); }
        if let Some(cur) = &m.nav.path { if !cur.is_done() && m.nav.target_pos == Some(p) { return Some(Some(cur.clone())); } }
        let path = find_fly_path(self, m, p, reach);
        if let Some(pa) = &path { m.nav.target_pos = Some(pa.target); m.nav.reach = reach; m.nav.timeout_node = [0; 3]; m.nav.timeout_timer = 0; m.nav.timeout_limit = 0.0; m.nav.stuck = false; }
        Some(path)
    }
    /// FlyingPathNavigation.tick (Bee's: nothing while it pollinates). False: not a flying navigation.
    pub fn fly_nav_tick(&mut self, m: &mut Mob) -> bool {
        if !flies(m.kind) { return false; }
        if m.kind == Kind::Bee && super::bee::pollinating(m) { return true; }
        m.nav.tick += 1;
        if m.nav.delayed { self.fly_recompute(m); }
        if m.nav.is_done() { return true; }
        self.fly_follow_path(m);
        if m.nav.is_done() { return true; }
        let Some(path) = &m.nav.path else { return true };
        let v = path.entity_pos_at(m.w, path.next);
        let sp = m.nav.speed;
        set_wanted(m, v, sp);
        true
    }
    fn fly_recompute(&mut self, m: &mut Mob) {
        if self.game_time() - m.nav.time_last_recompute > 20 {
            if let Some(t) = m.nav.target_pos { m.nav.path = None; let r = m.nav.reach; m.nav.path = self.create_path(m, t, r); m.nav.time_last_recompute = self.game_time(); m.nav.delayed = false; }
        } else { m.nav.delayed = true; }
    }
    /// PathNavigation.followThePath with FlyingPathNavigation's getTempMobPos (the position) and canMoveDirectly, then doStuckDetection.
    fn fly_follow_path(&mut self, m: &mut Mob) {
        let v = m.pos;
        m.nav.max_dist_wp = if m.w > 0.75 { m.w / 2.0 } else { 0.75 - m.w / 2.0 };
        let Some(path) = m.nav.path.clone() else { return };
        let np = path.next_pos();
        let d = (m.pos[0] - (np[0] as f64 + 0.5)).abs(); let e = (m.pos[1] - np[1] as f64).abs(); let f = (m.pos[2] - (np[2] as f64 + 0.5)).abs();
        let w = m.nav.max_dist_wp as f64;
        let close = d < w && f < w && e < 1.0;
        let ty = path.nodes[path.next].ty;
        let can_cut = ty != Pt::DangerFire && ty != Pt::DangerOther && ty != Pt::WalkableDoor;
        if close || can_cut && self.fly_next_in_direction(m, &path, v) { if let Some(p) = m.nav.path.as_mut() { p.next += 1; } }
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
    /// PathNavigation.shouldTargetNextNodeInDirection with isClearForMovementBetween(mob, from, to, true).
    fn fly_next_in_direction(&self, m: &Mob, path: &Path, v: [f64; 3]) -> bool {
        if path.next + 1 >= path.nodes.len() { return false; }
        let n = path.next_pos();
        let a = [n[0] as f64 + 0.5, n[1] as f64, n[2] as f64 + 0.5];
        if !(d2(v, a) < 4.0) { return false; }
        let ne = path.entity_pos_at(m.w, path.next);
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
    /// PathNavigation.moveTo(x, y, z, reach, speed).
    pub fn move_to_reach(&mut self, m: &mut Mob, w: [f64; 3], reach: i32, speed: f64) -> bool {
        let p = self.create_path(m, [w[0].floor() as i32, w[1].floor() as i32, w[2].floor() as i32], reach);
        self.move_to_path(m, p, speed)
    }
}

/// FlyingMoveControl(maxTurn, hoversInPlace).tick with Entity.noGravity.
pub fn fly_move_control(m: &mut Mob, max_turn: f32, hovers: bool) {
    if m.mv.op == 1 {
        m.mv.op = 0;
        super::st(m).no_gravity = true;
        let (d, e, f) = (m.mv.wanted[0] - m.pos[0], m.mv.wanted[1] - m.pos[1], m.mv.wanted[2] - m.pos[2]);
        let g = d * d + e * e + f * f;
        if g < 2.5000003E-7f32 as f64 { m.yya = 0.0; m.zza = 0.0; return; }
        let h = (atan2(f, d) * 180.0f32 as f64 / std::f32::consts::PI as f64) as f32 - 90.0;
        m.yaw = rotlerp(m.yaw, h, 90.0);
        let i = if m.ground { (m.mv.speed * m.a.speed.value()) as f32 } else { (m.mv.speed * m.a.fly.value()) as f32 };
        m.speed = i; m.zza = i;
        let j = (d * d + f * f).sqrt();
        if e.abs() > 1.0E-5f32 as f64 || j.abs() > 1.0E-5f32 as f64 {
            let k = -((atan2(e, j) * 180.0f32 as f64 / std::f32::consts::PI as f64) as f32);
            m.pitch = rotlerp(m.pitch, k, max_turn);
            m.yya = if e > 0.0 { i } else { -i };
        }
    } else {
        if !hovers { super::st(m).no_gravity = false; }
        m.yya = 0.0; m.zza = 0.0;
    }
}
/// MoveControl.rotlerp.
fn rotlerp(f: f32, g: f32, h: f32) -> f32 { let i = wrap(g - f).clamp(-h, h); let mut j = f + i; if j < 0.0 { j += 360.0; } else if j > 360.0 { j -= 360.0; } j }

// ---- RandomPos for flyers ----
/// RandomPos.generateRandomDirectionWithinRadians with the mob's random.
pub fn dir_within_radians(m: &mut Mob, i: i32, j: i32, k: i32, d: f64, e: f64, f: f64) -> Option<[i32; 3]> {
    let g = atan2(e, d) - (std::f64::consts::FRAC_PI_2 as f32) as f64;
    let h = g + (2.0f32 * m.rng.next_float() - 1.0f32) as f64 * f;
    let l = m.rng.next_double().sqrt() * (2.0f64.sqrt() as f32) as f64 * i as f64;
    let mm = -l * h.sin();
    let n = l * h.cos();
    if mm.abs() > i as f64 || n.abs() > i as f64 { return None; }
    let o = m.rng.next_int_b(2 * j + 1) - j + k;
    Some([mm.floor() as i32, o, n.floor() as i32])
}
/// The flying navigation's isStableDestination (Bee: the block below is not air; others: the cell's top face is sturdy).
fn stable(srv: &Server, m: &Mob, p: [i32; 3]) -> bool { if m.kind == Kind::Bee { !srv.bf([p[0], p[1] - 1, p[2]]).air } else { srv.bf(p).sturdy_up } }
/// GoalUtils.isSolid / isWater.
fn solid(srv: &Server, p: [i32; 3]) -> bool { srv.bf(p).solid }
fn water(srv: &Server, p: [i32; 3]) -> bool { srv.bf(p).fluid == 1 }
fn top() -> i32 { crate::tile::MINY + crate::tile::HEIGHT }
/// RandomPos.moveUpToAboveSolid(pos, i, maxY, isSolid).
fn up_above_solid(srv: &Server, p: [i32; 3], i: i32) -> [i32; 3] {
    if !solid(srv, p) { return p; }
    let mut q = [p[0], p[1] + 1, p[2]];
    while q[1] < top() && solid(srv, q) { q[1] += 1; }
    let base = q;
    while q[1] < top() && q[1] - base[1] < i { let n = [q[0], q[1] + 1, q[2]]; if solid(srv, n) { break; } q = n; }
    q
}
/// RandomPos.moveUpOutOfSolid(pos, maxY, isSolid).
fn up_out_of_solid(srv: &Server, p: [i32; 3]) -> [i32; 3] {
    if !solid(srv, p) { return p; }
    let mut q = [p[0], p[1] + 1, p[2]];
    while q[1] < top() && solid(srv, q) { q[1] += 1; }
    q
}
/// HoverRandomPos.getPos(mob, i, j, d, e, f, k, l).
pub fn hover_pos(srv: &mut Server, m: &mut Mob, i: i32, j: i32, d: f64, e: f64, f: f32, k: i32, l: i32) -> Option<[f64; 3]> {
    goals::pick(srv, m, &mut |srv: &mut Server, m: &mut Mob| {
        let dir = dir_within_radians(m, i, j, 0, d, e, f as f64)?;
        let p = goals::toward(m, dir);
        if goals::outside(p) || !stable(srv, m, p) { return None; }
        let n = m.rng.next_int_b(k - l + 1) + l;
        let p = up_above_solid(srv, p, n);
        if !water(srv, p) && !goals::has_malus(srv, m, p) { Some(p) } else { None }
    })
}
/// AirAndWaterRandomPos.generateRandomPos.
fn air_and_water(srv: &Server, m: &mut Mob, i: i32, j: i32, k: i32, d: f64, e: f64, f: f64) -> Option<[i32; 3]> {
    let dir = dir_within_radians(m, i, j, k, d, e, f)?;
    let p = goals::toward(m, dir);
    if goals::outside(p) { return None; }
    let p = up_out_of_solid(srv, p);
    if goals::has_malus(srv, m, p) { None } else { Some(p) }
}
/// AirAndWaterRandomPos.getPos.
pub fn air_and_water_pos(srv: &mut Server, m: &mut Mob, i: i32, j: i32, k: i32, d: f64, e: f64, f: f64) -> Option<[f64; 3]> {
    goals::pick(srv, m, &mut |srv: &mut Server, m: &mut Mob| air_and_water(srv, m, i, j, k, d, e, f))
}
/// AirRandomPos.getPosTowards.
pub fn air_pos_towards(srv: &mut Server, m: &mut Mob, i: i32, j: i32, k: i32, to: [f64; 3], f: f64) -> Option<[f64; 3]> {
    let v = [to[0] - m.pos[0], to[1] - m.pos[1], to[2] - m.pos[2]];
    goals::pick(srv, m, &mut |srv: &mut Server, m: &mut Mob| air_and_water(srv, m, i, j, k, v[0], v[2], f).filter(|p| !water(srv, *p)))
}
/// Entity.calculateViewVector(xRot, yRot).
pub fn view_vector(pitch: f32, yaw: f32) -> [f64; 3] {
    use crate::jrand::{mth_cos, mth_sin};
    let f = pitch * (std::f32::consts::PI / 180.0); let g = -yaw * (std::f32::consts::PI / 180.0);
    let (h, i, j, k) = (mth_cos(g), mth_sin(g), mth_cos(f), mth_sin(f));
    [(i * j) as f64, (-k) as f64, (h * j) as f64]
}

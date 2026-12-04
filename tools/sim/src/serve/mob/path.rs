//! Pathfinding as vanilla 1.21.1 runs it for ground mobs: PathFinder (A* with its BinaryHeap, the 1.5 heuristic fudge, maxVisitedNodes =
//! FOLLOW_RANGE x 16 fixed at the navigation's creation, the reach distance), Node / Target / Path, WalkNodeEvaluator (getStart,
//! getNeighbors with the four sides then the diagonals, findAcceptedNode with tryJumpOn / tryFindFirstNonWaterBelow /
//! tryFindFirstGroundNodeBelow, getPathTypeOfMob over the mob's box, getPathTypeStatic with checkNeighbourBlocks, the per-search caches),
//! PathNavigation + GroundPathNavigation (createPath with the ground snap, moveTo, tick, followThePath, shouldTargetNextNodeInDirection,
//! doStuckDetection with its timeouts, trimPath for cauldrons and avoidSun, recomputePath, isStableDestination).
//!
//! Differences from vanilla: nodes are keyed by position (vanilla keys them by Node.createHash, which collides only for positions 128 or more
//! blocks apart); the PathNavigationRegion's air outside its chunks is not modelled (the search never reaches that far).
use super::blocks::{Pt, Table, PT_N};
use crate::sim::Sim;
use std::collections::HashMap;

/// What a search needs of the mob (Mob / PathfinderMob / NodeEvaluator settings).
#[derive(Clone)]
pub struct Who {
    pub pos: [f64; 3], pub w: f32, pub h: f32, pub ground: bool, pub in_water: bool, pub step: f32, pub max_fall: i32,
    pub malus: [Option<f32>; PT_N], pub pass_doors: bool, pub open_doors: bool, pub float: bool, pub over_fences: bool,
    /// AmphibiousNodeEvaluator (mob/amphib/): 0 none, 1 amphibious, 2 the frog's (prefersShallowSwimming, FrogNodeEvaluator).
    pub amph: u8,
}
impl Who {
    /// Mob.getPathfindingMalus.
    pub fn malus(&self, t: Pt) -> f32 { self.malus[t as usize].unwrap_or(t.malus()) }
    fn bb(&self) -> [f64; 6] { let r = self.w as f64 / 2.0; [self.pos[0] - r, self.pos[1], self.pos[2] - r, self.pos[0] + r, self.pos[1] + self.h as f64, self.pos[2] + r] }
}

#[derive(Clone, Copy, Debug)]
pub struct Node { pub x: i32, pub y: i32, pub z: i32, heap: i32, g: f32, h: f32, f: f32, came: Option<usize>, closed: bool, walked: f32, pub cost: f32, pub ty: Pt }
impl Node {
    fn new(x: i32, y: i32, z: i32) -> Node { Node { x, y, z, heap: -1, g: 0.0, h: 0.0, f: 0.0, came: None, closed: false, walked: 0.0, cost: 0.0, ty: Pt::Blocked } }
    /// A finished node of another evaluator's search (SwimNodeEvaluator: mob/water/swim.rs).
    pub fn at(x: i32, y: i32, z: i32, ty: Pt, cost: f32) -> Node { Node { ty, cost, ..Node::new(x, y, z) } }
    fn dist(&self, o: &Node) -> f32 { let (a, b, c) = ((o.x - self.x) as f32, (o.y - self.y) as f32, (o.z - self.z) as f32); (a * a + b * b + c * c).sqrt() }
    fn dist_p(&self, p: [i32; 3]) -> f32 { let (a, b, c) = ((p[0] - self.x) as f32, (p[1] - self.y) as f32, (p[2] - self.z) as f32); (a * a + b * b + c * c).sqrt() }
    fn manhattan(&self, p: [i32; 3]) -> f32 { (p[0] - self.x).abs() as f32 + (p[1] - self.y).abs() as f32 + (p[2] - self.z).abs() as f32 }
    pub fn pos(&self) -> [i32; 3] { [self.x, self.y, self.z] }
}

/// Path: the nodes, the index of the next one, the target, whether it was reached, the distance of the last node to the target.
#[derive(Clone, Debug)]
pub struct Path { pub nodes: Vec<Node>, pub next: usize, pub target: [i32; 3], pub dist_to_target: f32, pub reached: bool }
impl Path {
    pub fn is_done(&self) -> bool { self.next >= self.nodes.len() }
    pub fn end(&self) -> Option<&Node> { self.nodes.last() }
    /// Path.getEntityPosAtNode: the node's corner plus half of (int)(width + 1).
    pub fn entity_pos_at(&self, w: f32, i: usize) -> [f64; 3] { let n = &self.nodes[i]; let k = ((w + 1.0) as i32) as f64 * 0.5; [n.x as f64 + k, n.y as f64, n.z as f64 + k] }
    pub fn next_pos(&self) -> [i32; 3] { self.nodes[self.next].pos() }
    /// Path.sameAs: the same node positions.
    pub fn same_as(&self, o: &Path) -> bool { self.nodes.len() == o.nodes.len() && self.nodes.iter().zip(&o.nodes).all(|(a, b)| a.pos() == b.pos()) }
}

/// One search (NodeEvaluator state + PathFinder.openSet): the nodes by position, the path-type caches of the search.
struct Search<'a> {
    s: &'a Sim, t: &'a Table, who: &'a Who,
    nodes: Vec<Node>, ix: HashMap<[i32; 3], usize>, heap: Vec<usize>,
    by_mob: HashMap<[i32; 3], Pt>, static_cache: HashMap<[i32; 3], Pt>, coll_cache: HashMap<[u64; 6], bool>,
    ew: i32, eh: i32, ed: i32, mob_cell: [i32; 3],
}

fn floor(v: f64) -> i32 { v.floor() as i32 }

impl<'a> Search<'a> {
    fn new(s: &'a Sim, t: &'a Table, who: &'a Who) -> Search<'a> {
        Search { s, t, who, nodes: vec![], ix: HashMap::new(), heap: vec![], by_mob: HashMap::new(), static_cache: HashMap::new(), coll_cache: HashMap::new(),
            ew: (who.w + 1.0).floor() as i32, eh: (who.h + 1.0).floor() as i32, ed: (who.w + 1.0).floor() as i32,
            mob_cell: [floor(who.pos[0]), floor(who.pos[1]), floor(who.pos[2])] }
    }
    fn st(&self, p: [i32; 3]) -> u16 { self.s.blk(p[0], p[1], p[2]).unwrap_or(self.s.d.air) }
    fn bf(&self, p: [i32; 3]) -> &super::blocks::Bf { self.t.get(self.st(p)) }
    /// NodeEvaluator.getNode: the node of a position, made once per search.
    fn node(&mut self, x: i32, y: i32, z: i32) -> usize {
        if let Some(&i) = self.ix.get(&[x, y, z]) { return i; }
        self.nodes.push(Node::new(x, y, z));
        let i = self.nodes.len() - 1;
        self.ix.insert([x, y, z], i);
        i
    }
    // ---- BinaryHeap ----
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

    // ---- path types ----
    /// WalkNodeEvaluator.getPathTypeStatic: an OPEN cell takes its type from the cell below (OPEN, WATER, LAVA, WALKABLE stay OPEN), otherwise
    /// WALKABLE unless a neighbour (checkNeighbourBlocks, the 3x3x3 ring minus the column) is dangerous, water or cautious.
    fn path_type(&mut self, x: i32, y: i32, z: i32) -> Pt {
        if let Some(&t) = self.static_cache.get(&[x, y, z]) { return t; }
        let t = if self.who.amph > 0 { super::amphib::path_type(self.s, self.t, [x, y, z], self.who.amph) } else { path_type_static(self.s, self.t, [x, y, z]) };
        self.static_cache.insert([x, y, z], t);
        t
    }
    /// WalkNodeEvaluator.getPathTypeOfMob over the box (getPathTypeWithinMobBB): FENCE or UNPASSABLE_RAIL win, then the first negative
    /// malus, else the type of highest malus (later ones win ties), and OPEN again for a 1-wide mob when that is 0 and the cell itself is open.
    fn by_mob(&mut self, x: i32, y: i32, z: i32) -> Pt {
        if let Some(&t) = self.by_mob.get(&[x, y, z]) { return t; }
        let mut set = 0u32;
        let mc = self.mob_cell;
        for l in 0..self.ew { for m in 0..self.eh { for n in 0..self.ed {
            let mut t = self.path_type(x + l, y + m, z + n);
            if t == Pt::DoorWoodClosed && self.who.open_doors && self.who.pass_doors { t = Pt::WalkableDoor; }
            if t == Pt::DoorOpen && !self.who.pass_doors { t = Pt::Blocked; }
            if t == Pt::Rail && self.path_type(mc[0], mc[1], mc[2]) != Pt::Rail && self.path_type(mc[0], mc[1] - 1, mc[2]) != Pt::Rail { t = Pt::UnpassableRail; }
            set |= 1 << t as u32;
        } } }
        let has = |t: Pt| set >> t as u32 & 1 != 0;
        let out = if has(Pt::Fence) { Pt::Fence } else if has(Pt::UnpassableRail) { Pt::UnpassableRail } else {
            let mut best = Pt::Blocked; let mut neg = None;
            for i in 0..PT_N as u8 {
                if set >> i & 1 == 0 { continue; }
                let t = Pt::from_u8(i);
                if self.who.malus(t) < 0.0 { neg = Some(t); break; }
                if self.who.malus(t) >= self.who.malus(best) { best = t; }
            }
            match neg { Some(t) => t, None => if self.ew <= 1 && best != Pt::Open && self.who.malus(best) == 0.0 && self.path_type(x, y, z) == Pt::Open { Pt::Open } else { best } }
        };
        self.by_mob.insert([x, y, z], out);
        out
    }
    /// WalkNodeEvaluator.getFloorLevel: half a block up in water for a floating mob, else the top of the collision shape below.
    fn floor_level(&self, p: [i32; 3]) -> f64 {
        if (self.who.float || self.who.amph > 0) && self.bf(p).fluid == 1 { return p[1] as f64 + 0.5; }
        floor_level(self.s, self.t, p)
    }
    /// !Level.noCollision for the blocks (the collision cache of the search).
    fn collides(&mut self, b: [f64; 6]) -> bool {
        let key = b.map(|v| v.to_bits());
        if let Some(&c) = self.coll_cache.get(&key) { return c; }
        // the mob's context (WalkNodeEvaluator: level.noCollision(mob, box)); its fall distance is not in Who
        let c = super::collides_for(self.s, &b, &crate::serve::ctx::Ctx { bottom: self.who.pos[1], descending: false, fall: 0.0, walks_on_powder: false });
        self.coll_cache.insert(key, c);
        c
    }
    fn update_cost_to_max(&mut self, x: i32, y: i32, z: i32, t: Pt, f: f32) -> usize { let n = self.node(x, y, z); self.nodes[n].ty = t; self.nodes[n].cost = self.nodes[n].cost.max(f); n }
    fn blocked_node(&mut self, x: i32, y: i32, z: i32) -> usize { let n = self.node(x, y, z); self.nodes[n].ty = Pt::Blocked; self.nodes[n].cost = -1.0; n }
    fn closed_node(&mut self, x: i32, y: i32, z: i32, t: Pt) -> usize { let n = self.node(x, y, z); self.nodes[n].closed = true; self.nodes[n].ty = t; self.nodes[n].cost = t.malus(); n }
    fn jump_height(&self) -> f64 { 1.125f64.max(self.who.step as f64) }
    /// WalkNodeEvaluator.canReachWithoutCollision.
    fn reach_without_collision(&mut self, n: usize) -> bool {
        let mut b = self.who.bb();
        let (xs, ys, zs) = (b[3] - b[0], b[4] - b[1], b[5] - b[2]);
        let nd = self.nodes[n];
        let mut v = [nd.x as f64 - self.who.pos[0] + xs / 2.0, nd.y as f64 - self.who.pos[1] + ys / 2.0, nd.z as f64 - self.who.pos[2] + zs / 2.0];
        let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        let i = (len / ((xs + ys + zs) / 3.0)).ceil() as i32;
        let k = (1.0f32 / i as f32) as f64;
        v = [v[0] * k, v[1] * k, v[2] * k];
        for _ in 1..=i { b = [b[0] + v[0], b[1] + v[1], b[2] + v[2], b[3] + v[0], b[4] + v[1], b[5] + v[2]]; if self.collides(b) { return false; } }
        true
    }
    /// WalkNodeEvaluator.findAcceptedNode.
    fn accepted(&mut self, x: i32, y: i32, z: i32, l: i32, d: f64, dir: [i32; 2], from: Pt) -> Option<usize> {
        let e = self.floor_level([x, y, z]);
        if e - d > self.jump_height() { return None; }
        let t2 = self.by_mob(x, y, z);
        let f = self.who.malus(t2);
        let mut node = if f >= 0.0 { Some(self.update_cost_to_max(x, y, z, t2, f)) } else { None };
        let partial = |t: Pt| matches!(t, Pt::Fence | Pt::DoorWoodClosed | Pt::DoorIronClosed);
        if partial(from) { if let Some(n) = node { if self.nodes[n].cost >= 0.0 && !self.reach_without_collision(n) { node = None; } } }
        if t2 == Pt::Walkable || self.who.amph > 0 && t2 == Pt::Water { return node; }
        let neg = node.map_or(true, |n| self.nodes[n].cost < 0.0);
        if neg && l > 0 && (t2 != Pt::Fence || self.who.over_fences) && t2 != Pt::UnpassableRail && t2 != Pt::Trapdoor && t2 != Pt::PowderSnow {
            node = self.try_jump_on(x, y, z, l, d, dir, from);
        } else if t2 == Pt::Water && !self.who.float && self.who.amph == 0 {
            node = self.first_non_water_below(x, y, z, node);
        } else if t2 == Pt::Open {
            node = Some(self.first_ground_below(x, y, z));
        } else if partial(t2) && node.is_none() {
            node = Some(self.closed_node(x, y, z, t2));
        }
        node
    }
    fn try_jump_on(&mut self, x: i32, y: i32, z: i32, l: i32, d: f64, dir: [i32; 2], from: Pt) -> Option<usize> {
        let n = self.accepted(x, y + 1, z, l - 1, d, dir, from)?;
        if self.who.w >= 1.0 { return Some(n); }
        if self.nodes[n].ty != Pt::Open && self.nodes[n].ty != Pt::Walkable { return Some(n); }
        let e = (x - dir[0]) as f64 + 0.5;
        let f = (z - dir[1]) as f64 + 0.5;
        let g = self.who.w as f64 / 2.0;
        let lo = self.floor_level([floor(e), y + 1, floor(f)]) + 0.001;
        let nd = self.nodes[n];
        let hi = self.who.h as f64 + self.floor_level([nd.x, nd.y, nd.z]) - 0.002;
        if self.collides([e - g, lo, f - g, e + g, hi, f + g]) { None } else { Some(n) }
    }
    fn first_non_water_below(&mut self, x: i32, mut y: i32, z: i32, mut node: Option<usize>) -> Option<usize> {
        y -= 1;
        while y > crate::tile::MINY {
            let t = self.by_mob(x, y, z);
            if t != Pt::Water { return node; }
            let f = self.who.malus(t);
            node = Some(self.update_cost_to_max(x, y, z, t, f));
            y -= 1;
        }
        node
    }
    fn first_ground_below(&mut self, x: i32, y: i32, z: i32) -> usize {
        let mut l = y - 1;
        while l >= crate::tile::MINY {
            if y - l > self.who.max_fall { return self.blocked_node(x, l, z); }
            let t = self.by_mob(x, l, z);
            let f = self.who.malus(t);
            if t != Pt::Open { return if f >= 0.0 { self.update_cost_to_max(x, l, z, t, f) } else { self.blocked_node(x, l, z) }; }
            l -= 1;
        }
        self.blocked_node(x, y, z)
    }
    fn neighbor_valid(&self, n: Option<usize>, from: usize) -> bool { n.map_or(false, |n| !self.nodes[n].closed && (self.nodes[n].cost >= 0.0 || self.nodes[from].cost < 0.0)) }
    fn diagonal_ok(&self, node: usize, a: Option<usize>, b: Option<usize>) -> bool {
        let (Some(a), Some(b)) = (a, b) else { return false };
        let (n, a, b) = (&self.nodes[node], &self.nodes[a], &self.nodes[b]);
        if b.y > n.y || a.y > n.y { return false; }
        if a.ty == Pt::WalkableDoor || b.ty == Pt::WalkableDoor { return false; }
        let fence = b.ty == Pt::Fence && a.ty == Pt::Fence && (self.who.w as f64) < 0.5;
        (b.y < n.y || b.cost >= 0.0 || fence) && (a.y < n.y || a.cost >= 0.0 || fence)
    }
    /// WalkNodeEvaluator.getNeighbors: north, east, south, west (Direction.Plane.HORIZONTAL), then each with its clockwise neighbour.
    fn neighbors(&mut self, n: usize, out: &mut Vec<usize>) {
        out.clear();
        let nd = self.nodes[n];
        let above = self.by_mob(nd.x, nd.y + 1, nd.z);
        let here = self.by_mob(nd.x, nd.y, nd.z);
        let j = if self.who.malus(above) >= 0.0 && here != Pt::StickyHoney { (1.0f32.max(self.who.step)).floor() as i32 } else { 0 };
        let d = self.floor_level([nd.x, nd.y, nd.z]);
        const H: [[i32; 2]; 4] = [[0, -1], [1, 0], [0, 1], [-1, 0]];
        let mut side: [Option<usize>; 4] = [None; 4];
        for (k, dir) in H.iter().enumerate() {
            let m = self.accepted(nd.x + dir[0], nd.y, nd.z + dir[1], j, d, *dir, here);
            side[k] = m;
            if self.neighbor_valid(m, n) { out.push(m.unwrap_or(0)); }
        }
        // get2DDataValue order: south 0, west 1, north 2, east 3; side[] is indexed N, E, S, W here, clockwise of N is E
        for k in 0..4 {
            let (dir, cw) = (H[k], H[(k + 1) % 4]);
            if self.diagonal_ok(n, side[k], side[(k + 1) % 4]) {
                let m = self.accepted(nd.x + dir[0] + cw[0], nd.y, nd.z + dir[1] + cw[1], j, d, dir, here);
                if let Some(m) = m { let x = &self.nodes[m]; if !x.closed && x.ty != Pt::WalkableDoor && x.cost >= 0.0 { out.push(m); } }
            }
        }
        if self.who.amph > 0 { self.amph_neighbors(n, j, d, here, out); }
    }
    /// AmphibiousNodeEvaluator.getNeighbors after WalkNodeEvaluator's: the water cells above and below, and +1 malus for deep water when the
    /// evaluator prefers shallow swimming (the frog's).
    fn amph_neighbors(&mut self, n: usize, j: i32, d: f64, here: Pt, out: &mut Vec<usize>) {
        let nd = self.nodes[n];
        let up = self.accepted(nd.x, nd.y + 1, nd.z, (j - 1).max(0), d, [0, 0], here);
        let down = self.accepted(nd.x, nd.y - 1, nd.z, j, d, [0, 0], here);
        if self.neighbor_valid(up, n) && up.map_or(false, |u| self.nodes[u].ty == Pt::Water) { out.push(up.unwrap_or(0)); }
        if self.neighbor_valid(down, n) && down.map_or(false, |u| self.nodes[u].ty == Pt::Water) && here != Pt::Trapdoor { out.push(down.unwrap_or(0)); }
        if self.who.amph == 2 { for &k in out.iter() { if self.nodes[k].ty == Pt::Water && self.nodes[k].y < super::undead::SEA - 10 { self.nodes[k].cost += 1.0; } } }
    }
    /// WalkNodeEvaluator.getStart.
    fn start(&mut self) -> Option<usize> {
        let w = self.who.clone();
        // AmphibiousNodeEvaluator.getStart in water: the box's corner at minY + 0.5 (the frog's at minY)
        if w.amph > 0 && w.in_water {
            let b = w.bb();
            let at = [floor(b[0]), floor(b[1] + if w.amph == 2 { 0.0 } else { 0.5 }), floor(b[2])];
            let n = self.node(at[0], at[1], at[2]);
            let t = self.by_mob(at[0], at[1], at[2]);
            self.nodes[n].ty = t; self.nodes[n].cost = self.who.malus(t);
            return Some(n);
        }
        let mut i = floor(w.pos[1]);
        let (cx, cz) = (floor(w.pos[0]), floor(w.pos[2]));
        if w.float && w.in_water {
            loop {
                let b = self.bf([cx, i, cz]);
                if !(b.fluid == 1 && (b.source || self.s.d.block(self.st([cx, i, cz])).name == "water")) { i -= 1; break; }
                i += 1;
            }
        } else if w.ground {
            i = floor(w.pos[1] + 0.5);
        } else {
            let mut y = floor(w.pos[1] + 1.0);
            while y > crate::tile::MINY {
                i = y;
                y -= 1;
                let b = *self.bf([cx, y, cz]);
                if !b.air && !path_type_from_state_pathfindable(&b) { break; }
            }
        }
        let can_start = |me: &mut Search, p: [i32; 3]| { let t = me.by_mob(p[0], p[1], p[2]); t != Pt::Open && me.who.malus(t) >= 0.0 };
        let mut at = [cx, i, cz];
        if !can_start(self, at) {
            let b = w.bb();
            for (x, z) in [(b[0], b[2]), (b[0], b[5]), (b[3], b[2]), (b[3], b[5])] {
                let p = [floor(x), i, floor(z)];
                if can_start(self, p) { at = p; break; }
            }
        }
        let n = self.node(at[0], at[1], at[2]);
        let t = self.by_mob(at[0], at[1], at[2]);
        self.nodes[n].ty = t; self.nodes[n].cost = self.who.malus(t);
        Some(n)
    }
}
/// isPathfindable(LAND) from the table: BLOCKED from getPathTypeFromState means not pathfindable for the other blocks.
fn path_type_from_state_pathfindable(b: &super::blocks::Bf) -> bool { !(b.pt == Pt::Blocked) }
/// WalkNodeEvaluator.getFloorLevel(level, pos): the top of the collision shape of the block below.
pub fn floor_level(s: &Sim, t: &Table, p: [i32; 3]) -> f64 {
    let b = t.get(s.blk(p[0], p[1] - 1, p[2]).unwrap_or(s.d.air));
    (p[1] - 1) as f64 + if b.empty { 0.0 } else { b.top }
}
/// WalkNodeEvaluator.getPathTypeStatic (no mob) for one cell.
pub fn path_type_static(s: &Sim, t: &Table, p: [i32; 3]) -> Pt {
    let st = |q: [i32; 3]| t.get(s.blk(q[0], q[1], q[2]).unwrap_or(s.d.air)).pt;
    let ty = st(p);
    if ty == Pt::Open && p[1] >= crate::tile::MINY + 1 {
        return match st([p[0], p[1] - 1, p[2]]) {
            Pt::Open | Pt::Water | Pt::Lava | Pt::Walkable => Pt::Open,
            Pt::DamageFire => Pt::DamageFire, Pt::DamageOther => Pt::DamageOther, Pt::StickyHoney => Pt::StickyHoney,
            Pt::PowderSnow => Pt::DangerPowderSnow, Pt::DamageCautious => Pt::DamageCautious, Pt::Trapdoor => Pt::DangerTrapdoor,
            _ => {
                for l in -1..=1 { for m in -1..=1 { for n in -1..=1 {
                    if l == 0 && n == 0 { continue; }
                    match st([p[0] + l, p[1] + m, p[2] + n]) {
                        Pt::DamageOther => return Pt::DangerOther,
                        Pt::DamageFire | Pt::Lava => return Pt::DangerFire,
                        Pt::Water => return Pt::WaterBorder,
                        Pt::DamageCautious => return Pt::DamageCautious,
                        _ => {}
                    }
                } } }
                Pt::Walkable
            }
        };
    }
    ty
}

/// PathFinder.findPath for one target position (PathNavigation.createPath(BlockPos)).
pub fn find_path(s: &Sim, t: &Table, who: &Who, target: [i32; 3], f: f32, reach: i32, max_visited: i32, mult: f32) -> Option<Path> {
    find_path_multi(s, t, who, &[target], f, reach, max_visited, mult)
}
/// Node.createHash (Target's hashCode, the order of PathFinder's HashMap<Target, BlockPos>).
pub fn node_hash(p: [i32; 3]) -> i32 {
    (p[1] & 255) | ((p[0] & 32767) << 8) | ((p[2] & 32767) << 24) | if p[0] < 0 { i32::MIN } else { 0 } | if p[2] < 0 { 32768 } else { 0 }
}
/// PathFinder.findPath over a set of target positions (AcquirePoi.findPathToPois, NearestBedSensor): maxVisitedNodes x multiplier visits,
/// the max path length `f` (FOLLOW_RANGE), the reach distance `reach` (Manhattan); each target keeps its best node (Target.updateBest from
/// getBestH, the heuristic the smallest distance to any target). The targets are walked in the HashMap order of their Node hash. Reached:
/// the path to the reached target with the fewest nodes; else the smallest distToTarget, then the fewest nodes (the first of equals). None
/// when there is no start node or no target.
pub fn find_path_multi(s: &Sim, t: &Table, who: &Who, targets: &[[i32; 3]], f: f32, reach: i32, max_visited: i32, mult: f32) -> Option<Path> {
    if targets.is_empty() { return None; }
    let mut sr = Search::new(s, t, who);
    let start = sr.start()?;
    // the targets in HashMap<Target, BlockPos> order (NodeEvaluator.getTarget makes a node in the search's map for each)
    let hs: Vec<i32> = targets.iter().map(|&p| node_hash(p)).collect();
    let order: Vec<[i32; 3]> = crate::serve::mob::brain::java_hash_order(&hs).into_iter().map(|i| targets[i]).collect();
    for p in &order { sr.node(p[0], p[1], p[2]); }
    let mut best: Vec<(f32, usize)> = vec![(f32::MAX, start); order.len()];
    let mut reached: Vec<bool> = vec![false; order.len()];
    // getBestH: every target's best node updated, the smallest distance
    fn best_h(sr: &Search, n: usize, order: &[[i32; 3]], best: &mut [(f32, usize)]) -> f32 {
        let mut h = f32::MAX;
        for (k, p) in order.iter().enumerate() { let g = sr.nodes[n].dist_p(*p); if g < best[k].0 { best[k] = (g, n); } h = h.min(g); }
        h
    }
    let h0 = best_h(&sr, start, &order, &mut best);
    sr.nodes[start].g = 0.0; sr.nodes[start].h = h0; sr.nodes[start].f = h0;
    sr.heap.clear();
    sr.insert(start);
    let k = (max_visited as f32 * mult) as i32;
    let mut j = 0;
    let mut nb = Vec::with_capacity(32);
    while !sr.heap.is_empty() {
        j += 1;
        if j >= k { break; }
        let n = sr.pop();
        sr.nodes[n].closed = true;
        let mut any = false;
        for (q, p) in order.iter().enumerate() { if sr.nodes[n].manhattan(*p) <= reach as f32 { reached[q] = true; any = true; } }
        if any { break; }
        if !(sr.nodes[n].dist(&sr.nodes[start]) >= f) {
            sr.neighbors(n, &mut nb);
            for &m in nb.iter() {
                let h = sr.nodes[n].dist(&sr.nodes[m]);
                sr.nodes[m].walked = sr.nodes[n].walked + h;
                let g = sr.nodes[n].g + h + sr.nodes[m].cost;
                if sr.nodes[m].walked < f && (sr.nodes[m].heap < 0 || g < sr.nodes[m].g) {
                    sr.nodes[m].came = Some(n);
                    sr.nodes[m].g = g;
                    let hh = best_h(&sr, m, &order, &mut best);
                    sr.nodes[m].h = hh * 1.5;
                    if sr.nodes[m].heap >= 0 { let ff = sr.nodes[m].g + sr.nodes[m].h; sr.change_cost(m, ff); }
                    else { sr.nodes[m].f = sr.nodes[m].g + sr.nodes[m].h; sr.insert(m); }
                }
            }
        }
    }
    // reconstructPath from each target's best node
    let build = |q: usize, ok: bool| -> Path {
        let mut list = vec![];
        let mut c = Some(best[q].1);
        while let Some(i) = c { list.push(sr.nodes[i]); c = sr.nodes[i].came; }
        list.reverse();
        let target = order[q];
        let d = list.last().map_or(f32::MAX, |n| n.manhattan(target));
        Path { nodes: list, next: 0, target, dist_to_target: d, reached: ok }
    };
    let any = reached.iter().any(|&r| r);
    let mut out: Option<Path> = None;
    for q in 0..order.len() {
        if any && !reached[q] { continue; }
        let p = build(q, any);
        let better = match &out {
            None => true,
            Some(o) => if any { p.nodes.len() < o.nodes.len() } else { p.dist_to_target < o.dist_to_target || (p.dist_to_target == o.dist_to_target && p.nodes.len() < o.nodes.len()) },
        };
        if better { out = Some(p); }
    }
    out
}

/// PathNavigation + GroundPathNavigation state.
#[derive(Clone, Debug, Default)]
pub struct Nav {
    pub path: Option<Path>, pub speed: f64, pub tick: i32, pub last_stuck_check: i32, pub last_stuck_pos: [f64; 3],
    pub timeout_node: [i32; 3], pub timeout_timer: i64, pub last_timeout_check: i64, pub timeout_limit: f64, pub max_dist_wp: f32,
    pub delayed: bool, pub time_last_recompute: i64, pub target_pos: Option<[i32; 3]>, pub reach: i32, pub mult: f32, pub stuck: bool,
    pub avoid_sun: bool, pub max_visited: i32,
}
impl Nav {
    pub fn new(follow: f64) -> Nav { Nav { max_dist_wp: 0.5, mult: 1.0, max_visited: (follow * 16.0).floor() as i32, ..Nav::default() } }
    pub fn is_done(&self) -> bool { self.path.as_ref().map_or(true, |p| p.is_done()) }
    pub fn stop(&mut self) { self.path = None; }
}

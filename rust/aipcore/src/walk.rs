//! The action layer's path calculator: src/skills/planner.js (A* over body cells: plan; Dijkstra reach), ported literally. Same neighbour
//! order, same float operations, the JS heap's sift code, stale duplicates counted as expansions: the parity test demands identical
//! paths and reach sets. What a cell is for walking comes from the table's W_* bits, which JS computes with world.js's own `kindOf`
//! (`coreBits` there), so the name rules exist once. Facts only the caller knows are `Rules` kinds: R_AVOID (a floor not to stand on),
//! R_GOAL (the goal predicate), R_H (the estimate); a goal that is just a cell (`Goal::Cell`) needs no callback at all.
//!
//! Both searches are resumable (`step` runs one slice of expansions): the JS drivers give the event loop back between slices, as the
//! JS generators do.

use crate::flags::{EMPTY_BOX, N_WALK0, W_CLIMB, W_DANGER, W_LIQUID, W_SOLID, W_WATER};
use crate::fx::{cell, FxMap, FxSet};
use crate::jsmath::hypot2;
use crate::table::Table;
use crate::world::{Gone, Rules, World};
use std::sync::Arc;

/// Rule kinds of this module (host_rule): each takes a cell, answers a number.
pub const R_AVOID: u32 = 1; //  bot.__avoidFloor(x, y, z): 1 = do not plan to stand on it
pub const R_GOAL: u32 = 2; //   isGoal({x, y, z}): 1 = goal
pub const R_H: u32 = 3; //      h({x, y, z}): the estimate

const MAX_DROP: f64 = 3.0;
const MAX_DROP_WATER: i32 = 8;
const SWIM: f64 = 2.5;
const CLIMB: f64 = 1.5;
const DIRS: [(i32, i32); 8] = [
    (1, 0),
    (-1, 0),
    (0, 1),
    (0, -1),
    (1, 1),
    (1, -1),
    (-1, 1),
    (-1, -1),
];

/// world.js `kindOf`, as a cell has it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum K {
    Unknown = 1,
    Air,
    Solid,
    Water,
    Climb,
    Liquid,
    Danger,
    Partial,
}

const KS: [K; 8] = [
    K::Unknown,
    K::Air,
    K::Solid,
    K::Water,
    K::Climb,
    K::Liquid,
    K::Danger,
    K::Partial,
];

/// What holds the body in a node.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NK {
    Stand,
    Swim,
    Climb,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mv {
    Start,
    Walk,
    Up,
    Drop,
    Climb,
    Descend,
    Swim,
}

/// What the caller's world model says besides the cells.
#[derive(Clone, Copy, Debug)]
pub struct Opts {
    /// `bot.__noVines`: vines are air.
    pub no_vines: bool,
    /// the caller has an avoid-floor rule (R_AVOID); without it no rule call is made.
    pub avoid: bool,
    /// `w.maxDrop()`; 0 (or NaN) means the default.
    pub max_drop: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct Nb {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub kind: NK,
    pub mv: Mv,
    pub cost: f64,
}

/// The JS planner's heap, sift code and all (ties break by this exact order).
pub struct Heap<T> {
    a: Vec<(f64, T)>,
}

impl<T> Default for Heap<T> {
    fn default() -> Self {
        Heap { a: Vec::new() }
    }
}

impl<T> Heap<T> {
    pub fn len(&self) -> usize {
        self.a.len()
    }
    pub fn is_empty(&self) -> bool {
        self.a.is_empty()
    }
    pub fn push(&mut self, f: f64, x: T) {
        let a = &mut self.a;
        a.push((f, x));
        let mut i = a.len() - 1;
        while i > 0 {
            let p = (i - 1) >> 1;
            if a[p].0 <= a[i].0 {
                break;
            }
            a.swap(p, i);
            i = p;
        }
    }
    pub fn pop(&mut self) -> Option<(f64, T)> {
        let a = &mut self.a;
        let last = a.pop()?;
        if a.is_empty() {
            return Some(last);
        }
        let top = std::mem::replace(&mut a[0], last);
        let mut i = 0;
        loop {
            let l = 2 * i + 1;
            let r = l + 1;
            let mut m = i;
            if l < a.len() && a[l].0 < a[m].0 {
                m = l;
            }
            if r < a.len() && a[r].0 < a[m].0 {
                m = r;
            }
            if m == i {
                break;
            }
            a.swap(m, i);
            i = m;
        }
        Some(top)
    }
}

/// The world as the planner reads it: cells through the table, the avoid-floor rule memoised per cell.
pub struct Env<W, R> {
    w: W,
    /// kinds read so far, by 16-cell section (code 0 = not read yet); the last section is remembered (neighbouring reads share it)
    secs: FxMap<u64, u32>,
    kinds: Vec<Box<[u8; 4096]>>,
    last: (u64, usize),
    r: R,
    t: Arc<Table>,
    o: Opts,
    max_drop: f64,
    avoid_memo: FxMap<u64, bool>,
}

impl<W, R> Env<W, R> {
    /// The same reads over another world and rules (a sliced search's next slice): the kinds and the avoid answers read so far are kept for
    /// the search's life, as the JS planner keeps them; cells not read yet come from the new world.
    fn swap<W2, R2>(self, w: W2, r: R2) -> (Env<W2, R2>, W, R) {
        let Env {
            w: old_w,
            secs,
            kinds,
            last,
            r: old_r,
            t,
            o,
            max_drop,
            avoid_memo,
        } = self;
        (
            Env {
                w,
                secs,
                kinds,
                last,
                r,
                t,
                o,
                max_drop,
                avoid_memo,
            },
            old_w,
            old_r,
        )
    }
}

#[inline]
fn passable(k: K) -> bool {
    k == K::Air || k == K::Climb
}

impl<W: World, R: Rules> Env<W, R> {
    pub fn new(w: W, r: R, t: Arc<Table>, o: Opts) -> Self {
        let max_drop = if o.max_drop != 0.0 && !o.max_drop.is_nan() {
            o.max_drop
        } else {
            MAX_DROP
        };
        Env {
            w,
            secs: FxMap::default(),
            kinds: Vec::new(),
            last: (u64::MAX, 0),
            r,
            t,
            o,
            max_drop,
            avoid_memo: FxMap::default(),
        }
    }

    #[inline]
    fn kind(&mut self, x: i32, y: i32, z: i32) -> K {
        let sk = cell(x >> 4, y >> 4, z >> 4);
        // (the packed key of section -1, -1, -1 is all ones, so the empty list is checked too)
        if sk != self.last.0 || self.kinds.is_empty() {
            let i = match self.secs.get(&sk) {
                Some(&i) => i as usize,
                None => {
                    self.kinds.push(Box::new([0; 4096]));
                    self.secs.insert(sk, (self.kinds.len() - 1) as u32);
                    self.kinds.len() - 1
                }
            };
            self.last = (sk, i);
        }
        let at = (((y & 15) << 8) | ((z & 15) << 4) | (x & 15)) as usize;
        let v = self.kinds[self.last.1][at];
        if v != 0 {
            return KS[v as usize - 1];
        }
        let k = self.read(x, y, z);
        self.kinds[self.last.1][at] = k as u8;
        k
    }

    /// The kind of a cell from the world and the table (uncached).
    fn read(&mut self, x: i32, y: i32, z: i32) -> K {
        let s = match self.w.state(x, y, z) {
            Some(s) => s,
            None => return K::Unknown,
        };
        let f = self.t.flags(s);
        if f & W_DANGER != 0 {
            K::Danger
        } else if f & W_WATER != 0 {
            K::Water
        } else if f & W_CLIMB != 0 {
            if self.o.no_vines && self.t.num(s, N_WALK0) == 1.0 {
                K::Air
            } else {
                K::Climb
            }
        } else if f & W_LIQUID != 0 {
            K::Liquid
        } else if f & W_SOLID != 0 {
            K::Solid
        } else if f & EMPTY_BOX != 0 {
            K::Air
        } else {
            K::Partial
        }
    }

    fn avoid_floor(&mut self, x: i32, y: i32, z: i32) -> bool {
        if !self.o.avoid {
            return false;
        }
        let k = cell(x, y, z);
        if let Some(&v) = self.avoid_memo.get(&k) {
            return v;
        }
        let v = self.r.rule(R_AVOID, x, y, z) != 0.0;
        self.avoid_memo.insert(k, v);
        v
    }

    #[inline]
    fn free(&mut self, x: i32, y: i32, z: i32) -> bool {
        passable(self.kind(x, y, z))
    }
    #[inline]
    fn open(&mut self, x: i32, y: i32, z: i32) -> bool {
        let k = self.kind(x, y, z);
        passable(k) || k == K::Water
    }

    pub fn standable(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.free(x, y, z)
            && self.free(x, y + 1, z)
            && self.kind(x, y - 1, z) == K::Solid
            && !self.avoid_floor(x, y - 1, z)
    }

    pub fn swimmable(&mut self, x: i32, y: i32, z: i32) -> bool {
        if self.kind(x, y, z) != K::Water {
            return false;
        }
        let h = self.kind(x, y + 1, z);
        h == K::Air || (h == K::Water && self.kind(x, y + 2, z) == K::Air)
    }

    pub fn climbable(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.kind(x, y, z) == K::Climb && self.free(x, y + 1, z)
    }

    pub fn node_kind(&mut self, x: i32, y: i32, z: i32) -> Option<NK> {
        if self.standable(x, y, z) {
            Some(NK::Stand)
        } else if self.swimmable(x, y, z) {
            Some(NK::Swim)
        } else if self.climbable(x, y, z) {
            Some(NK::Climb)
        } else {
            None
        }
    }

    /// planner.js `neighbours`: the moves from a node, in its order, into `out` (cleared first).
    pub fn neighbours(&mut self, nx: i32, ny: i32, nz: i32, here: NK, out: &mut Vec<Nb>) {
        out.clear();
        let mut push = |x: i32, y: i32, z: i32, kind: NK, mv: Mv, cost: f64| {
            let cost = if kind == NK::Swim || here == NK::Swim {
                cost * SWIM
            } else {
                cost
            };
            out.push(Nb {
                x,
                y,
                z,
                kind,
                mv,
                cost,
            });
        };
        for &(dx, dz) in &DIRS {
            let x = nx + dx;
            let z = nz + dz;
            let diag = dx != 0 && dz != 0;
            if let Some(k) = self.node_kind(x, ny, z) {
                if diag
                    && !(self.open(nx + dx, ny, nz)
                        && self.open(nx + dx, ny + 1, nz)
                        && self.open(nx, ny, nz + dz)
                        && self.open(nx, ny + 1, nz + dz))
                {
                    continue;
                }
                push(
                    x,
                    ny,
                    z,
                    k,
                    Mv::Walk,
                    if diag { std::f64::consts::SQRT_2 } else { 1.0 },
                );
                continue;
            }
            if diag {
                continue;
            }
            if self.standable(x, ny + 1, z) && self.open(nx, ny + 2, nz) {
                push(x, ny + 1, z, NK::Stand, Mv::Up, 2.0);
                continue;
            }
            if here != NK::Swim && self.free(x, ny, z) && self.free(x, ny + 1, z) {
                for d in 1..=MAX_DROP_WATER {
                    let fd = d as f64;
                    if fd <= self.max_drop && self.standable(x, ny - d, z) {
                        push(x, ny - d, z, NK::Stand, Mv::Drop, 1.0 + 0.5 * fd);
                        break;
                    }
                    if self.swimmable(x, ny - d, z) {
                        push(x, ny - d, z, NK::Swim, Mv::Drop, 1.0 + 0.2 * fd);
                        break;
                    }
                    if self.climbable(x, ny - d, z) {
                        push(x, ny - d, z, NK::Climb, Mv::Drop, 1.0 + 0.5 * fd);
                        break;
                    }
                    if !self.free(x, ny - d, z) {
                        break;
                    }
                }
            }
        }
        if self.climbable(nx, ny + 1, nz) && self.open(nx, ny + 2, nz) {
            push(nx, ny + 1, nz, NK::Climb, Mv::Climb, CLIMB);
        }
        if here == NK::Climb {
            if let Some(k) = self.node_kind(nx, ny - 1, nz) {
                if k == NK::Climb || k == NK::Stand {
                    out.push(Nb {
                        x: nx,
                        y: ny - 1,
                        z: nz,
                        kind: k,
                        mv: Mv::Descend,
                        cost: CLIMB,
                    });
                }
            }
        }
        if here == NK::Swim {
            for dy in [1, -1] {
                if self.swimmable(nx, ny + dy, nz) {
                    out.push(Nb {
                        x: nx,
                        y: ny + dy,
                        z: nz,
                        kind: NK::Swim,
                        mv: Mv::Swim,
                        cost: 1.0,
                    });
                }
            }
        }
    }
}

/// Where the plan goes.
#[derive(Clone, Copy, Debug)]
pub enum Goal {
    /// isGoal / h are the caller's callbacks (R_GOAL, R_H).
    Rules,
    /// motion.js `cellGoal`: that cell (`swim`: its column within one level), h = hypot(dx, dz) + 0.5 |dy|.
    Cell { x: i32, y: i32, z: i32, swim: bool },
}

#[derive(Clone, Copy)]
struct PNode {
    x: i32,
    y: i32,
    z: i32,
    kind: NK,
    mv: Mv,
    g: f64,
    f: f64,
    parent: u32,
    closed: bool,
}
const NONE: u32 = u32::MAX;

#[derive(Debug)]
pub struct PlanOut {
    pub path: Vec<(i32, i32, i32, NK, Mv)>,
    pub partial: bool,
    pub expanded: usize,
}

pub enum Step<T> {
    /// A slice is done; call `step` again.
    Yield,
    /// Finished (None: the plan's start is no node).
    Done(Option<T>),
}

/// planner.js `planSteps`: A* from `start` to the nearest goal cell.
pub struct Plan<W, R> {
    env: Env<W, R>,
    goal: Goal,
    nodes: Vec<PNode>,
    seen: FxMap<u64, u32>,
    heap: Heap<u32>,
    best: u32,
    expanded: usize,
    max_nodes: f64,
    slice: usize,
    nb: Vec<Nb>,
    none: bool,
}

/// A plan between two slices: no world, no rules (`Send`, no borrow); see [`Plan::park`].
pub type ParkedPlan = Plan<Gone, Gone>;

impl<W, R> Plan<W, R> {
    fn swap<W2, R2>(self, w: W2, r: R2) -> (Plan<W2, R2>, W, R) {
        let Plan {
            env,
            goal,
            nodes,
            seen,
            heap,
            best,
            expanded,
            max_nodes,
            slice,
            nb,
            none,
        } = self;
        let (env, w, r) = env.swap(w, r);
        (
            Plan {
                env,
                goal,
                nodes,
                seen,
                heap,
                best,
                expanded,
                max_nodes,
                slice,
                nb,
                none,
            },
            w,
            r,
        )
    }
    /// Takes the world and the rules out between two slices (a caller that awaits there); the cells read so far stay read.
    pub fn park(self) -> (ParkedPlan, W, R) {
        self.swap(Gone, Gone)
    }
}

impl ParkedPlan {
    /// The next slice reads `world` and asks `rules`.
    pub fn resume<W: World, R: Rules>(self, world: W, rules: R) -> Plan<W, R> {
        self.swap(world, rules).0
    }
}

impl<W: World, R: Rules> Plan<W, R> {
    pub fn new(
        env: Env<W, R>,
        start: (i32, i32, i32),
        goal: Goal,
        max_nodes: f64,
        slice: usize,
    ) -> Self {
        let mut p = Plan {
            env,
            goal,
            nodes: Vec::new(),
            seen: FxMap::default(),
            heap: Heap::default(),
            best: 0,
            expanded: 0,
            max_nodes,
            slice,
            nb: Vec::new(),
            none: false,
        };
        let (x, y, z) = start;
        match p.env.node_kind(x, y, z) {
            None => p.none = true,
            Some(kind) => {
                let f = p.h(x, y, z);
                p.nodes.push(PNode {
                    x,
                    y,
                    z,
                    kind,
                    mv: Mv::Start,
                    g: 0.0,
                    f,
                    parent: NONE,
                    closed: false,
                });
                p.seen.insert(cell(x, y, z), 0);
                p.heap.push(f, 0);
            }
        }
        p
    }

    fn h(&mut self, x: i32, y: i32, z: i32) -> f64 {
        match self.goal {
            Goal::Rules => self.env.r.rule(R_H, x, y, z),
            Goal::Cell {
                x: tx,
                y: ty,
                z: tz,
                ..
            } => hypot2((x - tx) as f64, (z - tz) as f64) + 0.5 * ((y - ty).abs() as f64),
        }
    }

    fn is_goal(&mut self, x: i32, y: i32, z: i32) -> bool {
        match self.goal {
            Goal::Rules => self.env.r.rule(R_GOAL, x, y, z) != 0.0,
            Goal::Cell {
                x: tx,
                y: ty,
                z: tz,
                swim,
            } => {
                (x == tx && y == ty && z == tz)
                    || (swim && x == tx && z == tz && (y - ty).abs() <= 1)
            }
        }
    }

    fn unwind(&self, mut i: u32, partial: bool) -> PlanOut {
        let mut path = Vec::new();
        while i != NONE {
            let n = &self.nodes[i as usize];
            path.push((n.x, n.y, n.z, n.kind, n.mv));
            i = n.parent;
        }
        path.reverse();
        PlanOut {
            path,
            partial,
            expanded: self.expanded,
        }
    }

    /// Run until finished or one slice of expansions is done.
    pub fn step(&mut self) -> Step<PlanOut> {
        if self.none {
            return Step::Done(None);
        }
        while !self.heap.is_empty() && (self.expanded as f64) < self.max_nodes {
            let id = match self.heap.pop() {
                Some((_, id)) => id,
                None => break,
            };
            if self.nodes[id as usize].closed {
                continue;
            }
            self.nodes[id as usize].closed = true;
            self.expanded += 1;
            crate::work::node();
            let n = self.nodes[id as usize];
            if self.is_goal(n.x, n.y, n.z) {
                return Step::Done(Some(self.unwind(id, false)));
            }
            let b = self.nodes[self.best as usize];
            if n.f - n.g < b.f - b.g {
                self.best = id;
            }
            let mut nb = std::mem::take(&mut self.nb);
            self.env.neighbours(n.x, n.y, n.z, n.kind, &mut nb);
            for m in &nb {
                let g = n.g + m.cost;
                let k = cell(m.x, m.y, m.z);
                if let Some(&o) = self.seen.get(&k) {
                    let old = &self.nodes[o as usize];
                    if old.closed || old.g <= g {
                        continue;
                    }
                }
                let f = g + self.h(m.x, m.y, m.z);
                let ix = self.nodes.len() as u32;
                self.nodes.push(PNode {
                    x: m.x,
                    y: m.y,
                    z: m.z,
                    kind: m.kind,
                    mv: m.mv,
                    g,
                    f,
                    parent: id,
                    closed: false,
                });
                self.seen.insert(k, ix);
                self.heap.push(f, ix);
            }
            self.nb = nb;
            if self.slice > 0 && self.expanded.is_multiple_of(self.slice) {
                return Step::Yield;
            }
        }
        Step::Done(Some(self.unwind(self.best, true)))
    }
}

#[derive(Clone, Copy)]
struct RNode {
    x: i32,
    y: i32,
    z: i32,
    kind: NK,
    p: i32,
}

#[derive(Debug)]
pub struct ReachOut {
    /// (x, y, z, cost, index of the parent cell in this list or -1) in the order the search settled them.
    pub cells: Vec<(i32, i32, i32, f64, i32)>,
}

/// planner.js `reachableSteps`: every node reachable within `max_nodes` settled cells and `radius` blocks.
pub struct Reach<W, R> {
    env: Env<W, R>,
    s: (i32, i32, i32),
    radius: f64,
    max_nodes: f64,
    slice: usize,
    /// settled-or-pending nodes by index; the heap holds (cost, index) so that sifting moves 16 bytes
    pend: Vec<RNode>,
    heap: Heap<u32>,
    done: FxSet<u64>,
    cells: Vec<(i32, i32, i32, f64, i32)>,
    nb: Vec<Nb>,
}

/// A reach between two slices: no world, no rules (`Send`, no borrow); see [`Reach::park`].
pub type ParkedReach = Reach<Gone, Gone>;

impl<W, R> Reach<W, R> {
    fn swap<W2, R2>(self, w: W2, r: R2) -> (Reach<W2, R2>, W, R) {
        let Reach {
            env,
            s,
            radius,
            max_nodes,
            slice,
            pend,
            heap,
            done,
            cells,
            nb,
        } = self;
        let (env, w, r) = env.swap(w, r);
        (
            Reach {
                env,
                s,
                radius,
                max_nodes,
                slice,
                pend,
                heap,
                done,
                cells,
                nb,
            },
            w,
            r,
        )
    }
    /// Takes the world and the rules out between two slices; the cells read so far stay read.
    pub fn park(self) -> (ParkedReach, W, R) {
        self.swap(Gone, Gone)
    }
}

impl ParkedReach {
    /// The next slice reads `world` and asks `rules`.
    pub fn resume<W: World, R: Rules>(self, world: W, rules: R) -> Reach<W, R> {
        self.swap(world, rules).0
    }
}

impl<W: World, R: Rules> Reach<W, R> {
    pub fn new(
        mut env: Env<W, R>,
        start: (i32, i32, i32),
        max_nodes: f64,
        radius: f64,
        slice: usize,
    ) -> Self {
        let mut heap = Heap::default();
        let mut pend = Vec::new();
        if let Some(kind) = env.node_kind(start.0, start.1, start.2) {
            pend.push(RNode {
                x: start.0,
                y: start.1,
                z: start.2,
                kind,
                p: -1,
            });
            heap.push(0.0, 0);
        }
        Reach {
            env,
            s: start,
            radius,
            max_nodes,
            slice,
            pend,
            heap,
            done: FxSet::default(),
            cells: Vec::new(),
            nb: Vec::new(),
        }
    }

    fn inside(&self, x: i32, y: i32, z: i32) -> bool {
        ((x as i64 - self.s.0 as i64).abs() as f64) <= self.radius
            && ((z as i64 - self.s.2 as i64).abs() as f64) <= self.radius
            && (y as i64 - self.s.1 as i64).abs() < 512
    }

    pub fn step(&mut self) -> Step<ReachOut> {
        while !self.heap.is_empty() && (self.cells.len() as f64) < self.max_nodes {
            let (cf, c) = match self.heap.pop() {
                Some((f, i)) => (f, self.pend[i as usize]),
                None => break,
            };
            let k = cell(c.x, c.y, c.z);
            if !self.done.insert(k) {
                continue;
            }
            self.cells.push((c.x, c.y, c.z, cf, c.p));
            crate::work::node();
            let idx = (self.cells.len() - 1) as i32;
            let mut nb = std::mem::take(&mut self.nb);
            self.env.neighbours(c.x, c.y, c.z, c.kind, &mut nb);
            for m in &nb {
                if self.inside(m.x, m.y, m.z) && !self.done.contains(&cell(m.x, m.y, m.z)) {
                    self.pend.push(RNode {
                        x: m.x,
                        y: m.y,
                        z: m.z,
                        kind: m.kind,
                        p: idx,
                    });
                    self.heap.push(cf + m.cost, (self.pend.len() - 1) as u32);
                }
            }
            self.nb = nb;
            if self.slice > 0 && self.cells.len().is_multiple_of(self.slice) {
                return Step::Yield;
            }
        }
        Step::Done(Some(ReachOut {
            cells: std::mem::take(&mut self.cells),
        }))
    }
}

#[cfg(target_arch = "wasm32")]
mod wasm {
    use super::*;
    use crate::abi::{fail, slice, table, with_out, HostRules, HostWorld, Slots};
    use std::cell::{Cell, RefCell};

    enum Job {
        Plan(Box<Plan<HostWorld, HostRules>>),
        Reach(Box<Reach<HostWorld, HostRules>>),
    }

    thread_local! {
        // a job is taken out of its cell while it runs: a JS callback that throws leaves no borrow behind
        static JOBS: RefCell<Slots<Cell<Option<Job>>>> = RefCell::new(Slots::default());
    }

    /// `o`: [noVines, avoid, maxDrop, ...rest]
    fn env(t: u32, wid: u32, ctx: u32, o: &[f64]) -> Result<Env<HostWorld, HostRules>, i32> {
        let tbl = table(t).ok_or_else(|| fail(-1, "walk: no such table"))?;
        Ok(Env::new(
            HostWorld(wid),
            HostRules(ctx),
            tbl,
            Opts {
                no_vines: o[0] != 0.0,
                avoid: o[1] != 0.0,
                max_drop: o[2],
            },
        ))
    }

    fn ints(o: &[f64], at: usize) -> (i32, i32, i32) {
        (o[at] as i32, o[at + 1] as i32, o[at + 2] as i32)
    }

    fn put(j: Job) -> i32 {
        JOBS.with(|s| s.borrow_mut().put(Cell::new(Some(j)))) as i32
    }

    /// A plan: `o` = [noVines, avoid, maxDrop, sx, sy, sz, maxNodes, slice, mode (0 rules, 1 cell), tx, ty, tz, swim]. Returns its handle.
    ///
    /// # Safety
    /// `o` from `alloc` with `n` f64s.
    #[no_mangle]
    pub unsafe extern "C" fn walk_plan_new(
        t: u32,
        wid: u32,
        ctx: u32,
        o: *const f64,
        n: usize,
    ) -> i32 {
        let o = slice(o, n);
        if o.len() < 13 {
            return fail(-2, "walk_plan_new: options");
        }
        let e = match env(t, wid, ctx, o) {
            Ok(e) => e,
            Err(c) => return c,
        };
        let goal = if o[8] == 1.0 {
            let (x, y, z) = ints(o, 9);
            Goal::Cell {
                x,
                y,
                z,
                swim: o[12] != 0.0,
            }
        } else {
            Goal::Rules
        };
        put(Job::Plan(Box::new(Plan::new(
            e,
            ints(o, 3),
            goal,
            o[6],
            o[7] as usize,
        ))))
    }

    /// A reach: `o` = [noVines, avoid, maxDrop, sx, sy, sz, maxNodes, radius, slice]. Returns its handle.
    ///
    /// # Safety
    /// `o` from `alloc` with `n` f64s.
    #[no_mangle]
    pub unsafe extern "C" fn walk_reach_new(
        t: u32,
        wid: u32,
        ctx: u32,
        o: *const f64,
        n: usize,
    ) -> i32 {
        let o = slice(o, n);
        if o.len() < 9 {
            return fail(-2, "walk_reach_new: options");
        }
        let e = match env(t, wid, ctx, o) {
            Ok(e) => e,
            Err(c) => return c,
        };
        put(Job::Reach(Box::new(Reach::new(
            e,
            ints(o, 3),
            o[6],
            o[7],
            o[8] as usize,
        ))))
    }

    /// Run one slice. 0: yielded (call again), 1: finished, the result is in the out buffer, 2: a plan whose start is no node (no result).
    /// Plan out: [partial, expanded, n, then x y z kind move per cell]; reach out: [n, then x y z cost parent per cell].
    /// Kinds: 0 stand 1 swim 2 climb; moves: 0 start 1 walk 2 up 3 drop 4 climb 5 descend 6 swim.
    #[no_mangle]
    pub extern "C" fn walk_step(h: u32) -> i32 {
        let job = JOBS.with(|s| s.borrow().get(h).and_then(|c| c.take()));
        let Some(mut job) = job else {
            return fail(-3, "walk_step: no such job (or it threw)");
        };
        let r = match &mut job {
            Job::Plan(p) => match p.step() {
                Step::Yield => 0,
                Step::Done(None) => 2,
                Step::Done(Some(o)) => {
                    with_out(|v| {
                        v.push(if o.partial { 1.0 } else { 0.0 });
                        v.push(o.expanded as f64);
                        v.push(o.path.len() as f64);
                        for (x, y, z, k, m) in &o.path {
                            v.extend_from_slice(&[
                                *x as f64,
                                *y as f64,
                                *z as f64,
                                *k as u8 as f64,
                                *m as u8 as f64,
                            ]);
                        }
                    });
                    1
                }
            },
            Job::Reach(p) => match p.step() {
                Step::Yield => 0,
                Step::Done(o) => {
                    let o = o.map(|o| o.cells).unwrap_or_default();
                    with_out(|v| {
                        v.push(o.len() as f64);
                        for (x, y, z, c, p) in &o {
                            v.extend_from_slice(&[*x as f64, *y as f64, *z as f64, *c, *p as f64]);
                        }
                    });
                    1
                }
            },
        };
        if r == 0 {
            JOBS.with(|s| {
                if let Some(c) = s.borrow().get(h) {
                    c.set(Some(job));
                }
            });
        }
        r
    }

    #[no_mangle]
    pub extern "C" fn walk_drop(h: u32) {
        JOBS.with(|s| s.borrow_mut().take(h));
    }

    /// `nodeKind` of a cell: `o` = [noVines, avoid, maxDrop, x, y, z]. 3 none, 0 stand, 1 swim, 2 climb.
    ///
    /// # Safety
    /// `o` from `alloc` with `n` f64s.
    #[no_mangle]
    pub unsafe extern "C" fn walk_node_kind(
        t: u32,
        wid: u32,
        ctx: u32,
        o: *const f64,
        n: usize,
    ) -> i32 {
        let o = slice(o, n);
        if o.len() < 6 {
            return fail(-2, "walk_node_kind: options");
        }
        let mut e = match env(t, wid, ctx, o) {
            Ok(e) => e,
            Err(c) => return c,
        };
        let (x, y, z) = ints(o, 3);
        e.node_kind(x, y, z).map_or(3, |k| k as i32)
    }

    /// `neighbours` of a node: `o` = [noVines, avoid, maxDrop, x, y, z, kind]; out: [n, then x y z kind move cost per move].
    ///
    /// # Safety
    /// `o` from `alloc` with `n` f64s.
    #[no_mangle]
    pub unsafe extern "C" fn walk_neighbours(
        t: u32,
        wid: u32,
        ctx: u32,
        o: *const f64,
        n: usize,
    ) -> i32 {
        let o = slice(o, n);
        if o.len() < 7 {
            return fail(-2, "walk_neighbours: options");
        }
        let mut e = match env(t, wid, ctx, o) {
            Ok(e) => e,
            Err(c) => return c,
        };
        let (x, y, z) = ints(o, 3);
        let here = match o[6] as i32 {
            1 => NK::Swim,
            2 => NK::Climb,
            _ => NK::Stand,
        };
        let mut nb = Vec::new();
        e.neighbours(x, y, z, here, &mut nb);
        with_out(|v| {
            v.push(nb.len() as f64);
            for m in &nb {
                v.extend_from_slice(&[
                    m.x as f64,
                    m.y as f64,
                    m.z as f64,
                    m.kind as u8 as f64,
                    m.mv as u8 as f64,
                    m.cost,
                ]);
            }
        });
        0
    }

    /// V8's two-argument `Math.hypot` (the parity test compares it with the engine's).
    #[no_mangle]
    pub extern "C" fn walk_hypot(a: f64, b: f64) -> f64 {
        hypot2(a, b)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flags::BLOCK_BOX;
    use crate::table::Row;
    use crate::world::{Grid, NoRules};

    // state ids
    const AIR: u32 = 0;
    const STONE: u32 = 1;
    const WATER_S: u32 = 2;
    const LAVA_S: u32 = 3;
    const LADDER: u32 = 4;
    const VINE: u32 = 5;
    const SLAB: u32 = 6;

    fn table() -> Arc<Table> {
        let rows: Vec<Row> = vec![
            (EMPTY_BOX, vec![], vec![]),
            (BLOCK_BOX | W_SOLID, vec![], vec![]),
            (EMPTY_BOX | W_WATER, vec![], vec![]),
            (EMPTY_BOX | W_DANGER, vec![], vec![]),
            (EMPTY_BOX | W_CLIMB, vec![], vec![]),
            (EMPTY_BOX | W_CLIMB, vec![(N_WALK0, 1.0)], vec![]),
            (BLOCK_BOX | crate::flags::W_PARTIAL, vec![], vec![]),
        ];
        Arc::new(Table::from_rows(&rows))
    }

    fn ground() -> Grid {
        let mut g = Grid {
            fill: AIR,
            ..Default::default()
        };
        for x in -12..=12 {
            for z in -12..=12 {
                g.set(x, 0, z, STONE);
            }
        }
        g
    }

    fn opts() -> Opts {
        Opts {
            no_vines: false,
            avoid: false,
            max_drop: 0.0,
        }
    }

    fn goal(x: i32, y: i32, z: i32) -> Goal {
        Goal::Cell {
            x,
            y,
            z,
            swim: false,
        }
    }

    fn run(g: Grid, s: (i32, i32, i32), goal: Goal, max: f64) -> Option<PlanOut> {
        let mut p = Plan::new(Env::new(g, NoRules, table(), opts()), s, goal, max, 7);
        loop {
            match p.step() {
                Step::Yield => {}
                Step::Done(o) => return o,
            }
        }
    }

    fn reach(g: Grid, s: (i32, i32, i32), max: f64, r: f64) -> ReachOut {
        let mut p = Reach::new(Env::new(g, NoRules, table(), opts()), s, max, r, 5);
        loop {
            if let Step::Done(o) = p.step() {
                return o.unwrap();
            }
        }
    }

    #[test]
    fn parked_searches_are_send_and_keep_what_they_read() {
        fn send<T: Send + 'static>(_: &T) {}
        let mut g = ground();
        for z in -3..=3 {
            for y in 1..=2 {
                g.set(3, y, z, STONE);
            }
        }
        let a = run(g.clone(), (0, 1, 0), goal(6, 1, 0), 20000.0).unwrap();
        let mut p = Plan::new(
            Env::new(g.clone(), NoRules, table(), opts()),
            (0, 1, 0),
            goal(6, 1, 0),
            20000.0,
            7,
        );
        let mut slices = 0;
        let b = loop {
            match p.step() {
                Step::Yield => {
                    let (q, _, _) = p.park();
                    send(&q);
                    slices += 1;
                    p = q.resume(g.clone(), NoRules);
                }
                Step::Done(o) => break o.unwrap(),
            }
        };
        assert!(slices > 2);
        assert_eq!(a.path, b.path);
        assert_eq!(a.expanded, b.expanded);
        // a cell read before the park keeps its kind (the JS planner's view of a search's life); a new cell comes from the new world
        let mut e = Env::new(g.clone(), NoRules, table(), opts());
        assert_eq!(e.kind(3, 1, 0), K::Solid);
        let mut g2 = g.clone();
        g2.set(3, 1, 0, AIR);
        g2.set(3, 2, 0, AIR);
        let (mut e, _, _) = e.swap(g2, NoRules);
        assert_eq!(e.kind(3, 1, 0), K::Solid);
        assert_eq!(e.kind(3, 2, 0), K::Air);
        let r = Reach::new(
            Env::new(g.clone(), NoRules, table(), opts()),
            (0, 1, 0),
            50.0,
            8.0,
            5,
        );
        let (q, _, _) = r.park();
        send(&q);
        let mut r = q.resume(g, NoRules);
        while let Step::Yield = r.step() {}
    }

    #[test]
    fn heap_orders_and_breaks_ties_like_js() {
        let mut h = Heap::default();
        for (i, f) in [3.0, 1.0, 1.0, 2.0, 1.0, 0.5].iter().enumerate() {
            h.push(*f, i);
        }
        let order: Vec<usize> = std::iter::from_fn(|| h.pop().map(|p| p.1)).collect();
        assert_eq!(order, vec![5, 2, 4, 1, 3, 0]);
    }

    #[test]
    fn hypot_matches_the_exact_cases() {
        assert_eq!(hypot2(3.0, 4.0), 5.0);
        assert_eq!(hypot2(0.0, 0.0), 0.0);
        assert_eq!(hypot2(-6.0, 0.0), 6.0);
        assert!(hypot2(f64::NAN, 1.0).is_nan());
        assert_eq!(hypot2(f64::NAN, f64::INFINITY), f64::INFINITY);
    }

    #[test]
    fn straight_line_and_wall() {
        let o = run(ground(), (0, 1, 0), goal(6, 1, 0), 20000.0).unwrap();
        assert!(!o.partial);
        assert_eq!(o.path.len(), 7);
        assert_eq!(o.path[0].4, Mv::Start);
        let mut g = ground();
        for z in -3..=3 {
            for y in 1..=2 {
                g.set(3, y, z, STONE);
            }
        }
        let o = run(g, (0, 1, 0), goal(6, 1, 0), 20000.0).unwrap();
        assert!(!o.partial);
        assert!(o.path.iter().any(|c| c.2.abs() >= 4), "round the wall");
    }

    #[test]
    fn up_drop_and_limits() {
        let mut g = ground();
        for x in 3..=9 {
            for z in -9..=9 {
                g.set(x, 1, z, STONE);
            }
        }
        let o = run(g, (0, 1, 0), goal(5, 2, 0), 20000.0).unwrap();
        assert!(!o.partial);
        assert!(o.path.iter().any(|c| c.4 == Mv::Up));
        // a 4-block drop is not taken, a 3-block drop is
        let mut pit = ground();
        for x in 2..=4 {
            for z in -5..=5 {
                for y in -3..=0 {
                    pit.set(x, y, z, AIR);
                }
                pit.set(x, -4, z, STONE);
            }
        }
        assert!(
            run(pit.clone(), (0, 1, 0), goal(3, -3, 0), 3000.0)
                .unwrap()
                .partial
        );
        for x in 2..=4 {
            for z in -5..=5 {
                pit.set(x, -3, z, STONE);
            }
        }
        let o = run(pit, (0, 1, 0), goal(3, -2, 0), 3000.0).unwrap();
        assert!(!o.partial);
        assert!(o.path.iter().any(|c| c.4 == Mv::Drop));
    }

    #[test]
    fn start_in_the_air_is_none() {
        assert!(run(ground(), (0, 5, 0), goal(3, 1, 0), 100.0).is_none());
    }

    #[test]
    fn no_corner_clipping_and_no_danger() {
        let mut g = ground();
        g.set(1, 1, 0, STONE);
        g.set(1, 2, 0, STONE);
        let o = run(g, (0, 1, 0), goal(1, 1, 1), 20000.0).unwrap();
        assert_eq!(o.path.len(), 3);
        let mut g = ground();
        g.set(1, 0, 0, LAVA_S);
        let o = run(g, (0, 1, 0), goal(2, 1, 0), 20000.0).unwrap();
        assert!(o.path.iter().all(|c| !(c.0 == 1 && c.2 == 0 && c.1 == 1)));
    }

    #[test]
    fn water_ladder_and_vines() {
        // a pond: swim across
        let mut g = ground();
        for x in 2..=4 {
            for z in -2..=2 {
                g.set(x, 0, z, WATER_S);
                g.set(x, 1, z, AIR);
            }
        }
        for x in 2..=4 {
            for z in -2..=2 {
                g.set(x, -1, z, STONE);
                g.set(x, 0, z, WATER_S);
            }
        }
        let o = run(g, (0, 1, 0), goal(3, 0, 0), 20000.0).unwrap();
        assert!(!o.partial);
        assert!(o.path.iter().any(|c| c.3 == NK::Swim));
        // a ladder up a wall
        let mut g = ground();
        for y in 1..=6 {
            g.set(2, y, 0, STONE);
            g.set(1, y, 0, LADDER);
        }
        let r = reach(g, (0, 1, 0), 3000.0, 10.0);
        assert!(
            r.cells.iter().any(|c| c.0 == 1 && c.1 == 6),
            "up the ladder"
        );
        // vines are air when the bot does not climb them
        let mut g = ground();
        g.set(1, 1, 0, VINE);
        g.set(1, 2, 0, VINE);
        let mut e = Env::new(
            g,
            NoRules,
            table(),
            Opts {
                no_vines: true,
                ..opts()
            },
        );
        assert_eq!(e.kind(1, 1, 0), K::Air);
        let mut e2 = Env::new(ground(), NoRules, table(), opts());
        assert_eq!(e2.kind(1, 0, 0), K::Solid);
        let _ = SLAB;
    }

    #[test]
    fn kinds_are_read_once_per_cell_across_sections_and_signs() {
        let mut g = ground();
        g.loaded = Some((-20, -5, -20, 20, 20, 20));
        let mut e = Env::new(g, NoRules, table(), opts());
        assert_eq!(
            e.kind(-1, -1, -1),
            K::Air,
            "the first read, in the section whose key is all ones"
        );
        for x in (-40i32..40).step_by(3) {
            for y in (-20..40).step_by(5) {
                for z in (-40i32..40).step_by(7) {
                    let want = if x < -20 || x > 20 || y < -5 || y > 20 || z < -20 || z > 20 {
                        K::Unknown
                    } else if y == 0 && x.abs() <= 12 && z.abs() <= 12 {
                        K::Solid
                    } else {
                        K::Air
                    };
                    assert_eq!(e.kind(x, y, z), want, "{x},{y},{z}");
                    assert_eq!(e.kind(x, y, z), want, "again {x},{y},{z}");
                }
            }
        }
    }

    #[test]
    fn reach_is_dijkstra_with_parents() {
        let r = reach(ground(), (0, 1, 0), 50.0, 20.0);
        assert_eq!(r.cells.len(), 50);
        assert_eq!(r.cells[0], (0, 1, 0, 0.0, -1));
        for (i, c) in r.cells.iter().enumerate().skip(1) {
            assert!(c.4 >= 0 && (c.4 as usize) < i);
            assert!(c.3 >= r.cells[c.4 as usize].3);
        }
        // the radius bounds it
        let r = reach(ground(), (0, 1, 0), 5000.0, 2.0);
        assert_eq!(r.cells.len(), 25);
    }

    #[test]
    fn slices_do_not_change_the_answer() {
        let mut g = ground();
        for z in -3..=3 {
            for y in 1..=2 {
                g.set(3, y, z, STONE);
            }
        }
        let mk = |slice| {
            let mut p = Plan::new(
                Env::new(g.clone(), NoRules, table(), opts()),
                (0, 1, 0),
                goal(6, 1, 0),
                20000.0,
                slice,
            );
            loop {
                if let Step::Done(o) = p.step() {
                    return o.unwrap();
                }
            }
        };
        let (a, b) = (mk(0), mk(3));
        assert_eq!(a.path, b.path);
        assert_eq!(a.expanded, b.expanded);
    }

    #[test]
    fn rules_goal_and_avoid_floor() {
        struct R;
        impl Rules for R {
            fn rule(&mut self, k: u32, x: i32, _: i32, z: i32) -> f64 {
                match k {
                    R_AVOID => (x == 1 && z == 0) as u8 as f64,
                    R_GOAL => (x == 3 && z == 0) as u8 as f64,
                    R_H => (3 - x).abs() as f64,
                    _ => 0.0,
                }
            }
        }
        let o = Opts {
            avoid: true,
            ..opts()
        };
        let mut p = Plan::new(
            Env::new(ground(), R, table(), o),
            (0, 1, 0),
            Goal::Rules,
            5000.0,
            600,
        );
        let out = loop {
            if let Step::Done(o) = p.step() {
                break o.unwrap();
            }
        };
        assert!(!out.partial);
        assert!(
            out.path.iter().all(|c| !(c.0 == 1 && c.2 == 0)),
            "not over the avoided floor"
        );
        assert_eq!(out.path.last().map(|c| c.0), Some(3));
    }
}

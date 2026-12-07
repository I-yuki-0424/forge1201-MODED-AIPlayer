//! NAV, the movement planner: src/nav/plan.js (`searchSteps`, `moves`, `view`, `overlay`, the Heap, and the two goals the walker uses).
//! A port that must give the same path, the same costs and the same dug cells as the JS: the heap is the JS heap's sift literally, the
//! moves come in the same order, every cost is added in the same order, `Math.hypot` is V8's algorithm, and a node popped twice (a stale
//! heap entry has its own `closed` flag in JS) is expanded twice here too.
//!
//! The world comes as kind codes in the flag bits NAV_K0..2 (world.js `kindOf`, computed in JS: src/nav/rust.js), the names the search reads
//! as bits (NAV_FALLING, NAV_NOSKY), and four rules of the caller (`R_*`), each asked once per cell and slice. A search is a value that runs
//! in slices of `slice` expansions, as the JS generator yields: the world is read afresh in each slice (the event loop ran in between).

use crate::flags::{NAV_FALLING, NAV_K0, NAV_NOSKY};

const KIND_SHIFT: u32 = NAV_K0.trailing_zeros();
use crate::fx::{cell, FxMap};
use crate::jsmath::{hypot, round};
use crate::table::Table;
use crate::world::{Gone, Rules, World};
use std::sync::Arc;

/// Rule kinds (host_rule): the pack's dig cost of the block at a cell (NaN: never; asked once per state id), and booleans.
pub const R_DIG: u32 = 1;
pub const R_PROTECTED: u32 = 2;
pub const R_KEEP: u32 = 3;
pub const R_TEMP: u32 = 4;
pub const R_AVOID: u32 = 5;

const PILLAR: f64 = 10.0;
const BRIDGE: f64 = 12.0;
const DESCEND: f64 = 5.0;
const SWIM: f64 = 2.5;
const CLIMB: f64 = 1.5;
/// B2 (unit b2water, `Opts::water`): one block laid on a water surface (or over the air above it) and stepped onto: cheaper than a
/// swim, dearer than a walk, so a way round on land up to 2.5 times as long still wins.
pub const WATER_BRIDGE: f64 = 2.5;
/// B2 (`Opts::water`): one block swum across: a swimmer is slow, cannot fight and is the drowned's target.
pub const SWIM_FAR: f64 = 5.0;
const MAX_DROP: i32 = 3;
const CARD: [[i32; 2]; 4] = [[1, 0], [-1, 0], [0, 1], [0, -1]];
const DIAG: [[i32; 2]; 4] = [[1, 1], [1, -1], [-1, 1], [-1, -1]];
const NONE: u32 = u32::MAX;

/// world.js `kindOf`, plus `Unknown` (the chunk is not loaded).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum K {
    Unknown,
    Partial,
    Air,
    Solid,
    Water,
    Climb,
    Liquid,
    Danger,
}
#[inline]
fn passable(k: K) -> bool {
    k == K::Air || k == K::Climb
}

/// The node kinds of a path.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum NK {
    Stand,
    Swim,
    Climb,
}
/// The moves; the discriminant is the code in the result (`MOVES` in src/nav/rust.js).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum M {
    Start,
    Walk,
    Dig,
    Drop,
    Bridge,
    Up,
    Pillar,
    Descend,
    Digdown,
    Climb,
    Swim,
}

type C3 = [i32; 3];

#[derive(Clone, Copy, Default)]
pub struct Opts {
    pub no_dig: bool,
    pub no_place: bool,
    pub has_dig: bool,
    pub has_protect: bool,
    pub has_keep: bool,
    pub has_temp: bool,
    pub has_avoid: bool,
    pub foreign_floor: bool,
    pub no_vines: bool,
    pub max_nodes: f64,
    pub slice: f64,
    pub radius: f64,
    pub weight: f64,
    /// Infinity when the pack is not limited.
    pub blocks: f64,
    pub max_drop: i32,
    /// B2 (unit b2water; the Rust walker only, the JS's searches leave it off): swimming costs [`SWIM_FAR`] a block, a standing node
    /// beside a water surface bridges onto it ([`WATER_BRIDGE`]), and a body in water never pillars (T26 MvW3: such a pillar was
    /// never confirmed, nine times at one cell).
    pub water: bool,
}

#[derive(Clone, Copy, Debug)]
pub enum Goal {
    /// `cellGoal`: `ty` is None for a column at any level.
    Cell {
        tx: f64,
        ty: Option<f64>,
        tz: f64,
        near: f64,
        near_y: f64,
    },
    /// `surfaceGoal`: a standing node that sees the sky; `s` the level to estimate against.
    Surface { s: f64 },
}

#[derive(Clone, Copy, Debug)]
pub struct Start {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub placed: bool,
    pub ground: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PathNode {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub kind: NK,
    pub mv: M,
    pub placed: bool,
    pub g: f64,
    pub dig: Vec<C3>,
    pub place: Option<C3>,
}

#[derive(Clone, Debug)]
pub struct Found {
    pub path: Vec<PathNode>,
    pub partial: bool,
    pub expanded: f64,
}

impl Goal {
    fn h(&self, x: i32, y: i32, z: i32) -> f64 {
        match *self {
            Goal::Cell {
                tx,
                ty,
                tz,
                near,
                near_y,
            } => {
                let (dx, dz) = (x as f64 - tx, z as f64 - tz);
                let a = f64::max(0.0, hypot([dx, dz]) - near);
                match ty {
                    Some(ty) => {
                        let yf = y as f64;
                        a + (f64::max(0.0, (yf - ty).abs() - near_y)
                            + 3.0 * f64::max(0.0, ty - yf - near_y))
                    }
                    None => a + 0.0,
                }
            }
            Goal::Surface { s } => f64::max(0.0, s - y as f64) * 9.0,
        }
    }
}

/// The world read once per cell and slice, in 16x16x16 tiles (a search reads about a hundred cells per expansion, nearly all of them in the tile of the last read: a
/// hash map per cell, `world::Cached`, was most of the search). A cell is valid when its epoch (the top byte) is the slice's; `clear` starts a new slice.
struct Tiles<W> {
    inner: W,
    map: FxMap<u64, u32>,
    tiles: Vec<Box<[u32; 4096]>>,
    last: Option<(u64, u32)>,
    epoch: u32,
}
const UNLOADED: u32 = 0xff_ffff;

impl<W> Tiles<W> {
    /// The tiles over another world (the epoch moves on at the next slice, so nothing read from the old one is used again).
    fn swap<W2>(self, inner: W2) -> (Tiles<W2>, W) {
        let Tiles {
            inner: old,
            map,
            tiles,
            last,
            epoch,
        } = self;
        (
            Tiles {
                inner,
                map,
                tiles,
                last,
                epoch,
            },
            old,
        )
    }
}

impl<W: World> Tiles<W> {
    fn new(inner: W) -> Self {
        Tiles {
            inner,
            map: FxMap::default(),
            tiles: Vec::new(),
            last: None,
            epoch: 1,
        }
    }
    fn clear(&mut self) {
        self.epoch += 1;
        if self.epoch > 255 {
            for t in self.tiles.iter_mut() {
                t.fill(0);
            }
            self.epoch = 1;
        }
    }
    #[inline]
    fn state(&mut self, x: i32, y: i32, z: i32) -> Option<u32> {
        let key = cell(x >> 4, y >> 4, z >> 4);
        let ti = match self.last {
            Some((k, t)) if k == key => t,
            _ => {
                let t = match self.map.get(&key) {
                    Some(&t) => t,
                    None => {
                        let t = self.tiles.len() as u32;
                        self.tiles.push(Box::new([0; 4096]));
                        self.map.insert(key, t);
                        t
                    }
                };
                self.last = Some((key, t));
                t
            }
        };
        let i = (((y & 15) << 8) | ((z & 15) << 4) | (x & 15)) as usize;
        let v = self.tiles[ti as usize][i];
        if v >> 24 == self.epoch {
            let s = v & UNLOADED;
            return if s == UNLOADED { None } else { Some(s) };
        }
        let r = self.inner.state(x, y, z);
        self.tiles[ti as usize][i] =
            (self.epoch << 24) | r.map_or(UNLOADED, |s| s.min(UNLOADED - 1));
        r
    }
}

/// What a search reads: the world through the table, and the caller's rules, memoised.
struct Env<W, R> {
    w: Tiles<W>,
    r: R,
    t: Arc<Table>,
    o: Opts,
    dig_memo: FxMap<u32, f64>,
    /// base_dig_cost per cell for the slice (NaN: None): the same cell is asked by every neighbour's moves
    dig_cache: FxMap<u64, f64>,
    bools: [FxMap<u64, bool>; 4],
    /// The cells the way to the node being expanded has dug: air for its moves (`overlay`).
    dug: Vec<C3>,
}

impl<W, R> Env<W, R> {
    fn swap<W2, R2>(self, w: W2, r: R2) -> (Env<W2, R2>, W, R) {
        let Env {
            w: tiles,
            r: old_r,
            t,
            o,
            dig_memo,
            dig_cache,
            bools,
            dug,
        } = self;
        let (w, old_w) = tiles.swap(w);
        (
            Env {
                w,
                r,
                t,
                o,
                dig_memo,
                dig_cache,
                bools,
                dug,
            },
            old_w,
            old_r,
        )
    }
}

impl<W: World, R: Rules> Env<W, R> {
    fn bkind(&mut self, x: i32, y: i32, z: i32) -> K {
        match self.w.state(x, y, z) {
            None => K::Unknown,
            Some(s) => match (self.t.flags(s) >> KIND_SHIFT) & 7 {
                0 => K::Partial,
                1 => K::Air,
                2 => K::Solid,
                3 => K::Water,
                4 => K::Climb,
                5 => K::Liquid,
                6 => K::Danger,
                _ => {
                    if self.o.no_vines {
                        K::Air
                    } else {
                        K::Climb
                    }
                }
            },
        }
    }
    #[inline]
    fn is_dug(&self, x: i32, y: i32, z: i32) -> bool {
        !self.dug.is_empty() && self.dug.contains(&[x, y, z])
    }
    fn kind(&mut self, x: i32, y: i32, z: i32) -> K {
        if self.is_dug(x, y, z) {
            K::Air
        } else {
            self.bkind(x, y, z)
        }
    }
    fn rule(&mut self, kind: u32, x: i32, y: i32, z: i32) -> bool {
        let k = cell(x, y, z);
        let m = (kind - 2) as usize;
        if let Some(&v) = self.bools[m].get(&k) {
            return v;
        }
        let v = self.r.rule(kind, x, y, z) != 0.0;
        self.bools[m].insert(k, v);
        v
    }
    fn avoid(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.o.has_avoid && self.rule(R_AVOID, x, y, z)
    }
    fn solid(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.kind(x, y, z) == K::Solid && !self.avoid(x, y, z)
    }
    fn falling(&mut self, x: i32, y: i32, z: i32) -> bool {
        match self.w.state(x, y, z) {
            Some(s) => self.t.has(s, NAV_FALLING),
            None => false,
        }
    }
    /// `view.digCost` on the base world: the cost of breaking the block so that the body passes, or None.
    fn base_dig_cost(&mut self, x: i32, y: i32, z: i32) -> Option<f64> {
        if !self.o.has_dig || self.o.no_dig {
            return None;
        }
        let key = cell(x, y, z);
        if let Some(&c) = self.dig_cache.get(&key) {
            return if c.is_nan() { None } else { Some(c) };
        }
        let c = self.compute_dig_cost(x, y, z);
        self.dig_cache.insert(key, c.unwrap_or(f64::NAN));
        c
    }
    fn compute_dig_cost(&mut self, x: i32, y: i32, z: i32) -> Option<f64> {
        let k = self.bkind(x, y, z);
        if k != K::Solid && k != K::Partial {
            return None;
        }
        if self.o.has_protect && self.rule(R_PROTECTED, x, y, z) {
            return None;
        }
        let s = self.w.state(x, y, z)?;
        let c = match self.dig_memo.get(&s) {
            Some(&c) => c,
            None => {
                let c = self.r.rule(R_DIG, x, y, z);
                self.dig_memo.insert(s, c);
                c
            }
        };
        if c.is_nan() {
            return None;
        }
        for [dx, dy, dz] in [[1, 0, 0], [-1, 0, 0], [0, 1, 0], [0, 0, 1], [0, 0, -1]] {
            let kk = self.bkind(x + dx, y + dy, z + dz);
            if matches!(kk, K::Water | K::Liquid | K::Danger | K::Unknown) {
                return None;
            }
        }
        let f = if self.falling(x, y + 1, z) { 4.0 } else { 0.0 };
        Some(3.0 + c + f)
    }
    fn dig_cost(&mut self, x: i32, y: i32, z: i32) -> Option<f64> {
        if self.is_dug(x, y, z) {
            None
        } else {
            self.base_dig_cost(x, y, z)
        }
    }
    /// `view.clear`: 0 when the body passes, the dig cost when it can be dug, None when neither.
    fn clear(&mut self, x: i32, y: i32, z: i32) -> Option<f64> {
        if self.is_dug(x, y, z) {
            return Some(0.0);
        }
        let k = self.bkind(x, y, z);
        if passable(k) || k == K::Water {
            return Some(0.0);
        }
        self.base_dig_cost(x, y, z)
    }
    fn swimmable(&mut self, x: i32, y: i32, z: i32) -> bool {
        if self.kind(x, y, z) != K::Water {
            return false;
        }
        let h = self.kind(x, y + 1, z);
        h == K::Air || (h == K::Water && self.kind(x, y + 2, z) == K::Air)
    }
    fn climbable(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.kind(x, y, z) == K::Climb && passable(self.kind(x, y + 1, z))
    }
    fn node_kind_of(&mut self, x: i32, y: i32, z: i32, placed: bool) -> Option<NK> {
        let k = self.kind(x, y, z);
        let h = self.kind(x, y + 1, z);
        if passable(k) && passable(h) && (placed || self.solid(x, y - 1, z)) {
            return Some(NK::Stand);
        }
        if self.swimmable(x, y, z) {
            return Some(NK::Swim);
        }
        if self.climbable(x, y, z) {
            return Some(NK::Climb);
        }
        None
    }
    /// `seesSky` (top 319), on the base world.
    fn sees_sky(&mut self, x: i32, y: i32, z: i32) -> bool {
        for yy in y + 1..=319 {
            let k = self.bkind(x, yy, z);
            if k == K::Unknown {
                return yy > y + 1;
            }
            if k != K::Air {
                return false;
            }
            if let Some(s) = self.w.state(x, yy, z) {
                if self.t.has(s, NAV_NOSKY) {
                    return false;
                }
            }
        }
        true
    }
}

#[derive(Clone, Copy)]
struct Node {
    x: i32,
    y: i32,
    z: i32,
    kind: NK,
    mv: M,
    g: f64,
    parent: u32,
    placed: bool,
    closed: bool,
    pc: u32,
    dig_at: u32,
    dig_n: u8,
    place: Option<C3>,
}

struct Mv {
    x: i32,
    y: i32,
    z: i32,
    kind: NK,
    mv: M,
    cost: f64,
    dig: [C3; 3],
    nd: usize,
    place: Option<C3>,
    placed: bool,
}

/// The JS Heap (plan.js), sift for sift: (f, node index).
#[derive(Default)]
struct Heap {
    a: Vec<(f64, u32)>,
}
impl Heap {
    fn push(&mut self, x: (f64, u32)) {
        let a = &mut self.a;
        a.push(x);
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
    fn pop(&mut self) -> (f64, u32) {
        let a = &mut self.a;
        let top = a[0];
        let last = a.pop().unwrap_or(top);
        if !a.is_empty() {
            a[0] = last;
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
        }
        top
    }
}

pub struct Search<W, R> {
    e: Env<W, R>,
    goal: Goal,
    /// Some(y0): the walker's score `h + 0.6 * max(0, y0 - y - 2)`; None: the goal's own estimate.
    score_y0: Option<f64>,
    start: Start,
    nodes: Vec<Node>,
    digs: Vec<C3>,
    seen: FxMap<u64, u32>,
    open: Heap,
    best: u32,
    best_score: f64,
    expanded: f64,
    /// The node a slice ended on (the JS generator yields before the goal check of that node).
    pending: Option<u32>,
    result: Option<Found>,
    /// The caller has an avoidFloor rule (it may switch on and off between slices: `avoid_now`).
    avoid_rule: bool,
}

/// A search between two slices: no world, no rules (`Send`, no borrow). The JS search reads the world live in every slice (the event
/// loop ran in between); a caller that awaits between slices parks the search and resumes it with the world and rules as they are then.
pub type Parked = Search<Gone, Gone>;

impl<W, R> Search<W, R> {
    fn swap<W2, R2>(self, w: W2, r: R2) -> (Search<W2, R2>, W, R) {
        let Search {
            e,
            goal,
            score_y0,
            start,
            nodes,
            digs,
            seen,
            open,
            best,
            best_score,
            expanded,
            pending,
            result,
            avoid_rule,
        } = self;
        let (e, w, r) = e.swap(w, r);
        (
            Search {
                e,
                goal,
                score_y0,
                start,
                nodes,
                digs,
                seen,
                open,
                best,
                best_score,
                expanded,
                pending,
                result,
                avoid_rule,
            },
            w,
            r,
        )
    }
    /// Takes the world and the rules out (after a slice): what is cached stays exactly as a slice leaves it (each slice reads the world afresh).
    pub fn park(self) -> (Parked, W, R) {
        self.swap(Gone, Gone)
    }
    /// The result once `step` returned None.
    pub fn found(&self) -> Option<&Found> {
        self.result.as_ref()
    }
}

impl Parked {
    /// The next slice reads `world` and asks `rules`.
    pub fn resume<W: World, R: Rules>(self, world: W, rules: R) -> Search<W, R> {
        self.swap(world, rules).0
    }
}

fn mv(x: i32, y: i32, z: i32, kind: NK, m: M, cost: f64, dig: &[C3]) -> Mv {
    let mut d = [[0; 3]; 3];
    d[..dig.len()].copy_from_slice(dig);
    Mv {
        x,
        y,
        z,
        kind,
        mv: m,
        cost,
        dig: d,
        nd: dig.len(),
        place: None,
        placed: false,
    }
}
fn placing(mut m: Mv, at: Option<C3>, placed: bool) -> Mv {
    m.place = at;
    m.placed = placed;
    m
}

impl<W: World, R: Rules> Search<W, R> {
    /// None when the start is no node (JS returns null).
    pub fn new(
        world: W,
        rules: R,
        table: Arc<Table>,
        o: Opts,
        goal: Goal,
        score_y0: Option<f64>,
        start: Start,
    ) -> Option<Self> {
        let e = Env {
            w: Tiles::new(world),
            r: rules,
            t: table,
            o,
            dig_memo: FxMap::default(),
            dig_cache: FxMap::default(),
            bools: Default::default(),
            dug: Vec::new(),
        };
        let mut s = Search {
            e,
            goal,
            score_y0,
            start,
            nodes: Vec::new(),
            digs: Vec::new(),
            seen: FxMap::default(),
            open: Heap::default(),
            best: 0,
            best_score: 0.0,
            expanded: 0.0,
            pending: None,
            result: None,
            avoid_rule: o.has_avoid,
        };
        let k0 = match s.e.node_kind_of(start.x, start.y, start.z, start.placed) {
            Some(k) => k,
            None if s.e.solid(start.x, start.y - 1, start.z) || start.ground => NK::Stand,
            None => return None,
        };
        s.nodes.push(Node {
            x: start.x,
            y: start.y,
            z: start.z,
            kind: k0,
            mv: M::Start,
            g: 0.0,
            parent: NONE,
            placed: start.placed,
            closed: false,
            pc: 0,
            dig_at: 0,
            dig_n: 0,
            place: None,
        });
        let f = o.weight * goal.h(start.x, start.y, start.z);
        s.seen.insert(cell(start.x, start.y, start.z), 0);
        s.open.push((f, 0));
        s.best_score = s.score(start.x, start.y, start.z);
        Some(s)
    }

    fn score(&self, x: i32, y: i32, z: i32) -> f64 {
        let h = self.goal.h(x, y, z);
        match self.score_y0 {
            Some(y0) => h + 0.6 * f64::max(0.0, y0 - y as f64 - 2.0),
            None => h,
        }
    }

    fn goal_is(&mut self, n: &Node) -> bool {
        match self.goal {
            Goal::Cell {
                tx,
                ty,
                tz,
                near,
                near_y,
            } => {
                (n.x as f64 - tx).abs() <= near
                    && (n.z as f64 - tz).abs() <= near
                    && ty.is_none_or(|ty| (n.y as f64 - ty).abs() <= near_y)
                    && n.kind != NK::Climb
            }
            Goal::Surface { .. } => n.kind == NK::Stand && self.e.sees_sky(n.x, n.y, n.z),
        }
    }

    fn add(&mut self, out: &mut Vec<Mv>, m: Mv) {
        if self.e.o.no_place && m.place.is_some() {
            return;
        }
        if let Some([px, py, pz]) = m.place {
            if self.e.o.has_keep && self.e.rule(R_KEEP, px, py, pz) {
                return;
            }
        }
        out.push(m);
    }

    /// The cost of one block swum across (`Opts::water`: [`SWIM_FAR`]).
    fn swim(&self) -> f64 {
        if self.e.o.water {
            SWIM_FAR
        } else {
            SWIM
        }
    }

    /// B2: the body at (x, y, z) is in water (the feet or the head cell holds water).
    fn wet(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.e.kind(x, y, z) == K::Water || self.e.kind(x, y + 1, z) == K::Water
    }

    /// B2 (`Opts::water`): from the standing node `n` one block into (xx, y - 1, zz), a water cell or the air over water, against the
    /// side of the floor; only with the body cells of (xx, y, zz) free of water and blocks (vanilla replaces a water cell with a placed
    /// block; the face clicked is the floor's, so open water a block from any solid face cannot be started on).
    fn water_bridge(&mut self, out: &mut Vec<Mv>, n: Node, xx: i32, zz: i32) {
        let (x, y, z) = (n.x, n.y, n.z);
        if !self.e.o.water
            || self.e.o.no_place
            || !(n.placed || (n.kind == NK::Stand && self.e.solid(x, y - 1, z)))
            || !passable(self.e.kind(xx, y, zz))
            || !passable(self.e.kind(xx, y + 1, zz))
        {
            return;
        }
        let m = mv(xx, y, zz, NK::Stand, M::Bridge, WATER_BRIDGE, &[]);
        self.add(out, placing(m, Some([xx, y - 1, zz]), true));
    }

    /// `moves(V, n, o)`: the moves out of node `ni`, in the JS order.
    fn moves(&mut self, ni: usize, out: &mut Vec<Mv>) {
        out.clear();
        // `dugOf`: the cells of the node and its last 15 ancestors
        self.e.dug.clear();
        let mut m = ni as u32;
        let mut i = 0;
        while m != NONE && i < 16 {
            let nd = self.nodes[m as usize];
            for c in &self.digs[nd.dig_at as usize..nd.dig_at as usize + nd.dig_n as usize] {
                self.e.dug.push(*c);
            }
            m = nd.parent;
            i += 1;
        }
        let n = self.nodes[ni];
        let (x, y, z, here) = (n.x, n.y, n.z, n.kind);
        let max_drop = self.e.o.max_drop;
        let partial_floor =
            here == NK::Stand && !n.placed && self.e.kind(x, y - 1, z) == K::Partial;
        if !partial_floor {
            for [dx, dz] in CARD {
                let (xx, zz) = (x + dx, z + dz);
                let c0 = self.e.clear(xx, y, zz);
                let c1 = self.e.clear(xx, y + 1, zz);
                // across at the same level (dig the two body cells if needed)
                if let (Some(c0), Some(c1)) = (c0, c1) {
                    let mut dig = [[0; 3]; 2];
                    let mut nd = 0;
                    if c0 != 0.0 {
                        dig[nd] = [xx, y, zz];
                        nd += 1;
                    }
                    if c1 != 0.0 {
                        dig[nd] = [xx, y + 1, zz];
                        nd += 1;
                    }
                    let k = self.e.kind(xx, y - 1, zz);
                    let target = match self.e.node_kind_of(xx, y, zz, false) {
                        Some(t) => Some(t),
                        None if nd > 0 && self.e.solid(xx, y - 1, zz) => Some(NK::Stand),
                        None => None,
                    };
                    if let Some(t) = target {
                        let base = if t == NK::Swim || here == NK::Swim {
                            self.swim()
                        } else {
                            1.0
                        };
                        let mm = if nd > 0 { M::Dig } else { M::Walk };
                        self.add(out, mv(xx, y, zz, t, mm, base + c0 + c1, &dig[..nd]));
                    } else if nd == 0 && here != NK::Swim && passable(k) {
                        // off an edge: the first floor within the drop, a water surface, or a bridge block when there is nothing
                        let mut landed = false;
                        let mut water_below = false;
                        for d in 1..=max_drop + 5 {
                            let kk = self.e.kind(xx, y - d, zz);
                            if kk == K::Water {
                                water_below = true;
                                if self.e.swimmable(xx, y - d, zz) {
                                    let c = 1.0 + 0.2 * d as f64;
                                    self.add(out, mv(xx, y - d, zz, NK::Swim, M::Drop, c, &[]));
                                }
                                landed = true;
                                break;
                            }
                            if d <= max_drop && self.e.solid(xx, y - d - 1, zz) && passable(kk) {
                                let c = 1.0 + 0.3 * d as f64;
                                self.add(out, mv(xx, y - d, zz, NK::Stand, M::Drop, c, &[]));
                                landed = true;
                                break;
                            }
                            if !passable(kk) {
                                landed = !(kk == K::Solid && d - 1 > max_drop);
                                break;
                            }
                        }
                        if !landed
                            && k == K::Air
                            && (n.placed || (here == NK::Stand && self.e.solid(x, y - 1, z)))
                            && !self.e.o.no_place
                        {
                            let m = mv(xx, y, zz, NK::Stand, M::Bridge, BRIDGE, &[]);
                            self.add(out, placing(m, Some([xx, y - 1, zz]), true));
                        } else if landed && water_below {
                            // B2: the drop lands in water: a block over it instead (into the air above the surface)
                            self.water_bridge(out, n, xx, zz);
                        }
                    } else if nd == 0 && here != NK::Swim && k == K::Water {
                        // B2: a water surface level with the floor (a beach): a block into the water cell against the floor's side
                        self.water_bridge(out, n, xx, zz);
                    }
                }
                // one up (jump onto the next cell's top); from water over shallow ground or from the surface cell of deep water
                if here != NK::Swim
                    || self.e.kind(x, y - 1, z) == K::Solid
                    || self.e.kind(x, y + 1, z) == K::Air
                {
                    let h = self.e.clear(x, y + 2, z);
                    let b0 = self.e.clear(xx, y + 1, zz);
                    let b1 = self.e.clear(xx, y + 2, zz);
                    if let (Some(h), Some(b0), Some(b1)) = (h, b0, b1) {
                        if self.e.solid(xx, y, zz) && self.e.kind(xx, y + 1, zz) != K::Water {
                            let mut dig = [[0; 3]; 3];
                            let mut nd = 0;
                            for (c, at) in [
                                (h, [x, y + 2, z]),
                                (b0, [xx, y + 1, zz]),
                                (b1, [xx, y + 2, zz]),
                            ] {
                                if c != 0.0 {
                                    dig[nd] = at;
                                    nd += 1;
                                }
                            }
                            let mm = if nd > 0 { M::Dig } else { M::Up };
                            self.add(
                                out,
                                mv(xx, y + 1, zz, NK::Stand, mm, 1.3 + h + b0 + b1, &dig[..nd]),
                            );
                        }
                    }
                }
                // one down by a staircase step dug into the ground
                if here == NK::Stand {
                    let a = self.e.clear(xx, y + 1, zz);
                    let b = self.e.clear(xx, y, zz);
                    let c = self.e.clear(xx, y - 1, zz);
                    if let (Some(a), Some(b), Some(c)) = (a, b, c) {
                        if (b != 0.0 || c != 0.0) && self.e.solid(xx, y - 2, zz) {
                            let mut dig = [[0; 3]; 3];
                            let mut nd = 0;
                            for (v, at) in
                                [(a, [xx, y + 1, zz]), (b, [xx, y, zz]), (c, [xx, y - 1, zz])]
                            {
                                if v != 0.0 {
                                    dig[nd] = at;
                                    nd += 1;
                                }
                            }
                            self.add(
                                out,
                                mv(
                                    xx,
                                    y - 1,
                                    zz,
                                    NK::Stand,
                                    M::Dig,
                                    1.3 + a + b + c,
                                    &dig[..nd],
                                ),
                            );
                        }
                    }
                }
            }
            for [dx, dz] in DIAG {
                let (xx, zz) = (x + dx, z + dz);
                let Some(k) = self.e.node_kind_of(xx, y, zz, false) else {
                    continue;
                };
                let mut open = true;
                for (a, b, c) in [(xx, y, z), (xx, y + 1, z), (x, y, zz), (x, y + 1, zz)] {
                    let kk = self.e.kind(a, b, c);
                    if !(passable(kk) || kk == K::Water) {
                        open = false;
                        break;
                    }
                }
                if !open {
                    continue;
                }
                let c = std::f64::consts::SQRT_2
                    * if k == NK::Swim || here == NK::Swim {
                        self.swim()
                    } else {
                        1.0
                    };
                self.add(out, mv(xx, y, zz, k, M::Walk, c, &[]));
            }
        }
        // straight up on a placed block (pillar), in open air only; not from another bot's block
        if here == NK::Stand
            && !self.e.o.no_place
            && !(self.e.o.foreign_floor && n.mv == M::Start)
            && (n.placed || self.e.solid(x, y - 1, z))
            && self.e.clear(x, y + 2, z) == Some(0.0)
            && !(self.e.o.water && self.wet(x, y, z))
        {
            let m = mv(x, y + 1, z, NK::Stand, M::Pillar, PILLAR, &[]);
            self.add(out, placing(m, Some([x, y, z]), true));
        }
        // straight down on a block this bot placed: one under it, then the one under the feet is broken
        if here == NK::Stand
            && !self.e.o.no_place
            && (n.placed || (self.e.o.has_temp && self.e.rule(R_TEMP, x, y - 1, z)))
        {
            let k2 = self.e.kind(x, y - 2, z);
            if k2 == K::Air {
                let m = mv(x, y - 1, z, NK::Stand, M::Descend, DESCEND, &[]);
                self.add(out, placing(m, Some([x, y - 2, z]), true));
            } else if k2 == K::Solid {
                self.add(out, mv(x, y - 1, z, NK::Stand, M::Descend, 1.5, &[]));
            }
        }
        // straight down: break the floor, land on the next floor within the drop (never into a fluid)
        if here == NK::Stand && !n.placed {
            if let Some(c) = self.e.dig_cost(x, y - 1, z) {
                for d in 2..=MAX_DROP + 1 {
                    let kk = self.e.kind(x, y - d, z);
                    if kk == K::Solid || kk == K::Partial {
                        let cost = 1.5 + c + 0.3 * (d - 2) as f64;
                        self.add(
                            out,
                            mv(
                                x,
                                y - d + 1,
                                z,
                                NK::Stand,
                                M::Digdown,
                                cost,
                                &[[x, y - 1, z]],
                            ),
                        );
                        break;
                    }
                    if !passable(kk) {
                        break;
                    }
                }
            }
        }
        // ladders and water columns (pushed without the placement filters, as in JS)
        if self.e.climbable(x, y + 1, z) && passable(self.e.kind(x, y + 2, z)) {
            out.push(mv(x, y + 1, z, NK::Climb, M::Climb, CLIMB, &[]));
        }
        if here == NK::Climb {
            if let Some(k) = self.e.node_kind_of(x, y - 1, z, false) {
                if k == NK::Climb || k == NK::Stand {
                    out.push(mv(x, y - 1, z, k, M::Climb, CLIMB, &[]));
                }
            }
        }
        if here == NK::Swim {
            for dy in [1, -1] {
                if self.e.swimmable(x, y + dy, z) {
                    out.push(mv(x, y + dy, z, NK::Swim, M::Swim, 1.0, &[]));
                }
            }
        }
        self.e.dug.clear();
    }

    /// Run one slice: until `slice` more expansions are done (returns Some(expanded) like the generator's yield) or the search ends (None).
    pub fn step(&mut self) -> Option<f64> {
        if self.result.is_some() {
            return None;
        }
        self.e.w.clear();
        self.e.dig_cache.clear();
        for m in self.e.bools.iter_mut() {
            m.clear();
        }
        let mut out: Vec<Mv> = Vec::new();
        loop {
            let ni = match self.pending.take() {
                Some(p) => p,
                None => {
                    if self.open.a.is_empty() || self.expanded >= self.e.o.max_nodes {
                        self.finish(self.best, true);
                        return None;
                    }
                    let ni = self.open.pop().1;
                    if self.nodes[ni as usize].closed {
                        continue;
                    }
                    self.nodes[ni as usize].closed = true;
                    self.expanded += 1.0;
                    if self.expanded % self.e.o.slice == 0.0 {
                        self.pending = Some(ni);
                        return Some(self.expanded);
                    }
                    ni
                }
            };
            let n = self.nodes[ni as usize];
            if self.goal_is(&n) {
                self.finish(ni, false);
                return None;
            }
            let sc = self.score(n.x, n.y, n.z);
            if sc < self.best_score {
                self.best = ni;
                self.best_score = sc;
            }
            self.moves(ni as usize, &mut out);
            for m in out.iter() {
                let o = self.e.o;
                if ((m.x - self.start.x).abs() as f64) > o.radius
                    || ((m.z - self.start.z).abs() as f64) > o.radius
                {
                    continue;
                }
                let pc = n.pc + u32::from(m.place.is_some());
                if m.place.is_some() && o.blocks.is_finite() && pc as f64 > o.blocks {
                    continue;
                }
                if self.e.bkind(m.x, m.y, m.z) == K::Unknown
                    || self.e.bkind(m.x, m.y + 1, m.z) == K::Unknown
                {
                    continue;
                }
                let g = n.g + m.cost;
                let k = cell(m.x, m.y, m.z);
                if let Some(&old) = self.seen.get(&k) {
                    let old = &self.nodes[old as usize];
                    if old.closed || old.g <= g {
                        continue;
                    }
                }
                let f = g + o.weight * self.goal.h(m.x, m.y, m.z);
                let idx = self.nodes.len() as u32;
                let dig_at = self.digs.len() as u32;
                self.digs.extend_from_slice(&m.dig[..m.nd]);
                self.nodes.push(Node {
                    x: m.x,
                    y: m.y,
                    z: m.z,
                    kind: m.kind,
                    mv: m.mv,
                    g,
                    parent: ni,
                    placed: m.placed,
                    closed: false,
                    pc,
                    dig_at,
                    dig_n: m.nd as u8,
                    place: m.place,
                });
                self.seen.insert(k, idx);
                self.open.push((f, idx));
            }
        }
    }

    fn finish(&mut self, from: u32, partial: bool) {
        let mut path = Vec::new();
        let mut i = from;
        while i != NONE {
            let n = &self.nodes[i as usize];
            let dig = self.digs[n.dig_at as usize..n.dig_at as usize + n.dig_n as usize].to_vec();
            path.push(PathNode {
                x: n.x,
                y: n.y,
                z: n.z,
                kind: n.kind,
                mv: n.mv,
                placed: n.placed,
                g: round(n.g * 10.0) / 10.0,
                dig,
                place: n.place,
            });
            i = n.parent;
        }
        path.reverse();
        self.result = Some(Found {
            path,
            partial,
            expanded: self.expanded,
        });
    }

    /// Is the avoidFloor rule answering this slice (world.js: `bot.__avoidFloor` set)? Off, it is not asked at all.
    pub fn avoid_now(&mut self, on: bool) {
        self.e.o.has_avoid = self.avoid_rule && on;
    }

    /// Run to the end (the synchronous `search`).
    pub fn run(&mut self) -> &Found {
        while self.step().is_some() {}
        self.result.as_ref().expect("finished")
    }
}

#[cfg(target_arch = "wasm32")]
mod wasm {
    use super::*;
    use crate::abi::{fail, slice, table, with_out, HostRules, HostWorld, Slots};
    use std::cell::RefCell;

    type S = Search<HostWorld, HostRules>;
    thread_local! {
        // a search is taken out of its slot while it runs: an exception from a host callback unwinds through Rust without dropping a RefCell guard
        static SEARCHES: RefCell<Slots<Option<Box<S>>>> = RefCell::new(Slots::default());
    }

    const P_LEN: usize = 22;

    /// Open a search. `p`: table, world, rules ctx, flag bits, maxNodes, slice, radius, weight, blocks (Infinity: unlimited), maxDrop, start x y z placed ground,
    /// goal type (0 cell, 1 surface), tx (surface: S), ty (NaN: none), tz, near, nearY, score y0 (NaN: the goal's own estimate). Flag bits: src/nav/rust.js `FLAGS`.
    /// Returns the handle (> 0), 0 when the start is no node, < 0 on an error.
    ///
    /// # Safety
    /// `p` from `alloc`, `n` f64s.
    #[no_mangle]
    pub unsafe extern "C" fn nav_open(p: *const f64, n: usize) -> i32 {
        let p = slice(p, n);
        if p.len() != P_LEN {
            return fail(-1, "nav_open: parameter count");
        }
        let Some(t) = table(p[0] as u32) else {
            return fail(-2, "nav_open: no such table");
        };
        let f = p[3] as u32;
        let o = Opts {
            no_dig: f & 1 != 0,
            no_place: f & 2 != 0,
            has_dig: f & 4 != 0,
            has_protect: f & 8 != 0,
            has_keep: f & 16 != 0,
            has_temp: f & 32 != 0,
            has_avoid: f & 64 != 0,
            foreign_floor: f & 128 != 0,
            no_vines: f & 256 != 0,
            max_nodes: p[4],
            slice: p[5],
            radius: p[6],
            weight: p[7],
            blocks: p[8],
            max_drop: p[9] as i32,
            water: false,
        };
        let start = Start {
            x: p[10] as i32,
            y: p[11] as i32,
            z: p[12] as i32,
            placed: p[13] != 0.0,
            ground: p[14] != 0.0,
        };
        let goal = if p[15] == 0.0 {
            Goal::Cell {
                tx: p[16],
                ty: if p[17].is_nan() { None } else { Some(p[17]) },
                tz: p[18],
                near: p[19],
                near_y: p[20],
            }
        } else {
            Goal::Surface { s: p[16] }
        };
        let y0 = if p[21].is_nan() { None } else { Some(p[21]) };
        match S::new(
            HostWorld(p[1] as u32),
            HostRules(p[2] as u32),
            t,
            o,
            goal,
            y0,
            start,
        ) {
            None => 0,
            Some(s) => SEARCHES.with(|c| c.borrow_mut().put(Some(Box::new(s)))) as i32,
        }
    }

    /// Run one slice (`avoid`: `bot.__avoidFloor` is set now): the expansions so far when the search yields, 0 when it ended (read it with `nav_result`).
    #[no_mangle]
    pub extern "C" fn nav_step(h: u32, avoid: i32) -> i32 {
        let taken = SEARCHES.with(|c| c.borrow_mut().get_mut(h).and_then(|s| s.take()));
        let Some(mut s) = taken else {
            return fail(-1, "nav_step: no such search");
        };
        s.avoid_now(avoid != 0);
        let r = s.step();
        SEARCHES.with(|c| {
            if let Some(slot) = c.borrow_mut().get_mut(h) {
                *slot = Some(s);
            }
        });
        match r {
            Some(e) => e as i32,
            None => 0,
        }
    }

    /// The finished search's result in the out buffer: partial, expanded, node count, then per node
    /// x y z kind move placed g (rounded) ndig [dig x y z]* hasPlace [x y z].
    #[no_mangle]
    pub extern "C" fn nav_result(h: u32) -> i32 {
        SEARCHES.with(|c| {
            let c = c.borrow();
            let Some(Some(s)) = c.get(h) else {
                return fail(-1, "nav_result: no such search");
            };
            let Some(f) = s.found() else {
                return fail(-2, "nav_result: not finished");
            };
            with_out(|o| {
                o.push(f64::from(u8::from(f.partial)));
                o.push(f.expanded);
                o.push(f.path.len() as f64);
                for n in &f.path {
                    o.extend_from_slice(&[
                        n.x as f64,
                        n.y as f64,
                        n.z as f64,
                        n.kind as u8 as f64,
                        n.mv as u8 as f64,
                        f64::from(u8::from(n.placed)),
                        n.g,
                        n.dig.len() as f64,
                    ]);
                    for d in &n.dig {
                        o.extend_from_slice(&[d[0] as f64, d[1] as f64, d[2] as f64]);
                    }
                    match n.place {
                        Some(p) => {
                            o.extend_from_slice(&[1.0, p[0] as f64, p[1] as f64, p[2] as f64])
                        }
                        None => o.push(0.0),
                    }
                }
            });
            0
        })
    }

    #[no_mangle]
    pub extern "C" fn nav_close(h: u32) {
        SEARCHES.with(|c| c.borrow_mut().take(h));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jsmath::hypot2;
    use crate::world::Grid;

    const AIR: u32 = 0;
    const STONE: u32 = 1;
    const WATER: u32 = 2;
    const LADDER: u32 = 4;
    const SAND: u32 = 5;
    const SLAB: u32 = 6;
    const VINE: u32 = 7;
    const LEAVES_AIR: u32 = 8;

    fn table() -> Arc<Table> {
        let k = |c: u64| c << 40;
        Arc::new(Table::from_rows(&[
            (k(1), vec![], vec![]),
            (k(2), vec![], vec![]),
            (k(3), vec![], vec![]),
            (k(6), vec![], vec![]),
            (k(4), vec![], vec![]),
            (k(2) | NAV_FALLING, vec![], vec![]),
            (k(0), vec![], vec![]),
            (k(7), vec![], vec![]),
            (k(1) | NAV_NOSKY, vec![], vec![]),
        ]))
    }

    struct Pack(bool);
    impl Rules for Pack {
        fn rule(&mut self, kind: u32, _: i32, _: i32, _: i32) -> f64 {
            if kind == R_DIG && self.0 {
                0.75
            } else {
                0.0
            }
        }
    }

    fn ground() -> Grid {
        let mut g = Grid {
            fill: AIR,
            ..Grid::default()
        };
        for x in -50..=50 {
            for z in -50..=50 {
                for y in 55..=63 {
                    g.set(x, y, z, STONE);
                }
            }
        }
        g
    }
    fn fill(g: &mut Grid, a: C3, b: C3, s: u32) {
        for x in a[0]..=b[0] {
            for y in a[1]..=b[1] {
                for z in a[2]..=b[2] {
                    g.set(x, y, z, s);
                }
            }
        }
    }
    fn opts(dig: bool) -> Opts {
        Opts {
            has_dig: dig,
            max_nodes: 16000.0,
            slice: 700.0,
            radius: 96.0,
            weight: 1.5,
            blocks: f64::INFINITY,
            max_drop: 3,
            ..Opts::default()
        }
    }
    fn cellg(x: i32, y: i32, z: i32) -> Goal {
        Goal::Cell {
            tx: x as f64,
            ty: Some(y as f64),
            tz: z as f64,
            near: 1.0,
            near_y: 1.0,
        }
    }
    fn start(x: i32, y: i32, z: i32) -> Start {
        Start {
            x,
            y,
            z,
            placed: false,
            ground: false,
        }
    }
    fn mk(g: Grid, o: Opts, goal: Goal, st: Start) -> Search<Grid, Pack> {
        Search::new(g, Pack(o.has_dig), table(), o, goal, None, st).unwrap()
    }
    fn go(g: Grid, o: Opts, goal: Goal) -> Found {
        mk(g, o, goal, start(0, 64, 0)).run().clone()
    }
    fn moves_of(f: &Found) -> Vec<M> {
        f.path.iter().skip(1).map(|n| n.mv).collect()
    }

    #[test]
    fn flat_ground_walks() {
        let f = go(ground(), opts(true), cellg(12, 64, 5));
        assert!(!f.partial);
        assert!(moves_of(&f).iter().all(|m| *m == M::Walk));
        let e = f.path.last().unwrap();
        assert!((e.x - 12).abs() <= 1 && (e.z - 5).abs() <= 1);
    }

    #[test]
    fn a_closed_wall_is_dug_not_climbed() {
        let mut g = ground();
        fill(&mut g, [5, 64, -40], [5, 70, 40], STONE);
        let mut o = opts(true);
        o.radius = 30.0;
        let f = go(g, o, cellg(10, 64, 0));
        assert!(!f.partial);
        let m = moves_of(&f);
        assert!(m.contains(&M::Dig));
        assert!(!m.contains(&M::Pillar) && !m.contains(&M::Bridge));
        assert!(f.path.iter().any(|n| !n.dig.is_empty()));
    }

    #[test]
    fn without_a_tool_a_cliff_is_pillared_and_no_place_forbids_it() {
        let mut g = ground();
        fill(&mut g, [1, 64, -40], [40, 68, 40], STONE);
        let mut o = opts(false);
        o.radius = 20.0;
        let f = go(g.clone(), o, cellg(4, 69, 0));
        assert!(!f.partial);
        assert!(moves_of(&f).contains(&M::Pillar));
        assert!(f.path.iter().any(|n| n.place.is_some() && n.placed));
        o.no_place = true;
        o.max_nodes = 3000.0;
        let f = go(g, o, cellg(4, 69, 0));
        assert!(f.partial);
        assert!(!moves_of(&f).contains(&M::Pillar));
    }

    #[test]
    fn no_ground_within_three_is_a_bridge_and_two_is_a_drop() {
        let mut g = Grid {
            fill: AIR,
            ..Grid::default()
        };
        for x in -50..=50 {
            for z in -50..=50 {
                if x <= 0 || x >= 6 {
                    g.set(x, 63, z, STONE);
                }
            }
        }
        let mut o = opts(false);
        o.radius = 20.0;
        let f = go(g.clone(), o, cellg(8, 64, 0));
        assert!(!f.partial);
        assert!(moves_of(&f).contains(&M::Bridge));
        for x in 1..=5 {
            for z in -50..=50 {
                g.set(x, 61, z, STONE);
            }
        }
        let f = go(g, o, cellg(8, 64, 0));
        assert!(!f.partial);
        assert!(!moves_of(&f).contains(&M::Bridge));
    }

    #[test]
    fn nothing_is_dug_beside_a_fluid() {
        let mut g = ground();
        fill(&mut g, [5, 64, -40], [5, 70, 40], STONE);
        fill(&mut g, [6, 64, -40], [6, 70, 40], WATER);
        let mut o = opts(true);
        o.radius = 30.0;
        o.max_nodes = 3000.0;
        let f = go(g, o, cellg(10, 64, 0));
        assert!(f.partial);
        assert!(f.path.iter().all(|n| n.dig.is_empty()));
    }

    #[test]
    fn surface_from_a_cave() {
        let mut g = Grid {
            fill: AIR,
            ..Grid::default()
        };
        fill(&mut g, [-60, 0, -60], [60, 80, 60], STONE);
        fill(&mut g, [-3, 40, -3], [3, 42, 3], AIR);
        let mut o = opts(true);
        o.max_nodes = 30000.0;
        let mut s = mk(g, o, Goal::Surface { s: 81.0 }, start(0, 40, 0));
        let f = s.run();
        assert!(!f.partial);
        let e = f.path.last().unwrap();
        assert!(e.y >= 80 && e.kind == NK::Stand);
        assert!(!f.path.iter().any(|n| n.mv == M::Bridge));
    }

    #[test]
    fn sky_is_blocked_by_leaves_and_water() {
        let mut g = Grid {
            fill: AIR,
            ..Grid::default()
        };
        g.set(0, 70, 0, LEAVES_AIR);
        g.set(1, 70, 0, WATER);
        g.loaded = Some((-5, 0, -5, 5, 100, 5));
        let st = Start {
            ground: true,
            ..start(0, 64, 0)
        };
        let mut s = mk(g, opts(false), Goal::Surface { s: 0.0 }, st);
        assert!(!s.e.sees_sky(0, 64, 0));
        assert!(!s.e.sees_sky(1, 64, 0));
        assert!(
            s.e.sees_sky(2, 64, 0),
            "the unloaded top of the column is open"
        );
    }

    #[test]
    fn slices_give_the_same_result_as_one_run() {
        let mut g = ground();
        fill(&mut g, [5, 64, -40], [5, 70, 40], STONE);
        let mut o = opts(true);
        o.radius = 30.0;
        let a = go(g.clone(), o, cellg(10, 64, 0));
        o.slice = 7.0;
        let mut s = mk(g, o, cellg(10, 64, 0), start(0, 64, 0));
        let mut yields = 0;
        while s.step().is_some() {
            yields += 1;
        }
        assert!(yields > 3);
        let b = s.found().unwrap();
        assert_eq!(a.path, b.path);
        assert_eq!(a.expanded, b.expanded);
    }

    #[test]
    fn a_parked_search_is_send_and_its_next_slice_reads_the_world_it_is_given() {
        fn send<T: Send + 'static>(_: &T) {}
        let mut g = ground();
        fill(&mut g, [5, 64, -40], [5, 70, 40], STONE);
        let mut o = opts(true);
        o.radius = 30.0;
        let a = go(g.clone(), o, cellg(10, 64, 0));
        o.slice = 7.0;
        // parked after every slice and resumed with the same world: the one-run result
        let mut s = mk(g.clone(), o, cellg(10, 64, 0), start(0, 64, 0));
        let mut slices = 0;
        let b = loop {
            let y = s.step();
            let (p, _, _) = s.park();
            send(&p);
            if y.is_none() {
                break p.found().cloned().unwrap();
            }
            slices += 1;
            s = p.resume(g.clone(), Pack(o.has_dig));
        };
        assert!(slices > 3);
        assert_eq!(a.path, b.path);
        assert_eq!(a.expanded, b.expanded);
        // a world changed between slices: the next slice reads the new cell, the rules' memo of the slice is gone
        let mut s = mk(g.clone(), o, cellg(10, 64, 0), start(0, 64, 0));
        assert!(s.step().is_some());
        assert_eq!(s.e.bkind(5, 64, 0), K::Solid);
        let (p, _, _) = s.park();
        let mut g2 = g.clone();
        g2.set(5, 64, 0, AIR);
        let mut s = p.resume(g2, Pack(o.has_dig));
        assert!(s.step().is_some());
        assert_eq!(s.e.bkind(5, 64, 0), K::Air);
    }

    #[test]
    fn ladders_vines_and_the_no_vines_switch() {
        let mut g = ground();
        fill(&mut g, [3, 64, 0], [3, 70, 0], LADDER);
        fill(&mut g, [3, 64, 1], [3, 70, 1], STONE);
        let o = opts(false);
        let f = go(g.clone(), o, cellg(3, 70, 0));
        assert!(!f.partial);
        assert!(moves_of(&f).contains(&M::Climb));
        fill(&mut g, [3, 64, 0], [3, 70, 0], VINE);
        let mut s = mk(g, o, cellg(3, 70, 0), start(0, 64, 0));
        assert!(s.e.kind(3, 66, 0) == K::Climb);
        s.e.o.no_vines = true;
        s.e.w.clear();
        assert!(s.e.kind(3, 66, 0) == K::Air);
    }

    #[test]
    fn falling_blocks_above_a_dig_cost_more_and_a_partial_floor_has_only_down() {
        let mut g = ground();
        let mut s = mk(g.clone(), opts(true), cellg(0, 64, 0), start(0, 64, 0));
        let plain = s.e.dig_cost(4, 63, 4).unwrap();
        g.set(4, 64, 4, SAND);
        let mut s = mk(g.clone(), opts(true), cellg(0, 64, 0), start(0, 64, 0));
        assert_eq!(s.e.dig_cost(4, 63, 4).unwrap(), plain + 4.0);
        g.set(0, 63, 0, SLAB);
        let st = Start {
            ground: true,
            ..start(0, 64, 0)
        };
        let mut s = mk(g, opts(false), cellg(9, 64, 0), st);
        let mut out = Vec::new();
        s.moves(0, &mut out);
        assert!(out
            .iter()
            .all(|m| m.mv == M::Digdown || m.mv == M::Climb || m.mv == M::Swim));
    }

    #[test]
    fn hypot_and_round_follow_js() {
        assert_eq!(hypot2(3.0, 4.0), 5.0);
        assert_eq!(hypot2(0.0, 0.0), 0.0);
        assert_eq!(hypot2(-5.0, 0.0), 5.0);
        assert!((hypot2(1.0, 1.0) - 2f64.sqrt()).abs() < 1e-15);
        assert_eq!(round(2.5), 3.0);
        assert_eq!(round(-2.5), -2.0);
        assert_eq!(round(0.49999999999999994), 0.0);
    }

    #[test]
    fn heap_pops_in_order() {
        let mut h = Heap::default();
        for (i, f) in [5.0, 1.0, 3.0, 1.0, 4.0, 1.0, 2.0].iter().enumerate() {
            h.push((*f, i as u32));
        }
        let mut fs = Vec::new();
        while !h.a.is_empty() {
            fs.push(h.pop().0);
        }
        assert_eq!(fs, vec![1.0, 1.0, 1.0, 2.0, 3.0, 4.0, 5.0]);
    }
}

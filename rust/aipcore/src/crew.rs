//! The crew's path calculator: src/build/move.js `plan0` with the parts of its `View` the search uses (TASK-086 stage 1).
//!
//! A literal port: the same moves in the same order, the same costs added in the same order, the heap's sift code as in JS, so a
//! search gives the same path, the same `plan.last` (best, placed, closest, all) as the JS oracle (tests/test_core_crew_pure.js).
//! The block-name rules come as flag bits from move.js's own regexes (its contributor to src/core/table.js); the build job's rules
//! are host rules ([`rule`]). The search is resumable: [`Search::run`] returns at the same node counts where JS yields to the event
//! loop, so the caller keeps budgetMs, the 25 ms slices and the pause accounting.
//!
//! Memos: what a JS View keeps for its life (diggable, deadly, nearLava, the cells it read) is kept for the search; the caller's
//! other rules are kept for one slice only: no other JS runs inside a slice, so the job's ledger, the bot's position and its pack
//! cannot change in it (only a rule's own Date.now() expiry can, by microseconds). The goal is asked at every pop, as in JS.

use crate::flags::*;
use crate::fx::{cell, FxMap};
use crate::table::Table;
use crate::world::{Cached, Gone, Rules, World};
use std::sync::Arc;

/// Rule kinds (host_rule): answers of the JS side, numbers (booleans 0/1).
pub mod rule {
    pub const CAN_DIG: u32 = 1; //      rules.canDig (JS View.digC)
    pub const OWN_TEMP: u32 = 2;
    pub const OCCUPIED: u32 = 3;
    pub const OTHERS_MOVE: u32 = 4;
    pub const COLUMN_BUSY: u32 = 5; //  (x, _, z)
    pub const BUILD_BLOCK: u32 = 6;
    pub const TEMP_COST: u32 = 7; //    a number; not finite: never
    pub const NO_PILLAR: u32 = 8;
    pub const NO_TEMP: u32 = 9;
    pub const DOOMED: u32 = 10;
    pub const OTHERS_TEMP: u32 = 11;
    pub const GOAL: u32 = 12;
    pub const DIG_TICKS: u32 = 13; //   (state id, 0, 0): with the bot's tools
    pub const LAVA_REGION: u32 = 14; // (rx, ry, rz): the bot's 5 s region cache (move.js lavaRegion)
    pub const NO_BRIDGE: u32 = 15; //   15..18: noBridge(x, y, z, x + dx, z + dz) for H[0..4]
}

/// JS COST.
const WALK: f64 = 4.6;
const DIAG: f64 = 6.5;
const UP: f64 = 9.0;
const DROP: f64 = 5.0;
const PILLAR: f64 = 14.0;
const BRIDGE: f64 = 40.0;
const TEMP: f64 = 6.0;
const SWIM: f64 = 8.0;
/// one cell up or down inside scaffolding (jump rises ~0.2 a tick, sneak sinks ~0.15)
const CLIMB: f64 = 7.0;
pub const LEAN_DEPTH: f64 = 4.0;

const H: [(i32, i32); 8] = [
    (1, 0),
    (-1, 0),
    (0, 1),
    (0, -1),
    (1, 1),
    (1, -1),
    (-1, 1),
    (-1, -1),
];
const NONE: u32 = u32::MAX;

/// What a cell is to a body (View.kind); `Other` is an overlay value that is none of the named ones.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Free = 1,
    Solid = 2,
    Avoid = 3,
    Water = 4,
    Unknown = 5,
    Other = 6,
}
impl Kind {
    pub fn from_code(c: f64) -> Kind {
        match c as i32 {
            1 => Kind::Free,
            2 => Kind::Solid,
            3 => Kind::Avoid,
            4 => Kind::Water,
            5 => Kind::Unknown,
            _ => Kind::Other,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Move {
    Start = 0,
    Walk,
    Up,
    Drop,
    Swim,
    Bridge,
    Pillar,
    Down,
    Sink,
    /// up or down one cell inside a scaffolding column, or into one from the side (Params.climb only)
    Climb,
}

/// leaveColumn: may a move from the top of its own column `col` high leave it: Some(false) 'go', Some(true) 'last', None never.
pub fn leave_column(col: i32, mv: Move, orth: bool, level: bool, depth: f64) -> Option<bool> {
    if col == 0 {
        return Some(false);
    }
    let c = col as f64;
    match mv {
        Move::Walk | Move::Bridge if orth && level => Some(c > depth),
        Move::Walk if !orth => (col <= 1).then_some(false),
        Move::Up => (col <= 1).then_some(false),
        Move::Drop | Move::Swim => (col <= 2).then_some(false),
        _ => None,
    }
}

#[inline]
fn truthy(v: f64) -> bool {
    v != 0.0 && !v.is_nan()
}

/// The world as movement sees it (move.js View): a cell's kind with the overlay, standing, placing, lava, falls, digging.
pub struct View<W, R> {
    tbl: Arc<Table>,
    world: Cached<W>,
    pub rules: R,
    mask: u32,
    over: FxMap<u64, Kind>,
    dig: FxMap<u64, bool>,
    dead: FxMap<u64, bool>,
    lava: FxMap<u64, bool>,
    memo: FxMap<(u32, u64), f64>,
}

impl<W, R> View<W, R> {
    /// The same view over another world and rules (a sliced search's next slice): what the JS View keeps for its life (the cells it
    /// read, diggable, deadly, nearLava) stays; the per-slice rule memo goes at the slice's start ([`Search::run`]).
    fn swap<W2, R2>(self, w: W2, r: R2) -> (View<W2, R2>, W, R) {
        let View {
            tbl,
            world,
            rules,
            mask,
            over,
            dig,
            dead,
            lava,
            memo,
        } = self;
        let (world, old_w) = world.swap(w);
        (
            View {
                tbl,
                world,
                rules: r,
                mask,
                over,
                dig,
                dead,
                lava,
                memo,
            },
            old_w,
            rules,
        )
    }
}

impl<W: World, R: Rules> View<W, R> {
    /// `mask`: bit k set when rule kind k exists on the JS side (an absent rule answers 0 without a call).
    pub fn new(tbl: Arc<Table>, world: W, rules: R, mask: u32, over: FxMap<u64, Kind>) -> Self {
        View {
            tbl,
            world: Cached::new(world),
            rules,
            mask,
            over,
            dig: FxMap::default(),
            dead: FxMap::default(),
            lava: FxMap::default(),
            memo: FxMap::default(),
        }
    }
    #[inline]
    fn state(&mut self, x: i32, y: i32, z: i32) -> Option<u32> {
        self.world.state(x, y, z)
    }
    #[inline]
    fn flags(&mut self, x: i32, y: i32, z: i32) -> Option<u64> {
        let s = self.state(x, y, z)?;
        Some(self.tbl.flags(s))
    }
    /// A rule's answer: absent 0; the goal every time; the others once per slice.
    fn rule(&mut self, k: u32, x: i32, y: i32, z: i32) -> f64 {
        if self.mask & (1 << k) == 0 {
            return 0.0;
        }
        if k == rule::GOAL {
            return self.rules.rule(k, x, y, z);
        }
        let key = (k, cell(x, y, z));
        if let Some(&v) = self.memo.get(&key) {
            return v;
        }
        let v = self.rules.rule(k, x, y, z);
        self.memo.insert(key, v);
        v
    }
    #[inline]
    fn is(&mut self, k: u32, x: i32, y: i32, z: i32) -> bool {
        truthy(self.rule(k, x, y, z))
    }
    /// A new slice: the per-slice memo goes.
    pub fn new_slice(&mut self) {
        self.memo.clear();
    }

    pub fn kind(&mut self, x: i32, y: i32, z: i32) -> Kind {
        if let Some(&o) = self.over.get(&cell(x, y, z)) {
            return o;
        }
        let Some(f) = self.flags(x, y, z) else {
            return Kind::Unknown;
        };
        if f & CREW_AVOID_IN != 0 {
            Kind::Avoid
        } else if f & (CREW_CLIMB | CREW_POWDER) != 0 {
            Kind::Solid
        } else if f & CREW_FALLING != 0 {
            Kind::Avoid
        } else if f & EMPTY_BOX != 0 {
            if f & WATER != 0 {
                Kind::Water
            } else {
                Kind::Free
            }
        } else {
            Kind::Solid
        }
    }
    /// A scaffolding block (the physics kind of its state): climbable from inside, a floor from above.
    pub fn scaf(&mut self, x: i32, y: i32, z: i32) -> bool {
        if self.over.contains_key(&cell(x, y, z)) {
            return false;
        }
        let Some(s) = self.state(x, y, z) else {
            return false;
        };
        let p1 = self.tbl.num(s, crate::flags::N_PHYS1);
        p1.is_finite() && p1 > 0.0 && (p1 as u64) & 15 == crate::physics::view::K_SCAFFOLD as u64
    }
    pub fn free(&mut self, x: i32, y: i32, z: i32) -> bool {
        matches!(self.kind(x, y, z), Kind::Free | Kind::Water)
    }
    pub fn placeable(&mut self, x: i32, y: i32, z: i32) -> bool {
        if self.is(rule::NO_TEMP, x, y, z) {
            return false;
        }
        if let Some(&o) = self.over.get(&cell(x, y, z)) {
            return o == Kind::Free;
        }
        self.flags(x, y, z).is_some_and(|f| f & CREW_PLACEABLE != 0)
    }
    pub fn fits(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.free(x, y, z) && self.free(x, y + 1, z)
    }
    pub fn stands(&mut self, x: i32, y: i32, z: i32) -> bool {
        if let Some(&o) = self.over.get(&cell(x, y, z)) {
            return o == Kind::Solid;
        }
        if self.is(rule::DOOMED, x, y, z) {
            return false;
        }
        self.flags(x, y, z).is_some_and(|f| f & CREW_STANDS != 0)
    }
    pub fn partial_top(&mut self, x: i32, y: i32, z: i32) -> Option<f64> {
        if self.stands(x, y, z) {
            return None;
        }
        let s = self.state(x, y, z)?;
        let t = self.tbl.num(s, N_CREW0);
        (t > 0.0).then_some(t)
    }
    /// The block under is a full cube (P.full of the raw block).
    fn full(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.flags(x, y, z).is_some_and(|f| f & FULL_CUBE != 0)
    }
    pub fn near_lava(&mut self, x: i32, y: i32, z: i32) -> bool {
        let k = cell(x, y, z);
        if let Some(&v) = self.lava.get(&k) {
            return v;
        }
        let v =
            self.lava_regions(x - 2, y - 2, z - 2, x + 2, y + 3, z + 2) && self.lava_scan(x, y, z);
        self.lava.insert(k, v);
        v
    }
    fn lava_scan(&mut self, x: i32, y: i32, z: i32) -> bool {
        for dy in -2..=3 {
            for dx in -2i32..=2 {
                for dz in -2i32..=2 {
                    if dx.abs() + dz.abs() > 2 || (dy < 0 && (dx != 0 || dz != 0)) {
                        continue;
                    }
                    let Some(f) = self.flags(x + dx, y + dy, z + dz) else {
                        continue;
                    };
                    if f & LAVA != 0 && self.sealed(x + dx, y + dy, z + dz) {
                        continue;
                    }
                    if f & LAVA != 0
                        || (f & CREW_FIRE != 0 && dx == 0 && dz == 0 && (-1..=1).contains(&dy))
                    {
                        return true;
                    }
                }
            }
        }
        false
    }
    fn lava_regions(&mut self, x0: i32, y0: i32, z0: i32, x1: i32, y1: i32, z1: i32) -> bool {
        const R: i32 = 8;
        for rx in x0.div_euclid(R)..=x1.div_euclid(R) {
            for ry in y0.div_euclid(R)..=y1.div_euclid(R) {
                for rz in z0.div_euclid(R)..=z1.div_euclid(R) {
                    if self.is(rule::LAVA_REGION, rx, ry, rz) {
                        return true;
                    }
                }
            }
        }
        false
    }
    fn sealed(&mut self, x: i32, y: i32, z: i32) -> bool {
        for (dx, dy, dz) in [(1, 0, 0), (-1, 0, 0), (0, 0, 1), (0, 0, -1), (0, -1, 0)] {
            match self.flags(x + dx, y + dy, z + dz) {
                Some(f) if f & BLOCK_BOX != 0 && f & (LAVA | WATER) == 0 => {}
                _ => return false,
            }
            if self.over.get(&cell(x + dx, y + dy, z + dz)) == Some(&Kind::Free) {
                return false;
            }
        }
        true
    }
    pub fn deadly(&mut self, x: i32, y: i32, z: i32) -> bool {
        let k = cell(x, y, z);
        if let Some(&v) = self.dead.get(&k) {
            return v;
        }
        let mut v = true;
        for d in 0..=64 {
            let Some(f) = self.flags(x, y - d, z) else {
                break;
            };
            if f & LAVA != 0 {
                break;
            }
            if f & WATER != 0 {
                v = false;
                break;
            }
            if f & BLOCK_BOX != 0 {
                v = d > 20;
                break;
            }
        }
        self.dead.insert(k, v);
        v
    }
    pub fn diggable(&mut self, x: i32, y: i32, z: i32) -> bool {
        if self.kind(x, y, z) != Kind::Solid {
            return false;
        }
        let k = cell(x, y, z);
        if let Some(&v) = self.dig.get(&k) {
            return v;
        }
        // (JS: `!!b && canDig(...)`: an unloaded cell is never solid, so b is always there)
        let v = truthy(self.rules.rule(rule::CAN_DIG, x, y, z));
        self.dig.insert(k, v);
        v
    }
    pub fn dig_ticks(&mut self, x: i32, y: i32, z: i32) -> f64 {
        match self.state(x, y, z) {
            None => f64::INFINITY,
            Some(s) => self.rule(rule::DIG_TICKS, s as i32, 0, 0),
        }
    }
}

/// edgeDrop: a horizontal neighbour free for `k` cells under the feet.
fn edge_drop<W: World, R: Rules>(v: &mut View<W, R>, x: i32, y: i32, z: i32, k: i32) -> bool {
    for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
        let mut j = 1;
        while j <= k && v.free(x + dx, y - j, z + dz) {
            j += 1;
        }
        if j > k {
            return true;
        }
    }
    false
}

/// A search's options (plan0's destructured `o`).
#[derive(Clone, Debug)]
pub struct Params {
    pub start: [i32; 3],
    pub h: [i32; 3],
    pub max_nodes: f64,
    pub temps: f64,
    pub bx: Option<[f64; 6]>,
    pub lava_cost: f64,
    pub max_drop: f64,
    pub flood: bool,
    pub lean_depth: f64,
    /// scaffolding is climbed (Move::Climb): a body may stand inside a column on the stable top of the block below, go up and down it and
    /// walk in and out of it; off, scaffolding is only a floor (the JS search)
    pub climb: bool,
}

#[derive(Clone, Debug)]
pub struct Node {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub g: f64,
    pub f: f64,
    pub t: i32,
    pub p: u32,
    pub mv: Move,
    pub col: i32,
    pub off: bool,
    pub temp_only: bool,
    pub dig: Option<Vec<[i32; 3]>>,
    pub place: Option<[i32; 3]>,
    pub sink: Option<[i32; 3]>,
}

/// One key of `best` (insertion ordered, as a JS Map): cell, the '|o' flag, its cost and temporary blocks, its node (flood).
#[derive(Clone, Debug)]
pub struct Entry {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub off: bool,
    pub g: f64,
    pub t: i32,
    pub node: u32,
    pub alive: bool,
    pub placed: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Closest {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub d: f64,
    pub t: i32,
    pub g: f64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Status {
    /// 25 ms of this slice are used: the caller yields (and stops when its budget is spent).
    Yield,
    /// The goal: [`Search::path`] from this node.
    Found(u32),
    /// Searched out (`open` empty) or out of nodes: [`Search::finish`].
    Done,
}

pub struct Search<W, R> {
    pub view: View<W, R>,
    pub p: Params,
    w: f64,
    pub arena: Vec<Node>,
    heap: Vec<(f64, u32)>,
    best: FxMap<(u64, bool), u32>,
    pub entries: Vec<Entry>,
    col_memo: FxMap<u64, i32>,
    pub n: u64,
    pub closest: Option<Closest>,
    pending: bool,
    pub nodes_order: Vec<u32>,
}

/// A crew search between two slices: no world, no rules (`Send`, no borrow); see [`Search::park`].
pub type Parked = Search<Gone, Gone>;

impl<W, R> Search<W, R> {
    fn swap<W2, R2>(self, w: W2, r: R2) -> (Search<W2, R2>, W, R) {
        let Search {
            view,
            p,
            w: weight,
            arena,
            heap,
            best,
            entries,
            col_memo,
            n,
            closest,
            pending,
            nodes_order,
        } = self;
        let (view, old_w, old_r) = view.swap(w, r);
        (
            Search {
                view,
                p,
                w: weight,
                arena,
                heap,
                best,
                entries,
                col_memo,
                n,
                closest,
                pending,
                nodes_order,
            },
            old_w,
            old_r,
        )
    }
    /// Takes the world and the rules out between two slices (a caller that awaits there): what the view keeps for its life stays.
    pub fn park(self) -> (Parked, W, R) {
        self.swap(Gone, Gone)
    }
}

impl Parked {
    /// The next slice reads `world` and asks `rules`.
    pub fn resume<W: World, R: Rules>(self, world: W, rules: R) -> Search<W, R> {
        self.swap(world, rules).0
    }
}

impl<W: World, R: Rules> Search<W, R> {
    pub fn new(mut view: View<W, R>, p: Params) -> Self {
        let [hx, hy, hz] = p.h;
        let air = p.temps > 0.0 && !view.stands(hx, hy - 1, hz) && view.free(hx, hy - 1, hz);
        let rock = !view.fits(hx, hy, hz);
        let w = if air || rock { 2.5 } else { 1.3 };
        let mut s = Search {
            view,
            p,
            w,
            arena: Vec::new(),
            heap: Vec::new(),
            best: FxMap::default(),
            entries: Vec::new(),
            col_memo: FxMap::default(),
            n: 0,
            closest: None,
            pending: false,
            nodes_order: Vec::new(),
        };
        let [sx, sy, sz] = s.p.start;
        let col0 = s.own_col(sx, sy - 1, sz);
        let f = s.hh(sx, sy, sz);
        s.arena.push(Node {
            x: sx,
            y: sy,
            z: sz,
            g: 0.0,
            f,
            t: 0,
            p: NONE,
            mv: Move::Start,
            col: col0,
            off: false,
            temp_only: false,
            dig: None,
            place: None,
            sink: None,
        });
        s.push(0);
        s.set_best(sx, sy, sz, false, 0.0, 0, false);
        s
    }

    fn hh(&self, x: i32, y: i32, z: i32) -> f64 {
        if self.p.flood {
            return 0.0;
        }
        let (hx, hy, hz) = (self.p.h[0] as f64, self.p.h[1] as f64, self.p.h[2] as f64);
        let (x, y, z) = (x as f64, y as f64, z as f64);
        let climb = if self.p.temps > 0.0 {
            PILLAR + TEMP
        } else {
            UP
        };
        let v = if hy > y {
            (hy - y) * climb * 0.9
        } else {
            (y - hy) * DROP * 0.5
        };
        self.w * (((x - hx).abs() + (z - hz).abs()) * WALK * 0.9 + v)
    }

    fn own_col(&mut self, x: i32, y: i32, z: i32) -> i32 {
        if self.view.mask & (1 << rule::OWN_TEMP) == 0 {
            return 0;
        }
        let k = cell(x, y, z);
        if let Some(&n) = self.col_memo.get(&k) {
            return n;
        }
        let mut n = 0;
        while n < 64 && self.view.is(rule::OWN_TEMP, x, y - n, z) {
            n += 1;
        }
        self.col_memo.insert(k, n);
        n
    }

    // ---- the heap (move.js Heap, sift code literally)
    fn push(&mut self, i: u32) {
        let nf = self.arena[i as usize].f;
        let a = &mut self.heap;
        a.push((nf, i));
        let mut j = a.len() - 1;
        while j > 0 {
            let p = (j - 1) >> 1;
            if a[p].0 <= nf {
                break;
            }
            a[j] = a[p];
            j = p;
        }
        a[j] = (nf, i);
    }
    fn pop(&mut self) -> u32 {
        let a = &mut self.heap;
        let top = a[0];
        let last = a.pop().unwrap_or(top);
        if !a.is_empty() {
            let mut i = 0;
            loop {
                let (l, r) = (2 * i + 1, 2 * i + 2);
                let mut m = i;
                if l < a.len() && a[l].0 < (if m == i { last.0 } else { a[m].0 }) {
                    m = l;
                }
                if r < a.len() && a[r].0 < (if m == i { last.0 } else { a[m].0 }) {
                    m = r;
                }
                if m == i {
                    break;
                }
                a[i] = a[m];
                i = m;
            }
            a[i] = last;
        }
        top.1
    }

    fn best_of(&self, x: i32, y: i32, z: i32, off: bool) -> f64 {
        match self.best.get(&(cell(x, y, z), off)) {
            Some(&i) => self.entries[i as usize].g,
            None => f64::INFINITY,
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn set_best(&mut self, x: i32, y: i32, z: i32, off: bool, g: f64, t: i32, placed: bool) -> u32 {
        let k = (cell(x, y, z), off);
        if let Some(&i) = self.best.get(&k) {
            let e = &mut self.entries[i as usize];
            e.g = g;
            e.t = t;
            e.placed |= placed;
            return i;
        }
        let i = self.entries.len() as u32;
        self.entries.push(Entry {
            x,
            y,
            z,
            off,
            g,
            t,
            node: NONE,
            alive: true,
            placed,
        });
        self.best.insert(k, i);
        i
    }

    /// The cells reached only as a stance off a tall column count as reached under their plain key (JS fold).
    pub fn fold(&mut self) {
        let len = self.entries.len();
        for i in 0..len {
            let e = self.entries[i].clone();
            if !e.alive || !e.off {
                continue;
            }
            self.entries[i].alive = false;
            self.best.remove(&(cell(e.x, e.y, e.z), true));
            let b = self.best.get(&(cell(e.x, e.y, e.z), false)).copied();
            match b {
                None => {
                    let j = self.entries.len() as u32;
                    self.entries.push(Entry {
                        node: NONE,
                        off: false,
                        ..e
                    });
                    self.best.insert((cell(e.x, e.y, e.z), false), j);
                }
                Some(j) if self.entries[j as usize].g > e.g => {
                    let b = &mut self.entries[j as usize];
                    b.g = e.g;
                    if e.placed {
                        b.t = e.t;
                        b.placed = true;
                    }
                }
                _ => {}
            }
        }
    }

    /// Run until the goal, the end, or a yield point (every 32 nodes, `now() - slice_start > 25`), as plan0's loop.
    pub fn run(&mut self, slice_start: f64, now: &mut dyn FnMut() -> f64) -> Status {
        self.view.new_slice();
        loop {
            if !self.pending {
                if self.heap.is_empty() {
                    return Status::Done;
                }
                let go = (self.n as f64) < self.p.max_nodes;
                self.n += 1;
                crate::work::node();
                if !go {
                    return Status::Done;
                }
                if self.n.is_multiple_of(32) && now() - slice_start > 25.0 {
                    self.pending = true;
                    return Status::Yield;
                }
            }
            self.pending = false;
            let ci = self.pop();
            let c = self.arena[ci as usize].clone();
            let [hx, hy, hz] = self.p.h;
            let d = ((c.x - hx) as f64).abs()
                + ((c.y - hy) as f64).abs() * 1.5
                + ((c.z - hz) as f64).abs();
            if self.closest.is_none_or(|q| d < q.d) {
                self.closest = Some(Closest {
                    x: c.x,
                    y: c.y,
                    z: c.z,
                    d,
                    t: c.t,
                    g: c.g,
                });
            }
            if self.view.is(rule::GOAL, c.x, c.y, c.z) {
                return Status::Found(ci);
            }
            if self.best_of(c.x, c.y, c.z, c.off) < c.g || c.off {
                continue;
            }
            self.expand(ci, &c);
        }
    }

    /// The nodes from the start to node `i`.
    pub fn path(&self, i: u32) -> Vec<&Node> {
        let mut out = Vec::new();
        let mut q = i;
        while q != NONE {
            out.push(&self.arena[q as usize]);
            q = self.arena[q as usize].p;
        }
        out.reverse();
        out
    }

    /// Searched out: `true` when cells were left (why 'nodes').
    pub fn left(&self) -> bool {
        !self.heap.is_empty()
    }

    #[allow(clippy::too_many_arguments)]
    fn add(
        &mut self,
        ci: u32,
        c: &Node,
        x: i32,
        y: i32,
        z: i32,
        cost: f64,
        mv: Move,
        place: Option<[i32; 3]>,
        dig: Option<Vec<[i32; 3]>>,
        sink: Option<[i32; 3]>,
    ) {
        if let Some(b) = self.p.bx {
            let (fx, fy, fz) = (x as f64, y as f64, z as f64);
            if !(fx >= b[0] && fx <= b[3] && fy >= b[1] && fy <= b[4] && fz >= b[2] && fz <= b[5]) {
                return;
            }
        }
        let v = &mut self.view;
        let mut extra = 0.0;
        if v.near_lava(x, y, z) {
            if !truthy(self.p.lava_cost) {
                return;
            }
            extra = self.p.lava_cost;
        }
        if v.is(rule::OCCUPIED, x, y, z) || v.is(rule::OCCUPIED, x, y + 1, z) {
            extra += 60.0;
        }
        if v.is(rule::OTHERS_MOVE, x, y - 1, z) {
            return;
        }
        if mv == Move::Pillar && v.is(rule::COLUMN_BUSY, x, 0, z) {
            extra += 40.0;
        }
        if mv == Move::Bridge && v.deadly(x, y - 1, z) {
            extra += BRIDGE;
        }
        let temp_only = mv == Move::Pillar && c.col > 0;
        let own = !temp_only && place.is_some_and(|q| v.is(rule::BUILD_BLOCK, q[0], q[1], q[2]));
        if let Some(q) = place {
            if !own && v.mask & (1 << rule::TEMP_COST) != 0 {
                let tc = v.rule(rule::TEMP_COST, q[0], q[1], q[2]);
                if !tc.is_finite() {
                    return;
                }
                extra += tc;
            }
        }
        let t = c.t + i32::from(place.is_some() && !own);
        if t as f64 > self.p.temps {
            return;
        }
        let (col, off) = match mv {
            Move::Pillar => (if own { 0 } else { c.col + 1 }, false),
            Move::Down => ((c.col - 1).max(0), false),
            Move::Sink => (1, false),
            Move::Climb => (0, false),
            _ => {
                let orth = (x - c.x).abs() + (z - c.z).abs() == 1;
                let Some(last) = leave_column(c.col, mv, orth, y == c.y, self.p.lean_depth) else {
                    return;
                };
                let base = if mv == Move::Bridge && !own { 1 } else { 0 };
                (base + self.own_col(x, y - 1 - base, z), last)
            }
        };
        let g = c.g + cost + extra;
        if g >= self.best_of(x, y, z, off) {
            return;
        }
        let f = g + self.hh(x, y, z);
        let ni = self.arena.len() as u32;
        self.arena.push(Node {
            x,
            y,
            z,
            g,
            f,
            t,
            p: ci,
            mv,
            col,
            off,
            temp_only,
            dig,
            place,
            sink,
        });
        let flood = self.p.flood;
        let e = self.set_best(x, y, z, off, g, t, flood);
        self.push(ni);
        if flood {
            let en = &mut self.entries[e as usize];
            if en.node == NONE {
                self.nodes_order.push(e);
            }
            en.node = ni;
        }
    }

    fn expand(&mut self, ci: u32, c: &Node) {
        let (cx, cy, cz) = (c.x, c.y, c.z);
        let head_free = self.view.free(cx, cy + 2, cz);
        let wet_here = self.view.kind(cx, cy, cz) == Kind::Water;
        for (dx, dy, dz) in [
            (1, 0, 0),
            (-1, 0, 0),
            (0, 0, 1),
            (0, 0, -1),
            (0, 1, 0),
            (0, -1, 0),
        ] {
            let (x, y, z) = (cx + dx, cy + dy, cz + dz);
            if !self.view.fits(x, y, z) {
                continue;
            }
            let wet_there = self.view.kind(x, y, z) == Kind::Water;
            if !(wet_here || wet_there) {
                continue;
            }
            if !wet_there && !self.view.stands(x, y - 1, z) {
                continue;
            }
            let cost =
                SWIM + (if self.view.kind(x, y + 1, z) == Kind::Water {
                    30.0
                } else {
                    0.0
                }) + (if dy < 0 { 10.0 } else { 0.0 });
            self.add(ci, c, x, y, z, cost, Move::Swim, None, None, None);
        }
        let pf = if c.mv == Move::Start {
            self.view.partial_top(cx, cy - 1, cz)
        } else {
            None
        };
        let low_floor = pf.is_some_and(|t| t < 0.8);
        for (hi, &(dx, dz)) in H.iter().enumerate() {
            let (x, z) = (cx + dx, cz + dz);
            let diag = dx != 0 && dz != 0;
            // (TASK-090) never diagonally out of a scaffolding column: Bd0d cut the corner at 31 blocks of air and fell to its death (c10L60)
            if diag && self.p.climb && (self.view.scaf(cx, cy, cz) || self.view.scaf(cx, cy - 1, cz)) {
                continue;
            }
            if diag && !(self.view.fits(cx + dx, cy, cz) && self.view.fits(cx, cy, cz + dz)) {
                continue;
            }
            if self.view.fits(x, cy, z) {
                if self.view.stands(x, cy - 1, z) {
                    self.add(
                        ci,
                        c,
                        x,
                        cy,
                        z,
                        if diag { DIAG } else { WALK },
                        Move::Walk,
                        None,
                        None,
                        None,
                    );
                    continue;
                }
                let mut landed = false;
                let mut k = 1;
                while (k as f64) <= self.p.max_drop && !diag {
                    if !self.view.free(x, cy - k, z) {
                        if self.view.is(rule::OTHERS_TEMP, x, cy - k, z) {
                            break;
                        }
                        let on = self.view.stands(x, cy - k, z)
                            && self.view.kind(x, cy - k + 1, z) != Kind::Water;
                        if on || self.view.kind(x, cy - k + 1, z) == Kind::Water {
                            let cost =
                                DROP + k as f64 + (if k > 4 { ((k - 4) * 15) as f64 } else { 0.0 });
                            self.add(ci, c, x, cy - k + 1, z, cost, Move::Drop, None, None, None);
                            landed = true;
                        }
                        break;
                    }
                    k += 1;
                }
                let on_temp = c.place == Some([cx, cy - 1, cz]);
                if !landed
                    && !diag
                    && !self.view.is(rule::NO_BRIDGE + hi as u32, cx, cy, cz)
                    && self.view.placeable(x, cy - 1, z)
                    && self.view.kind(x, cy - 1, z) != Kind::Water
                    && (on_temp
                        || pf.is_some()
                        || (self.view.stands(cx, cy - 1, cz) && self.view.full(cx, cy - 1, cz)))
                {
                    let cost = if self.view.is(rule::BUILD_BLOCK, x, cy - 1, z) {
                        12.0
                    } else {
                        BRIDGE + TEMP
                    };
                    self.add(
                        ci,
                        c,
                        x,
                        cy,
                        z,
                        cost,
                        Move::Bridge,
                        Some([x, cy - 1, z]),
                        None,
                        None,
                    );
                }
                continue;
            }
            if diag {
                continue;
            }
            if head_free && !low_floor && self.view.fits(x, cy + 1, z) && self.view.stands(x, cy, z)
            {
                let cost = UP
                    + (if edge_drop(&mut self.view, cx, cy, cz, 5) {
                        120.0
                    } else {
                        0.0
                    });
                self.add(ci, c, x, cy + 1, z, cost, Move::Up, None, None, None);
                continue;
            }
            if self.view.stands(x, cy, z) && !self.view.free(x, cy, z) {
                let cells = [[x, cy + 1, z], [x, cy + 2, z], [cx, cy + 2, cz]];
                let all = cells
                    .iter()
                    .all(|&[a, b, d]| self.view.free(a, b, d) || self.view.diggable(a, b, d));
                if all && cells.iter().any(|&[a, b, d]| !self.view.free(a, b, d)) {
                    let dig: Vec<[i32; 3]> = cells
                        .iter()
                        .copied()
                        .filter(|&[a, b, d]| !self.view.free(a, b, d))
                        .collect();
                    let mut ticks = 0.0;
                    for q in &dig {
                        ticks += self.view.dig_ticks(q[0], q[1], q[2]);
                    }
                    self.add(
                        ci,
                        c,
                        x,
                        cy + 1,
                        z,
                        UP + ticks,
                        Move::Up,
                        None,
                        Some(dig),
                        None,
                    );
                }
            }
            let d0 = !self.view.free(x, cy, z);
            let d1 = !self.view.free(x, cy + 1, z);
            if (!d0 || self.view.diggable(x, cy, z))
                && (!d1 || self.view.diggable(x, cy + 1, z))
                && self.view.stands(x, cy - 1, z)
            {
                let mut dig = Vec::new();
                let mut cost = WALK;
                if d0 {
                    dig.push([x, cy, z]);
                    cost += self.view.dig_ticks(x, cy, z);
                }
                if d1 {
                    dig.push([x, cy + 1, z]);
                    cost += self.view.dig_ticks(x, cy + 1, z);
                }
                self.add(ci, c, x, cy, z, cost, Move::Walk, None, Some(dig), None);
            }
        }
        if self.p.climb {
            self.climb_moves(ci, c);
        }
        let temps = self.p.temps;
        let more = temps > c.t as f64;
        if !low_floor
            && (more || self.view.is(rule::BUILD_BLOCK, cx, cy, cz))
            && self.view.placeable(cx, cy, cz)
            && self.view.kind(cx, cy + 2, cz) != Kind::Avoid
            && (head_free || self.view.diggable(cx, cy + 2, cz))
        {
            let dt = if head_free {
                0.0
            } else {
                self.view.dig_ticks(cx, cy + 2, cz)
            };
            let cost = PILLAR
                + TEMP
                + dt
                + (if self.view.is(rule::NO_PILLAR, cx, cy, cz) {
                    40.0
                } else {
                    0.0
                });
            let dig = if head_free {
                None
            } else {
                Some(vec![[cx, cy + 2, cz]])
            };
            self.add(
                ci,
                c,
                cx,
                cy + 1,
                cz,
                cost,
                Move::Pillar,
                Some([cx, cy, cz]),
                dig,
                None,
            );
        }
        if self.view.diggable(cx, cy - 1, cz) && self.view.stands(cx, cy - 2, cz) {
            let cost = DROP + self.view.dig_ticks(cx, cy - 1, cz);
            self.add(
                ci,
                c,
                cx,
                cy - 1,
                cz,
                cost,
                Move::Down,
                None,
                Some(vec![[cx, cy - 1, cz]]),
                None,
            );
        } else if more
            && (self.view.diggable(cx, cy - 1, cz)
                || c.place.is_some_and(|q| {
                    q[1] == cy - 1 && !self.view.is(rule::BUILD_BLOCK, q[0], q[1], q[2])
                }))
            && self.view.placeable(cx, cy - 2, cz)
            && !self.view.stands(cx, cy - 2, cz)
            && self.view.kind(cx, cy - 3, cz) != Kind::Avoid
            && !self.view.is(rule::NO_TEMP, cx, cy - 2, cz)
        {
            let cost = DROP + TEMP + self.view.dig_ticks(cx, cy - 1, cz);
            self.add(
                ci,
                c,
                cx,
                cy - 1,
                cz,
                cost,
                Move::Sink,
                Some([cx, cy - 2, cz]),
                None,
                Some([cx, cy - 1, cz]),
            );
        }
    }

    /// Params.climb: the moves through scaffolding. Inside a column the feet are in a scaffolding cell and stand on the stable top of the one
    /// below (or on the ground under the column's lowest block); the head's cell is scaffolding or free.
    fn climb_moves(&mut self, ci: u32, c: &Node) {
        let (cx, cy, cz) = (c.x, c.y, c.z);
        let v = &mut self.view;
        let head_ok =
            |v: &mut View<W, R>, x: i32, y: i32, z: i32| v.scaf(x, y, z) || v.free(x, y, z);
        let inside = v.scaf(cx, cy, cz);
        // up: to the next cell of the column, or out of its top onto it
        if inside
            && (v.scaf(cx, cy + 1, cz) || v.free(cx, cy + 1, cz))
            && head_ok(v, cx, cy + 2, cz)
        {
            self.add(ci, c, cx, cy + 1, cz, CLIMB, Move::Climb, None, None, None);
        }
        let v = &mut self.view;
        // down: into the column under the feet (from inside it or from standing on its top)
        if v.scaf(cx, cy - 1, cz) && (inside || v.free(cx, cy, cz)) {
            self.add(ci, c, cx, cy - 1, cz, CLIMB, Move::Climb, None, None, None);
        }
        // in from the side, level: the column's cell and its head's cell, a floor under it
        for &(dx, dz) in &[(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let (x, z) = (cx + dx, cz + dz);
            let v = &mut self.view;
            if v.scaf(x, cy, z)
                && head_ok(v, x, cy + 1, z)
                && (v.stands(x, cy - 1, z) || v.scaf(x, cy - 1, z))
            {
                self.add(ci, c, x, cy, z, WALK + 2.0, Move::Climb, None, None, None);
            }
        }
    }

    /// The flood's `all`: its nodes (latest per key, in first-insertion order) and every ancestor, renumbered: (records, keys).
    pub fn flood_nodes(&self) -> (Vec<u32>, Vec<u32>) {
        let mut keep = vec![NONE; self.arena.len()];
        let mut order = Vec::new();
        for &e in &self.nodes_order {
            let mut q = self.entries[e as usize].node;
            while q != NONE && keep[q as usize] == NONE {
                keep[q as usize] = 0;
                order.push(q);
                q = self.arena[q as usize].p;
            }
        }
        order.sort_unstable();
        for (i, &q) in order.iter().enumerate() {
            keep[q as usize] = i as u32;
        }
        let keys = self
            .nodes_order
            .iter()
            .map(|&e| keep[self.entries[e as usize].node as usize])
            .collect();
        (order, keys)
    }
}

/// The out-buffer layouts (read by move.js decodePath / decodeLast).
pub mod out {
    use super::*;

    fn node_cells(o: &mut Vec<f64>, n: &Node) {
        match &n.dig {
            None => o.push(-1.0),
            Some(d) => {
                o.push(d.len() as f64);
                for q in d {
                    o.extend_from_slice(&[q[0] as f64, q[1] as f64, q[2] as f64]);
                }
            }
        }
        for c in [n.place, n.sink] {
            match c {
                None => o.push(0.0),
                Some(q) => o.extend_from_slice(&[1.0, q[0] as f64, q[1] as f64, q[2] as f64]),
            }
        }
    }

    /// A path: count, then per entry x y z move off tempOnly, dig (-1 | n cells), place (0 | 1 x y z), sink (0 | 1 x y z).
    pub fn path<W: World, R: Rules>(s: &Search<W, R>, i: u32, o: &mut Vec<f64>) {
        let p = s.path(i);
        o.push(p.len() as f64);
        for n in p {
            o.extend_from_slice(&[
                n.x as f64,
                n.y as f64,
                n.z as f64,
                n.mv as u8 as f64,
                n.off as u8 as f64,
                n.temp_only as u8 as f64,
            ]);
            node_cells(o, n);
        }
    }

    /// plan.last: n, closest (0 | 1 x y z d t g), best (count, x y z g t placed), then with `all`: the flood's nodes (count, x y z g f t parent move col off tempOnly cells) and keys (count, record index).
    pub fn last<W: World, R: Rules>(s: &Search<W, R>, all: bool, o: &mut Vec<f64>) {
        o.push(s.n as f64);
        match s.closest {
            None => o.push(0.0),
            Some(c) => o.extend_from_slice(&[
                1.0, c.x as f64, c.y as f64, c.z as f64, c.d, c.t as f64, c.g,
            ]),
        }
        let at = o.len();
        o.push(0.0);
        let mut k = 0;
        for e in s.entries.iter().filter(|e| e.alive) {
            o.extend_from_slice(&[
                e.x as f64,
                e.y as f64,
                e.z as f64,
                e.g,
                e.t as f64,
                e.placed as u8 as f64,
            ]);
            k += 1;
        }
        o[at] = k as f64;
        if !all {
            return;
        }
        let (recs, keys) = s.flood_nodes();
        let mut idx = vec![-1.0; s.arena.len()];
        for (i, &q) in recs.iter().enumerate() {
            idx[q as usize] = i as f64;
        }
        o.push(recs.len() as f64);
        for &q in &recs {
            let n = &s.arena[q as usize];
            let parent = if n.p == NONE { -1.0 } else { idx[n.p as usize] };
            o.extend_from_slice(&[
                n.x as f64,
                n.y as f64,
                n.z as f64,
                n.g,
                n.f,
                n.t as f64,
                parent,
                n.mv as u8 as f64,
                n.col as f64,
                n.off as u8 as f64,
                n.temp_only as u8 as f64,
            ]);
            node_cells(o, n);
        }
        o.push(keys.len() as f64);
        o.extend(keys.iter().map(|&k| k as f64));
    }
}

#[cfg(target_arch = "wasm32")]
mod wasm {
    use super::*;
    use crate::abi::{self, HostRules, HostWorld, Slots};
    use std::cell::RefCell;

    type S = Search<HostWorld, HostRules>;
    thread_local! {
        // (the search is taken out while it runs: a rule callback may call into the core again)
        static SEARCHES: RefCell<Slots<Option<Box<S>>>> = RefCell::new(Slots::default());
    }

    fn with<T>(h: u32, f: impl FnOnce(&mut S) -> T) -> Result<T, i32> {
        let s = SEARCHES.with(|v| v.borrow_mut().get_mut(h).and_then(|s| s.take()));
        let Some(mut s) = s else {
            return Err(abi::fail(-1, "crew: no such search"));
        };
        let r = f(&mut s);
        SEARCHES.with(|v| {
            if let Some(slot) = v.borrow_mut().get_mut(h) {
                *slot = Some(s);
            }
        });
        Ok(r)
    }

    /// A search: `p` (19 f64: start xyz, h xyz, maxNodes, temps, hasBox, box x0 y0 z0 x1 y1 z1, lavaCost, maxDrop, flood, leanDepth),
    /// `over` (4 f64 per cell: x y z kind code). Returns its handle.
    ///
    /// # Safety
    /// Pointers from `alloc` holding the given element counts.
    #[no_mangle]
    pub unsafe extern "C" fn crew_begin(
        tbl: u32,
        wid: u32,
        ctx: u32,
        mask: u32,
        p: *const f64,
        np: usize,
        ov: *const f64,
        nov: usize,
    ) -> i32 {
        let Some(t) = abi::table(tbl) else {
            return abi::fail(-1, "crew: no such table");
        };
        let p = abi::slice(p, np);
        if p.len() != 19 {
            return abi::fail(-2, "crew: params");
        }
        let i = |k: usize| p[k] as i32;
        let params = Params {
            start: [i(0), i(1), i(2)],
            h: [i(3), i(4), i(5)],
            max_nodes: p[6],
            temps: p[7],
            bx: (p[8] != 0.0).then(|| [p[9], p[10], p[11], p[12], p[13], p[14]]),
            lava_cost: p[15],
            max_drop: p[16],
            flood: p[17] != 0.0,
            lean_depth: p[18],
            climb: false,
        };
        let mut over = FxMap::default();
        for q in abi::slice(ov, nov).as_chunks::<4>().0 {
            over.insert(
                cell(q[0] as i32, q[1] as i32, q[2] as i32),
                Kind::from_code(q[3]),
            );
        }
        let view = View::new(t, HostWorld(wid), HostRules(ctx), mask, over);
        let s = Box::new(Search::new(view, params));
        SEARCHES.with(|v| v.borrow_mut().put(Some(s))) as i32
    }

    /// Run a slice from `slice_start` (Date.now() of the caller): 0 yield, 1 found (the path in the out buffer), 2 done (plan.last in the out buffer).
    #[no_mangle]
    pub extern "C" fn crew_run(h: u32, slice_start: f64) -> i32 {
        let r = with(h, |s| match s.run(slice_start, &mut || abi::now_ms()) {
            Status::Yield => 0,
            Status::Found(i) => {
                abi::with_out(|o| out::path(s, i, o));
                1
            }
            Status::Done => {
                s.fold();
                let left = s.left();
                let flood = s.p.flood;
                abi::with_out(|o| {
                    o.push(if left { 2.0 } else { 3.0 });
                    out::last(s, flood, o)
                });
                2
            }
        });
        r.unwrap_or_else(|e| e)
    }

    /// The budget is spent (why 'time'): plan.last in the out buffer (no `all`).
    #[no_mangle]
    pub extern "C" fn crew_stop(h: u32) -> i32 {
        with(h, |s| {
            s.fold();
            abi::with_out(|o| {
                o.push(4.0);
                out::last(s, false, o)
            });
            0
        })
        .unwrap_or_else(|e| e)
    }

    #[no_mangle]
    pub extern "C" fn crew_drop(h: u32) {
        SEARCHES.with(|v| v.borrow_mut().take(h));
    }
}

#[cfg(test)]
#[path = "crew/tests.rs"]
mod tests;

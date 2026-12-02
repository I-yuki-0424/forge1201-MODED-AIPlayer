//! src/work/builder/order.js: the ORDER of placement and the dependencies between units. Lowest first, then the nearest to the last placed of
//! the area (the first of a level: the nearest to the area's middle); a SEED (a temporary support beside it) only when nothing can go;
//! fluids after what holds them, what covers a body after its source. Every Map / Set of the JS is an insertion-ordered map here: the ties
//! of the search are broken by that order.

use super::cells::{self, fluid_name, kind_of_cell, Abs, Cell, Kind};
use super::policy;
use super::{at, Dir, Key, DIRS, P3};
use crate::work::jobs::orient::{self, Recipe};
use crate::work::ordmap::OrdMap;
use crate::work::pat::bare;
use std::collections::{HashMap, HashSet};

/// `PARTIAL`.
pub fn partial(n: &str) -> bool {
    [
        "stairs",
        "_slab",
        "trapdoor",
        "hopper",
        "chest",
        "_bed",
        "piston",
        "composter",
        "fence",
        "gate",
        "torch",
        "sign",
        "wire",
        "repeater",
        "comparator",
        "lantern",
        "ladder",
        "pane",
        "bars",
        "door",
        "button",
        "lever",
        "carpet",
        "snow",
        "chain",
        "water",
        "lava",
        "cauldron",
        "head",
        "skull",
        "nether_portal",
        "soul_fire",
        "fire",
    ]
    .iter()
    .any(|s| n.ends_with(s))
}

/// `sturdy(name, d, placing)`: a full block a torch or sign can hang on (a wall or fence carries one on top, a sign hangs on a sign).
pub fn sturdy(name: &str, d: Dir, placing: &str) -> bool {
    if name.ends_with("_wall") || name.ends_with("_fence") {
        d == Dir::Down
    } else if name.ends_with("_sign") {
        placing.ends_with("_sign")
    } else {
        !partial(name)
    }
}

/// The areas: `n` slabs across the longer side, about equal in cells, a column never split.
#[derive(Clone, Debug, PartialEq)]
pub struct Partition {
    pub n: usize,
    /// 'x' or 'z'
    pub axis: char,
    pub cuts: Vec<i32>,
    renum: HashMap<usize, usize>,
    pub centre: Vec<[f64; 2]>,
}

impl Partition {
    fn raw(&self, p: P3) -> usize {
        let v = if self.axis == 'x' { p[0] } else { p[2] };
        self.cuts.iter().filter(|&&t| v >= t).count()
    }
    /// `of(cell)`.
    pub fn of(&self, p: P3) -> usize {
        self.renum.get(&self.raw(p)).copied().unwrap_or(0)
    }
}

/// `partition(cells, n)`.
pub fn partition(cells: &[P3], n: usize) -> Partition {
    let (xmin, xmax) = minmax(cells.iter().map(|c| c[0]));
    let (zmin, zmax) = minmax(cells.iter().map(|c| c[2]));
    let axis = if xmax - xmin >= zmax - zmin { 'x' } else { 'z' };
    let ax = |c: &P3| if axis == 'x' { c[0] } else { c[2] };
    let mut sorted: Vec<i32> = cells.iter().map(ax).collect();
    sorted.sort();
    let mut vals: Vec<i32> = Vec::new();
    for &v in &sorted {
        if vals.last() != Some(&v) {
            vals.push(v);
        }
    }
    let below = |t: i32| sorted.partition_point(|&v| v < t) as f64;
    let mut cuts: Vec<i32> = Vec::new();
    let len = sorted.len() as f64;
    for k in 1..n.max(1) {
        let want = (k as f64 * len) / n as f64;
        let mut best: Option<i32> = None;
        for &t in &vals {
            // `!best`: a cut at coordinate 0 is falsy and is replaced by the next candidate (JS)
            let falsy = best.is_none_or(|b| b == 0);
            if t > vals[0]
                && (falsy || (below(t) - want).abs() < (below(best.unwrap_or(0)) - want).abs())
            {
                best = Some(t);
            }
        }
        if let Some(b) = best {
            if cuts.is_empty() || b > cuts[cuts.len() - 1] {
                cuts.push(b);
            }
        }
    }
    let raw = |c: &P3| cuts.iter().filter(|&&t| ax(c) >= t).count();
    let mut used: Vec<usize> = Vec::new();
    for c in cells {
        let r = raw(c);
        if !used.contains(&r) {
            used.push(r);
        }
    }
    used.sort();
    let renum: HashMap<usize, usize> = used.iter().enumerate().map(|(i, &z)| (z, i)).collect();
    let centre = used
        .iter()
        .map(|&z| {
            let m: Vec<&P3> = cells.iter().filter(|c| raw(c) == z).collect();
            let l = m.len() as f64;
            [
                m.iter().fold(0.0, |a, c| a + c[0] as f64) / l,
                m.iter().fold(0.0, |a, c| a + c[2] as f64) / l,
            ]
        })
        .collect();
    Partition {
        n: used.len(),
        axis,
        cuts,
        renum,
        centre,
    }
}

fn minmax(it: impl Iterator<Item = i32>) -> (i32, i32) {
    it.fold((i32::MAX, i32::MIN), |(a, b), v| (a.min(v), b.max(v)))
}

/// `recipesFor(c, solid)` (orient's recipes; the JS memo is a cache of a pure function).
pub fn recipes_for(
    block: &str,
    props: &[(String, String)],
    solid: &dyn Fn(Dir) -> bool,
) -> Vec<Recipe> {
    orient::recipes(block, props, &|d: &str| Dir::of(d).is_some_and(solid))
}

/// The support directions of a block's recipes when every neighbour is solid, in order of first appearance (`new Set(...map(r => r.support))`).
pub fn free_dirs(block: &str, props: &[(String, String)]) -> Vec<Dir> {
    let mut out: Vec<Dir> = Vec::new();
    for r in recipes_for(block, props, &|_| true) {
        if let Some(d) = Dir::of(r.support) {
            if !out.contains(&d) {
                out.push(d);
            }
        }
    }
    out
}

/// `chunk(list, {max, span, layered})`: consecutive cells into units.
pub fn chunk(list: &[usize], cells: &[Cell], layered: bool) -> Vec<Vec<usize>> {
    const MAX: usize = 24;
    const SPAN: i32 = 9;
    struct Cur {
        cells: Vec<usize>,
        layer: i32,
        fluid: bool,
        b: [i32; 6],
    }
    let mut units: Vec<Cur> = Vec::new();
    for &i in list {
        let c = &cells[i];
        let p = c.p;
        let fits = units.last().is_some_and(|cur| {
            cur.cells.len() < MAX
                && c.fluid == cur.fluid
                && (!layered || c.layer == cur.layer)
                && cur.b[3].max(p[1]) - cur.b[2].min(p[1]) <= 2
                && cur.b[1].max(p[0]) - cur.b[0].min(p[0]) < SPAN
                && cur.b[5].max(p[2]) - cur.b[4].min(p[2]) < SPAN
        });
        if !fits {
            units.push(Cur {
                cells: Vec::new(),
                layer: c.layer,
                fluid: c.fluid,
                b: [p[0], p[0], p[1], p[1], p[2], p[2]],
            });
        }
        let Some(cur) = units.last_mut() else {
            continue;
        };
        cur.cells.push(i);
        cur.b = [
            cur.b[0].min(p[0]),
            cur.b[1].max(p[0]),
            cur.b[2].min(p[1]),
            cur.b[3].max(p[1]),
            cur.b[4].min(p[2]),
            cur.b[5].max(p[2]),
        ];
    }
    units.into_iter().map(|u| u.cells).collect()
}

/// The order's mode: `area`, `layer` (one barrier across the areas) or `zlayer` (one per area).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Area,
    Layer,
    ZLayer,
}
impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Mode::Area => "area",
            Mode::Layer => "layer",
            Mode::ZLayer => "zlayer",
        }
    }
    pub fn of(s: &str) -> Mode {
        match s {
            "layer" => Mode::Layer,
            "zlayer" => Mode::ZLayer,
            _ => Mode::Area,
        }
    }
    pub fn layered(self) -> bool {
        self != Mode::Area
    }
}

/// What `plan` returns: the cells in placement order (`list`, indices into the input cells), the units, their dependencies, the areas.
#[derive(Clone, Debug)]
pub struct Ordered {
    pub list: Vec<usize>,
    pub units: Vec<Vec<usize>>,
    pub deps: Vec<Vec<usize>>,
    pub unit_of: HashMap<Key, usize>,
    pub unit_layer: Vec<i32>,
    pub zones_n: usize,
    pub axis: char,
    pub centre: Vec<[f64; 2]>,
    pub zone_units: Vec<[usize; 2]>,
    pub zone_of_unit: Vec<usize>,
}

/// `plan(cells, real, ground, {zones, mode, weights})`. The cells are annotated in place (k, fluid, zone, late, sup, seed, seq, tempInStruct,
/// layer, pre, dirs).
pub fn plan(
    cells: &mut [Cell],
    real: &[Abs],
    ground: &dyn Fn(i32, i32, i32) -> bool,
    zones: usize,
    mode: Mode,
    weights: Option<&[f64]>,
) -> Ordered {
    let layered = mode.layered();
    let mut owned: OrdMap<Key, usize> = OrdMap::new();
    let mut by_pos: OrdMap<P3, usize> = OrdMap::new();
    for (i, c) in cells.iter_mut().enumerate() {
        c.k = Key {
            p: c.p,
            w: c.waterlog,
        };
        c.fluid = c.waterlog || kind_of_cell(c) == Kind::Fluid;
        owned.set(c.k, i);
        if !c.waterlog {
            by_pos.set(c.p, i);
        }
    }
    let ps: Vec<P3> = cells.iter().map(|c| c.p).collect();
    let part = partition(&ps, zones);
    for c in cells.iter_mut() {
        c.zone = part.of(c.p);
    }
    // pre: cell key -> keys placed first (a Set); later: key -> the cells waiting for it (pushed every time)
    let mut pre: OrdMap<Key, OrdMap<Key, ()>> = OrdMap::new();
    let mut later: HashMap<Key, Vec<usize>> = HashMap::new();
    let mut need = |ci: usize, ck: Key, k: Key, pre: &mut OrdMap<Key, OrdMap<Key, ()>>| {
        if !owned.has(&k) || k == ck {
            return;
        }
        if !pre.has(&ck) {
            pre.set(ck, OrdMap::new());
        }
        if let Some(s) = pre.get_mut(&ck) {
            s.set(k, ());
        }
        later.entry(k).or_default().push(ci);
    };
    for (i, c) in cells.iter().enumerate() {
        if c.waterlog {
            need(i, c.k, Key::pos(c.p), &mut pre);
        }
    }
    for (i, c) in cells.iter().enumerate() {
        if c.ignite {
            for f in &c.frame {
                need(i, c.k, Key::pos(*f), &mut pre);
            }
        }
    }
    // fluid bodies (flows included); the water of a waterlogged block is a source of a body too
    #[derive(Clone)]
    struct F {
        p: P3,
        name: String,
    }
    let mut fl: OrdMap<P3, F> = OrdMap::new();
    for c in real {
        if fluid_name(bare(&c.block)) {
            fl.set(
                c.p,
                F {
                    p: c.p,
                    name: bare(&c.block).to_string(),
                },
            );
        }
    }
    for c in real {
        if crate::work::js::get(&c.props, "waterlogged") == Some("true") && !fl.has(&c.p) {
            fl.set(
                c.p,
                F {
                    p: c.p,
                    name: "water".into(),
                },
            );
        }
    }
    let src_at = |b: P3| -> Option<usize> {
        if let Some(&o) = by_pos.get(&b) {
            if cells[o].fluid {
                return Some(o);
            }
        }
        owned.get(&Key { p: b, w: true }).copied()
    };
    const NB: [[i32; 3]; 6] = [
        [0, -1, 0],
        [0, 0, -1],
        [0, 0, 1],
        [1, 0, 0],
        [-1, 0, 0],
        [0, 1, 0],
    ];
    let mut seen: HashSet<P3> = HashSet::new();
    let fvals: Vec<F> = fl.values().cloned().collect();
    // the needs of the fluid bodies, gathered first (`need` borrows cells immutably through src_at)
    let mut fneeds: Vec<(usize, Key)> = Vec::new();
    for f in &fvals {
        if seen.contains(&f.p) {
            continue;
        }
        let name = f.name.clone();
        let mut body: Vec<P3> = Vec::new();
        let mut st = vec![f.p];
        seen.insert(f.p);
        while let Some(a) = st.pop() {
            body.push(a);
            for v in NB {
                let q = [a[0] + v[0], a[1] + v[1], a[2] + v[2]];
                if let Some(qf) = fl.get(&q) {
                    if qf.name == name && !seen.contains(&q) {
                        seen.insert(q);
                        st.push(q);
                    }
                }
            }
        }
        let in_body: HashSet<P3> = body.iter().copied().collect();
        let mut contain: OrdMap<P3, ()> = OrdMap::new();
        let mut covers: OrdMap<P3, ()> = OrdMap::new();
        for b in &body {
            for (di, v) in NB.iter().enumerate() {
                let n = [b[0] + v[0], b[1] + v[1], b[2] + v[2]];
                if in_body.contains(&n) || !by_pos.has(&n) {
                    continue;
                }
                if DIRS[di] == Dir::Up {
                    covers.set(n, ());
                } else {
                    contain.set(n, ());
                }
            }
        }
        let sources: Vec<usize> = body.iter().filter_map(|&b| src_at(b)).collect();
        for &s in &sources {
            for n in contain.keys() {
                let Some(&q) = by_pos.get(n) else { continue };
                let (qp, sp) = (cells[q].p, cells[s].p);
                if (qp[0] - sp[0]).abs().max((qp[2] - sp[2]).abs()) <= 8 && qp[1] <= sp[1] + 2 {
                    fneeds.push((s, Key::pos(*n)));
                }
            }
        }
        for n in covers.keys() {
            if !contain.has(n) {
                for &s in &sources {
                    if let Some(&c) = by_pos.get(n) {
                        fneeds.push((c, cells[s].k));
                    }
                }
            }
        }
        if sources.is_empty() {
            continue;
        }
        let (x0, x1) = minmax(body.iter().map(|b| b[0]));
        let (z0, z1) = minmax(body.iter().map(|b| b[2]));
        let top = sources
            .iter()
            .map(|&s| cells[s].p[1])
            .max()
            .unwrap_or(i32::MIN);
        if x1 - x0 <= 6 && z1 - z0 <= 6 {
            for (ci, c) in cells.iter().enumerate() {
                let p = c.p;
                if c.waterlog
                    || contain.has(&p)
                    || p[1] <= top
                    || p[0] < x0 - 1
                    || p[0] > x1 + 1
                    || p[2] < z0 - 1
                    || p[2] > z1 + 1
                {
                    continue;
                }
                for &s in &sources {
                    fneeds.push((ci, cells[s].k));
                }
            }
        }
    }
    for (ci, k) in fneeds {
        let ck = cells[ci].k;
        need(ci, ck, k, &mut pre);
    }
    drop(need);

    // ---- the order
    let mut built: HashSet<P3> = HashSet::new();
    let mut was_built: HashSet<Key> = HashSet::new();
    for c in cells.iter_mut() {
        if matches!(
            c.block.as_str(),
            "redstone_block" | "redstone_torch" | "redstone_wall_torch" | "lever"
        ) {
            c.late = true;
        }
    }
    let mut plain = cells.iter().filter(|c| !c.ignite && !c.late).count() as i64;
    let mut cand: OrdMap<Key, (usize, Dir)> = OrdMap::new();
    let mut left: OrdMap<Key, ()> = OrdMap::new();
    for k in owned.keys() {
        left.set(*k, ());
    }
    let mut free_cache: HashMap<Key, usize> = HashMap::new();
    let mut list: Vec<usize> = Vec::new();
    let mut last_z: Vec<Option<usize>> = vec![None; part.n];

    struct Ctx<'a> {
        ground: &'a dyn Fn(i32, i32, i32) -> bool,
    }
    let cx = Ctx { ground };
    let is_ready = |c: &Cell,
                    plain: i64,
                    was_built: &HashSet<Key>,
                    pre: &OrdMap<Key, OrdMap<Key, ()>>|
     -> bool {
        if (c.ignite || c.late) && plain > 0 {
            return false;
        }
        match pre.get(&c.k) {
            None => true,
            Some(p) => p.keys().all(|k| was_built.contains(k)),
        }
    };
    let sup_of = |c: &Cell, cells: &[Cell], built: &HashSet<P3>| -> Option<Dir> {
        if c.waterlog {
            return Some(Dir::Down);
        }
        let present = |q: P3| (cx.ground)(q[0], q[1], q[2]) || built.contains(&q);
        let have: Vec<Dir> = DIRS
            .iter()
            .copied()
            .filter(|&d| {
                let q = at(c.p, d);
                present(q)
                    && !by_pos
                        .get(&q)
                        .is_some_and(|&o| fluid_name(bare(&cells[o].block)))
            })
            .collect();
        if have.is_empty() {
            return None;
        }
        if c.fluid {
            return Some(have[0]);
        }
        let solid = |d: Dir| -> bool {
            let q = at(c.p, d);
            if (cx.ground)(q[0], q[1], q[2]) {
                return true;
            }
            match by_pos.get(&q) {
                Some(&o) => built.contains(&q) && sturdy(bare(&cells[o].block), d, bare(&c.block)),
                None => false,
            }
        };
        let recs = recipes_for(&c.block, &c.props, &solid);
        let ok: Vec<Dir> = recs.iter().filter_map(|r| Dir::of(r.support)).collect();
        DIRS.iter()
            .copied()
            .find(|d| have.contains(d) && ok.contains(d))
    };
    macro_rules! eval1 {
        ($i:expr) => {{
            let i: usize = $i;
            let k = cells[i].k;
            if !left.has(&k) {
                cand.delete(&k);
            } else {
                let s = if is_ready(&cells[i], plain, &was_built, &pre) {
                    sup_of(&cells[i], cells, &built)
                } else {
                    None
                };
                match s {
                    Some(s) => cand.set(k, (i, s)),
                    None => {
                        cand.delete(&k);
                    }
                }
            }
        }};
    }
    for i in 0..cells.len() {
        eval1!(i);
    }
    let nb_of = |p: P3, v: [i32; 3]| -> P3 { [p[0] + v[0], p[1] + v[1], p[2] + v[2]] };
    while !left.is_empty() {
        let mut best: Option<(usize, Option<Dir>)> = None;
        let mut seed = false;
        if let Some(w) = weights {
            let mut lows = vec![f64::INFINITY; part.n];
            for &(i, _) in cand.values() {
                let z = cells[i].zone;
                lows[z] = lows[z].min(cells[i].p[1] as f64);
            }
            let mut bk = f64::NAN;
            for &(i, s) in cand.values() {
                let c = &cells[i];
                // unlocksOf(c)
                let mut un = later.get(&c.k).map_or(0, |v| v.len());
                for v in NB {
                    if let Some(&q) = by_pos.get(&nb_of(c.p, v)) {
                        if left.has(&cells[q].k) && !cand.has(&cells[q].k) {
                            un += 1;
                        }
                    }
                }
                let last = last_z[c.zone].map(|l| {
                    let lp = cells[l].p;
                    [lp[0] as f64, lp[1] as f64, lp[2] as f64]
                });
                let f = policy::features(
                    c.p,
                    &policy::Fx {
                        last,
                        centre: part.centre[c.zone],
                        low: lows[c.zone],
                        sup: true,
                        unlocks: un as f64,
                        attached: kind_of_cell(c) == Kind::Attached
                            || cells::needs_support(&c.block),
                    },
                );
                let _ = s;
                let sc = policy::score(w, &f);
                if best.is_none() || sc < bk {
                    best = Some((i, Some(s)));
                    bk = sc;
                }
            }
        } else {
            let mut bk = (0i32, 0f64);
            for &(i, s) in cand.values() {
                let c = &cells[i];
                let l: [f64; 3] = match last_z[c.zone] {
                    Some(l) if cells[l].p[1] == c.p[1] => {
                        let lp = cells[l].p;
                        [lp[0] as f64, lp[1] as f64, lp[2] as f64]
                    }
                    _ => [
                        part.centre[c.zone][0],
                        c.p[1] as f64,
                        part.centre[c.zone][1],
                    ],
                };
                let (dx, dz, dy) = (
                    c.p[0] as f64 - l[0],
                    c.p[2] as f64 - l[2],
                    c.p[1] as f64 - l[1],
                );
                let d = dx * dx + dz * dz + 4.0 * (dy * dy);
                if best.is_none() || c.p[1] < bk.0 || (c.p[1] == bk.0 && d < bk.1) {
                    best = Some((i, Some(s)));
                    bk = (c.p[1], d);
                }
            }
        }
        if best.is_none() {
            // a floating piece starts here (or a cycle of waits is broken)
            let mut free = |i: usize, cells: &[Cell]| -> usize {
                let c = &cells[i];
                if c.waterlog || c.fluid {
                    return 6;
                }
                *free_cache
                    .entry(c.k)
                    .or_insert_with(|| free_dirs(&c.block, &c.props).len())
            };
            let mut t_of: HashMap<Key, u8> = HashMap::new();
            let mut tk = |i: usize, cells: &[Cell]| -> u8 {
                let c = &cells[i];
                *t_of.entry(c.k).or_insert_with(|| {
                    let ok = c.waterlog
                        || c.fluid
                        || recipes_for(&c.block, &c.props, &|_| true)
                            .iter()
                            .any(|r| Dir::of(r.support).is_some_and(|d| !by_pos.has(&at(c.p, d))));
                    u8::from(ok)
                })
            };
            let mut b: Option<usize> = None;
            let mut bn: i64 = -1;
            let keys: Vec<Key> = left.keys().copied().collect();
            for k in &keys {
                let Some(&i) = owned.get(k) else { continue };
                if !is_ready(&cells[i], plain, &was_built, &pre) {
                    continue;
                }
                let n = free(i, cells) as i64;
                let take = match b {
                    None => true,
                    Some(bi) => {
                        let (tc, tb) = (tk(i, cells), tk(bi, cells));
                        let (c, bb) = (&cells[i], &cells[bi]);
                        tc > tb
                            || (tc == tb
                                && (c.p[1] < bb.p[1]
                                    || (c.p[1] == bb.p[1]
                                        && (n > bn
                                            || (n == bn
                                                && (c.p[0] < bb.p[0]
                                                    || (c.p[0] == bb.p[0] && c.p[2] < bb.p[2])))))))
                    }
                };
                if take {
                    b = Some(i);
                    bn = n;
                }
            }
            if b.is_none() {
                for k in &keys {
                    let Some(&i) = owned.get(k) else { continue };
                    let c = &cells[i];
                    if (c.late || c.ignite) && plain > 0 {
                        continue;
                    }
                    if b.is_none_or(|bi| c.p[1] < cells[bi].p[1]) {
                        b = Some(i);
                    }
                }
            }
            if b.is_none() {
                for k in &keys {
                    let Some(&i) = owned.get(k) else { continue };
                    if b.is_none_or(|bi| cells[i].p[1] < cells[bi].p[1]) {
                        b = Some(i);
                    }
                }
            }
            // a piece that can only hang on one particular neighbour starts with a plain block of the same connected piece
            if let Some(bi) = b {
                if free(bi, cells) < 6 {
                    let mut seen_k: HashSet<Key> = HashSet::new();
                    seen_k.insert(cells[bi].k);
                    let mut q: std::collections::VecDeque<usize> =
                        std::collections::VecDeque::new();
                    q.push_back(bi);
                    let mut alt: Option<usize> = None;
                    while let Some(a) = q.pop_front() {
                        if free(a, cells) == 6 && alt.is_none_or(|x| cells[a].p[1] < cells[x].p[1])
                        {
                            alt = Some(a);
                        }
                        for v in NB {
                            if let Some(&n) = by_pos.get(&nb_of(cells[a].p, v)) {
                                if left.has(&cells[n].k) && !seen_k.contains(&cells[n].k) {
                                    seen_k.insert(cells[n].k);
                                    q.push_back(n);
                                }
                            }
                        }
                    }
                    if let Some(a) = alt {
                        b = Some(a);
                    }
                }
            }
            if let Some(bi) = b {
                if tk(bi, cells) == 0 {
                    cells[bi].temp_in_struct = true;
                }
            }
            best = b.map(|bi| (bi, None));
            seed = true;
        }
        let Some((ci, sup)) = best else { break };
        {
            let c = &mut cells[ci];
            c.sup = sup;
            c.seed = seed;
            c.seq = list.len();
        }
        list.push(ci);
        let ck = cells[ci].k;
        left.delete(&ck);
        cand.delete(&ck);
        was_built.insert(ck);
        if !cells[ci].waterlog {
            built.insert(cells[ci].p);
        }
        last_z[cells[ci].zone] = Some(ci);
        if !cells[ci].ignite && !cells[ci].late {
            plain -= 1;
            if plain == 0 {
                let keys: Vec<Key> = left.keys().copied().collect();
                for k in keys {
                    if let Some(&i) = owned.get(&k) {
                        eval1!(i);
                    }
                }
            }
        }
        let cp = cells[ci].p;
        for v in NB {
            if let Some(&q) = by_pos.get(&nb_of(cp, v)) {
                eval1!(q);
            }
        }
        if let Some(ws) = later.get(&ck).cloned() {
            for q in ws {
                eval1!(q);
            }
        }
        if !cells[ci].waterlog {
            if let Some(&w) = owned.get(&Key { p: cp, w: true }) {
                eval1!(w);
            }
        }
    }
    // the level of a cell: the highest y placed up to and including it (layer mode), else its y
    let mut top = i32::MIN;
    for &i in &list {
        top = top.max(cells[i].p[1]);
        cells[i].layer = if layered { top } else { cells[i].p[1] };
    }
    for &i in &list {
        let k = cells[i].k;
        cells[i].pre = pre
            .get(&k)
            .map_or_else(Vec::new, |s| s.keys().copied().collect());
        cells[i].dirs = if cells[i].waterlog || cells[i].fluid {
            DIRS.to_vec()
        } else {
            free_dirs(&cells[i].block, &cells[i].props)
        };
    }
    let mut units: Vec<Vec<usize>> = Vec::new();
    let mut zone_units: Vec<[usize; 2]> = Vec::new();
    for z in 0..part.n {
        let from = units.len();
        let lz: Vec<usize> = list
            .iter()
            .copied()
            .filter(|&i| cells[i].zone == z)
            .collect();
        units.extend(chunk(&lz, cells, layered));
        zone_units.push([from, units.len()]);
    }
    let mut unit_of: HashMap<Key, usize> = HashMap::new();
    for (u, cs) in units.iter().enumerate() {
        for &i in cs {
            unit_of.insert(cells[i].k, u);
        }
    }
    let mut zone_of_unit = vec![0usize; units.len()];
    for (z, [a, b]) in zone_units.iter().enumerate() {
        for u in zone_of_unit.iter_mut().take(*b).skip(*a) {
            *u = z;
        }
    }
    let deps: Vec<Vec<usize>> = units
        .iter()
        .enumerate()
        .map(|(u, cs)| {
            let mut s: Vec<usize> = Vec::new();
            let mut add = |x: Option<usize>| {
                if let Some(x) = x {
                    if !s.contains(&x) {
                        s.push(x);
                    }
                }
            };
            for &i in cs {
                let c = &cells[i];
                if let (Some(d), false) = (c.sup, c.waterlog) {
                    if let Some(&q) = by_pos.get(&at(c.p, d)) {
                        add(unit_of.get(&cells[q].k).copied());
                    }
                }
                if c.waterlog {
                    add(unit_of.get(&Key::pos(c.p)).copied());
                }
                if let Some(p) = pre.get(&c.k) {
                    for k in p.keys() {
                        add(unit_of.get(k).copied());
                    }
                }
            }
            s.retain(|&x| x != u);
            s.sort();
            s
        })
        .collect();
    let unit_layer = units.iter().map(|u| cells[u[0]].layer).collect();
    Ordered {
        list,
        units,
        deps,
        unit_of,
        unit_layer,
        zones_n: part.n,
        axis: part.axis,
        centre: part.centre,
        zone_units,
        zone_of_unit,
    }
}

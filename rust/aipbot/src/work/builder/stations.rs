//! src/work/builder/stations.js: where a builder stands. A station is a feet cell S with room for the body and either a full block under it
//! (`native`: NAV walks there) or nothing (`pillar`: a temporary block goes under it, which is also a support for the cells beside it).
//! `choose_station` scores every candidate by how many of the next cells it serves minus what it costs to get there. Pure: the world comes in
//! as a [`View`]; the JS closures (`ok`, `first`, `reach`) are passed as values or functions of the view.

use super::cells::Cell;
use super::order::partial;
use super::plan::Plan;
use super::{at, Dir, Key, View, DIRS, K, P3};
use crate::work::js;
use std::collections::HashSet;

pub const EYE: f64 = 1.62;
pub const REACH: f64 = 4.2;
pub const REACH_FLUID: f64 = 3.4;

/// stations.js `REPLACEABLE` (wider than cells.js's).
pub fn replaceable(n: &str) -> bool {
    matches!(
        n,
        "air"
            | "cave_air"
            | "void_air"
            | "grass"
            | "tall_grass"
            | "short_grass"
            | "fern"
            | "large_fern"
            | "snow"
            | "dead_bush"
            | "seagrass"
            | "tall_seagrass"
            | "vine"
            | "glow_lichen"
    )
}

/// `reachTo(S, p)`: the distance from the eye at feet cell S to the nearest point of block cell p.
pub fn reach_to(s: P3, p: P3) -> f64 {
    let ex = s[0] as f64 + 0.5;
    let ey = s[1] as f64 + EYE;
    let ez = s[2] as f64 + 0.5;
    let d = |a: f64, lo: i32| {
        let lo = lo as f64;
        (lo - a).max(0.0).max(a - (lo + 1.0))
    };
    js::hypot3(d(ex, p[0]), d(ey, p[1]), d(ez, p[2]))
}

/// The view a station search reads (stations.js `viewOf`): the world plus the structure's cells and the other bots.
pub struct SView<'a> {
    pub w: &'a mut dyn View,
    pub cell_set: &'a HashSet<P3>,
    /// `view.others` (set by chooseStation from `avoid`)
    pub others: Vec<[f64; 3]>,
}

impl<'a> SView<'a> {
    pub fn new(w: &'a mut dyn View, cell_set: &'a HashSet<P3>) -> SView<'a> {
        SView {
            w,
            cell_set,
            others: Vec::new(),
        }
    }
    #[inline]
    pub fn kind(&mut self, p: P3) -> K {
        self.w.kind(p[0], p[1], p[2])
    }
    pub fn present(&mut self, p: P3) -> bool {
        let Some(s) = self.w.sid(p[0], p[1], p[2]) else {
            return false;
        };
        let k = self.w.kind_of(s);
        if k == K::Unknown || k == K::Water || k == K::Liquid {
            return false;
        }
        let n = self.w.name_of(s);
        !n.is_empty() && !replaceable(n) && n != "lava"
    }
    #[inline]
    pub fn opaque(&mut self, p: P3) -> bool {
        matches!(self.kind(p), K::Solid | K::Partial)
    }
    #[inline]
    pub fn free(&mut self, p: P3) -> bool {
        self.kind(p) == K::Air
    }
    #[inline]
    pub fn solid(&mut self, p: P3) -> bool {
        self.kind(p) == K::Solid
    }
}

/// `lineClear(view, S, p, face)`: a line from the eye at S to the centre of `face` of block p is clear of blocks (samples every 0.2).
pub fn line_clear(view: &mut SView, s: P3, p: P3, face: Dir) -> bool {
    let (ex, ey, ez) = (s[0] as f64 + 0.5, s[1] as f64 + EYE, s[2] as f64 + 0.5);
    let v = face.v();
    let (v0, v1, v2) = (v[0] as f64, v[1] as f64, v[2] as f64);
    let tx = p[0] as f64 + 0.5 + v0 * 0.5;
    let ty = p[1] as f64 + 0.5 + v1 * 0.5;
    let tz = p[2] as f64 + 0.5 + v2 * 0.5;
    if (ex - tx) * v0 + (ey - ty) * v1 + (ez - tz) * v2 <= 0.05 {
        return false;
    }
    let len = js::hypot3(tx - ex, ty - ey, tz - ez);
    let n = (len / 0.2).ceil().max(1.0) as i64;
    for i in 1..n {
        let t = i as f64 / n as f64;
        let q = [
            (ex + (tx - ex) * t).floor() as i32,
            (ey + (ty - ey) * t).floor() as i32,
            (ez + (tz - ez) * t).floor() as i32,
        ];
        if q == p {
            continue;
        }
        if view.opaque(q) {
            return false;
        }
    }
    true
}

/// `sees(view, S, c)`: a clear line from the eye at S to the centre of cell c.
pub fn sees(view: &mut SView, s: P3, c: P3) -> bool {
    let (ex, ey, ez) = (s[0] as f64 + 0.5, s[1] as f64 + EYE, s[2] as f64 + 0.5);
    let (tx, ty, tz) = (c[0] as f64 + 0.5, c[1] as f64 + 0.5, c[2] as f64 + 0.5);
    let n = (js::hypot3(tx - ex, ty - ey, tz - ez) / 0.2)
        .ceil()
        .max(1.0) as i64;
    for i in 1..n {
        let t = i as f64 / n as f64;
        let q = [
            (ex + (tx - ex) * t).floor() as i32,
            (ey + (ty - ey) * t).floor() as i32,
            (ez + (tz - ez) * t).floor() as i32,
        ];
        if q == c {
            continue;
        }
        if view.opaque(q) {
            return false;
        }
    }
    true
}

/// `bodyFits(view, S, avoid)`: room above, no hazard beside, nobody near.
pub fn body_fits(view: &mut SView, s: P3, avoid: &[[f64; 3]]) -> bool {
    if !view.free(s) || !view.free([s[0], s[1] + 1, s[2]]) {
        return false;
    }
    for o in avoid {
        if (o[0] - (s[0] as f64 + 0.5)).abs() < 2.2
            && (o[2] - (s[2] as f64 + 0.5)).abs() < 2.2
            && (o[1] - s[1] as f64).abs() < 3.0
        {
            return false;
        }
    }
    for [dx, dz] in [[1, 0], [-1, 0], [0, 1], [0, -1]] {
        let k = view.kind([s[0] + dx, s[1], s[2] + dz]);
        if k == K::Danger || k == K::Liquid {
            return false;
        }
    }
    true
}

/// `hasExit(view, S)`: a neighbour a body can stand in at its level, one step up or one down.
pub fn has_exit(view: &mut SView, s: P3) -> bool {
    for [dx, dz] in [[1, 0], [-1, 0], [0, 1], [0, -1]] {
        let (x, z) = (s[0] + dx, s[2] + dz);
        if view.free([x, s[1], z])
            && view.free([x, s[1] + 1, z])
            && (view.solid([x, s[1] - 1, z])
                || (view.free([x, s[1] - 1, z]) && view.solid([x, s[1] - 2, z])))
        {
            return true;
        }
        if view.solid([x, s[1], z])
            && view.free([x, s[1] + 1, z])
            && view.free([x, s[1] + 2, z])
            && view.free([s[0], s[1] + 2, s[2]])
        {
            return true;
        }
    }
    false
}

/// One cell a station serves: the plan cell, the support to click (None: the cell itself, a bucket on a waterlogged block), the temporary
/// support beside it, the jump placement at the feet.
#[derive(Clone, Debug, PartialEq)]
pub struct Serve {
    pub cell: usize,
    pub sup: Option<Dir>,
    pub temp: Option<P3>,
    pub jump: bool,
}

/// `o.first(c)`: can the cell go now (run.js cellReady).
pub type FirstFn<'f> = &'f dyn Fn(&mut dyn View, &Cell) -> bool;

/// `ok(c, local)`: may the cell go now, given the keys placed so far from this station (run.js readyLocal).
pub type OkFn<'f> = &'f dyn Fn(&mut dyn View, &Cell, &HashSet<Key>) -> bool;

/// `serves(view, S, cells, T, ok)`.
pub fn serves(
    view: &mut SView,
    plan: &Plan,
    s: P3,
    cells: &[usize],
    t: Option<P3>,
    ok: Option<OkFn>,
) -> Vec<Serve> {
    let mut out: Vec<Serve> = Vec::new();
    let mut local: HashSet<P3> = HashSet::new();
    let mut done: HashSet<Key> = HashSet::new();
    let mut slf: Option<usize> = None;
    for &ci in cells {
        let c = &plan.cells[ci];
        let p = c.p;
        if p[0] == s[0] && p[2] == s[2] && (p[1] == s[1] || p[1] == s[1] + 1) {
            if slf.is_none() && p[1] == s[1] {
                slf = Some(ci);
            }
            continue;
        }
        if view.others.iter().any(|o| {
            o[0].floor() as i32 == p[0]
                && o[2].floor() as i32 == p[2]
                && (o[1].floor() as i32 - p[1]).abs() <= 1
        }) {
            continue;
        }
        if let Some(ok) = ok {
            if !ok(&mut *view.w, c, &done) {
                continue;
            }
        }
        let mut pick: Option<Option<Dir>> = None;
        let mut tmp: Option<P3> = None;
        if c.waterlog {
            if reach_to(s, p) <= REACH_FLUID && view.present(p) && sees(view, s, p) {
                pick = Some(None);
            }
        } else {
            // `c.dirs || DIRS`: every plan cell has its dirs (an empty list is truthy in JS)
            let dirs: &[Dir] = &c.dirs;
            let mut order: Vec<Dir> = Vec::with_capacity(6);
            match c.sup {
                Some(sd) if dirs.contains(&sd) => {
                    order.push(sd);
                    order.extend(dirs.iter().copied().filter(|&d| d != sd));
                }
                _ => order.extend_from_slice(dirs),
            }
            for d in order {
                let q = at(p, d);
                let present = view.present(q) || local.contains(&q) || t == Some(q);
                if !present || reach_to(s, q) > if c.fluid { REACH_FLUID } else { REACH } {
                    continue;
                }
                if c.fluid && !view.solid(q) && !local.contains(&q) {
                    continue;
                }
                if c.fluid && d == Dir::Down && (s[1] as f64 + EYE) < (q[1] as f64 + 1.3) {
                    continue;
                }
                if c.fluid && !line_clear(view, s, q, d.opp()) {
                    continue;
                }
                pick = Some(Some(d));
                break;
            }
        }
        if pick.is_none() && !c.fluid && !c.waterlog {
            let dirs: &[Dir] = &c.dirs;
            let mut any = false;
            for &d in dirs {
                let q = at(p, d);
                if view.present(q) || local.contains(&q) || t == Some(q) {
                    any = true;
                    break;
                }
            }
            if !any {
                for &d in dirs {
                    let tt = at(p, d);
                    if !view.free(tt)
                        || (view.cell_set.contains(&tt) && !c.temp_in_struct)
                        || (tt[0] == s[0] && tt[2] == s[2] && (tt[1] == s[1] || tt[1] == s[1] + 1))
                        || reach_to(s, tt) > REACH
                    {
                        continue;
                    }
                    let mut u = false;
                    for e in DIRS {
                        let q = at(tt, e);
                        if q == p {
                            continue;
                        }
                        let present = view.present(q) || local.contains(&q) || t == Some(q);
                        if present
                            && (view.solid(q) || local.contains(&q))
                            && reach_to(s, q) <= REACH
                        {
                            u = true;
                            break;
                        }
                    }
                    if u {
                        pick = Some(Some(d));
                        tmp = Some(tt);
                        break;
                    }
                }
            }
        }
        if let Some(sup) = pick {
            out.push(Serve {
                cell: ci,
                sup,
                temp: tmp,
                jump: false,
            });
            done.insert(c.k);
            if !c.waterlog {
                local.insert(p);
            }
        }
    }
    // the cell at the feet itself, last: the bot jumps and places it under its feet (a full cube only, from a block under the feet)
    if let (Some(si), None) = (slf, t) {
        let c = &plan.cells[si];
        let n = crate::work::pat::bare(&c.block);
        let cube = !(n.ends_with("_wall")
            || n.ends_with("_fence")
            || n.ends_with("_fence_gate")
            || n.ends_with("snow"))
            && !partial(n);
        let dirs: &[Dir] = &c.dirs;
        if !c.fluid
            && !c.waterlog
            && cube
            && dirs.contains(&Dir::Down)
            && view.solid([s[0], s[1] - 1, s[2]])
            && view.free([s[0], s[1] + 2, s[2]])
            && ok.is_none_or(|ok| ok(&mut *view.w, c, &done))
        {
            out.push(Serve {
                cell: si,
                sup: Some(Dir::Down),
                temp: None,
                jump: true,
            });
        }
    }
    out
}

/// A straight bridge to floor cell T from a native floor at the same level.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bridge {
    pub g: i32,
    pub from: P3,
    pub far: bool,
}

/// `bridgeTo(view, T, maxGap)`.
pub fn bridge_to(view: &mut SView, t: P3, max_gap: i32) -> Option<Bridge> {
    let mut best: Option<Bridge> = None;
    for [dx, dz] in [[1, 0], [-1, 0], [0, 1], [0, -1]] {
        for g in 1..=max_gap {
            let f = [t[0] - dx * g, t[1], t[2] - dz * g];
            if view.solid(f)
                && view.free([f[0], f[1] + 1, f[2]])
                && view.free([f[0], f[1] + 2, f[2]])
            {
                if best.is_none_or(|b| g < b.g) {
                    best = Some(Bridge {
                        g,
                        from: f,
                        far: false,
                    });
                }
                break;
            }
            if !view.free(f) || view.cell_set.contains(&f) {
                break;
            }
        }
    }
    best
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SKind {
    Native,
    Pillar,
}
impl SKind {
    pub fn name(self) -> &'static str {
        match self {
            SKind::Native => "native",
            SKind::Pillar => "pillar",
        }
    }
}

/// A chosen station.
#[derive(Clone, Debug, PartialEq)]
pub struct Station {
    pub s: P3,
    pub kind: SKind,
    pub serves: Vec<Serve>,
    pub base: Option<P3>,
    pub bridge: Option<Bridge>,
    pub score: f64,
}

/// The counts of `o.diag` (a key absent in JS is 0 here).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Diag {
    pub tested: u32,
    pub skipped: u32,
    pub body: u32,
    pub no_exit: u32,
    pub no_walk: u32,
    pub floors: u32,
    pub no_serve: u32,
    pub not_first: u32,
    pub no_base: u32,
}

impl Diag {
    /// The JS object's entries (only the keys JS would have set), in the order they were first set.
    pub fn entries(&self) -> Vec<(&'static str, u32)> {
        let all = [
            ("tested", self.tested),
            ("skipped", self.skipped),
            ("body", self.body),
            ("noExit", self.no_exit),
            ("noWalk", self.no_walk),
            ("floors", self.floors),
            ("noServe", self.no_serve),
            ("notFirst", self.not_first),
            ("noBase", self.no_base),
        ];
        all.into_iter().filter(|e| e.1 > 0).collect()
    }
}

/// The options of `chooseStation`.
pub struct Choose<'f> {
    pub from: Option<P3>,
    pub avoid: Vec<[f64; 3]>,
    pub skip: HashSet<P3>,
    pub ok: Option<OkFn<'f>>,
    /// `o.first(c)`
    pub first: Option<FirstFn<'f>>,
    /// `o.reach(x, y, z)`: where the bot can walk from here (None: anywhere)
    pub reach: Option<&'f dyn Fn(P3) -> bool>,
    pub lookahead: usize,
    pub max_climb: i32,
    pub diag: bool,
}

impl Default for Choose<'_> {
    fn default() -> Self {
        Choose {
            from: None,
            avoid: Vec::new(),
            skip: HashSet::new(),
            ok: None,
            first: None,
            reach: None,
            lookahead: 40,
            max_climb: 48,
            diag: false,
        }
    }
}

/// `chooseStation(view, cells, o)`: where to stand for the next cells (`cells`: plan indices that can be placed now, in order).
pub fn choose_station(
    view: &mut SView,
    plan: &Plan,
    cells: &[usize],
    o: &Choose,
    dg: &mut Diag,
) -> Option<Station> {
    if cells.is_empty() {
        return None;
    }
    view.others = o.avoid.clone();
    let from = o.from.unwrap_or(plan.cells[cells[0]].p);
    let look = &cells[..cells
        .len()
        .min(if o.lookahead == 0 { 40 } else { o.lookahead })];
    let empty: HashSet<Key> = HashSet::new();
    let mut c0 = look[0];
    for &ci in look {
        let c = &plan.cells[ci];
        let ok1 = o.ok.is_none_or(|ok| ok(&mut *view.w, c, &empty));
        if ok1 && o.first.is_none_or(|f| f(&mut *view.w, c)) {
            c0 = ci;
            break;
        }
    }
    const R: i32 = 5;
    let mut best: Option<Station> = None;
    let cp = plan.cells[c0].p;
    let mut consider = |view: &mut SView,
                        s: P3,
                        kind: SKind,
                        t: Option<P3>,
                        base: Option<P3>,
                        br: Option<Bridge>,
                        dg: &mut Diag| {
        let sv = serves(view, plan, s, look, t, o.ok);
        if o.diag {
            dg.floors += 1;
            if sv.is_empty() {
                dg.no_serve += 1;
            } else if !sv.iter().any(|q| q.cell == c0) {
                dg.not_first += 1;
            }
        }
        if sv.is_empty() || !sv.iter().any(|q| q.cell == c0) {
            return;
        }
        let here = s == from;
        let flat = ((s[0] - from[0]).abs() + (s[2] - from[2]).abs()) as f64;
        let dy = (s[1] - from[1]).abs() as f64;
        let mut cost = 0.0;
        if !here {
            cost = if kind == SKind::Native {
                20.0 + 2.5 * flat + 5.0 * dy
            } else {
                let by = base.map_or(0, |b| b[1]);
                let climb = 40.0 + 26.0 * ((s[1] - 1 - by) as f64).max(0.0) + flat;
                let bridge = match br {
                    Some(b) => 45.0 + 20.0 * b.g as f64 + flat,
                    None => f64::INFINITY,
                };
                climb.min(bridge)
            };
        }
        let above = sv
            .iter()
            .filter(|q| s[1] + 1 >= plan.cells[q.cell].p[1])
            .count() as f64;
        let jump = if sv.iter().any(|q| q.jump) { 3.0 } else { 0.0 };
        let score = 12.0 * sv.len() as f64 + 3.0 * above - cost - jump;
        if best.as_ref().is_none_or(|b| score > b.score) {
            best = Some(Station {
                s,
                kind,
                serves: sv,
                base,
                bridge: br,
                score,
            });
        }
    };
    let walkable = |c: P3| {
        o.reach.is_none_or(|r| {
            (c[0] == from[0] && c[1] + 1 == from[1] && c[2] == from[2]) || r([c[0], c[1] + 1, c[2]])
        })
    };
    for dx in -R..=R {
        for dz in -R..=R {
            for dy in -5..=4 {
                let s = [cp[0] + dx, cp[1] + dy, cp[2] + dz];
                if o.diag {
                    dg.tested += 1;
                }
                if o.skip.contains(&s) {
                    if o.diag {
                        dg.skipped += 1;
                    }
                    continue;
                }
                if !body_fits(view, s, &o.avoid) {
                    if o.diag {
                        dg.body += 1;
                    }
                    continue;
                }
                if view.solid([s[0], s[1] - 1, s[2]]) {
                    let stay = s == from;
                    if !stay && !has_exit(view, s) {
                        if o.diag {
                            dg.no_exit += 1;
                        }
                        continue;
                    }
                    if let Some(r) = o.reach {
                        if !stay && !r(s) {
                            if o.diag {
                                dg.no_walk += 1;
                            }
                            continue;
                        }
                    }
                    consider(view, s, SKind::Native, None, None, None, dg);
                    continue;
                }
                let t = [s[0], s[1] - 1, s[2]];
                if !view.free(t) || view.cell_set.contains(&t) {
                    continue;
                }
                let mut base: Option<P3> = None;
                let mc = if o.max_climb == 0 { 48 } else { o.max_climb };
                for k in 1..=mc {
                    let y = t[1] - k;
                    let kd = view.kind([s[0], y, s[2]]);
                    if kd == K::Solid {
                        base = Some([s[0], y, s[2]]);
                        break;
                    }
                    if kd != K::Air {
                        break;
                    }
                }
                let mut br = bridge_to(view, t, 5);
                if let Some(b) = base {
                    if !walkable(b) {
                        if o.diag {
                            dg.no_base += 1;
                        }
                        base = None;
                    }
                }
                if br.is_some_and(|b| !walkable(b.from)) {
                    br = None;
                }
                if base.is_none() && br.is_none() {
                    let mut near: Option<P3> = None;
                    'n: for ax in -6..=6 {
                        for az in -6..=6 {
                            for ay in (-14..=0).rev() {
                                let f = [s[0] + ax, s[1] - 1 + ay, s[2] + az];
                                if view.solid(f)
                                    && view.free([f[0], f[1] + 1, f[2]])
                                    && view.free([f[0], f[1] + 2, f[2]])
                                    && walkable(f)
                                {
                                    near = Some(f);
                                    break 'n;
                                }
                            }
                        }
                    }
                    if let Some(nr) = near {
                        consider(
                            view,
                            s,
                            SKind::Pillar,
                            Some(t),
                            Some(nr),
                            Some(Bridge {
                                g: 6,
                                from: nr,
                                far: true,
                            }),
                            dg,
                        );
                    }
                } else {
                    consider(
                        view,
                        s,
                        SKind::Pillar,
                        Some(t),
                        Some(base.unwrap_or([s[0], s[1] - 2, s[2]])),
                        br,
                        dg,
                    );
                }
            }
        }
    }
    best
}

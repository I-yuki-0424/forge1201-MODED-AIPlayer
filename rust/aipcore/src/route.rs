//! The chunk-exit movement router's computation: src/experts/route/{candidates,features,policy}.js in one call per decision. The control loop (router.js: it awaits the
//! game's moves) stays in JS and asks `decide` for the candidates, their features and the policy's scores; the path calculator's reach comes in as an input.
//! Every float operation is in the order of the JS code (parity test tests/test_core_route_pure.js compares bits), with V8's own `Math.hypot`/`tanh` (jsmath.rs).

use crate::flags::{R_PASS, R_SOLID, R_WATER};
use crate::fx::{cell, FxMap, FxSet};
use crate::jsmath::{self as js, hypot};
use crate::table::Table;
use crate::world::{Cached, Rules, World};
use std::cmp::Ordering;

pub const DK: usize = 21;
pub const DC: usize = 9;
pub const MAX_K: usize = 48;
/// Rule kind: `bot.__avoidFloor(x, y, z)` (another bot's scaffolding is no floor).
pub const RULE_AVOID_FLOOR: u32 = 1;
const WP_RADIUS: i32 = 2;
const PER_COLUMN: usize = 2;

/// Cells by walking kind (src/skills/world.js): the flag bits R_* of the state's table row; a cell whose chunk is not loaded has no kind ('unknown').
pub struct Cells<'a, W: World, R: Rules> {
    w: Cached<W>,
    t: &'a Table,
    rules: R,
    use_rules: bool,
    avoid: FxMap<u64, bool>,
}

impl<'a, W: World, R: Rules> Cells<'a, W, R> {
    pub fn new(world: W, t: &'a Table, rules: R, use_rules: bool) -> Self {
        Cells {
            w: Cached::new(world),
            t,
            rules,
            use_rules,
            avoid: FxMap::default(),
        }
    }
    #[inline]
    pub fn state(&mut self, x: i32, y: i32, z: i32) -> Option<u32> {
        self.w.state(x, y, z)
    }
    #[inline]
    pub fn has(&mut self, x: i32, y: i32, z: i32, bit: u64) -> bool {
        match self.w.state(x, y, z) {
            Some(s) => self.t.has(s, bit),
            None => false,
        }
    }
    #[inline]
    pub fn pass(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.has(x, y, z, R_PASS)
    }
    #[inline]
    pub fn solid(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.has(x, y, z, R_SOLID)
    }
    #[inline]
    pub fn water(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.has(x, y, z, R_WATER)
    }
    fn avoid_floor(&mut self, x: i32, y: i32, z: i32) -> bool {
        if !self.use_rules {
            return false;
        }
        let k = cell(x, y, z);
        if let Some(&v) = self.avoid.get(&k) {
            return v;
        }
        let v = self.rules.rule(RULE_AVOID_FLOOR, x, y, z) != 0.0;
        self.avoid.insert(k, v);
        v
    }
    /// world.js `standable`: feet and head free, solid below, no one's scaffolding.
    pub fn standable(&mut self, x: i32, y: i32, z: i32) -> bool {
        self.pass(x, y, z)
            && self.pass(x, y + 1, z)
            && self.solid(x, y - 1, z)
            && !self.avoid_floor(x, y - 1, z)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Side {
    Fwd,
    Lat,
    Back,
    Wp,
    Reach,
}
impl Side {
    pub fn code(self) -> f64 {
        self as u8 as f64
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Cand {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub side: Side,
    pub dir: (i32, i32),
    pub diag: f64,
    pub off: f64,
    pub rc: Option<f64>,
}

fn cand(x: i32, y: i32, z: i32, side: Side, dir: (i32, i32), diag: f64, off: f64) -> Cand {
    Cand {
        x,
        y,
        z,
        side,
        dir,
        diag,
        off,
        rc: None,
    }
}

fn chunk_of(v: i32) -> i32 {
    v.div_euclid(16)
}
fn sgn(v: i32) -> i32 {
    v.signum()
}
fn hd(ax: f64, az: f64, bx: f64, bz: f64) -> f64 {
    hypot([ax - bx, az - bz])
}

/// candidates.js `chunkStep`.
pub fn chunk_step(c0: (i32, i32), c1: (i32, i32)) -> (i32, i32) {
    let (dx, dz) = (c1.0 - c0.0, c1.1 - c0.1);
    let n = dx.abs().max(dz.abs());
    if n == 0 {
        return (0, 0);
    }
    let r = |d: i32| js::round(d.abs() as f64 / n as f64) as i32;
    (sgn(dx) * r(dx), sgn(dz) * r(dz))
}

/// Standable cells of the column x, z between y0 and y1, top first.
fn stands<W: World, R: Rules>(c: &mut Cells<W, R>, x: i32, z: i32, y0: i32, y1: i32) -> Vec<i32> {
    (y0..=y1).rev().filter(|&y| c.standable(x, y, z)).collect()
}

/// The stands of a column nearest `to_y` first (stable), at most `n`.
fn nearest<W: World, R: Rules>(
    c: &mut Cells<W, R>,
    x: i32,
    z: i32,
    (y0, y1): (i32, i32),
    to_y: i32,
    n: usize,
) -> Vec<i32> {
    let mut ys = stands(c, x, z, y0, y1);
    ys.sort_by_key(|&y| (y - to_y).abs());
    ys.truncate(n);
    ys
}

/// candidates.js `exitCandidates`.
pub fn exit_candidates<W: World, R: Rules>(
    c: &mut Cells<W, R>,
    here: (i32, i32, i32),
    to: (i32, i32),
    back: bool,
    ty: Option<i32>,
) -> Vec<Cand> {
    let c0 = (chunk_of(here.0), chunk_of(here.2));
    let step = chunk_step(c0, (chunk_of(to.0), chunk_of(to.1)));
    let t = ty.unwrap_or(here.1);
    let y_top = 318.min(here.1.max(t) + 6);
    let y_bot = (-63).max(here.1.min(t) - 6);
    let mut out = Vec::new();
    for (sx, sz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
        let dot = sx * step.0 + sz * step.1;
        let side = match dot.cmp(&0) {
            Ordering::Greater => Side::Fwd,
            Ordering::Equal => Side::Lat,
            Ordering::Less => Side::Back,
        };
        if side == Side::Back && !back {
            continue;
        }
        let ex = if sx > 0 {
            16 * (c0.0 + 1)
        } else {
            16 * c0.0 - 1
        };
        let ez = if sz > 0 {
            16 * (c0.1 + 1)
        } else {
            16 * c0.1 - 1
        };
        for i in 0..16 {
            let x = if sx != 0 { ex } else { 16 * c0.0 + i };
            let z = if sz != 0 { ez } else { 16 * c0.1 + i };
            for y in nearest(c, x, z, (y_bot, y_top), here.1, PER_COLUMN) {
                out.push(cand(x, y, z, side, (sx, sz), 0.0, 0.0));
            }
        }
    }
    if step.0 != 0 && step.1 != 0 {
        let x = if step.0 > 0 {
            16 * (c0.0 + 1)
        } else {
            16 * c0.0 - 1
        };
        let z = if step.1 > 0 {
            16 * (c0.1 + 1)
        } else {
            16 * c0.1 - 1
        };
        for y in nearest(c, x, z, (y_bot, y_top), here.1, PER_COLUMN) {
            out.push(cand(x, y, z, Side::Fwd, step, 1.0, 0.0));
        }
    }
    out
}

/// candidates.js `waypointCandidates`.
pub fn waypoint_candidates<W: World, R: Rules>(
    c: &mut Cells<W, R>,
    here: (i32, i32, i32),
    to: (i32, i32),
    frac: f64,
    ty: Option<i32>,
) -> Vec<Cand> {
    let (hx, hy, hz) = (here.0 as f64, here.1 as f64, here.2 as f64);
    let px = hx + (to.0 as f64 - hx) * frac;
    let pz = hz + (to.1 as f64 - hz) * frac;
    let py = match ty {
        None => here.1,
        Some(t) => js::round(hy + (t as f64 - hy) * frac) as i32,
    };
    let (ux, uz) = (to.0 - here.0, to.1 - here.2);
    let dir = if ux.abs() >= uz.abs() {
        (sgn(ux), 0)
    } else {
        (0, sgn(uz))
    };
    let (rx, rz) = (js::round(px) as i32, js::round(pz) as i32);
    let mut out = Vec::new();
    for dx in -WP_RADIUS..=WP_RADIUS {
        for dz in -WP_RADIUS..=WP_RADIUS {
            let (x, z) = (rx + dx, rz + dz);
            for y in nearest(c, x, z, (py - 4, py + 4), py, 1) {
                let off = hypot([x as f64 - px, z as f64 - pz]);
                out.push(cand(x, y, z, Side::Wp, dir, 0.0, off));
            }
        }
    }
    out
}

/// candidates.js `ahead`: the share of the 3 x 5 patch beyond a cell that can be stood on at about its level, is water, is walled in, and its mean rise.
pub fn ahead<W: World, R: Rules>(
    c: &mut Cells<W, R>,
    p: (i32, i32, i32),
    dir: (i32, i32),
) -> [f64; 4] {
    let (dx, dz) = if dir.0 != 0 || dir.1 != 0 {
        dir
    } else {
        (1, 0)
    };
    let (px, pz) = (-dz, dx);
    let (mut open, mut water, mut wall, mut rise, mut n) = (0, 0, 0, 0, 0);
    for a in 1..=5 {
        for s in -1..=1 {
            let (x, z) = (p.0 + dx * a + px * s, p.2 + dz * a + pz * s);
            n += 1;
            if let Some(y) = (p.1 - 3..=p.1 + 3).rev().find(|&y| c.standable(x, y, z)) {
                open += 1;
                rise += y - p.1;
                continue;
            }
            if c.water(x, p.1, z) || c.water(x, p.1 - 1, z) {
                water += 1;
            } else if c.solid(x, p.1, z) || c.solid(x, p.1 + 1, z) {
                wall += 1;
            }
        }
    }
    let (nf, of) = (n as f64, open as f64);
    [
        of / nf,
        water as f64 / nf,
        wall as f64 / nf,
        if open > 0 {
            rise as f64 / of / 3.0
        } else {
            0.0
        },
    ]
}

/// candidates.js `frontierCandidates`: cells of the path calculator's reach (`reach`: x, y, z, cost per cell) that gain most toward the arrival point, 4 blocks apart.
fn frontier(
    reach: &[f64],
    here: (i32, i32, i32),
    to: (i32, i32),
    ty: Option<i32>,
    k: usize,
) -> Vec<Cand> {
    let d3 = |x: i32, y: i32, z: i32| {
        hypot([
            x as f64 - to.0 as f64,
            z as f64 - to.1 as f64,
            ty.map_or(0.0, |t| (y - t) as f64),
        ])
    };
    let d0 = d3(here.0, here.1, here.2);
    let mut best: Vec<(f64, i32, i32, i32)> = Vec::new();
    for r in reach.as_chunks::<4>().0 {
        let (x, y, z) = (r[0] as i32, r[1] as i32, r[2] as i32);
        let g = d0 - d3(x, y, z);
        if g <= 1.0 {
            continue;
        }
        best.push((g, x, y, z));
    }
    best.sort_by(|a, b| {
        let d = b.0 - a.0;
        if d != 0.0 && !d.is_nan() {
            return if d < 0.0 {
                Ordering::Less
            } else {
                Ordering::Greater
            };
        }
        a.1.cmp(&b.1).then(a.3.cmp(&b.3)).then(a.2.cmp(&b.2))
    });
    let mut out: Vec<Cand> = Vec::new();
    for &(_, x, y, z) in &best {
        if out.len() >= k {
            break;
        }
        if out
            .iter()
            .any(|o| (o.x - x).abs().max((o.z - z).abs()) < 4 && (o.y - y).abs() <= 2)
        {
            continue;
        }
        let (dx, dz) = (to.0 - x, to.1 - z);
        let dir = if dx.abs() >= dz.abs() {
            (sgn(dx), 0)
        } else {
            (0, sgn(dz))
        };
        out.push(cand(x, y, z, Side::Reach, dir, 0.0, 0.0));
    }
    out
}

/// One decision's inputs (router.js state at the moment of the decision).
pub struct Input<'a> {
    pub here: (i32, i32, i32),
    pub to: (i32, i32),
    pub ty: Option<i32>,
    pub in_dest: bool,
    pub wp_left: i32,
    pub stalls: f64,
    pub legs: f64,
    pub fails_leg: f64,
    pub back: bool,
    pub no_frontier: bool,
    /// the path calculator's reach: x, y, z, cost per cell, in its order
    pub reach: &'a [f64],
    pub radius: f64,
    pub complete: bool,
    /// chunk visit counts: cx, cz, count
    pub visits: &'a [(i32, i32, f64)],
    pub failed: &'a [(i32, i32, i32)],
    pub prev: Option<(i32, i32)>,
    pub mv: Option<(f64, f64)>,
}

/// The policy (policy.js): score = lin . x + w2 . tanh(W1 x + b1), x = [DK candidate features, DC context].
pub struct Model<'a> {
    pub hidden: usize,
    pub lin: &'a [f64],
    pub w1: &'a [f64],
    pub b1: &'a [f64],
    pub w2: &'a [f64],
}

impl<'a> Model<'a> {
    /// From the flat vector lin[DIN], W1[DIN x H] row-major, b1[H], w2[H].
    pub fn from_params(v: &'a [f64], hidden: usize) -> Option<Model<'a>> {
        let din = DK + DC;
        if v.len() != din + din * hidden + 2 * hidden {
            return None;
        }
        let (lin, r) = v.split_at(din);
        let (w1, r) = r.split_at(din * hidden);
        let (b1, w2) = r.split_at(hidden);
        Some(Model {
            hidden,
            lin,
            w1,
            b1,
            w2,
        })
    }

    // the loops keep the JS code's index order (the float sums must come out bit for bit)
    #[allow(clippy::needless_range_loop)]
    pub fn scores(&self, feat: &[f64], ctx: &[f64; DC], k: usize) -> Vec<f64> {
        let h = self.hidden;
        let mut base = 0.0;
        for j in 0..DC {
            base += self.lin[DK + j] * ctx[j];
        }
        let mut pre0 = self.b1.to_vec();
        for j in 0..DC {
            let x = ctx[j];
            if x == 0.0 {
                continue;
            }
            let r = (DK + j) * h;
            for u in 0..h {
                pre0[u] += x * self.w1[r + u];
            }
        }
        let mut hid = vec![0.0; h];
        let mut out = Vec::with_capacity(k);
        for c in 0..k {
            let mut s = base;
            hid.copy_from_slice(&pre0);
            for i in 0..DK {
                let x = feat[c * DK + i];
                if x == 0.0 {
                    continue;
                }
                s += self.lin[i] * x;
                let r = i * h;
                for u in 0..h {
                    hid[u] += x * self.w1[r + u];
                }
            }
            for u in 0..h {
                s += self.w2[u] * js::tanh(hid[u]);
            }
            out.push(s);
        }
        out
    }
}

/// policy.js `argmax`: the first best, None for no scores.
pub fn argmax(s: &[f64]) -> Option<usize> {
    let mut b: Option<usize> = None;
    for (k, &v) in s.iter().enumerate() {
        if b.is_none_or(|i| v > s[i]) {
            b = Some(k);
        }
    }
    b
}

pub struct Decision {
    pub cands: Vec<Cand>,
    pub feat: Vec<f64>,
    pub ctx: [f64; DC],
    pub scores: Vec<f64>,
    pub pick: usize,
}

/// features.js `build`: the candidates kept (at most MAX_K), DK numbers each, and the context vector.
fn build<W: World, R: Rules>(
    c: &mut Cells<W, R>,
    inp: &Input,
    mut cands: Vec<Cand>,
) -> (Vec<Cand>, Vec<f64>, [f64; DC]) {
    let (here, to) = (inp.here, inp.to);
    let (hx, hy, hz) = (here.0 as f64, here.1 as f64, here.2 as f64);
    let (tx, tz) = (to.0 as f64, to.1 as f64);
    let d0 = hd(hx, hz, tx, tz);
    let dd = if d0 == 0.0 || d0.is_nan() { 1.0 } else { d0 };
    let (ux, uz) = ((tx - hx) / dd, (tz - hz) / dd);
    let fwd: Vec<&Cand> = cands.iter().filter(|q| q.side == Side::Fwd).collect();
    let blocked = if inp.in_dest {
        0.0
    } else if fwd.is_empty() {
        1.0
    } else {
        1.0 - fwd.iter().filter(|q| q.rc.is_some()).count() as f64 / fwd.len() as f64
    };
    let (pmn, pm) = match inp.mv {
        Some((x, z)) => (hypot([x, z]), (x, z)),
        None => (0.0, (0.0, 0.0)),
    };
    if cands.len() > MAX_K {
        let hds: Vec<f64> = cands
            .iter()
            .map(|q| hd(q.x as f64, q.z as f64, tx, tz))
            .collect();
        let mut idx: Vec<usize> = (0..cands.len()).collect();
        idx.sort_by(|&i, &j| {
            let (a, b) = (&cands[i], &cands[j]);
            let r = (b.rc.is_some() as i32) - (a.rc.is_some() as i32);
            if r != 0 {
                return r.cmp(&0);
            }
            let d = (d0 - hds[j]) - (d0 - hds[i]);
            if d != 0.0 && !d.is_nan() {
                return if d < 0.0 {
                    Ordering::Less
                } else {
                    Ordering::Greater
                };
            }
            a.x.cmp(&b.x).then(a.z.cmp(&b.z)).then(a.y.cmp(&b.y))
        });
        cands = idx.into_iter().take(MAX_K).map(|i| cands[i]).collect();
    }
    let k = cands.len();
    let mut feat = vec![0.0; k * DK];
    let visits: FxMap<(i32, i32), f64> = inp.visits.iter().map(|&(a, b, n)| ((a, b), n)).collect();
    for (ci, q) in cands.iter().enumerate() {
        let o = ci * DK;
        let (qx, qy, qz) = (q.x as f64, q.y as f64, q.z as f64);
        let d1 = hd(qx, qz, tx, tz);
        let a = ahead(c, (q.x, q.y, q.z), q.dir);
        let lat = (qx - hx) * -uz + (qz - hz) * ux;
        let tabu = inp
            .failed
            .iter()
            .any(|f| (f.0 - q.x).abs() <= 2 && (f.2 - q.z).abs() <= 2 && (f.1 - q.y).abs() <= 3);
        let key = (chunk_of(q.x), chunk_of(q.z));
        let f = &mut feat[o..o + DK];
        f[0] = js::clip((d0 - d1) / 16.0, -1.5, 1.5);
        f[1] = js::clip(d1 / 256.0, 0.0, 1.0);
        f[2] = js::clip(lat / 16.0, -2.0, 2.0);
        f[3] = js::clip((qy - hy) / 32.0, -2.0, 2.0);
        f[4] = inp
            .ty
            .map_or(0.0, |t| js::clip((t - q.y).abs() as f64 / 64.0, 0.0, 2.0));
        f[5] = inp.ty.map_or(0.0, |t| {
            js::clip(
                (((t - here.1).abs() - (t - q.y).abs()) as f64) / 16.0,
                -2.0,
                2.0,
            )
        });
        f[6] = q.rc.is_some() as u8 as f64;
        f[7] = q.rc.map_or(0.0, |r| js::clip(r / 64.0, 0.0, 2.0));
        f[8] = ((q.x - here.0).abs().max((q.z - here.2).abs()) as f64 <= inp.radius) as u8 as f64;
        f[9] = a[0];
        f[10] = a[1];
        f[11] = a[2];
        f[12] = a[3];
        f[13] = js::clip(visits.get(&key).copied().unwrap_or(0.0) / 3.0, 0.0, 2.0);
        f[14] = tabu as u8 as f64;
        f[15] = (q.side == Side::Back || inp.prev == Some(key)) as u8 as f64;
        f[16] = (q.side == Side::Lat) as u8 as f64;
        f[17] = if q.side == Side::Wp {
            js::clip(q.off / 4.0, 0.0, 1.0)
        } else {
            q.diag
        };
        let (mx, mz) = (qx - hx, qz - hz);
        let mn = hypot([mx, mz]);
        f[18] = if pmn > 0.5 && mn > 0.5 {
            (mx * pm.0 + mz * pm.1) / (mn * pmn)
        } else {
            0.0
        };
        f[19] = (q.side == Side::Reach) as u8 as f64;
        f[20] = if q.side == Side::Lat || q.side == Side::Reach {
            blocked
        } else {
            0.0
        };
    }
    let mut ctx = [0.0; DC];
    ctx[0] = js::clip(d0 / 256.0, 0.0, 1.5);
    ctx[1] = inp.ty.map_or(0.0, |t| {
        js::clip((t - here.1).abs() as f64 / 64.0, 0.0, 2.0)
    });
    ctx[2] = js::clip(inp.stalls / 3.0, 0.0, 2.0);
    ctx[3] = js::clip(inp.legs / 20.0, 0.0, 2.0);
    ctx[4] = inp.in_dest as u8 as f64;
    ctx[5] = k as f64 / MAX_K as f64;
    ctx[6] = inp.complete as u8 as f64;
    ctx[7] = js::clip(inp.fails_leg / 4.0, 0.0, 2.0);
    ctx[8] = blocked;
    (cands, feat, ctx)
}

/// router.js's candidate step and `P.scores`: None when no cell to stand on exists at the chunk border (the caller fails the walk).
pub fn decide<W: World, R: Rules>(
    c: &mut Cells<W, R>,
    inp: &Input,
    model: &Model,
) -> Option<Decision> {
    let (here, to, ty) = (inp.here, inp.to, inp.ty);
    let mut cands = if inp.in_dest {
        let exact = inp.wp_left <= 1
            && ty.is_some_and(|t| {
                c.state(to.0, t, to.1).is_some() && !stands(c, to.0, to.1, t, t).is_empty()
            });
        if exact {
            vec![cand(
                to.0,
                ty.unwrap_or(0),
                to.1,
                Side::Wp,
                (0, 0),
                0.0,
                0.0,
            )]
        } else {
            let frac = if inp.wp_left <= 1 {
                1.0
            } else {
                1.0 / (inp.wp_left as f64 + 1.0)
            };
            waypoint_candidates(c, here, to, frac, ty)
        }
    } else {
        exit_candidates(c, here, to, inp.back, ty)
    };
    if cands.is_empty() {
        cands = exit_candidates(c, here, to, true, ty);
    }
    if cands.is_empty() {
        return None;
    }
    let mut rc: FxMap<u64, f64> = FxMap::default();
    for r in inp.reach.as_chunks::<4>().0 {
        rc.insert(cell(r[0] as i32, r[1] as i32, r[2] as i32), r[3]);
    }
    if !inp.no_frontier && (!inp.in_dest || ty.is_some_and(|t| (t - here.1).abs() > 6)) {
        let have: FxSet<u64> = cands.iter().map(|q| cell(q.x, q.y, q.z)).collect();
        for q in frontier(inp.reach, here, to, ty, 8) {
            if !have.contains(&cell(q.x, q.y, q.z)) {
                cands.push(q);
            }
        }
    }
    for q in &mut cands {
        q.rc = rc.get(&cell(q.x, q.y, q.z)).copied();
    }
    let (cands, feat, ctx) = build(c, inp, cands);
    let scores = model.scores(&feat, &ctx, cands.len());
    let pick = argmax(&scores)?;
    Some(Decision {
        cands,
        feat,
        ctx,
        scores,
        pick,
    })
}

#[cfg(target_arch = "wasm32")]
mod wasm {
    use super::*;
    use crate::abi::{fail, slice, table, with_out, HostRules, HostWorld};
    use crate::world::NoRules;

    const HDR: usize = 29;

    /// One decision. `a`: [table, world, rules ctx (0: none), here x y z, to x z, ty (NaN: none), in_dest, wp_left, stalls, legs, fails_leg, back, no_frontier, reach radius,
    /// reach complete, prev (has, cx, cz), move (has, x, z), full, hidden, n_reach, n_visits, n_failed, then reach cells (x y z cost), visits (cx cz n), failed (x y z), model params].
    /// Out: [k, pick, score, chosen row (9)], and with `full`: ctx (9), scores (k), features (k x 21), rows (k x 9); a row is x y z side dirx dirz diag off rc (NaN: not reached).
    /// Returns 0, or 1 when there is no candidate at all.
    ///
    /// # Safety
    /// `a` from `alloc`, `n` f64s.
    #[no_mangle]
    pub unsafe extern "C" fn route_decide(a: *const f64, n: usize) -> i32 {
        let a = slice(a, n);
        if a.len() < HDR {
            return fail(-1, "route_decide: short input");
        }
        let Some(t) = table(a[0] as u32) else {
            return fail(-2, "route_decide: no such table");
        };
        let (nr, nv, nf) = (a[26] as usize, a[27] as usize, a[28] as usize);
        let hidden = a[25] as usize;
        let din = DK + DC;
        let np = din + din * hidden + 2 * hidden;
        if a.len() != HDR + nr * 4 + nv * 3 + nf * 3 + np {
            return fail(-1, "route_decide: input length");
        }
        let (reach, r) = a[HDR..].split_at(nr * 4);
        let (vs, r) = r.split_at(nv * 3);
        let (fs, params) = r.split_at(nf * 3);
        let visits: Vec<(i32, i32, f64)> = vs
            .as_chunks::<3>()
            .0
            .iter()
            .map(|v| (v[0] as i32, v[1] as i32, v[2]))
            .collect();
        let failed: Vec<(i32, i32, i32)> = fs
            .as_chunks::<3>()
            .0
            .iter()
            .map(|v| (v[0] as i32, v[1] as i32, v[2] as i32))
            .collect();
        let Some(model) = Model::from_params(params, hidden) else {
            return fail(-1, "route_decide: model size");
        };
        let inp = Input {
            here: (a[3] as i32, a[4] as i32, a[5] as i32),
            to: (a[6] as i32, a[7] as i32),
            ty: if a[8].is_nan() {
                None
            } else {
                Some(a[8] as i32)
            },
            in_dest: a[9] != 0.0,
            wp_left: a[10] as i32,
            stalls: a[11],
            legs: a[12],
            fails_leg: a[13],
            back: a[14] != 0.0,
            no_frontier: a[15] != 0.0,
            reach,
            radius: a[16],
            complete: a[17] != 0.0,
            visits: &visits,
            failed: &failed,
            prev: if a[18] != 0.0 {
                Some((a[19] as i32, a[20] as i32))
            } else {
                None
            },
            mv: if a[21] != 0.0 {
                Some((a[22], a[23]))
            } else {
                None
            },
        };
        let ctx = a[2] as u32;
        let d = if ctx > 0 {
            decide(
                &mut Cells::new(HostWorld(a[1] as u32), &t, HostRules(ctx), true),
                &inp,
                &model,
            )
        } else {
            decide(
                &mut Cells::new(HostWorld(a[1] as u32), &t, NoRules, false),
                &inp,
                &model,
            )
        };
        let Some(d) = d else {
            return 1;
        };
        let row = |q: &Cand| {
            [
                q.x as f64,
                q.y as f64,
                q.z as f64,
                q.side.code(),
                q.dir.0 as f64,
                q.dir.1 as f64,
                q.diag,
                q.off,
                q.rc.unwrap_or(f64::NAN),
            ]
        };
        with_out(|o| {
            o.extend_from_slice(&[d.cands.len() as f64, d.pick as f64, d.scores[d.pick]]);
            o.extend_from_slice(&row(&d.cands[d.pick]));
            if a[24] != 0.0 {
                o.extend_from_slice(&d.ctx);
                o.extend_from_slice(&d.scores);
                o.extend_from_slice(&d.feat);
                for q in &d.cands {
                    o.extend_from_slice(&row(q));
                }
            }
        });
        0
    }

    /// `Math.tanh` and `Math.hypot` of Rust, for the parity test of jsmath.rs: out = [tanh(x), hypot(x, y, z)].
    #[no_mangle]
    pub extern "C" fn route_math(x: f64, y: f64, z: f64) -> i32 {
        with_out(|o| {
            o.push(js::tanh(x));
            o.push(hypot([x, y, z]));
        });
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::{Grid, NoRules};

    // states: 0 air, 1 stone, 2 water
    fn table() -> Table {
        Table::from_rows(&[
            (R_PASS, vec![], vec![]),
            (R_SOLID, vec![], vec![]),
            (R_WATER, vec![], vec![]),
        ])
    }
    fn flat() -> Grid {
        let mut g = Grid::default();
        for x in -40..60 {
            for z in -40..60 {
                for y in 60..=63 {
                    g.set(x, y, z, 1);
                }
            }
        }
        g
    }
    fn model(h: usize) -> Vec<f64> {
        // the heuristic of policy.js (network part zero)
        let mut v = vec![0.0; DK + DC + (DK + DC) * h + 2 * h];
        for (i, w) in [
            (0, 2.0),
            (5, 2.5),
            (6, 4.0),
            (7, -1.0),
            (9, 1.0),
            (10, -1.0),
            (11, -1.5),
            (13, -1.5),
            (14, -8.0),
            (15, -2.0),
            (16, -0.5),
        ] {
            v[i] = w;
        }
        v
    }

    #[test]
    fn chunk_step_follows_the_straight_line() {
        assert_eq!(chunk_step((0, 0), (10, 0)), (1, 0));
        assert_eq!(chunk_step((0, 0), (10, 3)), (1, 0));
        assert_eq!(chunk_step((0, 0), (10, 6)), (1, 1));
        assert_eq!(chunk_step((5, 5), (-3, 5)), (-1, 0));
        assert_eq!(chunk_step((2, 2), (2, 2)), (0, 0));
    }

    #[test]
    fn exit_candidates_on_flat_ground() {
        let t = table();
        let mut c = Cells::new(flat(), &t, NoRules, false);
        let cs = exit_candidates(&mut c, (5, 64, 5), (100, 5), false, None);
        let fwd: Vec<_> = cs.iter().filter(|q| q.side == Side::Fwd).collect();
        assert_eq!(fwd.len(), 16);
        assert!(fwd
            .iter()
            .all(|q| q.x == 16 && q.y == 64 && (0..16).contains(&q.z)));
        assert_eq!(cs.iter().filter(|q| q.side == Side::Lat).count(), 32);
        assert!(cs.iter().all(|q| q.side != Side::Back));
        let neg = exit_candidates(&mut c, (-3, 64, -3), (-100, -3), false, None);
        assert!(neg
            .iter()
            .filter(|q| q.side == Side::Fwd)
            .all(|q| q.x == -17));
        let diag = exit_candidates(&mut c, (5, 64, 5), (100, 80), false, None);
        assert_eq!(diag.iter().filter(|q| q.diag == 1.0).count(), 1);
    }

    #[test]
    fn a_decision_prefers_progress_and_reach() {
        let t = table();
        let mut c = Cells::new(flat(), &t, NoRules, false);
        let reach: Vec<f64> = (0..20)
            .flat_map(|i| [5.0 + i as f64, 64.0, 5.0, i as f64])
            .collect();
        let inp = Input {
            here: (5, 64, 5),
            to: (200, 5),
            ty: Some(64),
            in_dest: false,
            wp_left: 0,
            stalls: 0.0,
            legs: 0.0,
            fails_leg: 0.0,
            back: false,
            no_frontier: false,
            reach: &reach,
            radius: 32.0,
            complete: true,
            visits: &[],
            failed: &[],
            prev: None,
            mv: None,
        };
        let p = model(16);
        let m = Model::from_params(&p, 16).unwrap();
        let d = decide(&mut c, &inp, &m).unwrap();
        let best = d.cands[d.pick];
        assert!(best.x >= 16, "{best:?}");
        assert!(d.cands.len() <= MAX_K);
        assert_eq!(d.feat.len(), d.cands.len() * DK);
        assert_eq!(argmax(&d.scores), Some(d.pick));
        assert!(Model::from_params(&p, 15).is_none());
    }

    #[test]
    fn no_ground_no_candidates() {
        let t = table();
        let mut c = Cells::new(Grid::default(), &t, NoRules, false);
        let inp = Input {
            here: (5, 64, 5),
            to: (200, 5),
            ty: None,
            in_dest: false,
            wp_left: 0,
            stalls: 0.0,
            legs: 0.0,
            fails_leg: 0.0,
            back: false,
            no_frontier: true,
            reach: &[],
            radius: 32.0,
            complete: true,
            visits: &[],
            failed: &[],
            prev: None,
            mv: None,
        };
        let p = model(16);
        assert!(decide(&mut c, &inp, &Model::from_params(&p, 16).unwrap()).is_none());
    }

    #[test]
    fn ahead_counts_open_water_and_wall() {
        let t = table();
        let mut g = flat();
        for z in 4..=6 {
            for y in 64..=70 {
                g.set(8, y, z, 1);
            }
            g.set(9, 63, z, 2);
            g.set(9, 62, z, 2);
        }
        let mut c = Cells::new(g, &t, NoRules, false);
        let a = ahead(&mut c, (5, 64, 5), (1, 0));
        assert_eq!(a, [0.6, 0.2, 0.2, 0.0]);
    }
}

//! NoiseChunk (unit W1): the router mapped to the chunk's caches (FlatCache, Cache2D, CacheOnce, CacheAllInCell) and cell interpolators
//! (NoiseInterpolator) with vanilla's counters and evaluation order, the Beardifier, Aquifer.NoiseBasedAquifer (and the disabled one) with
//! NoiseBasedChunkGenerator's global fluid picker, OreVeinifier, and NoiseBasedChunkGenerator.doFill (the NOISE stage's blocks) and
//! iterateNoiseColumn (getBaseHeight / getBaseColumn).
use super::density::{map_t, shift, weird, end_islands, Graph, Id, Mark, Node, Op, RandomState, Router};
use super::noise::{clamp, clamped_map, floor, jmax, jmin, lerp, lerp3, map};
use super::rand::Pos;
use std::collections::HashMap;

/// Structure terrain adaptation (TerrainAdjustment) of a Beardifier piece.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Adapt { None, Bury, BeardThin, BeardBox, Encapsulate }
impl Adapt {
    pub fn parse(s: &str) -> Adapt {
        match s { "bury" => Adapt::Bury, "beard_thin" => Adapt::BeardThin, "beard_box" => Adapt::BeardBox, "encapsulate" => Adapt::Encapsulate, _ => Adapt::None }
    }
}
/// The Beardifier's inputs (Beardifier.forStructuresInChunk): rigid pieces (box minX, minY, minZ, maxX, maxY, maxZ; adaptation; ground
/// level delta) and jigsaw junctions (x, ground y, z), in vanilla's order.
// Unit W4 collects these from the chunk's structure starts: wg::structure::Structures::beard (Beardifier.forStructuresInChunk).
#[derive(Clone, Debug, Default)]
pub struct Beard { pub rigids: Vec<([i32; 6], Adapt, i32)>, pub junctions: Vec<(i32, i32, i32)> }

fn beard_kernel() -> &'static [f32] {
    static K: std::sync::OnceLock<Vec<f32>> = std::sync::OnceLock::new();
    K.get_or_init(|| {
        let mut fs = vec![0f32; 13824];
        for i in 0..24 { for j in 0..24 { for k in 0..24 {
            let (a, c, e) = (j - 12, k - 12, i - 12);
            let dd = c as f64 + 0.5;
            let l2 = (a as f64) * (a as f64) + dd * dd + (e as f64) * (e as f64);
            fs[(i * 24 * 24 + j * 24 + k) as usize] = std::f64::consts::E.powf(-l2 / 16.0) as f32;
        } } }
        fs
    })
}
/// Mth.fastInvSqrt.
fn fast_inv_sqrt(d: f64) -> f64 {
    let e = 0.5 * d;
    let mut l = d.to_bits() as i64;
    l = 6910469410427058090i64.wrapping_sub(l >> 1);
    let mut d = f64::from_bits(l as u64);
    d *= 1.5 - e * d * d;
    d
}
fn beard_contribution(i: i32, j: i32, k: i32, l: i32) -> f64 {
    let (m, n, o) = (i + 12, j + 12, k + 12);
    if (0..24).contains(&m) && (0..24).contains(&n) && (0..24).contains(&o) {
        let d = l as f64 + 0.5;
        let e = (i as f64) * (i as f64) + d * d + (k as f64) * (k as f64);
        let f = -d * fast_inv_sqrt(e / 2.0) / 2.0;
        f * beard_kernel()[(o * 24 * 24 + m * 24 + n) as usize] as f64
    } else { 0.0 }
}
fn bury_contribution(d: f64, e: f64, f: f64) -> f64 { let g = (d * d + e * e + f * f).sqrt(); clamped_map(g, 0.0, 6.0, 1.0, 0.0) }
impl Beard {
    /// Beardifier.compute.
    pub fn compute(&self, i: i32, j: i32, k: i32) -> f64 {
        let mut d = 0.0;
        for &(bx, ad, l) in &self.rigids {
            let m = 0.max((bx[0] - i).max(i - bx[3]));
            let n = 0.max((bx[2] - k).max(k - bx[5]));
            let o = bx[1] + l;
            let p = j - o;
            let q = match ad { Adapt::None => 0, Adapt::Bury | Adapt::BeardThin => p, Adapt::BeardBox => 0.max((o - j).max(j - bx[4])),
                Adapt::Encapsulate => 0.max((bx[1] - j).max(j - bx[4])) };
            d += match ad {
                Adapt::None => 0.0,
                Adapt::Bury => bury_contribution(m as f64, q as f64 / 2.0, n as f64),
                Adapt::BeardThin | Adapt::BeardBox => beard_contribution(m, q, n, p) * 0.8,
                Adapt::Encapsulate => bury_contribution(m as f64 / 2.0, q as f64 / 2.0, n as f64 / 2.0) * 0.8,
            };
        }
        for &(x, gy, z) in &self.junctions {
            let r = i - x;
            let l = j - gy;
            let m = k - z;
            d += beard_contribution(r, l, m, l) * 0.4;
        }
        d
    }
}

/// The cache state of a wrapper node.
#[derive(Clone, Debug)]
enum Slot {
    /// `np`: unit E6, the corners of the cell before the last select_cell_yz (see `St::ver_v`).
    Interp { slice0: Vec<Vec<f64>>, slice1: Vec<Vec<f64>>, n: [f64; 8], np: [f64; 8], xz: [f64; 4], z: [f64; 2], value: f64 },
    Flat(Vec<Vec<f64>>),
    C2D { last: Option<(i32, i32)>, value: f64 },
    Once { last_counter: i64, last_array_counter: i64, last_value: f64, last_array: Option<Vec<f64>> },
    Cell(Vec<f64>),
}

/// The ContextProvider a fillArray runs against: the NoiseChunk itself (a cell) or the slice filler (a column of cell corners).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Prov { Chunk, Slice }
/// The FunctionContext: the NoiseChunk (None, its current position) or a SinglePointContext.
type Ctx = Option<(i32, i32, i32)>;

/// NoiseChunk's geometry and counters.
#[derive(Clone, Debug)]
struct St {
    cell_width: i32, cell_height: i32, cell_count_xz: i32, cell_count_y: i32, cell_noise_min_y: i32, first_cell_x: i32, first_cell_z: i32,
    first_noise_x: i32, first_noise_z: i32, noise_size_xz: i32,
    interpolating: bool, filling_cell: bool, cell_start_x: i32, cell_start_y: i32, cell_start_z: i32, in_x: i32, in_y: i32, in_z: i32,
    interp_counter: i64, array_counter: i64, array_index: usize,
    slots: Vec<Slot>, interpolators: Vec<(u32, Id)>, cell_caches: Vec<(u32, Id)>,
    /// Unit E2: spare arrays for fillArray's second operand (taken and given back, no allocation per cell).
    spare: Vec<Vec<f64>>,
    /// Unit E6: `i as f64 / cellWidth` and `i as f64 / cellHeight` (the interpolator's in-cell fractions, the same divisions done once).
    fw: Vec<f64>, fh: Vec<f64>,
    /// Unit E6: per node of the wrapped graph, whether it is `Ev::pure_cell` (evaluated array-wise inside a cell, see `fill_pure`).
    pure: Vec<bool>,
    /// Unit E6: the tests run the evaluator without its fast paths (the old evaluator) to compare bit patterns (wg/e6_tests.rs).
    #[cfg(test)]
    old: bool,
    /// Unit E6: the interpolators' updateForY/X/Z are recorded, not applied to every interpolator per block: `nver` counts
    /// select_cell_yz calls, `ver_y` = (nver, d) of the last updateForY, `ver_x` = ver_y then d of the last updateForX, `ver_v` = ver_x then
    /// d of the last updateForZ. An interpolator's value (`interp_value`) is computed when read, from its corners of that version (`n`
    /// for the current one, `np` for the one before) with the same lerps updateForY/X/Z do. A select_cell_yz that would drop corners a
    /// record still needs makes the values real (`materialize`) and turns `eager` on: from then on the updates run as vanilla's.
    nver: u32, ver_y: (u32, f64), ver_x: (u32, f64, f64), ver_v: (u32, f64, f64, f64), eager: bool,
    /// Unit E6: per node, `Ev::pure_pos`; `pm` = (node, position, value) of the RangeChoice input being chosen on (see `Ev::range_memo`).
    pure_pos: Vec<bool>, pm: (Id, (i32, i32, i32), f64),
}
/// Unit E6: valueXZ (updateForY), valueZ (updateForX) and value (updateForZ) of one interpolator from its corners and the fractions.
fn xz_of(n: &[f64; 8], dy: f64) -> [f64; 4] { [lerp(dy, n[0], n[2]), lerp(dy, n[4], n[6]), lerp(dy, n[1], n[3]), lerp(dy, n[5], n[7])] }
fn z_of(xz: &[f64; 4], dx: f64) -> [f64; 2] { [lerp(dx, xz[0], xz[1]), lerp(dx, xz[2], xz[3])] }
impl St {
    /// Unit E6: the corners of version `v` (the current cell's or the one before).
    fn corners<'a>(&self, n: &'a [f64; 8], np: &'a [f64; 8], v: u32) -> &'a [f64; 8] { if v == self.nver { n } else { np } }
    /// Unit E6: the value updateForZ would have left in this interpolator (see `ver_v`).
    fn interp_value(&self, slot: usize) -> f64 {
        let Slot::Interp { n, np, value, .. } = &self.slots[slot] else { return 0.0 };
        if self.eager { return *value; }
        let (v, dy, dx, dz) = self.ver_v;
        let z = z_of(&xz_of(self.corners(n, np, v), dy), dx);
        lerp(dz, z[0], z[1])
    }
    /// Unit E6: the recorded updates applied to every interpolator, then vanilla's eager updates from here on.
    fn materialize(&mut self) {
        let (vy, vx, vv) = (self.ver_y, self.ver_x, self.ver_v);
        for k in 0..self.interpolators.len() {
            let slot = self.interpolators[k].0 as usize;
            let (nn, pp) = match &self.slots[slot] { Slot::Interp { n, np, .. } => (*n, *np), _ => continue };
            let new_xz = xz_of(self.corners(&nn, &pp, vy.0), vy.1);
            let new_z = z_of(&xz_of(self.corners(&nn, &pp, vx.0), vx.1), vx.2);
            let zv = z_of(&xz_of(self.corners(&nn, &pp, vv.0), vv.1), vv.2);
            if let Slot::Interp { xz, z, value, .. } = &mut self.slots[slot] { *xz = new_xz; *z = new_z; *value = lerp(vv.3, zv[0], zv[1]); }
        }
        self.eager = true;
    }
    /// Unit E6: the fast paths are on (always outside the tests).
    #[inline(always)]
    fn fast(&self) -> bool {
        #[cfg(test)]
        { !self.old }
        #[cfg(not(test))]
        { true }
    }
}

struct Ev<'a> { g: &'a Graph, beard: &'a Beard }
impl Ev<'_> {
    fn pos(st: &St, ctx: Ctx) -> (i32, i32, i32) {
        ctx.unwrap_or((st.cell_start_x + st.in_x, st.cell_start_y + st.in_y, st.cell_start_z + st.in_z))
    }
    /// Unit E6: compute(id) at the NoiseChunk's position for the reads doFill makes per block: a cell cache or an interpolator is read
    /// directly (what chunk_compute does for them), anything else is computed.
    #[inline]
    fn read(&self, st: &mut St, id: Id) -> f64 {
        if st.fast() && st.interpolating && id != st.pm.0 {
            match self.g.nodes[id as usize] {
                Node::Chunk(Mark::CacheAllInCell, slot, _) => {
                    let (i, j, k) = (st.in_x, st.in_y, st.in_z);
                    if i >= 0 && j >= 0 && k >= 0 && i < st.cell_width && j < st.cell_height && k < st.cell_width {
                        let idx = (((st.cell_height - 1 - j) * st.cell_width + i) * st.cell_width + k) as usize;
                        if let Slot::Cell(v) = &st.slots[slot as usize] { return v[idx]; }
                    }
                }
                Node::Chunk(Mark::Interpolated, slot, _) if !st.filling_cell && !st.eager => return st.interp_value(slot as usize),
                _ => {}
            }
        }
        self.compute(st, id, None)
    }
    fn compute(&self, st: &mut St, id: Id, ctx: Ctx) -> f64 {
        let g = self.g;
        if id == st.pm.0 && Ev::pos(st, ctx) == st.pm.1 { return st.pm.2; }
        match g.nodes[id as usize] {
            Node::Const(v) => f64::from_bits(v),
            Node::Noise { n, xz, y } => {
                let (bx, by, bz) = Ev::pos(st, ctx);
                g.noises[n as usize].get_value(bx as f64 * f64::from_bits(xz), by as f64 * f64::from_bits(y), bz as f64 * f64::from_bits(xz))
            }
            Node::Shifted { sx, sy, sz, xz, y, n } => {
                let (bx, by, bz) = Ev::pos(st, ctx);
                let d = bx as f64 * f64::from_bits(xz) + self.compute(st, sx, ctx);
                let e = by as f64 * f64::from_bits(y) + self.compute(st, sy, ctx);
                let f = bz as f64 * f64::from_bits(xz) + self.compute(st, sz, ctx);
                g.noises[n as usize].get_value(d, e, f)
            }
            Node::Shift(t, n) => { let (x, y, z) = Ev::pos(st, ctx); shift(&g.noises[n as usize], t, x, y, z) }
            Node::Ap2(op, a, c) => {
                let v = self.compute(st, a, ctx);
                match op {
                    Op::Add => v + self.compute(st, c, ctx),
                    Op::Mul => if v == 0.0 { 0.0 } else { v * self.compute(st, c, ctx) },
                    Op::Min => if v < g.min[c as usize] { v } else { jmin(v, self.compute(st, c, ctx)) },
                    Op::Max => if v > g.max[c as usize] { v } else { jmax(v, self.compute(st, c, ctx)) },
                }
            }
            Node::MulOrAdd { mul, input, arg } => { let v = self.compute(st, input, ctx); if mul { v * f64::from_bits(arg) } else { v + f64::from_bits(arg) } }
            Node::Clamp(i, lo, hi) => clamp(self.compute(st, i, ctx), f64::from_bits(lo), f64::from_bits(hi)),
            Node::Mapped(t, i) => map_t(t, self.compute(st, i, ctx)),
            Node::Range { input, lo, hi, a, b } => {
                let v = self.compute(st, input, ctx);
                let old = Ev::range_memo(st, input, ctx, v);
                let r = if v >= f64::from_bits(lo) && v < f64::from_bits(hi) { self.compute(st, a, ctx) } else { self.compute(st, b, ctx) };
                st.pm = old;
                r
            }
            Node::YGrad { from_y, to_y, from_v, to_v } => {
                let (_, y, _) = Ev::pos(st, ctx);
                clamped_map(y as f64, from_y as f64, to_y as f64, f64::from_bits(from_v), f64::from_bits(to_v))
            }
            Node::Spline(s) => g.splines[s as usize].apply(&mut |c| self.compute(st, c, ctx) as f32) as f64,
            Node::BlendAlpha => 1.0,
            Node::BlendOffset | Node::Beardifier => 0.0,
            Node::ChunkBeard => { let (x, y, z) = Ev::pos(st, ctx); self.beard.compute(x, y, z) }
            Node::BlendDensity(i) | Node::Marker(_, i) | Node::Holder(i) => self.compute(st, i, ctx),
            Node::EndIslands(i) => { let (x, _, z) = Ev::pos(st, ctx); end_islands(&g.islands[i as usize], x, z) }
            Node::OldBlended(i) => { let (x, y, z) = Ev::pos(st, ctx); g.blended[i as usize].compute(x, y, z) }
            Node::Weird { input, n, t2 } => { let v = self.compute(st, input, ctx); let (x, y, z) = Ev::pos(st, ctx); weird(&g.noises[n as usize], t2, v, x, y, z) }
            Node::Chunk(m, slot, w) => self.chunk_compute(st, m, slot as usize, w, ctx),
        }
    }
    fn chunk_compute(&self, st: &mut St, m: Mark, slot: usize, w: Id, ctx: Ctx) -> f64 {
        match m {
            Mark::Interpolated => {
                if ctx.is_some() || !st.interpolating { return self.compute(st, w, ctx); }
                if let Slot::Interp { n, value, .. } = &st.slots[slot] {
                    if !st.filling_cell && !st.eager { return st.interp_value(slot); }
                    if st.filling_cell {
                        // unit E6: the fractions from the tables (the same divisions) when the position is inside the cell
                        let (fx, fy, fz) = match (st.fw.get(st.in_x as usize), st.fh.get(st.in_y as usize), st.fw.get(st.in_z as usize)) {
                            (Some(&a), Some(&b), Some(&c)) if st.fast() && st.in_x >= 0 && st.in_y >= 0 && st.in_z >= 0 => (a, b, c),
                            _ => (st.in_x as f64 / st.cell_width as f64, st.in_y as f64 / st.cell_height as f64, st.in_z as f64 / st.cell_width as f64),
                        };
                        lerp3(fx, fy, fz, n[0], n[4], n[2], n[6], n[1], n[5], n[3], n[7])
                    } else { *value }
                } else { 0.0 }
            }
            Mark::FlatCache => {
                let (x, _, z) = Ev::pos(st, ctx);
                let k = (x >> 2) - st.first_noise_x;
                let l = (z >> 2) - st.first_noise_z;
                if let Slot::Flat(v) = &st.slots[slot] {
                    let mm = v.len() as i32;
                    if k >= 0 && l >= 0 && k < mm && l < mm { return v[k as usize][l as usize]; }
                }
                self.compute(st, w, ctx)
            }
            Mark::Cache2D => {
                let (x, _, z) = Ev::pos(st, ctx);
                if let Slot::C2D { last: Some(p), value } = &st.slots[slot] { if *p == (x, z) { return *value; } }
                if let Slot::C2D { last, .. } = &mut st.slots[slot] { *last = Some((x, z)); }
                let d = self.compute(st, w, ctx);
                if let Slot::C2D { value, .. } = &mut st.slots[slot] { *value = d; }
                d
            }
            Mark::CacheOnce => {
                if ctx.is_some() { return self.compute(st, w, ctx); }
                if let Slot::Once { last_counter, last_array_counter, last_value, last_array } = &st.slots[slot] {
                    if let Some(a) = last_array { if *last_array_counter == st.array_counter { return a.get(st.array_index).copied().unwrap_or(0.0); } }
                    if *last_counter == st.interp_counter { return *last_value; }
                }
                let c = st.interp_counter;
                if let Slot::Once { last_counter, .. } = &mut st.slots[slot] { *last_counter = c; }
                let d = self.compute(st, w, ctx);
                if let Slot::Once { last_value, .. } = &mut st.slots[slot] { *last_value = d; }
                d
            }
            Mark::CacheAllInCell => {
                if ctx.is_some() || !st.interpolating { return self.compute(st, w, ctx); }
                let (i, j, k) = (st.in_x, st.in_y, st.in_z);
                if i >= 0 && j >= 0 && k >= 0 && i < st.cell_width && j < st.cell_height && k < st.cell_width {
                    let idx = (((st.cell_height - 1 - j) * st.cell_width + i) * st.cell_width + k) as usize;
                    if let Slot::Cell(v) = &st.slots[slot] { return v[idx]; }
                }
                self.compute(st, w, ctx)
            }
        }
    }
    fn for_index(st: &mut St, p: Prov, i: usize) {
        match p {
            Prov::Chunk => {
                let i = i as i32;
                let j = i.rem_euclid(st.cell_width);
                let k = i.div_euclid(st.cell_width);
                let l = k.rem_euclid(st.cell_width);
                let m = st.cell_height - 1 - k.div_euclid(st.cell_width);
                st.in_x = l;
                st.in_y = m;
                st.in_z = j;
                st.array_index = i as usize;
            }
            Prov::Slice => {
                st.cell_start_y = (i as i32 + st.cell_noise_min_y) * st.cell_height;
                st.interp_counter += 1;
                st.in_y = 0;
                st.array_index = i;
            }
        }
    }
    fn fill_directly(&self, st: &mut St, p: Prov, ds: &mut [f64], id: Id) {
        match p {
            Prov::Chunk => {
                st.array_index = 0;
                for y in (0..st.cell_height).rev() {
                    st.in_y = y;
                    for x in 0..st.cell_width {
                        st.in_x = x;
                        for z in 0..st.cell_width {
                            st.in_z = z;
                            // ds[this.arrayIndex++] = compute(this): the index is taken and incremented before compute runs
                            let i = st.array_index;
                            st.array_index += 1;
                            ds[i] = self.compute(st, id, None);
                        }
                    }
                }
            }
            Prov::Slice => {
                for (i, d) in ds.iter_mut().enumerate().take(st.cell_count_y as usize + 1) {
                    st.cell_start_y = (i as i32 + st.cell_noise_min_y) * st.cell_height;
                    st.interp_counter += 1;
                    st.in_y = 0;
                    st.array_index = i;
                    *d = self.compute(st, id, None);
                }
            }
        }
    }
    /// Unit E6: a node is pure inside a cell when computing it at a cell position reads no cache state that computing changes and costs
    /// no noise: constants, y gradients, the interpolators (lerp3 of the cell's corners), the chunk's beardifier and arithmetic over them. Computing such a node
    /// at positions vanilla skips (Mul by 0, Min/Max past the bound, the other branch of a RangeChoice) changes nothing, so it may be
    /// filled array-wise for the whole cell and picked from per position, with the same operations per value.
    fn pure_cell(g: &Graph, id: Id, memo: &mut [u8]) -> bool {
        match memo[id as usize] { 1 => return true, 2 => return false, _ => {} }
        let r = match g.nodes[id as usize] {
            Node::Const(_) | Node::BlendAlpha | Node::BlendOffset | Node::Beardifier | Node::YGrad { .. } | Node::Chunk(Mark::Interpolated, _, _)
            | Node::ChunkBeard => true,
            Node::Ap2(_, a, c) => Ev::pure_cell(g, a, memo) && Ev::pure_cell(g, c, memo),
            Node::Range { input, a, b, .. } => Ev::pure_cell(g, input, memo) && Ev::pure_cell(g, a, memo) && Ev::pure_cell(g, b, memo),
            Node::MulOrAdd { input: i, .. } | Node::Clamp(i, _, _) | Node::Mapped(_, i) | Node::BlendDensity(i) | Node::Marker(_, i) | Node::Holder(i) => Ev::pure_cell(g, i, memo),
            _ => false,
        };
        memo[id as usize] = if r { 1 } else { 2 };
        r
    }
    /// Unit E6: a node whose value is a function of the position's x and z alone, whatever cache state it is computed in: noises with y
    /// scale 0 (y * 0.0 is 0.0 or -0.0, either gives the same sample: ImprovedNoise adds the offset, wrap keeps a zero), shift_a / shift_b,
    /// end islands, arithmetic and splines over such nodes, FlatCache / Cache2D over such a node.
    fn y_free(g: &Graph, id: Id, memo: &mut [u8]) -> bool {
        match memo[id as usize] { 1 => return true, 2 => return false, _ => {} }
        let r = match g.nodes[id as usize] {
            Node::Const(_) | Node::BlendAlpha | Node::BlendOffset | Node::Beardifier | Node::EndIslands(_) => true,
            Node::Noise { y, .. } => f64::from_bits(y) == 0.0,
            Node::Shifted { sx, sy, sz, y, .. } => f64::from_bits(y) == 0.0 && Ev::y_free(g, sx, memo) && Ev::y_free(g, sy, memo) && Ev::y_free(g, sz, memo),
            Node::Shift(t, _) => !matches!(t, super::density::ShiftT::Xyz),
            Node::Ap2(_, a, c) => Ev::y_free(g, a, memo) && Ev::y_free(g, c, memo),
            Node::Range { input, a, b, .. } => Ev::y_free(g, input, memo) && Ev::y_free(g, a, memo) && Ev::y_free(g, b, memo),
            // a FlatCache at a position inside its array: the value stored for the position's quart x and z
            Node::Chunk(Mark::FlatCache, _, _) => true,
            Node::MulOrAdd { input: i, .. } | Node::Clamp(i, _, _) | Node::Mapped(_, i) | Node::BlendDensity(i) | Node::Marker(_, i) | Node::Holder(i)
            | Node::Chunk(Mark::Cache2D, _, i) => Ev::y_free(g, i, memo),
            Node::Spline(k) => Ev::coords(&g.splines[k as usize]).into_iter().all(|i| Ev::y_free(g, i, memo)),
            _ => false,
        };
        memo[id as usize] = if r { 1 } else { 2 };
        r
    }
    fn coords(s: &super::density::Spline) -> Vec<Id> {
        fn go(s: &super::density::Spline, out: &mut Vec<Id>) { if let super::density::Spline::M { coord, vals, .. } = s { out.push(*coord); for v in vals { go(v, out); } } }
        let mut c = vec![];
        go(s, &mut c);
        c
    }
    /// Unit E6: a node whose value is a function of the position alone, whatever cache state and context it is computed in, so that
    /// skipping a computation of it (and of everything below it) changes no later value: no CacheOnce (keyed by counters, and its first
    /// value is 0), interpolator or cell cache below it, and a Cache2D only over a y-free node (a Cache2D over a y-dependent node returns
    /// the value of the last y). Both analyses hold at positions inside the FlatCaches' arrays (`in_flat`), where a FlatCache returns its
    /// stored value and never computes what it wraps (vanilla's overworld wraps a CacheOnce of blend_alpha there).
    fn pure_at(g: &Graph, id: Id, memo: &mut [u8], yf: &mut [u8]) -> bool {
        match memo[id as usize] { 1 => return true, 2 => return false, _ => {} }
        let r = match g.nodes[id as usize] {
            Node::Const(_) | Node::BlendAlpha | Node::BlendOffset | Node::Beardifier | Node::EndIslands(_) | Node::Noise { .. } | Node::Shift(..)
            | Node::YGrad { .. } | Node::OldBlended(_) | Node::ChunkBeard => true,
            Node::Shifted { sx, sy, sz, .. } => Ev::pure_at(g, sx, memo, yf) && Ev::pure_at(g, sy, memo, yf) && Ev::pure_at(g, sz, memo, yf),
            Node::Ap2(_, a, c) => Ev::pure_at(g, a, memo, yf) && Ev::pure_at(g, c, memo, yf),
            Node::Range { input, a, b, .. } => Ev::pure_at(g, input, memo, yf) && Ev::pure_at(g, a, memo, yf) && Ev::pure_at(g, b, memo, yf),
            Node::MulOrAdd { input: i, .. } | Node::Clamp(i, _, _) | Node::Mapped(_, i) | Node::BlendDensity(i) | Node::Marker(_, i) | Node::Holder(i)
            | Node::Weird { input: i, .. } => Ev::pure_at(g, i, memo, yf),
            Node::Chunk(Mark::FlatCache, _, _) => true,
            Node::Chunk(Mark::Cache2D, _, i) => Ev::y_free(g, i, yf),
            Node::Spline(k) => Ev::coords(&g.splines[k as usize]).into_iter().all(|i| Ev::pure_at(g, i, memo, yf)),
            _ => false,
        };
        memo[id as usize] = if r { 1 } else { 2 };
        r
    }
    /// Unit E6: RangeChoice computes its input, then a branch that may compute the same input again at the same position (vanilla's
    /// overworld final density does so with sloped_cheese at every cell corner). When the input is `pure_at`, the branch takes the value
    /// already computed. Returns the previous memo, to put back after the branch.
    #[inline(always)]
    fn range_memo(st: &mut St, input: Id, ctx: Ctx, v: f64) -> (Id, (i32, i32, i32), f64) {
        let old = st.pm;
        if st.fast() && st.pure_pos.get(input as usize).copied().unwrap_or(false) {
            let p = Ev::pos(st, ctx);
            if Ev::in_flat(st, p.0, p.2) { st.pm = (input, p, v); }
        }
        old
    }
    /// Unit E6: the position's quart x and z index every FlatCache's array (filled at construction, noise_size_xz + 1 per side).
    fn in_flat(st: &St, x: i32, z: i32) -> bool {
        let (k, l) = ((x >> 2) - st.first_noise_x, (z >> 2) - st.first_noise_z);
        k >= 0 && l >= 0 && k <= st.noise_size_xz && l <= st.noise_size_xz
    }
    /// Unit E6: `fill_pure` into a spare array.
    fn pure_array(&self, st: &mut St, n: usize, id: Id) -> Vec<f64> {
        let mut es = st.spare.pop().unwrap_or_default();
        es.clear();
        es.resize(n, 0.0);
        self.fill_pure(st, &mut es, id);
        es
    }
    /// Unit E6: a pure node (`pure_cell`) at every position of the cell being filled, index i as NoiseChunk.forIndex maps it; each value is
    /// what `compute` gives there (the same operations in the same order). It leaves the position fields alone: inside a cell fill every
    /// compute sets them first, and after select_cell_yz updateForY, X and Z set them again before anything reads them (doFill,
    /// iterateNoiseColumn).
    fn fill_pure(&self, st: &mut St, ds: &mut [f64], id: Id) {
        let g = self.g;
        let (w, h) = (st.cell_width as usize, st.cell_height as usize);
        match g.nodes[id as usize] {
            Node::Const(v) => ds.fill(f64::from_bits(v)),
            Node::BlendAlpha => ds.fill(1.0),
            Node::BlendOffset | Node::Beardifier => ds.fill(0.0),
            Node::Chunk(Mark::Interpolated, slot, _) => {
                let n = if let Slot::Interp { n, .. } = &st.slots[slot as usize] { *n } else { [0.0; 8] };
                // lerp3(fx, fy, fz, n000, n100, n010, n110, n001, n101, n011, n111) = lerp(fz, lerp(fy, lerp(fx, n000, n100), lerp(fx, n010,
                // n110)), lerp(fy, lerp(fx, n001, n101), lerp(fx, n011, n111))): the lerps that depend on x only, then on (x, y) only, are
                // done once each (the same operands give the same values); index i = ((h - 1 - y) * w + x) * w + z as forIndex maps it
                let mut ax = [[0.0f64; 4]; 16];
                if w > ax.len() {
                    for (i, d) in ds.iter_mut().enumerate() {
                        let (z, k) = (i % w, i / w);
                        let (x, y) = (k % w, h - 1 - k / w);
                        *d = lerp3(st.fw[x], st.fh[y], st.fw[z], n[0], n[4], n[2], n[6], n[1], n[5], n[3], n[7]);
                    }
                    return;
                }
                for (x, a) in ax.iter_mut().enumerate().take(w) {
                    let fx = st.fw[x];
                    *a = [lerp(fx, n[0], n[4]), lerp(fx, n[2], n[6]), lerp(fx, n[1], n[5]), lerp(fx, n[3], n[7])];
                }
                let mut rows = ds.chunks_exact_mut(w);
                for y in (0..h).rev() {
                    let fy = st.fh[y];
                    for a in ax.iter().take(w) {
                        let (b1, b2) = (lerp(fy, a[0], a[1]), lerp(fy, a[2], a[3]));
                        let Some(row) = rows.next() else { return };
                        for (d, &fz) in row.iter_mut().zip(st.fw.iter()) { *d = lerp(fz, b1, b2); }
                    }
                }
            }
            Node::ChunkBeard => {
                let mut cells = ds.iter_mut();
                for y in (0..h as i32).rev() { for x in 0..w as i32 { for z in 0..w as i32 {
                    let Some(d) = cells.next() else { return };
                    *d = self.beard.compute(st.cell_start_x + x, st.cell_start_y + y, st.cell_start_z + z);
                } } }
            }
            Node::YGrad { from_y, to_y, from_v, to_v } => {
                // the value depends on y only: once per y, for the w * w positions of that y
                for (k, plane) in ds.chunks_exact_mut(w * w).enumerate() {
                    let y = st.cell_start_y + (h - 1 - k) as i32;
                    plane.fill(clamped_map(y as f64, from_y as f64, to_y as f64, f64::from_bits(from_v), f64::from_bits(to_v)));
                }
            }
            Node::Ap2(op, a, c) => {
                self.fill_pure(st, ds, a);
                let mut es = self.pure_array(st, ds.len(), c);
                match op {
                    Op::Add => for (d, e) in ds.iter_mut().zip(es.iter()) { *d += *e; },
                    Op::Mul => for (d, e) in ds.iter_mut().zip(es.iter()) { *d = if *d == 0.0 { 0.0 } else { *d * *e }; },
                    Op::Min => { let m = g.min[c as usize]; for (d, e) in ds.iter_mut().zip(es.iter()) { *d = if *d < m { *d } else { jmin(*d, *e) }; } }
                    Op::Max => { let m = g.max[c as usize]; for (d, e) in ds.iter_mut().zip(es.iter()) { *d = if *d > m { *d } else { jmax(*d, *e) }; } }
                }
                es.clear();
                st.spare.push(es);
            }
            Node::MulOrAdd { mul, input, arg } => { self.fill_pure(st, ds, input); let a = f64::from_bits(arg); for d in ds.iter_mut() { *d = if mul { *d * a } else { *d + a }; } }
            Node::Clamp(i, lo, hi) => { self.fill_pure(st, ds, i); for d in ds.iter_mut() { *d = clamp(*d, f64::from_bits(lo), f64::from_bits(hi)); } }
            Node::Mapped(t, i) => { self.fill_pure(st, ds, i); for d in ds.iter_mut() { *d = map_t(t, *d); } }
            Node::Range { input, lo, hi, a, b } => {
                self.fill_pure(st, ds, input);
                let ea = self.pure_array(st, ds.len(), a);
                let eb = self.pure_array(st, ds.len(), b);
                let (lo, hi) = (f64::from_bits(lo), f64::from_bits(hi));
                for ((d, x), y) in ds.iter_mut().zip(ea.iter()).zip(eb.iter()) { *d = if *d >= lo && *d < hi { *x } else { *y }; }
                st.spare.push(ea);
                st.spare.push(eb);
            }
            Node::BlendDensity(i) | Node::Marker(_, i) | Node::Holder(i) => self.fill_pure(st, ds, i),
            // not pure_cell: never reached (fill only calls this for pure nodes)
            _ => self.fill_directly(st, Prov::Chunk, ds, id),
        }
    }
    fn fill(&self, st: &mut St, p: Prov, ds: &mut [f64], id: Id) {
        let g = self.g;
        // unit E6: a pure subtree inside a cell is evaluated array-wise (fill_pure)
        let cell = p == Prov::Chunk && st.filling_cell && st.interpolating && st.fast() && ds.len() == (st.cell_width * st.cell_width * st.cell_height) as usize;
        if cell && st.pure[id as usize] { return self.fill_pure(st, ds, id); }
        match g.nodes[id as usize] {
            Node::Const(v) => ds.fill(f64::from_bits(v)),
            Node::BlendAlpha => ds.fill(1.0),
            Node::BlendOffset | Node::Beardifier => ds.fill(0.0),
            Node::Ap2(op, a, c) => {
                self.fill(st, p, ds, a);
                match op {
                    Op::Add => {
                        let mut es = st.spare.pop().unwrap_or_default();
                        es.clear();
                        es.resize(ds.len(), 0.0);
                        self.fill(st, p, &mut es, c);
                        for (d, e) in ds.iter_mut().zip(es.iter()) { *d += *e; }
                        st.spare.push(es);
                    }
                    Op::Mul | Op::Min | Op::Max if cell && st.pure[c as usize] => {
                        let mut es = self.pure_array(st, ds.len(), c);
                        match op {
                            Op::Mul => for (d, e) in ds.iter_mut().zip(es.iter()) { *d = if *d == 0.0 { 0.0 } else { *d * *e }; },
                            Op::Min => { let m = g.min[c as usize]; for (d, e) in ds.iter_mut().zip(es.iter()) { *d = if *d < m { *d } else { jmin(*d, *e) }; } }
                            _ => { let m = g.max[c as usize]; for (d, e) in ds.iter_mut().zip(es.iter()) { *d = if *d > m { *d } else { jmax(*d, *e) }; } }
                        }
                        es.clear();
                        st.spare.push(es);
                    }
                    Op::Mul => for j in 0..ds.len() { let d = ds[j]; ds[j] = if d == 0.0 { 0.0 } else { Ev::for_index(st, p, j); d * self.compute(st, c, None) }; },
                    Op::Min => { let e = g.min[c as usize]; for k in 0..ds.len() { let f = ds[k]; ds[k] = if f < e { f } else { Ev::for_index(st, p, k); jmin(f, self.compute(st, c, None)) }; } }
                    Op::Max => { let e = g.max[c as usize]; for k in 0..ds.len() { let f = ds[k]; ds[k] = if f > e { f } else { Ev::for_index(st, p, k); jmax(f, self.compute(st, c, None)) }; } }
                }
            }
            Node::MulOrAdd { mul, input, arg } => { self.fill(st, p, ds, input); let a = f64::from_bits(arg); for d in ds.iter_mut() { *d = if mul { *d * a } else { *d + a }; } }
            Node::Clamp(i, lo, hi) => { self.fill(st, p, ds, i); for d in ds.iter_mut() { *d = clamp(*d, f64::from_bits(lo), f64::from_bits(hi)); } }
            Node::Mapped(t, i) => { self.fill(st, p, ds, i); for d in ds.iter_mut() { *d = map_t(t, *d); } }
            Node::BlendDensity(i) => { self.fill(st, p, ds, i); for j in 0..ds.len() { Ev::for_index(st, p, j); } }
            Node::Weird { input, n, t2 } => {
                self.fill(st, p, ds, input);
                for j in 0..ds.len() { Ev::for_index(st, p, j); let (x, y, z) = Ev::pos(st, None); ds[j] = weird(&g.noises[n as usize], t2, ds[j], x, y, z); }
            }
            Node::Range { input, lo, hi, a, b } if cell && st.pure[a as usize] && st.pure[b as usize] => {
                self.fill(st, p, ds, input);
                let ea = self.pure_array(st, ds.len(), a);
                let eb = self.pure_array(st, ds.len(), b);
                let (lo, hi) = (f64::from_bits(lo), f64::from_bits(hi));
                for ((d, x), y) in ds.iter_mut().zip(ea.iter()).zip(eb.iter()) { *d = if *d >= lo && *d < hi { *x } else { *y }; }
                st.spare.push(ea);
                st.spare.push(eb);
            }
            Node::Range { input, lo, hi, a, b } => {
                self.fill(st, p, ds, input);
                for i in 0..ds.len() {
                    let d = ds[i];
                    Ev::for_index(st, p, i);
                    let old = Ev::range_memo(st, input, None, d);
                    ds[i] = if d >= f64::from_bits(lo) && d < f64::from_bits(hi) { self.compute(st, a, None) } else { self.compute(st, b, None) };
                    st.pm = old;
                }
            }
            Node::Marker(_, w) | Node::Holder(w) => self.fill(st, p, ds, w),
            Node::Chunk(Mark::Cache2D, _, w) => self.fill(st, p, ds, w),
            Node::Chunk(Mark::Interpolated, _, w) => if st.filling_cell { self.fill_directly(st, p, ds, id) } else { self.fill(st, p, ds, w) },
            Node::Chunk(Mark::CacheOnce, slot, w) => {
                let slot = slot as usize;
                if let Slot::Once { last_array: Some(a), last_array_counter, .. } = &st.slots[slot] {
                    if *last_array_counter == st.array_counter { let n = ds.len(); ds.copy_from_slice(&a[..n]); return; }
                }
                self.fill(st, p, ds, w);
                let ac = st.array_counter;
                if let Slot::Once { last_array, last_array_counter, .. } = &mut st.slots[slot] {
                    match last_array { Some(a) if a.len() == ds.len() => a.copy_from_slice(ds), _ => *last_array = Some(ds.to_vec()) }
                    *last_array_counter = ac;
                }
            }
            _ => self.fill_directly(st, p, ds, id),
        }
    }
}

/// Aquifer.FluidStatus with the fluid as a palette index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Fluid { level: i32, block: u8 }
const AIR: u8 = 0;
const DEFAULT_BLOCK: u8 = 1;
const LAVA: u8 = 2;
const DEFAULT_FLUID: u8 = 3;
const PALETTE_FIXED: [&str; 7] = ["minecraft:copper_ore", "minecraft:raw_copper_block", "minecraft:granite", "minecraft:deepslate_iron_ore",
    "minecraft:raw_iron_block", "minecraft:tuff", "minecraft:water[level=0]"];
const COPPER_ORE: u8 = 4;
impl Fluid { fn at(&self, y: i32) -> u8 { if y < self.level { self.block } else { AIR } } }

/// Aquifer.NoiseBasedAquifer's state.
struct Aq {
    pos: Pos, cache: Vec<Option<Fluid>>, loc: Vec<Option<(i32, i32, i32)>>, min_gx: i32, min_gy: i32, min_gz: i32, size_x: i32, size_z: i32,
    pub schedule: bool,
    /// Unit E7: the last location scans (four slots).
    scans: [Scan; 4],
}

/// The NOISE stage of one chunk: blocks (index (y - min_y) * 256 + z * 16 + x over the level's height) and their palette.
#[derive(Clone, Debug)]
pub struct NoiseOut { pub min_y: i32, pub height: i32, pub palette: Vec<String>, pub blocks: Vec<u8> }
impl NoiseOut {
    pub fn get(&self, x: i32, y: i32, z: i32) -> &str { &self.palette[self.blocks[(((y - self.min_y) * 16 + z) * 16 + x) as usize] as usize] }
}

/// NoiseChunk.
pub struct NoiseChunk<'a> {
    rs: &'a RandomState, g: Graph, st: St, beard: Beard, pub router: Router, final_fill: Id, prelim: crate::wg::fx::FxMap<(i32, i32), i32>,
    aq: Option<Aq>, palette: Vec<String>, sea_level: i32,
    /// Unit E2: per palette index, 1 = lava, 2 = water (the palette's names tested once).
    fluid: Vec<u8>,
    /// The context the aquifer samples the barrier noise in: None = this NoiseChunk, Some = a SinglePointContext (the carvers, unit W2).
    pt: Ctx,
    /// Unit W6: ChunkAccess.markPosForPostprocessing of NOISE (doFill) and CARVERS (WorldCarver.carveBlock), in call order (block positions).
    pub post: Vec<(i32, i32, i32)>,
    /// Unit E7 tests: computeSubstance without the scan cache; the substance and schedule flag of every block doFill computes.
    #[cfg(test)]
    aq_old: bool,
    #[cfg(test)]
    aq_log: Option<Vec<u16>>,
}

impl<'a> NoiseChunk<'a> {
    /// Aquifer.shouldScheduleFluidUpdate (false for a disabled aquifer).
    pub fn should_schedule(&self) -> bool { self.aq.as_ref().map_or(false, |a| a.schedule) }
    /// new NoiseChunk(cellCountXZ, randomState, blockX, blockZ, noiseSettings, beardifier, settings, fluidPicker, Blender.empty()).
    pub fn new(cell_count_xz: i32, rs: &'a RandomState, block_x: i32, block_z: i32, beard: Beard) -> NoiseChunk<'a> {
        let s = &rs.settings;
        let (w, h) = (s.cell_width, s.cell_height);
        let mut st = St {
            cell_width: w, cell_height: h, cell_count_xz, cell_count_y: s.height.div_euclid(h), cell_noise_min_y: s.min_y.div_euclid(h),
            first_cell_x: block_x.div_euclid(w), first_cell_z: block_z.div_euclid(w), first_noise_x: block_x >> 2, first_noise_z: block_z >> 2,
            noise_size_xz: (cell_count_xz * w) >> 2, interpolating: false, filling_cell: false, cell_start_x: 0, cell_start_y: 0, cell_start_z: 0,
            in_x: 0, in_y: 0, in_z: 0, interp_counter: 0, array_counter: 0, array_index: 0, slots: vec![], interpolators: vec![], cell_caches: vec![],
            spare: vec![], fw: (0..w).map(|i| i as f64 / w as f64).collect(), fh: (0..h).map(|i| i as f64 / h as f64).collect(), pure: vec![],
            #[cfg(test)]
            old: false,
            nver: 0, ver_y: (0, 0.0), ver_x: (0, 0.0, 0.0), ver_v: (0, 0.0, 0.0, 0.0), eager: false, pure_pos: vec![], pm: (Id::MAX, (0, 0, 0), 0.0),
        };
        let mut g = Graph { noises: rs.g.noises.clone(), blended: rs.g.blended.clone(), islands: rs.g.islands.clone(), ..Default::default() };
        let mut memo = HashMap::new();
        let mut wrapped: HashMap<(Mark, Id), Id> = HashMap::new();
        let empty = Beard::default();
        // NoiseChunk.wrap: markers become the chunk's caches (deduplicated by equality), holders unwrap, the beardifier marker is the chunk's
        let mut visit = |g: &mut Graph, n: Node| -> Id {
            match n {
                Node::Marker(m, w0) => {
                    if let Some(&id) = wrapped.get(&(m, w0)) { return id; }
                    let slot = st.slots.len() as u32;
                    let sl = match m {
                        Mark::Interpolated => {
                            let a = vec![vec![0.0; st.cell_count_y as usize + 1]; cell_count_xz as usize + 1];
                            st.interpolators.push((slot, w0));
                            Slot::Interp { slice0: a.clone(), slice1: a, n: [0.0; 8], np: [0.0; 8], xz: [0.0; 4], z: [0.0; 2], value: 0.0 }
                        }
                        Mark::FlatCache => {
                            let k = st.noise_size_xz as usize + 1;
                            let mut v = vec![vec![0.0; k]; k];
                            for (i, row) in v.iter_mut().enumerate() {
                                let bx = (st.first_noise_x + i as i32) << 2;
                                for (l, c) in row.iter_mut().enumerate() {
                                    let bz = (st.first_noise_z + l as i32) << 2;
                                    *c = Ev { g, beard: &empty }.compute(&mut st, w0, Some((bx, 0, bz)));
                                }
                            }
                            Slot::Flat(v)
                        }
                        Mark::Cache2D => Slot::C2D { last: None, value: 0.0 },
                        Mark::CacheOnce => Slot::Once { last_counter: 0, last_array_counter: 0, last_value: 0.0, last_array: None },
                        Mark::CacheAllInCell => { st.cell_caches.push((slot, w0)); Slot::Cell(vec![0.0; (w * w * h) as usize]) }
                    };
                    st.slots.push(sl);
                    let id = g.add(Node::Chunk(m, slot, w0));
                    wrapped.insert((m, w0), id);
                    id
                }
                Node::Holder(i) => i,
                Node::Beardifier => g.add(Node::ChunkBeard),
                other => g.add(other),
            }
        };
        let router = rs.router.map(&mut |id| rs.map_graph(&mut g, &mut memo, id, &mut visit));
        // DensityFunctions.cacheAllInCell(add(finalDensity, BeardifierMarker)).mapAll(wrap)
        let beard_id = g.add(Node::ChunkBeard);
        let sum = g.two(Op::Add, router.final_density, beard_id);
        let final_fill = visit(&mut g, Node::Marker(Mark::CacheAllInCell, sum));
        let mut memo = vec![0u8; g.nodes.len()];
        st.pure = (0..g.nodes.len() as Id).map(|i| Ev::pure_cell(&g, i, &mut memo)).collect();
        let (mut m1, mut m2) = (vec![0u8; g.nodes.len()], vec![0u8; g.nodes.len()]);
        st.pure_pos = (0..g.nodes.len() as Id).map(|i| Ev::pure_at(&g, i, &mut m1, &mut m2)).collect();
        let mut palette: Vec<String> = vec!["minecraft:air".into(), s.default_block.clone(), "minecraft:lava[level=0]".into(), s.default_fluid.clone()];
        palette.extend(PALETTE_FIXED.iter().map(|x| x.to_string()));
        let aq = if s.aquifers {
            let cx = block_x >> 4;
            let cz = block_z >> 4;
            let min_gx = (cx * 16).div_euclid(16) - 1;
            let size_x = ((cx * 16 + 15).div_euclid(16) + 1) - min_gx + 1;
            let min_gy = s.min_y.div_euclid(12) - 1;
            let m = ((s.min_y + s.height).div_euclid(12) + 1) - min_gy + 1;
            let min_gz = (cz * 16).div_euclid(16) - 1;
            let size_z = ((cz * 16 + 15).div_euclid(16) + 1) - min_gz + 1;
            let o = (size_x * m * size_z) as usize;
            Some(Aq { pos: rs.aquifer_random, cache: vec![None; o], loc: vec![None; o], min_gx, min_gy, min_gz, size_x, size_z, schedule: false, scans: [Scan::EMPTY; 4] })
        } else { None };
        let fluid = palette.iter().map(|n| if n.starts_with("minecraft:lava") { 1 } else if n.starts_with("minecraft:water") { 2 } else { 0 }).collect();
        NoiseChunk { rs, g, st, beard, router, final_fill, prelim: Default::default(), aq, palette, sea_level: s.sea_level, fluid, pt: None, post: vec![],
            #[cfg(test)]
            aq_old: false,
            #[cfg(test)]
            aq_log: None,
        }
    }

    /// Unit E5: every Cache2D wrapper of this chunk's graph wraps a function that ignores y (no node below it reads the position's y). Then a
    /// Cache2D's state left by a BIOMES fill (the value at the fill's last (x, z), whatever its y) equals what the NOISE stage would compute
    /// there, so a recorded fill may stand in for the chunk's own (WorldGen::fill_biomes).
    pub fn cache2d_y_free(&self) -> bool {
        fn free(g: &Graph, id: Id, memo: &mut Vec<u8>) -> bool {
            match memo[id as usize] { 1 => return true, 2 => return false, _ => {} }
            let r = match g.nodes[id as usize] {
                Node::Const(_) | Node::BlendAlpha | Node::BlendOffset | Node::Beardifier | Node::EndIslands(_) => true,
                Node::Noise { y, .. } => f64::from_bits(y) == 0.0,
                Node::Shifted { sx, sy, sz, y, .. } => f64::from_bits(y) == 0.0 && free(g, sx, memo) && free(g, sy, memo) && free(g, sz, memo),
                Node::Shift(t, _) => !matches!(t, super::density::ShiftT::Xyz),
                Node::Ap2(_, a, c) => free(g, a, memo) && free(g, c, memo),
                Node::Range { input, a, b, .. } => free(g, input, memo) && free(g, a, memo) && free(g, b, memo),
                Node::MulOrAdd { input: i, .. } | Node::Clamp(i, _, _) | Node::Mapped(_, i) | Node::BlendDensity(i) | Node::Marker(_, i) | Node::Holder(i) | Node::Chunk(_, _, i) => free(g, i, memo),
                Node::Spline(k) => { let mut c = vec![]; coords(&g.splines[k as usize], &mut c); c.into_iter().all(|i| free(g, i, memo)) }
                Node::YGrad { .. } | Node::OldBlended(_) | Node::Weird { .. } | Node::ChunkBeard => false,
            };
            memo[id as usize] = if r { 1 } else { 2 };
            r
        }
        fn coords(s: &super::density::Spline, out: &mut Vec<Id>) {
            if let super::density::Spline::M { coord, vals, .. } = s { out.push(*coord); for v in vals { coords(v, out); } }
        }
        let mut memo = vec![0u8; self.g.nodes.len()];
        (0..self.g.nodes.len()).all(|i| match self.g.nodes[i] { Node::Chunk(Mark::Cache2D, _, w) => free(&self.g, w, &mut memo), _ => true })
    }
    /// Evaluates a node of this chunk's graph at a single point (Climate.Sampler on cachedClimateSampler, the aquifer's point samples).
    pub fn point(&mut self, id: Id, x: i32, y: i32, z: i32) -> f64 { let ev = Ev { g: &self.g, beard: &self.beard }; ev.compute(&mut self.st, id, Some((x, y, z))) }

    fn fill_slice(&mut self, first: bool, i: i32) {
        let ev = Ev { g: &self.g, beard: &self.beard };
        let st = &mut self.st;
        st.cell_start_x = i * st.cell_width;
        st.in_x = 0;
        for j in 0..(st.cell_count_xz + 1) as usize {
            let k = st.first_cell_z + j as i32;
            st.cell_start_z = k * st.cell_width;
            st.in_z = 0;
            st.array_counter += 1;
            for ii in 0..st.interpolators.len() {
                let (slot, w) = st.interpolators[ii];
                let slot = slot as usize;
                let n = st.cell_count_y as usize + 1;
                // the column's previous array, refilled (fillArray writes every entry)
                let old = if let Slot::Interp { slice0, slice1, .. } = &mut st.slots[slot] { std::mem::take(if first { &mut slice0[j] } else { &mut slice1[j] }) } else { vec![] };
                let mut ds = if old.len() == n { old } else { vec![0.0; n] };
                // NoiseInterpolator.fillArray: not filling a cell, so the wrapped function fills
                ev.fill(st, Prov::Slice, &mut ds, w);
                if let Slot::Interp { slice0, slice1, .. } = &mut st.slots[slot] { if first { slice0[j] = ds; } else { slice1[j] = ds; } }
            }
        }
        st.array_counter += 1;
    }
    pub fn initialize_for_first_cell_x(&mut self) {
        self.st.interpolating = true;
        self.st.interp_counter = 0;
        let x = self.st.first_cell_x;
        self.fill_slice(true, x);
    }
    pub fn advance_cell_x(&mut self, i: i32) {
        let x = self.st.first_cell_x + i + 1;
        self.fill_slice(false, x);
        self.st.cell_start_x = (self.st.first_cell_x + i) * self.st.cell_width;
    }
    pub fn select_cell_yz(&mut self, i: i32, j: i32) {
        let st = &mut self.st;
        // unit E6: a record that refers to the corners before the current ones would lose them
        if !st.eager && (st.ver_y.0 != st.nver || st.ver_x.0 != st.nver || st.ver_v.0 != st.nver) { st.materialize(); }
        st.nver = st.nver.wrapping_add(1);
        for &(slot, _) in &st.interpolators {
            if let Slot::Interp { slice0, slice1, n, np, .. } = &mut st.slots[slot as usize] {
                let (i, j) = (i as usize, j as usize);
                *np = *n;
                *n = [slice0[j][i], slice0[j + 1][i], slice0[j][i + 1], slice0[j + 1][i + 1], slice1[j][i], slice1[j + 1][i], slice1[j][i + 1], slice1[j + 1][i + 1]];
            }
        }
        st.filling_cell = true;
        st.cell_start_y = (i + st.cell_noise_min_y) * st.cell_height;
        st.cell_start_z = (st.first_cell_z + j) * st.cell_width;
        st.array_counter += 1;
        let ev = Ev { g: &self.g, beard: &self.beard };
        for c in 0..st.cell_caches.len() {
            let (slot, w) = st.cell_caches[c];
            let n = (st.cell_width * st.cell_width * st.cell_height) as usize;
            // the previous cell's array, refilled (fillArray writes every entry)
            let mut vals = match std::mem::replace(&mut st.slots[slot as usize], Slot::Cell(vec![])) { Slot::Cell(v) if v.len() == n => v, _ => vec![0.0; n] };
            ev.fill(st, Prov::Chunk, &mut vals, w);
            st.slots[slot as usize] = Slot::Cell(vals);
        }
        st.array_counter += 1;
        st.filling_cell = false;
    }
    // n = [000, 001, 010, 011, 100, 101, 110, 111] with the digits x, y, z
    pub fn update_for_y(&mut self, i: i32, d: f64) {
        let st = &mut self.st;
        st.in_y = i - st.cell_start_y;
        if !st.eager { st.ver_y = (st.nver, d); return; }
        for &(slot, _) in &st.interpolators {
            if let Slot::Interp { n, xz, .. } = &mut st.slots[slot as usize] {
                // valueXZ00 = lerp(d, noise000, noise010) ...
                *xz = [lerp(d, n[0], n[2]), lerp(d, n[4], n[6]), lerp(d, n[1], n[3]), lerp(d, n[5], n[7])];
            }
        }
    }
    pub fn update_for_x(&mut self, i: i32, d: f64) {
        let st = &mut self.st;
        st.in_x = i - st.cell_start_x;
        if !st.eager { st.ver_x = (st.ver_y.0, st.ver_y.1, d); return; }
        for &(slot, _) in &st.interpolators {
            if let Slot::Interp { xz, z, .. } = &mut st.slots[slot as usize] { *z = [lerp(d, xz[0], xz[1]), lerp(d, xz[2], xz[3])]; }
        }
    }
    pub fn update_for_z(&mut self, i: i32, d: f64) {
        let st = &mut self.st;
        st.in_z = i - st.cell_start_z;
        st.interp_counter += 1;
        if !st.eager { st.ver_v = (st.ver_x.0, st.ver_x.1, st.ver_x.2, d); return; }
        for &(slot, _) in &st.interpolators {
            if let Slot::Interp { z, value, .. } = &mut st.slots[slot as usize] { *value = lerp(d, z[0], z[1]); }
        }
    }
    pub fn stop_interpolation(&mut self) { self.st.interpolating = false; }
    pub fn swap_slices(&mut self) {
        let st = &mut self.st;
        for &(slot, _) in &st.interpolators {
            if let Slot::Interp { slice0, slice1, .. } = &mut st.slots[slot as usize] { std::mem::swap(slice0, slice1); }
        }
    }

    /// NoiseChunk.preliminarySurfaceLevel.
    pub fn preliminary_surface_level(&mut self, i: i32, j: i32) -> i32 {
        let k = (i >> 2) << 2;
        let l = (j >> 2) << 2;
        if let Some(&v) = self.prelim.get(&(k, l)) { return v; }
        let s = &self.rs.settings;
        let (min_y, height, ch) = (s.min_y, s.height, s.cell_height);
        let mut m = min_y + height;
        let id = self.router.initial_density_without_jaggedness;
        let mut r = i32::MAX;
        while m >= min_y {
            if self.point(id, k, m, l) > 0.390625 { r = m; break; }
            m -= ch;
        }
        self.prelim.insert((k, l), r);
        r
    }

    /// NoiseBasedChunkGenerator.createFluidPicker.
    fn global_fluid(&self, _x: i32, y: i32, _z: i32) -> Fluid {
        if y < (-54).min(self.sea_level) { Fluid { level: -54, block: LAVA } } else { Fluid { level: self.sea_level, block: DEFAULT_FLUID } }
    }
    fn is_lava(&self, b: u8) -> bool { self.fluid[b as usize] == 1 }
    fn is_water(&self, b: u8) -> bool { self.fluid[b as usize] == 2 }

    /// The block rule list: the aquifer over the final density, then the ore veins. None = the default block.
    fn interpolated_state(&mut self) -> Option<u8> {
        let ev = Ev { g: &self.g, beard: &self.beard };
        let d = ev.read(&mut self.st, self.final_fill);
        let (x, y, z) = Ev::pos(&self.st, None);
        let r = self.compute_substance(x, y, z, d);
        #[cfg(test)]
        if let Some(l) = self.aq_log.as_mut() { l.push(r.map_or(0x100, |b| b as u16) | if self.aq.as_ref().map_or(false, |a| a.schedule) { 0x200 } else { 0 }); }
        if r.is_some() { return r; }
        if self.rs.settings.ore_veins { return self.ore(x, y, z); }
        None
    }

    fn compute_substance(&mut self, i: i32, j: i32, k: i32, d: f64) -> Option<u8> {
        #[cfg(test)]
        if self.aq_old { return self.compute_substance_old(i, j, k, d); }
        if self.aq.is_none() {
            // Aquifer.createDisabled
            return if d > 0.0 { None } else { Some(self.global_fluid(i, j, k).at(j)) };
        }
        if d > 0.0 { self.set_schedule(false); return None; }
        let fs = self.global_fluid(i, j, k);
        if self.is_lava(fs.at(j)) { self.set_schedule(false); return Some(LAVA); }
        let l = (i - 5).div_euclid(16);
        let m = (j + 1).div_euclid(12);
        let n = (k - 5).div_euclid(16);
        let a = self.aq.as_mut()?;
        // Unit E7: the 12 aquifer cells around the block (vanilla's aquiferLocationCache reads, same cells in the same order) are looked up
        // once per (l, m, n), not per block; each entry keeps the location cache's index, which is also the aquiferCache index of its centre
        // (a centre lies in its own grid cell: rand(10) < 16, rand(9) < 12).
        // Four slots by the parity of l and n: a 4-block cell column crossing a grid boundary at x or z = 5 (mod 16) alternates between
        // two keys per row.
        let (mgx, mgy, mgz, szx, szz) = (a.min_gx, a.min_gy, a.min_gz, a.size_x, a.size_z);
        let Aq { scans, loc, pos, .. } = a;
        let sc = &mut scans[((l & 1) * 2 + (n & 1)) as usize];
        if sc.key != (l, m, n) {
            let mut c = 0;
            for u in 0..=1 {
                for v in -1..=1 {
                    for w in 0..=1 {
                        let (x, y, z) = (l + u, m + v, n + w);
                        let aa = (((y - mgy) * szz + (z - mgz)) * szx + (x - mgx)).max(0) as usize; // Aq::idx
                        let ac = match loc[aa] {
                            Some(c) => c,
                            None => {
                                let mut rs = pos.at(x, y, z);
                                let c = (x * 16 + rs.next_int_b(10), y * 12 + rs.next_int_b(9), z * 16 + rs.next_int_b(10));
                                loc[aa] = Some(c);
                                c
                            }
                        };
                        (sc.x[c], sc.y[c], sc.z[c], sc.idx[c]) = (ac.0, ac.1, ac.2, aa);
                        c += 1;
                    }
                }
            }
            sc.key = (l, m, n);
            sc.row = None;
        }
        // ad * ad + ae * ae (the same sum vanilla adds af * af to) per centre, once per (x, y) row
        if sc.row != Some((i, j)) {
            for c in 0..12 { let (ad, ae) = (sc.x[c] - i, sc.y[c] - j); sc.dxy[c] = ad * ad + ae * ae; }
            sc.row = Some((i, j));
        }
        let (mut o, mut p, mut q) = (i32::MAX, i32::MAX, i32::MAX);
        let (mut r, mut s, mut t) = (0usize, 0usize, 0usize);
        for c in 0..12 {
            let af = sc.z[c] - k;
            let ag = sc.dxy[c] + af * af;
            if o >= ag { t = s; s = r; r = c; q = p; p = o; o = ag; }
            else if p >= ag { t = s; s = c; q = p; p = ag; }
            else if q >= ag { t = c; q = ag; }
        }
        let (r, s, t) = (r & 15, s & 15, t & 15); // < 12: lets the reads below go without bounds checks
        let (r, s, t) = ((sc.x[r], sc.y[r], sc.z[r], sc.idx[r]), (sc.x[s], sc.y[s], sc.z[s], sc.idx[s]), (sc.x[t], sc.y[t], sc.z[t], sc.idx[t]));
        let fs2 = self.status_at(r);
        let e = similarity(o, p);
        let bs = fs2.at(j);
        if e <= 0.0 { self.set_schedule(e >= similarity(100, 144)); return Some(bs); }
        if self.is_water(bs) && self.is_lava(self.global_fluid(i, j - 1, k).at(j - 1)) { self.set_schedule(true); return Some(bs); }
        let mut barrier = f64::NAN;
        let fs3 = self.status_at(s);
        let f = e * self.pressure(i, j, k, &mut barrier, fs2, fs3);
        if d + f > 0.0 { self.set_schedule(false); return None; }
        let fs4 = self.status_at(t);
        let g = similarity(o, q);
        if g > 0.0 {
            let h = e * g * self.pressure(i, j, k, &mut barrier, fs2, fs4);
            if d + h > 0.0 { self.set_schedule(false); return None; }
        }
        let h = similarity(p, q);
        if h > 0.0 {
            let ah = e * h * self.pressure(i, j, k, &mut barrier, fs3, fs4);
            if d + ah > 0.0 { self.set_schedule(false); return None; }
        }
        self.set_schedule(true);
        Some(bs)
    }
    /// getAquiferStatus of a centre from the scan (unit E7: its aquiferCache index known).
    fn status_at(&mut self, c: (i32, i32, i32, usize)) -> Fluid {
        if let Some(f) = self.aq.as_ref().and_then(|a| a.cache[c.3]) { return f; }
        let f = self.compute_fluid(c.0, c.1, c.2);
        if let Some(a) = self.aq.as_mut() { a.cache[c.3] = Some(f); }
        f
    }
    /// Unit E7: computeSubstance before E7 (a location scan per block), kept for wg/e7_tests.rs.
    #[cfg(test)]
    fn compute_substance_old(&mut self, i: i32, j: i32, k: i32, d: f64) -> Option<u8> {
        if self.aq.is_none() {
            // Aquifer.createDisabled
            return if d > 0.0 { None } else { Some(self.global_fluid(i, j, k).at(j)) };
        }
        if d > 0.0 { self.set_schedule(false); return None; }
        let fs = self.global_fluid(i, j, k);
        if self.is_lava(fs.at(j)) { self.set_schedule(false); return Some(LAVA); }
        let l = (i - 5).div_euclid(16);
        let m = (j + 1).div_euclid(12);
        let n = (k - 5).div_euclid(16);
        let (mut o, mut p, mut q) = (i32::MAX, i32::MAX, i32::MAX);
        let (mut r, mut s, mut t) = ((0, 0, 0), (0, 0, 0), (0, 0, 0));
        let a = self.aq.as_mut()?;
        for u in 0..=1 {
            for v in -1..=1 {
                for w in 0..=1 {
                    let (x, y, z) = (l + u, m + v, n + w);
                    let aa = a.idx(x, y, z);
                    let ac = match a.loc[aa] {
                        Some(c) => c,
                        None => {
                            let mut rs = a.pos.at(x, y, z);
                            let c = (x * 16 + rs.next_int_b(10), y * 12 + rs.next_int_b(9), z * 16 + rs.next_int_b(10));
                            a.loc[aa] = Some(c);
                            c
                        }
                    };
                    let (ad, ae, af) = (ac.0 - i, ac.1 - j, ac.2 - k);
                    let ag = ad * ad + ae * ae + af * af;
                    if o >= ag { t = s; s = r; r = ac; q = p; p = o; o = ag; }
                    else if p >= ag { t = s; s = ac; q = p; p = ag; }
                    else if q >= ag { t = ac; q = ag; }
                }
            }
        }
        let fs2 = self.aquifer_status(r);
        let e = similarity(o, p);
        let bs = fs2.at(j);
        if e <= 0.0 { self.set_schedule(e >= similarity(100, 144)); return Some(bs); }
        if self.is_water(bs) && self.is_lava(self.global_fluid(i, j - 1, k).at(j - 1)) { self.set_schedule(true); return Some(bs); }
        let mut barrier = f64::NAN;
        let fs3 = self.aquifer_status(s);
        let f = e * self.pressure(i, j, k, &mut barrier, fs2, fs3);
        if d + f > 0.0 { self.set_schedule(false); return None; }
        let fs4 = self.aquifer_status(t);
        let g = similarity(o, q);
        if g > 0.0 {
            let h = e * g * self.pressure(i, j, k, &mut barrier, fs2, fs4);
            if d + h > 0.0 { self.set_schedule(false); return None; }
        }
        let h = similarity(p, q);
        if h > 0.0 {
            let ah = e * h * self.pressure(i, j, k, &mut barrier, fs3, fs4);
            if d + ah > 0.0 { self.set_schedule(false); return None; }
        }
        self.set_schedule(true);
        Some(bs)
    }
    /// Aquifer.computeSubstance(new SinglePointContext(x, y, z), 0.0) as WorldCarver.getCarveState calls it (unit W2): the state's name,
    /// None = the carver leaves the block.
    pub fn carve_substance(&mut self, x: i32, y: i32, z: i32) -> Option<String> {
        self.pt = Some((x, y, z));
        let r = self.compute_substance(x, y, z, 0.0);
        self.pt = None;
        r.map(|b| self.palette[b as usize].clone())
    }
    fn set_schedule(&mut self, b: bool) { if let Some(a) = self.aq.as_mut() { a.schedule = b; } }

    /// NoiseBasedAquifer.calculatePressure (the barrier noise sampled once per block, at the chunk's context).
    fn pressure(&mut self, _i: i32, j: i32, _k: i32, md: &mut f64, a: Fluid, b: Fluid) -> f64 {
        let (ba, bb) = (a.at(j), b.at(j));
        if (self.is_lava(ba) && self.is_water(bb)) || (self.is_water(ba) && self.is_lava(bb)) { return 2.0; }
        let jj = (a.level - b.level).abs();
        if jj == 0 { return 0.0; }
        let d = 0.5 * (a.level + b.level) as f64;
        let e = j as f64 + 0.5 - d;
        let f = jj as f64 / 2.0;
        let o = f - e.abs();
        let q = if e > 0.0 { let p = 0.0 + o; if p > 0.0 { p / 1.5 } else { p / 2.5 } } else { let p = 3.0 + o; if p > 0.0 { p / 3.0 } else { p / 10.0 } };
        let r = if !(q < -2.0) && !(q > 2.0) {
            if md.is_nan() {
                let ev = Ev { g: &self.g, beard: &self.beard };
                let t = ev.compute(&mut self.st, self.router.barrier, self.pt);
                *md = t;
                t
            } else { *md }
        } else { 0.0 };
        2.0 * (r + q)
    }
    #[cfg(test)]
    fn aquifer_status(&mut self, c: (i32, i32, i32)) -> Fluid {
        let (i, j, k) = c;
        let Some(p) = self.aq.as_ref().map(|a| a.idx(i.div_euclid(16), j.div_euclid(12), k.div_euclid(16))) else { return self.global_fluid(i, j, k) };
        if let Some(f) = self.aq.as_ref().and_then(|a| a.cache[p]) { return f; }
        let f = self.compute_fluid(i, j, k);
        if let Some(a) = self.aq.as_mut() { a.cache[p] = Some(f); }
        f
    }
    fn compute_fluid(&mut self, i: i32, j: i32, k: i32) -> Fluid {
        const OFFS: [(i32, i32); 13] = [(0, 0), (-2, -1), (-1, -1), (0, -1), (1, -1), (-3, 0), (-2, 0), (-1, 0), (1, 0), (-2, 1), (-1, 1), (0, 1), (1, 1)];
        let fs = self.global_fluid(i, j, k);
        let mut l = i32::MAX;
        let m = j + 12;
        let n = j - 12;
        let mut bl = false;
        for (a, b) in OFFS {
            let o = i + (a << 4);
            let p = k + (b << 4);
            let q = self.preliminary_surface_level(o, p);
            let r = q.wrapping_add(8);
            let bl2 = a == 0 && b == 0;
            if bl2 && n > r { return fs; }
            let bl3 = m > r;
            if bl3 || bl2 {
                let fs2 = self.global_fluid(o, r, p);
                if fs2.at(r) != AIR {
                    if bl2 { bl = true; }
                    if bl3 { return fs2; }
                }
            }
            l = l.min(q);
        }
        let s = self.surface_level(i, j, k, fs, l, bl);
        Fluid { level: s, block: self.fluid_type(i, j, k, fs, s) }
    }
    fn surface_level(&mut self, i: i32, j: i32, k: i32, fs: Fluid, l: i32, bl: bool) -> i32 {
        let (er, dp) = (self.router.erosion, self.router.depth);
        // OverworldBiomeBuilder.isDeepDarkRegion: erosion < -0.225F && depth > 0.9F (the second only when the first holds)
        let deep = self.point(er, i, j, k) < -0.225f32 as f64 && self.point(dp, i, j, k) > 0.9f32 as f64;
        let (d, e) = if deep { (-1.0, -1.0) } else {
            let m = l.wrapping_add(8).wrapping_sub(j);
            let f = if bl { clamped_map(m as f64, 0.0, 64.0, 1.0, 0.0) } else { 0.0 };
            let fl = self.router.fluid_level_floodedness;
            let g = clamp(self.point(fl, i, j, k), -1.0, 1.0);
            let h = map(f, 1.0, 0.0, -0.3, 0.8);
            let o = map(f, 1.0, 0.0, -0.8, 0.4);
            (g - o, g - h)
        };
        if e > 0.0 { fs.level } else if d > 0.0 { self.randomized_surface(i, j, k, l) } else { -32512 }
    }
    fn randomized_surface(&mut self, i: i32, j: i32, k: i32, l: i32) -> i32 {
        let o = i.div_euclid(16);
        let p = j.div_euclid(40);
        let q = k.div_euclid(16);
        let r = p * 40 + 20;
        let sp = self.router.fluid_level_spread;
        let d = self.point(sp, o, p, q) * 10.0;
        let t = floor(d / 3.0) * 3;
        l.min(r + t)
    }
    fn fluid_type(&mut self, i: i32, j: i32, k: i32, fs: Fluid, l: i32) -> u8 {
        let mut b = fs.block;
        if l <= -10 && l != -32512 && !self.is_lava(fs.block) {
            let lv = self.router.lava;
            let d = self.point(lv, i.div_euclid(64), j.div_euclid(40), k.div_euclid(64));
            if d.abs() > 0.3 { b = LAVA; }
        }
        b
    }

    /// OreVeinifier's filler.
    fn ore(&mut self, x: i32, i: i32, z: i32) -> Option<u8> {
        let ev = Ev { g: &self.g, beard: &self.beard };
        let d = ev.read(&mut self.st, self.router.vein_toggle);
        let copper = d > 0.0;
        let (min_y, max_y) = if copper { (0, 50) } else { (-60, -8) };
        let e = d.abs();
        let j = max_y - i;
        let k = i - min_y;
        if k < 0 || j < 0 { return None; }
        let l = j.min(k);
        let f = clamped_map(l as f64, 0.0, 20.0, -0.2, 0.0);
        if e + f < 0.4f32 as f64 { return None; }
        let mut r = self.rs.ore_random.at(x, i, z);
        if r.next_float() > 0.7f32 { return None; }
        if ev.read(&mut self.st, self.router.vein_ridged) >= 0.0 { return None; }
        let g = clamped_map(e, 0.4f32 as f64, 0.6f32 as f64, 0.1f32 as f64, 0.3f32 as f64);
        let base = if copper { COPPER_ORE } else { COPPER_ORE + 3 };
        if (r.next_float() as f64) < g && ev.compute(&mut self.st, self.router.vein_gap, None) > -0.3f32 as f64 {
            Some(if r.next_float() < 0.02f32 { base + 1 } else { base })
        } else { Some(base + 2) }
    }

    /// NoiseBasedChunkGenerator.doFill for the chunk at (block_x, block_z) (this NoiseChunk made with cellCountXZ = 16 / cellWidth), over a
    /// level from `level_min_y` with `level_height` blocks (above the noise: air).
    pub fn fill(&mut self, level_min_y: i32, level_height: i32) -> NoiseOut {
        let s = self.rs.settings.clone();
        let mut out = NoiseOut { min_y: level_min_y, height: level_height, palette: self.palette.clone(), blocks: vec![AIR; (level_height * 256) as usize] };
        let i = s.min_y.div_euclid(s.cell_height);
        let jn = s.height.div_euclid(s.cell_height);
        if jn <= 0 { return out; }
        let (m, n) = (s.cell_width, s.cell_height);
        let k = self.st.first_cell_x * m;
        let l = self.st.first_cell_z * m;
        self.initialize_for_first_cell_x();
        let o = 16 / m;
        for q in 0..o {
            self.advance_cell_x(q);
            for r in 0..o {
                for t in (0..jn).rev() {
                    self.select_cell_yz(t, r);
                    for u in (0..n).rev() {
                        let v = (i + t) * n + u;
                        self.update_for_y(v, u as f64 / n as f64);
                        for y in 0..m {
                            let z = k + q * m + y;
                            self.update_for_x(z, y as f64 / m as f64);
                            for ab in 0..m {
                                let ac = l + r * m + ab;
                                self.update_for_z(ac, ab as f64 / m as f64);
                                let b = self.interpolated_state().unwrap_or(DEFAULT_BLOCK);
                                if b != AIR && v >= level_min_y && v < level_min_y + level_height {
                                    out.blocks[(((v - level_min_y) * 16 + (ac & 15)) * 16 + (z & 15)) as usize] = b;
                                    // unit W6: doFill marks a fluid the aquifer wants updated
                                    if self.should_schedule() && self.fluid.get(b as usize).map_or(false, |&f| f != 0) { self.post.push((z, v, ac)); }
                                }
                            }
                        }
                    }
                }
            }
            self.swap_slices();
        }
        self.stop_interpolation();
        out
    }

    /// NoiseBasedChunkGenerator.iterateNoiseColumn: the column's states from the top down (index from the noise bottom); `stop` ends at
    /// the first state it accepts and returns that y + 1. This NoiseChunk must be made with cellCountXZ = 1 at the cell of (x, z).
    pub fn column(&mut self, x: i32, z: i32, stop: &dyn Fn(&str) -> bool) -> (Option<i32>, Vec<String>) {
        let s = self.rs.settings.clone();
        let (k, l) = (s.cell_height, s.min_y);
        let m = l.div_euclid(k);
        let n = s.height.div_euclid(k);
        let mut col = vec![String::new(); s.height.max(0) as usize];
        if n <= 0 { return (None, col); }
        let o = s.cell_width;
        let d = x.rem_euclid(o) as f64 / o as f64;
        let e = z.rem_euclid(o) as f64 / o as f64;
        self.initialize_for_first_cell_x();
        self.advance_cell_x(0);
        for v in (0..n).rev() {
            self.select_cell_yz(v, 0);
            for w in (0..k).rev() {
                let xy = (m + v) * k + w;
                self.update_for_y(xy, w as f64 / k as f64);
                self.update_for_x(x, d);
                self.update_for_z(z, e);
                let b = self.interpolated_state().unwrap_or(DEFAULT_BLOCK);
                let name = self.palette[b as usize].clone();
                col[(v * k + w) as usize] = name.clone();
                if stop(&name) { self.stop_interpolation(); return (Some(xy + 1), col); }
            }
        }
        self.stop_interpolation();
        (None, col)
    }
}

/// Unit E7: a location scan of NoiseBasedAquifer.computeSubstance: the grid cell (l, m, n), its 12 centres in vanilla's scan order with their
/// cache index, and the row (x, y) the partial squared distances `dxy` were computed for.
/// (Arrays of 16 for unchecked reads by an index & 15; entries 12..16 unused.)
struct Scan { key: (i32, i32, i32), x: [i32; 16], y: [i32; 16], z: [i32; 16], idx: [usize; 16], row: Option<(i32, i32)>, dxy: [i32; 16] }
impl Scan {
    const EMPTY: Scan = Scan { key: (i32::MIN, i32::MIN, i32::MIN), x: [0; 16], y: [0; 16], z: [0; 16], idx: [0; 16], row: None, dxy: [0; 16] };
}

impl Aq {
    #[cfg(test)]
    fn idx(&self, i: i32, j: i32, k: i32) -> usize {
        let (l, m, n) = (i - self.min_gx, j - self.min_gy, k - self.min_gz);
        ((m * self.size_z + n) * self.size_x + l).max(0) as usize
    }
}
fn similarity(i: i32, j: i32) -> f64 { 1.0 - (j - i).abs() as f64 / 25.0 }

/// Unit E6: hooks for wg/e6_tests.rs (the evaluator with and without its fast paths).
#[cfg(test)]
impl NoiseChunk<'_> {
    pub fn set_old_evaluator(&mut self, old: bool) { self.st.old = old; self.st.eager = old; }
    /// Unit E7: computeSubstance without the location scan cache (`old`), and the log of every block's substance and schedule flag.
    pub fn set_old_aquifer(&mut self, old: bool) { self.aq_old = old; self.aq_log = Some(vec![]); }
    pub fn aquifer_log(&mut self) -> Vec<u16> { self.aq_log.take().unwrap_or_default() }
    /// Unit E7: computeSubstance at a single point (as the carvers call it, with any density) and the schedule flag after it.
    pub fn substance_at(&mut self, x: i32, y: i32, z: i32, d: f64) -> (Option<u8>, bool) {
        self.pt = Some((x, y, z));
        let r = self.compute_substance(x, y, z, d);
        self.pt = None;
        (r, self.should_schedule())
    }
    /// Unit E7: the aquifer's caches (centres and fluid statuses per grid cell).
    pub fn aquifer_caches(&self) -> String { self.aq.as_ref().map_or(String::new(), |a| format!("{:?} {:?}", a.loc, a.cache)) }
    /// doFill's loops without the block rules: the bits of every cell cache after each select_cell_yz, of compute(final_fill) at every
    /// block and, at every 61st block, of every router function computed in this NoiseChunk's context.
    pub fn fill_trace(&mut self) -> Vec<u64> {
        let s = self.rs.settings.clone();
        let mut out = vec![];
        let jn = s.height.div_euclid(s.cell_height);
        if jn <= 0 { return out; }
        let (m, n) = (s.cell_width, s.cell_height);
        let i = s.min_y.div_euclid(n);
        let (k, l) = (self.st.first_cell_x * m, self.st.first_cell_z * m);
        let ids = self.router.ids();
        let mut count = 0u32;
        self.initialize_for_first_cell_x();
        for q in 0..16 / m {
            self.advance_cell_x(q);
            for r in 0..16 / m {
                for t in (0..jn).rev() {
                    self.select_cell_yz(t, r);
                    for c in 0..self.st.cell_caches.len() {
                        if let Slot::Cell(v) = &self.st.slots[self.st.cell_caches[c].0 as usize] { out.extend(v.iter().map(|d| d.to_bits())); }
                    }
                    for u in (0..n).rev() {
                        self.update_for_y((i + t) * n + u, u as f64 / n as f64);
                        for y in 0..m {
                            self.update_for_x(k + q * m + y, y as f64 / m as f64);
                            for ab in 0..m {
                                self.update_for_z(l + r * m + ab, ab as f64 / m as f64);
                                let ev = Ev { g: &self.g, beard: &self.beard };
                                out.push(ev.read(&mut self.st, self.final_fill).to_bits());
                                count += 1;
                                if count % 61 == 0 { for &id in &ids { out.push(ev.compute(&mut self.st, id, None).to_bits()); } }
                            }
                        }
                    }
                }
            }
            self.swap_slices();
        }
        self.stop_interpolation();
        out
    }
    /// Calls out of doFill's order: an updateForY or X with no updateForZ before a read, cells selected without updates (a record that
    /// must be made real), the bits of every router function after each step. Reads come after updateForY, X and Z have set the position
    /// once since the last select_cell_yz: the position fields a cell fill leaves are not read by any caller (doFill, iterateNoiseColumn
    /// and the aquifer read after the updates), and unit E6's array-wise cell fill leaves them alone.
    pub fn odd_trace(&mut self) -> Vec<u64> {
        let ids = self.router.ids();
        let mut out = vec![];
        let read = |nc: &mut Self, out: &mut Vec<u64>| { let ev = Ev { g: &nc.g, beard: &nc.beard }; for &id in &ids { out.push(ev.compute(&mut nc.st, id, None).to_bits()); } };
        let (x0, z0) = (self.st.first_cell_x * self.st.cell_width, self.st.first_cell_z * self.st.cell_width);
        let (c, h, ny) = (self.st.cell_count_y / 2, self.st.cell_height, self.st.cell_noise_min_y * self.st.cell_height);
        self.initialize_for_first_cell_x();
        self.advance_cell_x(0);
        read(self, &mut out);
        self.select_cell_yz(c, 0);
        self.update_for_y(c * h + ny + 3, 0.375);
        self.update_for_x(x0 + 1, 0.25);
        self.update_for_z(z0 + 2, 0.5);
        read(self, &mut out);
        self.update_for_y(c * h + ny + 1, 0.125);
        read(self, &mut out);
        self.update_for_x(x0 + 2, 0.5);
        read(self, &mut out);
        self.update_for_z(z0 + 3, 0.75);
        read(self, &mut out);
        self.select_cell_yz(c + 1, 1);
        self.update_for_y((c + 1) * h + ny + 2, 0.25);
        self.select_cell_yz(c - 1, 0);
        self.update_for_y((c - 1) * h + ny + 5, 0.625);
        self.update_for_x(x0 + 3, 0.75);
        self.update_for_z(z0 + 1, 0.25);
        read(self, &mut out);
        self.update_for_y((c - 1) * h + ny, 0.0);
        self.update_for_x(x0, 0.0);
        self.update_for_z(z0, 0.0);
        read(self, &mut out);
        self.advance_cell_x(1);
        read(self, &mut out);
        self.stop_interpolation();
        out
    }
}

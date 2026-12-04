//! Density functions (unit W1): DensityFunctions.* and CubicSpline as a hash-consed node graph, read from the jar's worldgen/density_function
//! and noise_settings (data/wg-1.21.1.json), wired as RandomState does (NoiseWiringHelper: the noises by key, old_blended_noise's "terrain"
//! random, end_islands with the seed, the legacy nether biome noises), with each node's minValue/maxValue computed by the same rules as
//! TwoArgumentSimpleFunction.create, Mapped.create, MulOrAdd and CubicSpline.Multipoint.create. `point` evaluates a node at a
//! SinglePointContext (the markers pass through, the beardifier marker is 0, the blender is empty); NoiseChunk (chunk.rs) maps the same graph
//! to its caches and interpolators.
use super::noise::{clamp, clamped_map, jmax, jmax_f, jmin, jmin_f, lerp_f, Blended, Normal, Simplex};
use super::rand::{Legacy, Pos, Rng};
use crate::json::J;
use std::collections::HashMap;

pub type Id = u32;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Op { Add, Mul, Min, Max }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MapT { Abs, Square, Cube, HalfNeg, QuarterNeg, Squeeze }
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mark { Interpolated, FlatCache, Cache2D, CacheOnce, CacheAllInCell }
/// Shift kinds: shift_a (x, 0, z), shift_b (z, x, 0), shift (x, y, z).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ShiftT { A, B, Xyz }

/// A node. Doubles are kept as bits so nodes hash; noise and spline fields index the graph's tables.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Node {
    Const(u64),
    Noise { n: u32, xz: u64, y: u64 },
    Shifted { sx: Id, sy: Id, sz: Id, xz: u64, y: u64, n: u32 },
    Shift(ShiftT, u32),
    Ap2(Op, Id, Id),
    MulOrAdd { mul: bool, input: Id, arg: u64 },
    Clamp(Id, u64, u64),
    Mapped(MapT, Id),
    Range { input: Id, lo: u64, hi: u64, a: Id, b: Id },
    YGrad { from_y: i32, to_y: i32, from_v: u64, to_v: u64 },
    Spline(u32),
    BlendAlpha,
    BlendOffset,
    BlendDensity(Id),
    Beardifier,
    EndIslands(u32),
    OldBlended(u32),
    Weird { input: Id, n: u32, t2: bool },
    Marker(Mark, Id),
    Holder(Id),
    /// NoiseChunk's wrappers (chunk.rs): the slot of the cache state, the wrapped node.
    Chunk(Mark, u32, Id),
    /// NoiseChunk's Beardifier (the structures' terrain adaptation; chunk.rs).
    ChunkBeard,
}

/// CubicSpline: Constant or Multipoint (coordinate = a node; values are nested splines).
#[derive(Clone, Debug)]
pub enum Spline { C(f32), M { coord: Id, locs: Vec<f32>, vals: Vec<Spline>, ders: Vec<f32>, min: f32, max: f32 } }
impl Spline {
    pub fn min_value(&self) -> f32 { match self { Spline::C(v) => *v, Spline::M { min, .. } => *min } }
    pub fn max_value(&self) -> f32 { match self { Spline::C(v) => *v, Spline::M { max, .. } => *max } }
    fn linear_extend(f: f32, fs: &[f32], g: f32, gs: &[f32], i: usize) -> f32 { let h = gs[i]; if h == 0.0 { g } else { g + h * (f - fs[i]) } }
    /// CubicSpline.Multipoint.create: the min and max from the coordinate's range and the points.
    fn multipoint(coord: Id, cmin: f32, cmax: f32, locs: Vec<f32>, vals: Vec<Spline>, ders: Vec<f32>) -> Spline {
        let i = locs.len() - 1;
        let mut f = f32::INFINITY;
        let mut g = f32::NEG_INFINITY;
        let (h, j) = (cmin, cmax);
        if h < locs[0] {
            let k = Spline::linear_extend(h, &locs, vals[0].min_value(), &ders, 0);
            let l = Spline::linear_extend(h, &locs, vals[0].max_value(), &ders, 0);
            f = jmin_f(f, jmin_f(k, l));
            g = jmax_f(g, jmax_f(k, l));
        }
        if j > locs[i] {
            let k = Spline::linear_extend(j, &locs, vals[i].min_value(), &ders, i);
            let l = Spline::linear_extend(j, &locs, vals[i].max_value(), &ders, i);
            f = jmin_f(f, jmin_f(k, l));
            g = jmax_f(g, jmax_f(k, l));
        }
        for s in &vals { f = jmin_f(f, s.min_value()); g = jmax_f(g, s.max_value()); }
        for m in 0..i {
            let (l, n) = (locs[m], locs[m + 1]);
            let o = n - l;
            let (p, q) = (vals[m].min_value(), vals[m].max_value());
            let (r, s) = (vals[m + 1].min_value(), vals[m + 1].max_value());
            let (t, u) = (ders[m], ders[m + 1]);
            if t != 0.0 || u != 0.0 {
                let v = t * o;
                let w = u * o;
                let x = jmin_f(p, r);
                let y = jmax_f(q, s);
                let z = v - s + p;
                let aa = v - r + q;
                let ab = -w + r - q;
                let ac = -w + s - p;
                let ad = jmin_f(z, ab);
                let ae = jmax_f(aa, ac);
                f = jmin_f(f, x + 0.25 * ad);
                g = jmax_f(g, y + 0.25 * ae);
            }
        }
        Spline::M { coord, locs, vals, ders, min: f, max: g }
    }
    /// CubicSpline.Multipoint.apply with the coordinate's value supplied by `c`.
    pub fn apply(&self, c: &mut dyn FnMut(Id) -> f32) -> f32 {
        match self {
            Spline::C(v) => *v,
            Spline::M { coord, locs, vals, ders, .. } => {
                let f = c(*coord);
                // Mth.binarySearch(0, n, i -> f < locs[i]) - 1
                let (mut lo, mut k) = (0usize, locs.len());
                while k > 0 { let l = k / 2; let m = lo + l; if f < locs[m] { k = l; } else { lo = m + 1; k -= l + 1; } }
                let i = lo as isize - 1;
                let j = locs.len() - 1;
                if i < 0 { return Spline::linear_extend(f, locs, vals[0].apply(c), ders, 0); }
                let i = i as usize;
                if i == j { return Spline::linear_extend(f, locs, vals[j].apply(c), ders, j); }
                let g = locs[i];
                let h = locs[i + 1];
                let k = (f - g) / (h - g);
                let (l, m) = (ders[i], ders[i + 1]);
                let n = vals[i].apply(c);
                let o = vals[i + 1].apply(c);
                let p = l * (h - g) - (o - n);
                let q = -m * (h - g) + (o - n);
                lerp_f(k, n, o) + k * (1.0 - k) * lerp_f(k, p, q)
            }
        }
    }
    /// mapAll over the coordinates (Multipoint.create again with the mapped coordinates' ranges).
    fn map(&self, g: &Graph, f: &mut dyn FnMut(Id) -> Id) -> Spline {
        match self {
            Spline::C(v) => Spline::C(*v),
            Spline::M { coord, locs, vals, ders, .. } => {
                let c = f(*coord);
                let vals: Vec<Spline> = vals.iter().map(|s| s.map(g, f)).collect();
                Spline::multipoint(c, g.min[c as usize] as f32, g.max[c as usize] as f32, locs.clone(), vals, ders.clone())
            }
        }
    }
}

fn b(d: f64) -> u64 { d.to_bits() }
fn d(u: u64) -> f64 { f64::from_bits(u) }

/// The graph and the tables its nodes index. `min`/`max` are the nodes' minValue()/maxValue().
#[derive(Clone, Debug, Default)]
pub struct Graph {
    pub nodes: Vec<Node>, pub min: Vec<f64>, pub max: Vec<f64>, cons: HashMap<Node, Id>,
    pub noises: Vec<Normal>, pub splines: Vec<Spline>, pub blended: Vec<Blended>, pub islands: Vec<Simplex>,
}
impl Graph {
    /// Adds a node (hash-consed: an equal node is the same node, as vanilla's wrapping maps dedupe equal records) with its range.
    pub fn add(&mut self, n: Node) -> Id {
        if let Some(&id) = self.cons.get(&n) { return id; }
        let (lo, hi) = self.range(&n);
        let id = self.nodes.len() as Id;
        self.nodes.push(n.clone());
        self.min.push(lo);
        self.max.push(hi);
        if !matches!(n, Node::Spline(_)) { self.cons.insert(n, id); }
        id
    }
    fn mn(&self, i: Id) -> f64 { self.min[i as usize] }
    fn mx(&self, i: Id) -> f64 { self.max[i as usize] }
    fn range(&self, n: &Node) -> (f64, f64) {
        match *n {
            Node::Const(v) => (d(v), d(v)),
            Node::Noise { n, .. } | Node::Shifted { n, .. } => { let m = self.noises[n as usize].max_value; (-m, m) }
            Node::Shift(_, n) => { let m = self.noises[n as usize].max_value * 4.0; (-m, m) }
            Node::Ap2(op, a, c) => two_arg_range(op, self.mn(a), self.mx(a), self.mn(c), self.mx(c)),
            Node::MulOrAdd { mul, input, arg } => {
                let (dd, e, a) = (self.mn(input), self.mx(input), d(arg));
                if !mul { (dd + a, e + a) } else if a >= 0.0 { (dd * a, e * a) } else { (e * a, dd * a) }
            }
            Node::Clamp(_, lo, hi) => (d(lo), d(hi)),
            Node::Mapped(t, input) => {
                let dd = self.mn(input);
                let e = map_t(t, dd);
                let f = map_t(t, self.mx(input));
                if t != MapT::Abs && t != MapT::Square { (e, f) } else { (jmax(0.0, dd), jmax(e, f)) }
            }
            Node::Range { a, b: c, .. } => (jmin(self.mn(a), self.mn(c)), jmax(self.mx(a), self.mx(c))),
            Node::YGrad { from_v, to_v, .. } => (jmin(d(from_v), d(to_v)), jmax(d(from_v), d(to_v))),
            Node::Spline(s) => { let s = &self.splines[s as usize]; (s.min_value() as f64, s.max_value() as f64) }
            Node::BlendAlpha => (1.0, 1.0),
            Node::BlendOffset => (0.0, 0.0),
            Node::BlendDensity(_) => (f64::NEG_INFINITY, f64::INFINITY),
            Node::Beardifier => (0.0, 0.0),
            Node::EndIslands(_) => (-0.84375, 0.5625),
            Node::OldBlended(i) => { let m = self.blended[i as usize].max_value; (-m, m) }
            Node::Weird { n, t2, .. } => (0.0, if t2 { 3.0 } else { 2.0 } * self.noises[n as usize].max_value),
            Node::Marker(_, w) | Node::Holder(w) => (self.mn(w), self.mx(w)),
            Node::Chunk(_, _, w) => (self.mn(w), self.mx(w)),
            Node::ChunkBeard => (f64::NEG_INFINITY, f64::INFINITY),
        }
    }
    /// DensityFunctions.TwoArgumentSimpleFunction.create: a constant argument makes a MulOrAdd.
    pub fn two(&mut self, op: Op, a: Id, c: Id) -> Id {
        if op == Op::Mul || op == Op::Add {
            if let Node::Const(v) = self.nodes[a as usize] { return self.add(Node::MulOrAdd { mul: op == Op::Mul, input: c, arg: v }); }
            if let Node::Const(v) = self.nodes[c as usize] { return self.add(Node::MulOrAdd { mul: op == Op::Mul, input: a, arg: v }); }
        }
        self.add(Node::Ap2(op, a, c))
    }
    pub fn constant(&mut self, v: f64) -> Id { self.add(Node::Const(b(v))) }

    /// Evaluates a node at a single point (SinglePointContext; no chunk caches in this graph).
    pub fn point(&self, id: Id, x: i32, y: i32, z: i32) -> f64 {
        match self.nodes[id as usize] {
            Node::Const(v) => d(v),
            Node::Noise { n, xz, y: ys } => self.noises[n as usize].get_value(x as f64 * d(xz), y as f64 * d(ys), z as f64 * d(xz)),
            Node::Shifted { sx, sy, sz, xz, y: ys, n } => {
                let dd = x as f64 * d(xz) + self.point(sx, x, y, z);
                let e = y as f64 * d(ys) + self.point(sy, x, y, z);
                let f = z as f64 * d(xz) + self.point(sz, x, y, z);
                self.noises[n as usize].get_value(dd, e, f)
            }
            Node::Shift(t, n) => shift(&self.noises[n as usize], t, x, y, z),
            Node::Ap2(op, a, c) => {
                let v = self.point(a, x, y, z);
                match op {
                    Op::Add => v + self.point(c, x, y, z),
                    Op::Mul => if v == 0.0 { 0.0 } else { v * self.point(c, x, y, z) },
                    Op::Min => if v < self.mn(c) { v } else { jmin(v, self.point(c, x, y, z)) },
                    Op::Max => if v > self.mx(c) { v } else { jmax(v, self.point(c, x, y, z)) },
                }
            }
            Node::MulOrAdd { mul, input, arg } => { let v = self.point(input, x, y, z); if mul { v * d(arg) } else { v + d(arg) } }
            Node::Clamp(i, lo, hi) => clamp(self.point(i, x, y, z), d(lo), d(hi)),
            Node::Mapped(t, i) => map_t(t, self.point(i, x, y, z)),
            Node::Range { input, lo, hi, a, b: c } => {
                let v = self.point(input, x, y, z);
                if v >= d(lo) && v < d(hi) { self.point(a, x, y, z) } else { self.point(c, x, y, z) }
            }
            Node::YGrad { from_y, to_y, from_v, to_v } => clamped_map(y as f64, from_y as f64, to_y as f64, d(from_v), d(to_v)),
            Node::Spline(s) => self.splines[s as usize].apply(&mut |c| self.point(c, x, y, z) as f32) as f64,
            Node::BlendAlpha => 1.0,
            Node::BlendOffset | Node::Beardifier | Node::ChunkBeard => 0.0,
            Node::BlendDensity(i) | Node::Marker(_, i) | Node::Holder(i) | Node::Chunk(_, _, i) => self.point(i, x, y, z),
            Node::EndIslands(i) => end_islands(&self.islands[i as usize], x, z),
            Node::OldBlended(i) => self.blended[i as usize].compute(x, y, z),
            Node::Weird { input, n, t2 } => weird(&self.noises[n as usize], t2, self.point(input, x, y, z), x, y, z),
        }
    }
}

pub fn two_arg_range(op: Op, dd: f64, f: f64, e: f64, g: f64) -> (f64, f64) {
    // d, f = argument1 min, max; e, g = argument2 min, max (TwoArgumentSimpleFunction.create)
    let h = match op {
        Op::Add => dd + e,
        Op::Mul => if dd > 0.0 && e > 0.0 { dd * e } else if f < 0.0 && g < 0.0 { f * g } else { jmin(dd * g, f * e) },
        Op::Min => jmin(dd, e),
        Op::Max => jmax(dd, e),
    };
    let i = match op {
        Op::Add => f + g,
        Op::Mul => if dd > 0.0 && e > 0.0 { f * g } else if f < 0.0 && g < 0.0 { dd * e } else { jmax(dd * e, f * g) },
        Op::Min => jmin(f, g),
        Op::Max => jmax(f, g),
    };
    (h, i)
}

pub fn map_t(t: MapT, v: f64) -> f64 {
    match t {
        MapT::Abs => v.abs(),
        MapT::Square => v * v,
        MapT::Cube => v * v * v,
        MapT::HalfNeg => if v > 0.0 { v } else { v * 0.5 },
        MapT::QuarterNeg => if v > 0.0 { v } else { v * 0.25 },
        MapT::Squeeze => { let e = clamp(v, -1.0, 1.0); e / 2.0 - e * e * e / 24.0 }
    }
}

/// ShiftNoise.compute: the offset noise at a quarter of the position, times 4.
pub fn shift(n: &Normal, t: ShiftT, x: i32, y: i32, z: i32) -> f64 {
    let (a, bb, c) = match t { ShiftT::A => (x as f64, 0.0, z as f64), ShiftT::B => (z as f64, x as f64, 0.0), ShiftT::Xyz => (x as f64, y as f64, z as f64) };
    n.get_value(a * 0.25, bb * 0.25, c * 0.25) * 4.0
}

/// WeirdScaledSampler.transform (NoiseRouterData.QuantizedSpaghettiRarity).
pub fn weird(n: &Normal, t2: bool, v: f64, x: i32, y: i32, z: i32) -> f64 {
    let e = if t2 {
        if v < -0.75 { 0.5 } else if v < -0.5 { 0.75 } else if v < 0.5 { 1.0 } else if v < 0.75 { 2.0 } else { 3.0 }
    } else if v < -0.5 { 0.75 } else if v < 0.0 { 1.0 } else if v < 0.5 { 1.5 } else { 2.0 };
    e * n.get_value(x as f64 / e, y as f64 / e, z as f64 / e).abs()
}

/// EndIslandDensityFunction.getHeightValue (float arithmetic as in Java).
pub fn end_height(s: &Simplex, i: i32, j: i32) -> f32 {
    let k = i / 2;
    let l = j / 2;
    let m = i % 2;
    let n = j % 2;
    let mut f = 100.0f32 - ((i.wrapping_mul(i).wrapping_add(j.wrapping_mul(j))) as f32).sqrt() * 8.0;
    f = super::noise::clamp_f(f, -100.0, 80.0);
    for o in -12..=12 {
        for p in -12..=12 {
            let q = (k + o) as i64;
            let r = (l + p) as i64;
            if q * q + r * r > 4096 && s.get_value_2d(q as f64, r as f64) < -0.9f32 as f64 {
                let g = ((q as f32).abs() * 3439.0 + (r as f32).abs() * 147.0) % 13.0 + 9.0;
                let h = (m - o * 2) as f32;
                let s2 = (n - p * 2) as f32;
                let mut t = 100.0f32 - (h * h + s2 * s2).sqrt() * g;
                t = super::noise::clamp_f(t, -100.0, 80.0);
                f = jmax_f(f, t);
            }
        }
    }
    f
}
pub fn end_islands(s: &Simplex, x: i32, z: i32) -> f64 { (end_height(s, x / 8, z / 8) as f64 - 8.0) / 128.0 }

/// NoiseGeneratorSettings: the parts the noise stage and the biome sources read.
#[derive(Clone, Debug)]
pub struct Settings {
    pub min_y: i32, pub height: i32, pub cell_width: i32, pub cell_height: i32, pub sea_level: i32,
    pub default_block: String, pub default_fluid: String, pub aquifers: bool, pub ore_veins: bool, pub legacy: bool,
}

/// The NoiseRouter's fields, as node ids.
#[derive(Clone, Copy, Debug)]
pub struct Router {
    pub barrier: Id, pub fluid_level_floodedness: Id, pub fluid_level_spread: Id, pub lava: Id, pub temperature: Id, pub vegetation: Id,
    pub continents: Id, pub erosion: Id, pub depth: Id, pub ridges: Id, pub initial_density_without_jaggedness: Id, pub final_density: Id,
    pub vein_toggle: Id, pub vein_ridged: Id, pub vein_gap: Id,
}
impl Router {
    pub const FIELDS: [&'static str; 15] = ["final_density", "initial_density_without_jaggedness", "temperature", "vegetation", "continents",
        "erosion", "depth", "ridges", "barrier", "fluid_level_floodedness", "fluid_level_spread", "lava", "vein_toggle", "vein_ridged", "vein_gap"];
    /// The fields in density.json's order ("fields").
    pub fn ids(&self) -> [Id; 15] {
        [self.final_density, self.initial_density_without_jaggedness, self.temperature, self.vegetation, self.continents, self.erosion, self.depth,
         self.ridges, self.barrier, self.fluid_level_floodedness, self.fluid_level_spread, self.lava, self.vein_toggle, self.vein_ridged, self.vein_gap]
    }
    pub fn map(&self, f: &mut dyn FnMut(Id) -> Id) -> Router {
        Router {
            barrier: f(self.barrier), fluid_level_floodedness: f(self.fluid_level_floodedness), fluid_level_spread: f(self.fluid_level_spread),
            lava: f(self.lava), temperature: f(self.temperature), vegetation: f(self.vegetation), continents: f(self.continents),
            erosion: f(self.erosion), depth: f(self.depth), ridges: f(self.ridges),
            initial_density_without_jaggedness: f(self.initial_density_without_jaggedness), final_density: f(self.final_density),
            vein_toggle: f(self.vein_toggle), vein_ridged: f(self.vein_ridged), vein_gap: f(self.vein_gap),
        }
    }
}

/// RandomState: the wired router graph, the positional randoms, the settings.
#[derive(Clone, Debug)]
pub struct RandomState {
    pub seed: i64, pub settings: Settings, pub g: Graph, pub router: Router, pub random: Pos, pub aquifer_random: Pos, pub ore_random: Pos,
}

struct Builder<'a> {
    data: &'a J, g: Graph, seed: i64, legacy: bool, random: Pos, noise_ids: HashMap<String, u32>, refs: HashMap<String, Id>,
}
impl Builder<'_> {
    fn noise(&mut self, key: &str) -> Result<u32, String> {
        let key = if key.contains(':') { key.to_string() } else { format!("minecraft:{key}") };
        if let Some(&i) = self.noise_ids.get(&key) { return Ok(i); }
        let p = self.data.get("noise").get(&key);
        if p.is_null() { return Err(format!("no noise {key}")); }
        let first = p.at(0).i() as i32;
        let amps: Vec<f64> = p.at(1).arr().iter().map(|a| a.f()).collect();
        // RandomState.NoiseWiringHelper.visitNoise: the legacy nether biome noises and the shift noise for legacy settings
        let n = if self.legacy && (key == "minecraft:temperature" || key == "minecraft:vegetation") {
            let off = if key == "minecraft:temperature" { 0 } else { 1 };
            Normal::new(&mut Rng::L(Legacy::new(self.seed.wrapping_add(off))), -7, &[1.0, 1.0], false)
        } else if self.legacy && key == "minecraft:offset" {
            Normal::new(&mut self.random.from_hash_of("minecraft:offset"), 0, &[0.0], true)
        } else {
            Normal::new(&mut self.random.from_hash_of(&key), first, &amps, true)
        };
        let i = self.g.noises.len() as u32;
        self.g.noises.push(n);
        self.noise_ids.insert(key, i);
        Ok(i)
    }
    fn f(j: &J, k: &str) -> f64 { j.get(k).f() }
    fn func(&mut self, j: &J) -> Result<Id, String> {
        match j {
            J::Num(v) => Ok(self.g.constant(*v)),
            J::Str(s) => {
                if let Some(&id) = self.refs.get(s) { return Ok(id); }
                let key = if s.contains(':') { s.clone() } else { format!("minecraft:{s}") };
                let df = self.data.get("df").get(&key);
                if df.is_null() { return Err(format!("no density function {key}")); }
                let df = df.clone();
                let inner = self.func(&df)?;
                let id = self.g.add(Node::Holder(inner));
                self.refs.insert(s.clone(), id);
                Ok(id)
            }
            J::Obj(_) => self.obj(j),
            _ => Err("bad density function".into()),
        }
    }
    fn obj(&mut self, j: &J) -> Result<Id, String> {
        let t = j.get("type").s();
        let t = t.strip_prefix("minecraft:").unwrap_or(t);
        let arg = |s: &mut Self, k: &str| s.func(j.get(k));
        Ok(match t {
            "add" | "mul" | "min" | "max" => {
                let op = match t { "add" => Op::Add, "mul" => Op::Mul, "min" => Op::Min, _ => Op::Max };
                let a = arg(self, "argument1")?;
                let c = arg(self, "argument2")?;
                self.g.two(op, a, c)
            }
            "abs" | "square" | "cube" | "half_negative" | "quarter_negative" | "squeeze" => {
                let m = match t { "abs" => MapT::Abs, "square" => MapT::Square, "cube" => MapT::Cube, "half_negative" => MapT::HalfNeg,
                    "quarter_negative" => MapT::QuarterNeg, _ => MapT::Squeeze };
                let a = arg(self, "argument")?;
                self.g.add(Node::Mapped(m, a))
            }
            "clamp" => { let a = arg(self, "input")?; self.g.add(Node::Clamp(a, b(Self::f(j, "min")), b(Self::f(j, "max")))) }
            "noise" => { let n = self.noise(j.get("noise").s())?; self.g.add(Node::Noise { n, xz: b(Self::f(j, "xz_scale")), y: b(Self::f(j, "y_scale")) }) }
            "shifted_noise" => {
                let sx = arg(self, "shift_x")?;
                let sy = arg(self, "shift_y")?;
                let sz = arg(self, "shift_z")?;
                let n = self.noise(j.get("noise").s())?;
                self.g.add(Node::Shifted { sx, sy, sz, xz: b(Self::f(j, "xz_scale")), y: b(Self::f(j, "y_scale")), n })
            }
            "shift_a" | "shift_b" | "shift" => {
                let st = match t { "shift_a" => ShiftT::A, "shift_b" => ShiftT::B, _ => ShiftT::Xyz };
                let n = self.noise(j.get("argument").s())?;
                self.g.add(Node::Shift(st, n))
            }
            "range_choice" => {
                let input = arg(self, "input")?;
                let a = arg(self, "when_in_range")?;
                let c = arg(self, "when_out_of_range")?;
                self.g.add(Node::Range { input, lo: b(Self::f(j, "min_inclusive")), hi: b(Self::f(j, "max_exclusive")), a, b: c })
            }
            "y_clamped_gradient" => self.g.add(Node::YGrad { from_y: j.get("from_y").i() as i32, to_y: j.get("to_y").i() as i32,
                from_v: b(Self::f(j, "from_value")), to_v: b(Self::f(j, "to_value")) }),
            "spline" => { let s = self.spline(j.get("spline"))?; let i = self.g.splines.len() as u32; self.g.splines.push(s); self.g.add(Node::Spline(i)) }
            "blend_alpha" => self.g.add(Node::BlendAlpha),
            "blend_offset" => self.g.add(Node::BlendOffset),
            "beardifier" => self.g.add(Node::Beardifier),
            "blend_density" => { let a = arg(self, "argument")?; self.g.add(Node::BlendDensity(a)) }
            "end_islands" => {
                // new EndIslandDensityFunction(seed): LegacyRandomSource(seed), 17292 draws skipped, a SimplexNoise
                let mut r = Rng::L(Legacy::new(self.seed));
                r.consume(17292);
                let i = self.g.islands.len() as u32;
                self.g.islands.push(Simplex::new(&mut r));
                self.g.add(Node::EndIslands(i))
            }
            "old_blended_noise" => {
                let mut r = if self.legacy { Rng::L(Legacy::new(self.seed)) } else { self.random.from_hash_of("minecraft:terrain") };
                let bn = Blended::new(&mut r, Self::f(j, "xz_scale"), Self::f(j, "y_scale"), Self::f(j, "xz_factor"), Self::f(j, "y_factor"),
                    Self::f(j, "smear_scale_multiplier"));
                let i = self.g.blended.len() as u32;
                self.g.blended.push(bn);
                self.g.add(Node::OldBlended(i))
            }
            "weird_scaled_sampler" => {
                let input = arg(self, "input")?;
                let n = self.noise(j.get("noise").s())?;
                self.g.add(Node::Weird { input, n, t2: j.get("rarity_value_mapper").s() == "type_2" })
            }
            "interpolated" | "flat_cache" | "cache_2d" | "cache_once" | "cache_all_in_cell" => {
                let m = match t { "interpolated" => Mark::Interpolated, "flat_cache" => Mark::FlatCache, "cache_2d" => Mark::Cache2D,
                    "cache_once" => Mark::CacheOnce, _ => Mark::CacheAllInCell };
                let a = arg(self, "argument")?;
                self.g.add(Node::Marker(m, a))
            }
            "constant" => self.g.constant(Self::f(j, "argument")),
            _ => return Err(format!("density function type {t}")),
        })
    }
    fn spline(&mut self, j: &J) -> Result<Spline, String> {
        if let J::Num(v) = j { return Ok(Spline::C(*v as f32)); }
        let coord = self.func(j.get("coordinate"))?;
        let (mut locs, mut vals, mut ders) = (vec![], vec![], vec![]);
        for p in j.get("points").arr() {
            locs.push(p.get("location").f() as f32);
            vals.push(self.spline(p.get("value"))?);
            ders.push(p.get("derivative").f() as f32);
        }
        if locs.is_empty() { return Err("spline without points".into()); }
        Ok(Spline::multipoint(coord, self.g.min[coord as usize] as f32, self.g.max[coord as usize] as f32, locs, vals, ders))
    }
}

impl RandomState {
    /// RandomState.create(settings, noises, seed) for a noise settings id ("minecraft:overworld", "minecraft:nether", ...).
    pub fn new(data: &J, settings_id: &str, seed: i64) -> Result<RandomState, String> {
        let s = data.get("settings").get(settings_id);
        if s.is_null() { return Err(format!("no noise settings {settings_id}")); }
        let n = s.get("noise");
        let blk = |j: &J| -> String {
            let mut name = j.get("Name").s().to_string();
            let props = j.get("Properties").obj();
            if !props.is_empty() { name += &format!("[{}]", props.iter().map(|(k, v)| format!("{k}={}", v.s())).collect::<Vec<_>>().join(",")); }
            name
        };
        let settings = Settings {
            min_y: n.get("min_y").i() as i32, height: n.get("height").i() as i32, cell_width: n.get("size_horizontal").i() as i32 * 4,
            cell_height: n.get("size_vertical").i() as i32 * 4, sea_level: s.get("sea_level").i() as i32, default_block: blk(s.get("default_block")),
            default_fluid: blk(s.get("default_fluid")), aquifers: s.get("aquifers_enabled").b(), ore_veins: s.get("ore_veins_enabled").b(),
            legacy: s.get("legacy_random_source").b(),
        };
        let mut base = if settings.legacy { Rng::legacy(seed) } else { Rng::xoro(seed) };
        let random = base.fork_positional();
        let aquifer_random = random.from_hash_of("minecraft:aquifer").fork_positional();
        let ore_random = random.from_hash_of("minecraft:ore").fork_positional();
        let mut bd = Builder { data, g: Graph::default(), seed, legacy: settings.legacy, random, noise_ids: HashMap::new(), refs: HashMap::new() };
        let r = s.get("noise_router");
        let mut f = |k: &str| bd.func(r.get(k));
        let router = Router {
            barrier: f("barrier")?, fluid_level_floodedness: f("fluid_level_floodedness")?, fluid_level_spread: f("fluid_level_spread")?,
            lava: f("lava")?, temperature: f("temperature")?, vegetation: f("vegetation")?, continents: f("continents")?, erosion: f("erosion")?,
            depth: f("depth")?, ridges: f("ridges")?, initial_density_without_jaggedness: f("initial_density_without_jaggedness")?,
            final_density: f("final_density")?, vein_toggle: f("vein_toggle")?, vein_ridged: f("vein_ridged")?, vein_gap: f("vein_gap")?,
        };
        Ok(RandomState { seed, settings, g: bd.g, router, random, aquifer_random, ore_random })
    }

    /// Maps the router graph into `out` with `visit` applied to every rebuilt node (DensityFunction.mapAll with a visitor), memoized per node.
    pub fn map_graph(&self, out: &mut Graph, memo: &mut HashMap<Id, Id>, id: Id, visit: &mut dyn FnMut(&mut Graph, Node) -> Id) -> Id {
        if let Some(&v) = memo.get(&id) { return v; }
        let n = self.g.nodes[id as usize].clone();
        let mut m = |s: &Self, out: &mut Graph, memo: &mut HashMap<Id, Id>, c: Id, visit: &mut dyn FnMut(&mut Graph, Node) -> Id| s.map_graph(out, memo, c, visit);
        let r = match n {
            Node::Ap2(op, a, c) => { let a = m(self, out, memo, a, visit); let c = m(self, out, memo, c, visit); let t = out.two(op, a, c); visit(out, out.nodes[t as usize].clone()) }
            Node::MulOrAdd { mul, input, arg } => { let i = m(self, out, memo, input, visit); out.add(Node::MulOrAdd { mul, input: i, arg }) }
            Node::Clamp(i, lo, hi) => { let i = m(self, out, memo, i, visit); out.add(Node::Clamp(i, lo, hi)) }
            Node::Mapped(t, i) => { let i = m(self, out, memo, i, visit); out.add(Node::Mapped(t, i)) }
            Node::Shifted { sx, sy, sz, xz, y, n } => {
                let sx = m(self, out, memo, sx, visit);
                let sy = m(self, out, memo, sy, visit);
                let sz = m(self, out, memo, sz, visit);
                visit(out, Node::Shifted { sx, sy, sz, xz, y, n })
            }
            Node::Range { input, lo, hi, a, b: c } => {
                let input = m(self, out, memo, input, visit);
                let a = m(self, out, memo, a, visit);
                let c = m(self, out, memo, c, visit);
                visit(out, Node::Range { input, lo, hi, a, b: c })
            }
            Node::Spline(s) => {
                let sp = self.g.splines[s as usize].clone();
                let mut cs = vec![];
                collect_coords(&sp, &mut cs);
                let mut table = HashMap::new();
                for c in cs { let v = m(self, out, memo, c, visit); table.insert(c, v); }
                let mapped = sp.map(out, &mut |c| table.get(&c).copied().unwrap_or(c));
                let i = out.splines.len() as u32;
                out.splines.push(mapped);
                visit(out, Node::Spline(i))
            }
            Node::BlendDensity(i) => { let i = m(self, out, memo, i, visit); visit(out, Node::BlendDensity(i)) }
            Node::Weird { input, n, t2 } => { let i = m(self, out, memo, input, visit); visit(out, Node::Weird { input: i, n, t2 }) }
            Node::Marker(k, i) => { let i = m(self, out, memo, i, visit); visit(out, Node::Marker(k, i)) }
            Node::Holder(i) => { let i = m(self, out, memo, i, visit); visit(out, Node::Holder(i)) }
            other => visit(out, other),
        };
        memo.insert(id, r);
        r
    }
}

fn collect_coords(s: &Spline, out: &mut Vec<Id>) {
    if let Spline::M { coord, vals, .. } = s {
        if !out.contains(coord) { out.push(*coord); }
        for v in vals { collect_coords(v, out); }
    }
}

//! Unit W2 (TASK-20261203-089, docs/proposed/fabric-engine/unit-W2.md): ChunkStatus CARVERS. The configured carvers (configured_carver
//! data: probability, y, yScale, lava level, the replaceable blocks, the radius multipliers and floor level, the canyon's shape) with their
//! float and height providers, WorldCarver (carveEllipsoid, carveBlock with the aquifer and the grass/mycelium top material),
//! CaveWorldCarver, NetherWorldCarver, CanyonWorldCarver, the carving mask and NoiseBasedChunkGenerator.applyCarvers's order.
use super::chunk::NoiseChunk;
use super::noise::floor;
use super::rand::Rng;
use super::surface::{anchor, biome_id, biome_table, block_of, BiomeLookup, Proto, SurfaceSystem};
use super::{data, WorldGen};
use crate::jrand::{mth_cos, mth_sin};
use crate::json::J;
use std::collections::{HashMap, HashSet};

/// A FloatProvider (constant, uniform, trapezoid).
#[derive(Clone, Copy, Debug)]
pub enum FloatP { C(f32), U(f32, f32), T { min: f32, max: f32, plateau: f32 } }
impl FloatP {
    pub fn parse(j: &J) -> Result<FloatP, String> {
        if let J::Num(v) = j { return Ok(FloatP::C(*v as f32)); }
        let f = |k: &str| j.get(k).f() as f32;
        match j.get("type").s().trim_start_matches("minecraft:") {
            "constant" => Ok(FloatP::C(f("value"))),
            "uniform" => Ok(FloatP::U(f("min_inclusive"), f("max_exclusive"))),
            "trapezoid" => Ok(FloatP::T { min: f("min"), max: f("max"), plateau: f("plateau") }),
            t => Err(format!("unsupported float provider {t}")),
        }
    }
    pub fn sample(&self, r: &mut Rng) -> f32 {
        match *self {
            FloatP::C(v) => v,
            // Mth.randomBetween
            FloatP::U(a, b) => r.next_float() * (b - a) + a,
            FloatP::T { min, max, plateau } => {
                let f = max - min;
                let g = (f - plateau) / 2.0f32;
                let h = f - g;
                min + r.next_float() * h + r.next_float() * g
            }
        }
    }
}

/// The carver kinds of 1.21.1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind { Cave, Nether, Canyon }

/// CanyonCarverConfiguration's own fields.
#[derive(Clone, Debug)]
pub struct Canyon { vrot: FloatP, distance: FloatP, thickness: FloatP, smooth: i32, hrad: FloatP, vdef: f32, vcen: f32 }

/// A ConfiguredWorldCarver with its anchors resolved against the generation context.
#[derive(Clone, Debug)]
pub struct Carver {
    pub kind: Kind, pub probability: f32, y_min: i32, y_max: i32, y_scale: FloatP, lava_level: i32, replace: HashSet<String>,
    hmul: FloatP, vmul: FloatP, floor_level: FloatP, canyon: Option<Canyon>,
}
impl Carver {
    pub fn parse(j: &J, min_y: i32, depth: i32) -> Result<Carver, String> {
        let kind = match j.get("type").s().trim_start_matches("minecraft:") {
            "cave" => Kind::Cave, "nether_cave" => Kind::Nether, "canyon" => Kind::Canyon, t => return Err(format!("unknown carver {t}")),
        };
        let c = j.get("config");
        let y = c.get("y");
        let (y_min, y_max) = match y.get("type").s().trim_start_matches("minecraft:") {
            "uniform" => (anchor(y.get("min_inclusive"), min_y, depth)?, anchor(y.get("max_inclusive"), min_y, depth)?),
            "constant" => { let v = anchor(y.get("value"), min_y, depth)?; (v, v) }
            "" => { let v = anchor(y, min_y, depth)?; (v, v) }
            t => return Err(format!("unsupported height provider {t}")),
        };
        let opt = |k: &str| if c.get(k).is_null() { Ok(FloatP::C(0.0)) } else { FloatP::parse(c.get(k)) };
        let canyon = if kind == Kind::Canyon {
            let s = c.get("shape");
            Some(Canyon { vrot: FloatP::parse(c.get("vertical_rotation"))?, distance: FloatP::parse(s.get("distance_factor"))?,
                thickness: FloatP::parse(s.get("thickness"))?, smooth: s.get("width_smoothness").i() as i32,
                hrad: FloatP::parse(s.get("horizontal_radius_factor"))?, vdef: s.get("vertical_radius_default_factor").f() as f32,
                vcen: s.get("vertical_radius_center_factor").f() as f32 })
        } else { None };
        Ok(Carver {
            kind, probability: c.get("probability").f() as f32, y_min, y_max, y_scale: FloatP::parse(c.get("yScale"))?,
            lava_level: anchor(c.get("lava_level"), min_y, depth)?, replace: c.get("replaceable").arr().iter().map(|b| b.s().to_string()).collect(),
            hmul: opt("horizontal_radius_multiplier")?, vmul: opt("vertical_radius_multiplier")?, floor_level: opt("floor_level")?, canyon,
        })
    }
    /// UniformHeight.sample (an empty range gives its bottom).
    fn sample_y(&self, r: &mut Rng) -> i32 { if self.y_min > self.y_max { self.y_min } else { r.next_int_b(self.y_max - self.y_min + 1) + self.y_min } }
}

/// The carvers of a dimension: every configured carver and each biome's list of them (GenerationStep.Carving.AIR).
#[derive(Debug)]
pub struct Carvers { pub by_id: HashMap<String, Carver>, pub by_biome: Vec<Vec<String>>, uniform: Option<Vec<String>> }
impl Carvers {
    pub fn new(src: &super::biome::Source, min_y: i32, depth: i32) -> Result<Carvers, String> {
        let mut by_id = HashMap::new();
        for (k, j) in data().get("carvers").obj() { by_id.insert(k.clone(), Carver::parse(j, min_y, depth)?); }
        let by_biome: Vec<Vec<String>> = biome_table().0.iter().map(|b| b.carvers.clone()).collect();
        // when every biome the source can give has the same list, the biome lookup cannot change the result: skip it
        let names: Vec<String> = match src {
            super::biome::Source::Multi(p) => p.biomes.clone(),
            super::biome::Source::End => ["the_end", "end_highlands", "end_midlands", "small_end_islands", "end_barrens"].iter().map(|s| format!("minecraft:{s}")).collect(),
        };
        let lists: Vec<&Vec<String>> = names.iter().filter_map(|n| by_biome.get(biome_id(n) as usize)).collect();
        let uniform = if lists.len() == names.len() && lists.windows(2).all(|w| w[0] == w[1]) { lists.first().map(|l| (*l).clone()) } else { None };
        Ok(Carvers { by_id, by_biome, uniform })
    }
}

/// What a carver works on: the chunk, its NoiseChunk (aquifer, preliminary surface), the carving mask, the biome manager, the context.
struct Env<'e, 'a, 'b> {
    sys: &'e SurfaceSystem, nc: &'e mut NoiseChunk<'a>, p: &'e mut Proto, bl: &'e mut BiomeLookup<'b>, mask: &'e mut [bool], min_y: i32, depth: i32,
}
impl Env<'_, '_, '_> {
    fn mask_idx(&self, x: i32, y: i32, z: i32) -> usize { ((x & 15) | (z & 15) << 4 | (y - self.p.min_y) << 8) as usize }
}

const PI_F: f32 = std::f64::consts::PI as f32;
const TAU_F: f32 = (std::f64::consts::PI * 2.0) as f32;
const HALF_PI_F: f32 = (std::f64::consts::PI / 2.0) as f32;

/// WorldCarver.canReach.
fn can_reach(cx: i32, cz: i32, d: f64, e: f64, i: i32, j: i32, f: f32) -> bool {
    let k = d - ((cx << 4) + 8) as f64;
    let l = e - ((cz << 4) + 8) as f64;
    let m = (j - i) as f64;
    let n = (f + 2.0f32 + 16.0f32) as f64;
    k * k + l * l - m * m <= n * n
}

impl Carver {
    /// WorldCarver.carveEllipsoid.
    #[allow(clippy::too_many_arguments)]
    fn carve_ellipsoid(&self, env: &mut Env, d: f64, e: f64, f: f64, g: f64, h: f64, skip: &dyn Fn(f64, f64, f64, i32) -> bool) -> bool {
        let (cx, cz) = (env.p.cx, env.p.cz);
        let (i, j) = (((cx << 4) + 8) as f64, ((cz << 4) + 8) as f64);
        let k = 16.0 + g * 2.0;
        if (d - i).abs() > k || (f - j).abs() > k { return false; }
        let (l, m) = (cx << 4, cz << 4);
        let n = (floor(d - g) - l - 1).max(0);
        let o = (floor(d + g) - l).min(15);
        let p = (floor(e - h) - 1).max(env.min_y + 1);
        let r = (floor(e + h) + 1).min(env.min_y + env.depth - 1 - 7);
        let s = (floor(f - g) - m - 1).max(0);
        let t = (floor(f + g) - m).min(15);
        let mut bl = false;
        for u in n..=o {
            let v = l + u;
            let w = (v as f64 + 0.5 - d) / g;
            for x in s..=t {
                let y = m + x;
                let z = (y as f64 + 0.5 - f) / g;
                if w * w + z * z >= 1.0 { continue; }
                let mut grass = false;
                let mut aa = r;
                while aa > p {
                    let ab = (aa as f64 - 0.5 - e) / h;
                    if !skip(w, ab, z, aa) {
                        let mi = env.mask_idx(u, aa, x);
                        if !env.mask.get(mi).copied().unwrap_or(true) {
                            env.mask[mi] = true;
                            bl |= self.carve_block(env, u, aa, x, v, y, &mut grass);
                        }
                    }
                    aa -= 1;
                }
            }
        }
        bl
    }

    /// WorldCarver.carveBlock (NetherWorldCarver.carveBlock for the nether cave).
    #[allow(clippy::too_many_arguments)]
    fn carve_block(&self, env: &mut Env, lx: i32, y: i32, lz: i32, x: i32, z: i32, grass: &mut bool) -> bool {
        let b = block_of(env.p.get(lx, y, lz));
        if self.kind == Kind::Nether {
            if !self.replace.contains(b) { return false; }
            let s = if y <= env.min_y + 31 { "minecraft:lava[level=0]" } else { "minecraft:cave_air" };
            env.p.set(lx, y, lz, s);
            return true;
        }
        if b == "minecraft:grass_block" || b == "minecraft:mycelium" { *grass = true; }
        if !self.replace.contains(b) { return false; }
        // getCarveState
        let s = if y <= self.lava_level { "minecraft:lava[level=0]".to_string() } else {
            match env.nc.carve_substance(x, y, z) { Some(s) => s, None => return false }
        };
        env.p.set(lx, y, lz, &s);
        let fluid = s.starts_with("minecraft:water") || s.starts_with("minecraft:lava");
        // unit W6: markPosForPostprocessing with the aquifer's last shouldScheduleFluidUpdate (the lava level keeps the previous answer)
        if fluid && env.nc.should_schedule() { env.nc.post.push((x, y, z)); }
        if *grass && block_of(env.p.get(lx, y - 1, lz)) == "minecraft:dirt" {
            let top = env.sys.top_material(env.nc, env.p, env.bl, x, y - 1, z, fluid).map(|t| t.to_string());
            if let Some(t) = top {
                if t.starts_with("minecraft:water") || t.starts_with("minecraft:lava") || t.contains("waterlogged=true") { env.nc.post.push((x, y - 1, z)); }
                env.p.set(lx, y - 1, lz, &t);
            }
        }
        true
    }

    /// ConfiguredWorldCarver.isStartChunk.
    fn is_start(&self, r: &mut Rng) -> bool { r.next_float() <= self.probability }

    /// ConfiguredWorldCarver.carve for the start chunk (ccx, ccz).
    fn carve(&self, env: &mut Env, r: &mut Rng, ccx: i32, ccz: i32) {
        match self.kind {
            Kind::Canyon => self.canyon(env, r, ccx, ccz),
            _ => self.cave(env, r, ccx, ccz),
        }
    }

    /// CaveWorldCarver.carve.
    fn cave(&self, env: &mut Env, r: &mut Rng, ccx: i32, ccz: i32) {
        let nether = self.kind == Kind::Nether;
        let i = (4 * 2 - 1) << 4;
        let a = r.next_int_b(if nether { 10 } else { 15 });
        let b = r.next_int_b(a + 1);
        let j = r.next_int_b(b + 1);
        for _ in 0..j {
            let d = ((ccx << 4) + r.next_int_b(16)) as f64;
            let e = self.sample_y(r) as f64;
            let f = ((ccz << 4) + r.next_int_b(16)) as f64;
            let g = self.hmul.sample(r) as f64;
            let h = self.vmul.sample(r) as f64;
            let l = self.floor_level.sample(r) as f64;
            let skip = move |d: f64, e: f64, f: f64, _y: i32| e <= l || d * d + e * e + f * f >= 1.0;
            let mut m = 1;
            if r.next_int_b(4) == 0 {
                let n = self.y_scale.sample(r) as f64;
                let o = 1.0f32 + r.next_float() * 6.0f32;
                // createRoom
                let ri = 1.5 + (mth_sin(HALF_PI_F) * o) as f64;
                let rj = ri * n;
                self.carve_ellipsoid(env, d + 1.0, e, f, ri, rj, &skip);
                m += r.next_int_b(4);
            }
            for _ in 0..m {
                let q = r.next_float() * TAU_F;
                let o = (r.next_float() - 0.5f32) / 4.0f32;
                let rr = if nether { (r.next_float() * 2.0f32 + r.next_float()) * 2.0f32 } else {
                    let mut f = r.next_float() * 2.0f32 + r.next_float();
                    if r.next_int_b(10) == 0 { f *= r.next_float() * r.next_float() * 3.0f32 + 1.0f32; }
                    f
                };
                let s = i - r.next_int_b(i / 4);
                let seed = r.next_long();
                self.tunnel(env, seed, d, e, f, g, h, rr, q, o, 0, s, if nether { 5.0 } else { 1.0 }, &skip);
            }
        }
    }

    /// CaveWorldCarver.createTunnel.
    #[allow(clippy::too_many_arguments)]
    fn tunnel(&self, env: &mut Env, seed: i64, mut d: f64, mut e: f64, mut f: f64, g: f64, h: f64, i: f32, mut j: f32, mut k: f32, m: i32, n: i32, o: f64,
        skip: &dyn Fn(f64, f64, f64, i32) -> bool) {
        let mut r = Rng::legacy(seed);
        let p = r.next_int_b(n / 2) + n / 4;
        let bl = r.next_int_b(6) == 0;
        let (mut q, mut rr) = (0.0f32, 0.0f32);
        for s in m..n {
            let t = 1.5 + (mth_sin(PI_F * s as f32 / n as f32) * i) as f64;
            let u = t * o;
            let v = mth_cos(k);
            d += (mth_cos(j) * v) as f64;
            e += mth_sin(k) as f64;
            f += (mth_sin(j) * v) as f64;
            k *= if bl { 0.92f32 } else { 0.7f32 };
            k += rr * 0.1f32;
            j += q * 0.1f32;
            rr *= 0.9f32;
            q *= 0.75f32;
            rr += (r.next_float() - r.next_float()) * r.next_float() * 2.0f32;
            q += (r.next_float() - r.next_float()) * r.next_float() * 4.0f32;
            if s == p && i > 1.0f32 {
                let s1 = r.next_long();
                let t1 = r.next_float() * 0.5f32 + 0.5f32;
                self.tunnel(env, s1, d, e, f, g, h, t1, j - HALF_PI_F, k / 3.0f32, s, n, 1.0, skip);
                let s2 = r.next_long();
                let t2 = r.next_float() * 0.5f32 + 0.5f32;
                self.tunnel(env, s2, d, e, f, g, h, t2, j + HALF_PI_F, k / 3.0f32, s, n, 1.0, skip);
                return;
            }
            if r.next_int_b(4) != 0 {
                if !can_reach(env.p.cx, env.p.cz, d, f, s, n, i) { return; }
                self.carve_ellipsoid(env, d, e, f, t * g, u * h, skip);
            }
        }
    }

    /// CanyonWorldCarver.carve.
    fn canyon(&self, env: &mut Env, r: &mut Rng, ccx: i32, ccz: i32) {
        let Some(cy) = &self.canyon else { return };
        let i = (4 * 2 - 1) * 16;
        let d = ((ccx << 4) + r.next_int_b(16)) as f64;
        let j = self.sample_y(r);
        let e = ((ccz << 4) + r.next_int_b(16)) as f64;
        let f = r.next_float() * TAU_F;
        let g = cy.vrot.sample(r);
        let h = self.y_scale.sample(r) as f64;
        let k = cy.thickness.sample(r);
        let l = (i as f32 * cy.distance.sample(r)) as i32;
        let seed = r.next_long();
        self.canyon_carve(env, cy, seed, d, j as f64, e, k, f, g, 0, l, h);
    }

    /// CanyonWorldCarver.doCarve.
    #[allow(clippy::too_many_arguments)]
    fn canyon_carve(&self, env: &mut Env, cy: &Canyon, seed: i64, mut d: f64, mut e: f64, mut f: f64, g: f32, mut h: f32, mut i: f32, j: i32, k: i32, m: f64) {
        let mut r = Rng::legacy(seed);
        // initWidthFactors
        let mut fs = vec![0.0f32; env.depth.max(0) as usize];
        let mut wf = 1.0f32;
        for (jj, v) in fs.iter_mut().enumerate() {
            if jj == 0 || r.next_int_b(cy.smooth) == 0 { wf = 1.0f32 + r.next_float() * r.next_float(); }
            *v = wf * wf;
        }
        let min_y = env.min_y;
        let skip = |d: f64, e: f64, f: f64, y: i32| {
            let j = y - min_y;
            let w = fs.get((j - 1).max(0) as usize).copied().unwrap_or(1.0);
            (d * d + f * f) * w as f64 + e * e / 6.0 >= 1.0
        };
        let (mut n, mut o) = (0.0f32, 0.0f32);
        for p in j..k {
            let mut q = 1.5 + (mth_sin(p as f32 * PI_F / k as f32) * g) as f64;
            let mut rr = q * m;
            q *= cy.hrad.sample(&mut r) as f64;
            // updateVerticalRadius
            let hh = 1.0f32 - (0.5f32 - p as f32 / k as f32).abs() * 2.0f32;
            let ii = cy.vdef + cy.vcen * hh;
            let rb = r.next_float() * (1.0f32 - 0.75f32) + 0.75f32;
            rr = ii as f64 * rr * rb as f64;
            let s = mth_cos(i);
            let t = mth_sin(i);
            d += (mth_cos(h) * s) as f64;
            e += t as f64;
            f += (mth_sin(h) * s) as f64;
            i *= 0.7f32;
            i += o * 0.05f32;
            h += n * 0.05f32;
            o *= 0.8f32;
            n *= 0.5f32;
            o += (r.next_float() - r.next_float()) * r.next_float() * 2.0f32;
            n += (r.next_float() - r.next_float()) * r.next_float() * 4.0f32;
            if r.next_int_b(4) != 0 {
                if !can_reach(env.p.cx, env.p.cz, d, f, p, k, g) { return; }
                self.carve_ellipsoid(env, d, e, f, q, rr, &skip);
            }
        }
    }
}

/// NoiseBasedChunkGenerator.applyCarvers (GenerationStep.Carving.AIR) on the chunk after SURFACE: the carvers of the biomes of the 17 x 17
/// chunks around it, each seeded by WorldgenRandom.setLargeFeatureSeed(seed + index, x, z). Returns the carving mask.
pub fn apply_carvers(wg: &WorldGen, nc: &mut NoiseChunk, p: &mut Proto) -> Vec<bool> {
    let mut mask = vec![false; (256 * p.height.max(0)) as usize];
    let cs = &wg.carvers;
    let mut bl = BiomeLookup::new(wg, false);
    let mut carver_bl = BiomeLookup::new(wg, false);
    let seed = wg.rs.seed;
    let mut r = Rng::legacy(0);
    let (cx, cz) = (p.cx, p.cz);
    let sys = &wg.surface;
    for j in -8..=8 {
        for k in -8..=8 {
            let (x, z) = (cx + j, cz + k);
            // ChunkAccess.carverBiome: the noise biome at the chunk's corner, quart y 0
            let list = match &cs.uniform {
                Some(l) => l,
                None => {
                    let b = carver_bl.noise(x << 2, 0, z << 2);
                    match cs.by_biome.get(b as usize) { Some(l) => l, None => continue }
                }
            };
            for (m, id) in list.iter().enumerate() {
                let Some(c) = cs.by_id.get(id) else { continue };
                r.set_large_feature_seed(seed.wrapping_add(m as i64), x, z);
                if c.is_start(&mut r) {
                    let mut env = Env { sys, nc: &mut *nc, p: &mut *p, bl: &mut bl, mask: &mut mask, min_y: cs_min_y(wg), depth: cs_depth(wg) };
                    c.carve(&mut env, &mut r, x, z);
                }
            }
        }
    }
    mask
}
fn cs_min_y(wg: &WorldGen) -> i32 { wg.surface.min_gen_y }
fn cs_depth(wg: &WorldGen) -> i32 { wg.surface.gen_depth }

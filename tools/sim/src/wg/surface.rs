//! Unit W2 (TASK-20261203-089, docs/proposed/fabric-engine/unit-W2.md): ChunkStatus SURFACE. The chunk under generation (ProtoChunk's
//! blocks and its WORLD_SURFACE_WG heightmap), BiomeManager's zoom, Biome's temperature (coldEnoughToSnow, the frozen modifier), every
//! SurfaceRules rule and condition source of 1.21.1 read from noise_settings' surface_rule, and SurfaceSystem (buildSurface with the
//! surface depth noise, the clay bands, eroded badlands pillars, frozen ocean icebergs, topMaterial for the carvers).
use super::chunk::{NoiseChunk, NoiseOut};
use super::noise::{floor, jmin, lerp2, map, Normal, PerlinSimplex};
use super::rand::{Legacy, Pos, Rng};
use super::{data, WorldGen};
use crate::json::J;
use std::collections::HashMap;

// ---------------------------------------------------------------- the chunk

/// DimensionType.WAY_BELOW_MIN_Y.
pub const WAY_BELOW_MIN_Y: i32 = -2032 << 4;
const K_AIR: u8 = 1;
const K_FLUID: u8 = 2;
const K_WATER: u8 = 4;

/// The block id of a state name ("minecraft:water[level=0]" -> "minecraft:water").
pub fn block_of(s: &str) -> &str { s.split('[').next().unwrap_or(s) }
fn kind_of(s: &str) -> u8 {
    let b = block_of(s);
    match b {
        "minecraft:air" | "minecraft:cave_air" | "minecraft:void_air" => K_AIR,
        "minecraft:water" => K_FLUID | K_WATER,
        "minecraft:lava" => K_FLUID,
        _ => 0,
    }
}

/// A chunk between NOISE and FEATURES (ProtoChunk): block states by palette index (index ((y - min_y) * 16 + z) * 16 + x, x and z
/// chunk-local), the quart biome grid of BIOMES, and the WORLD_SURFACE_WG heightmap kept as ProtoChunk.setBlockState updates it.
#[derive(Clone, Debug)]
pub struct Proto {
    pub cx: i32, pub cz: i32, pub min_y: i32, pub height: i32, pub palette: Vec<String>, pub blocks: Vec<u16>, pub biomes: Vec<String>,
    index: crate::wg::fx::FxMap<String, u16>, kinds: Vec<u8>, ws: Vec<i32>,
}
impl Proto {
    /// The chunk after NOISE (with its biomes), the heightmap primed from the blocks (as doFill leaves it).
    pub fn from_noise(cx: i32, cz: i32, n: &NoiseOut, biomes: Vec<String>) -> Proto {
        let mut p = Proto { cx, cz, min_y: n.min_y, height: n.height, palette: vec![], blocks: Vec::with_capacity(n.blocks.len()), biomes,
            index: Default::default(), kinds: vec![], ws: vec![n.min_y; 256] };
        let map: Vec<u16> = n.palette.iter().map(|s| p.id(s)).collect();
        p.blocks.extend(n.blocks.iter().map(|&b| map[b as usize]));
        for x in 0..16 { for z in 0..16 {
            let mut y = p.min_y + p.height - 1;
            while y >= p.min_y && p.kind(x, y, z) & K_AIR != 0 { y -= 1; }
            p.ws[(z * 16 + x) as usize] = y + 1;
        } }
        p
    }
    /// The palette index of a state (added when new).
    pub fn id(&mut self, s: &str) -> u16 {
        if let Some(&i) = self.index.get(s) { return i; }
        let i = self.palette.len() as u16;
        self.palette.push(s.to_string());
        self.kinds.push(kind_of(s));
        self.index.insert(s.to_string(), i);
        i
    }
    fn idx(&self, x: i32, y: i32, z: i32) -> Option<usize> {
        if y < self.min_y || y >= self.min_y + self.height { return None; }
        Some((((y - self.min_y) * 16 + (z & 15)) * 16 + (x & 15)) as usize)
    }
    /// getBlockState (outside the build height: void_air).
    pub fn get(&self, x: i32, y: i32, z: i32) -> &str {
        match self.idx(x, y, z) { Some(i) => &self.palette[self.blocks[i] as usize], None => "minecraft:void_air" }
    }
    fn get_id(&self, x: i32, y: i32, z: i32) -> Option<u16> { self.idx(x, y, z).map(|i| self.blocks[i]) }
    fn kind(&self, x: i32, y: i32, z: i32) -> u8 { match self.idx(x, y, z) { Some(i) => self.kinds[self.blocks[i] as usize], None => K_AIR } }
    pub fn is_air(&self, x: i32, y: i32, z: i32) -> bool { self.kind(x, y, z) & K_AIR != 0 }
    fn has_fluid(&self, x: i32, y: i32, z: i32) -> bool { self.kind(x, y, z) & K_FLUID != 0 }
    fn is_water(&self, x: i32, y: i32, z: i32) -> bool { self.kind(x, y, z) & K_WATER != 0 }
    /// ChunkAccess.getHeight(WORLD_SURFACE_WG, x, z): the heightmap's first available y minus one.
    pub fn height_ws(&self, x: i32, z: i32) -> i32 { self.ws[((z & 15) * 16 + (x & 15)) as usize] - 1 }
    /// ProtoChunk.setBlockState (inside the build height) with Heightmap.update of WORLD_SURFACE_WG (predicate NOT_AIR).
    pub fn set_id(&mut self, x: i32, y: i32, z: i32, b: u16) {
        let Some(i) = self.idx(x, y, z) else { return };
        self.blocks[i] = b;
        let hi = ((z & 15) * 16 + (x & 15)) as usize;
        let l = self.ws[hi];
        if y <= l - 2 { return; }
        if self.kinds[b as usize] & K_AIR == 0 {
            if y >= l { self.ws[hi] = y + 1; }
        } else if l - 1 == y {
            let mut m = y - 1;
            while m >= self.min_y {
                if !self.is_air(x, m, z) { self.ws[hi] = m + 1; return; }
                m -= 1;
            }
            self.ws[hi] = self.min_y;
        }
    }
    pub fn set(&mut self, x: i32, y: i32, z: i32, s: &str) { let b = self.id(s); self.set_id(x, y, z, b); }
}

// ---------------------------------------------------------------- biomes

/// A biome's climate settings and carvers (worldgen/biome/*.json).
#[derive(Debug)]
pub struct BiomeInfo { pub name: String, pub temperature: f32, pub frozen: bool, pub carvers: Vec<String> }
/// The biome table (data "biomes"): biomes by id and ids by name.
pub fn biome_table() -> &'static (Vec<BiomeInfo>, HashMap<String, u16>) {
    static T: std::sync::OnceLock<(Vec<BiomeInfo>, HashMap<String, u16>)> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        let mut v = vec![];
        let mut m = HashMap::new();
        for (k, b) in data().get("biomes").obj() {
            m.insert(k.clone(), v.len() as u16);
            v.push(BiomeInfo { name: k.clone(), temperature: b.at(0).f() as f32, frozen: b.at(1).s() == "frozen",
                carvers: b.at(2).arr().iter().map(|c| c.s().to_string()).collect() });
        }
        (v, m)
    })
}
pub fn biome_id(name: &str) -> u16 { biome_table().1.get(name).copied().unwrap_or(u16::MAX) }
fn biome_info(id: u16) -> Option<&'static BiomeInfo> { biome_table().0.get(id as usize) }

struct ClimateNoises { temperature: PerlinSimplex, frozen: PerlinSimplex, info: PerlinSimplex }
fn climate_noises() -> &'static ClimateNoises {
    static N: std::sync::OnceLock<ClimateNoises> = std::sync::OnceLock::new();
    // Biome.TEMPERATURE_NOISE, FROZEN_TEMPERATURE_NOISE, BIOME_INFO_NOISE (WorldgenRandom over LegacyRandomSource draws the same)
    N.get_or_init(|| ClimateNoises {
        temperature: PerlinSimplex::new(&mut Rng::L(Legacy::new(1234)), &[0]),
        frozen: PerlinSimplex::new(&mut Rng::L(Legacy::new(3456)), &[-2, -1, 0]),
        info: PerlinSimplex::new(&mut Rng::L(Legacy::new(2345)), &[0]),
    })
}
/// Unit W3a: Biome.BIOME_INFO_NOISE.getValue(x, z, false) (noise_based_count, noise_threshold_count).
pub fn biome_info_noise(x: f64, z: f64) -> f64 { climate_noises().info.get_value(x, z, false) }
/// Biome.getTemperature (getHeightAdjustedTemperature; the cache only memoizes it).
pub fn biome_temperature(b: &BiomeInfo, x: i32, y: i32, z: i32) -> f32 {
    let n = climate_noises();
    let mut f = b.temperature;
    if b.frozen {
        // TemperatureModifier.FROZEN.modifyTemperature
        let d = n.frozen.get_value(x as f64 * 0.05, z as f64 * 0.05, false) * 7.0;
        let e = n.info.get_value(x as f64 * 0.2, z as f64 * 0.2, false);
        if d + e < 0.3 && n.info.get_value(x as f64 * 0.09, z as f64 * 0.09, false) < 0.8 { f = 0.2; }
    }
    if y > 80 {
        let g = (n.temperature.get_value((x as f32 / 8.0f32) as f64, (z as f32 / 8.0f32) as f64, false) * 8.0) as f32;
        f - (g + y as f32 - 80.0f32) * 0.05f32 / 40.0f32
    } else { f }
}
/// Biome.coldEnoughToSnow.
pub fn cold_enough_to_snow(b: &BiomeInfo, x: i32, y: i32, z: i32) -> bool { !(biome_temperature(b, x, y, z) >= 0.15f32) }

fn lcg(l: i64, m: i64) -> i64 { l.wrapping_mul(l.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407)).wrapping_add(m) }
fn fiddle(l: i64) -> f64 { let d = (l >> 24).rem_euclid(1024) as f64 / 1024.0; (d - 0.5) * 0.9 }
/// BiomeManager.getFiddledDistance.
pub fn fiddled_distance(l: i64, i: i32, j: i32, k: i32, d: f64, e: f64, f: f64) -> f64 {
    let mut m = lcg(l, i as i64);
    m = lcg(m, j as i64);
    m = lcg(m, k as i64);
    m = lcg(m, i as i64);
    m = lcg(m, j as i64);
    m = lcg(m, k as i64);
    let g = fiddle(m);
    m = lcg(m, l);
    let h = fiddle(m);
    m = lcg(m, l);
    let n = fiddle(m);
    (f + n) * (f + n) + (e + h) * (e + h) + (d + g) * (d + g)
}

/// BiomeManager over a noise biome source: the region's chunks (WorldGenRegion.getNoiseBiome = the BIOMES grid of the chunk, quart y
/// clamped to the level) when made by `chunks`, else the biome source itself (the carvers' biomeManager.withDifferentSource), memoized
/// per quart. A neighbour's grid is filled in fill_biomes's order: the climate RTree's last-result tie-break depends on the query order.
pub struct BiomeLookup<'a> {
    wg: &'a WorldGen, seed: i64, clamp: Option<(i32, i32)>, cache: crate::wg::fx::FxMap<(i32, i32, i32), u16>, grids: Option<Vec<((i32, i32), Vec<u16>)>>,
}
impl<'a> BiomeLookup<'a> {
    pub fn new(wg: &'a WorldGen, clamp: bool) -> BiomeLookup<'a> {
        let lo = wg.level_min_y >> 2;
        BiomeLookup { wg, seed: crate::rsupport::obfuscate_seed(wg.rs.seed), clamp: clamp.then_some((lo, lo + (wg.level_height >> 2) - 1)), cache: Default::default(), grids: None }
    }
    /// The region's biome manager around chunk (cx, cz), whose own grid is `grid` (index (qy * 4 + qz) * 4 + qx).
    pub fn chunks(wg: &'a WorldGen, cx: i32, cz: i32, grid: &[String]) -> BiomeLookup<'a> {
        let mut b = BiomeLookup::new(wg, true);
        let mut g = vec![];
        if grid.len() == (wg.level_height / 4 * 16) as usize { g.push(((cx, cz), grid.iter().map(|s| biome_id(s)).collect())); }
        b.grids = Some(g);
        b
    }
    fn grid_biome(&mut self, i: i32, j: i32, k: i32) -> Option<u16> {
        let lo = self.wg.level_min_y >> 2;
        let (cx, cz) = (i >> 2, k >> 2);
        let wg = self.wg;
        let grids = self.grids.as_mut()?;
        // the neighbour's BIOMES status, as ChunkStatusTasks.generateBiomes makes it (its own NoiseChunk; structures do not change climate)
        // the chunk and its neighbours: a short list, searched from the chunk's own grid
        let i0 = match grids.iter().position(|e| e.0 == (cx, cz)) { Some(i0) => i0, None => { grids.push(((cx, cz), wg.grid_of(cx, cz))); grids.len() - 1 } };
        grids[i0].1.get((((j - lo) * 4 + (k & 3)) * 4 + (i & 3)) as usize).copied()
    }
    pub fn noise(&mut self, i: i32, j: i32, k: i32) -> u16 {
        let j = match self.clamp { Some((lo, hi)) => j.clamp(lo, hi), None => j };
        if let Some(b) = self.grid_biome(i, j, k) { return b; }
        if let Some(&b) = self.cache.get(&(i, j, k)) { return b; }
        let b = biome_id(&self.wg.biome_at(i, j, k));
        self.cache.insert((i, j, k), b);
        b
    }
    /// BiomeManager.getBiome(pos).
    pub fn get(&mut self, x: i32, y: i32, z: i32) -> u16 {
        let (i, j, k) = (x - 2, y - 2, z - 2);
        let (l, m, n) = (i >> 2, j >> 2, k >> 2);
        let (d, e, f) = ((i & 3) as f64 / 4.0, (j & 3) as f64 / 4.0, (k & 3) as f64 / 4.0);
        let mut o = 0;
        let mut g = f64::INFINITY;
        for p in 0..8 {
            let (bl, bl2, bl3) = (p & 4 == 0, p & 2 == 0, p & 1 == 0);
            let v = fiddled_distance(self.seed, if bl { l } else { l + 1 }, if bl2 { m } else { m + 1 }, if bl3 { n } else { n + 1 },
                if bl { d } else { d - 1.0 }, if bl2 { e } else { e - 1.0 }, if bl3 { f } else { f - 1.0 });
            if g > v { o = p; g = v; }
        }
        self.noise(if o & 4 == 0 { l } else { l + 1 }, if o & 2 == 0 { m } else { m + 1 }, if o & 1 == 0 { n } else { n + 1 })
    }
}

// ---------------------------------------------------------------- rules

/// VerticalAnchor.resolveY against a WorldGenerationContext (min gen y, gen depth).
pub fn anchor(j: &J, min_y: i32, depth: i32) -> Result<i32, String> {
    let o = j.obj();
    match o.first() {
        Some((k, v)) if k == "absolute" => Ok(v.i() as i32),
        Some((k, v)) if k == "above_bottom" => Ok(min_y + v.i() as i32),
        Some((k, v)) if k == "below_top" => Ok(depth - 1 + min_y - v.i() as i32),
        _ => Err(format!("bad vertical anchor {}", j.dump())),
    }
}
/// A block state as BlockStateParser.serialize writes it (properties sorted by name, as StateDefinition holds them).
pub fn state_name(j: &J) -> String {
    let mut props: Vec<(String, String)> = j.get("Properties").obj().iter().map(|(k, v)| (k.clone(), v.s().to_string())).collect();
    props.sort();
    let n = j.get("Name").s();
    if props.is_empty() { n.to_string() } else { format!("{n}[{}]", props.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join(",")) }
}

/// SurfaceRules.ConditionSource, applied (anchors resolved, noises and randoms fetched).
#[derive(Debug)]
pub enum Cond {
    Biome(Vec<u16>),
    Noise { n: usize, min: f64, max: f64 },
    VGrad { r: Pos, t: i32, f: i32 },
    YAbove { y: i32, mul: i32, add: bool },
    Water { off: i32, mul: i32, add: bool },
    Temperature,
    Steep,
    Hole,
    AbovePrelim,
    Not(Box<Cond>),
    StoneDepth { off: i32, add: bool, range: i32, ceiling: bool },
}
/// SurfaceRules.RuleSource, applied.
#[derive(Debug)]
pub enum Rule { Bands, Block(String), Seq(Vec<Rule>), If(Cond, Box<Rule>) }

struct RuleBuilder<'a> { random: Pos, min_y: i32, depth: i32, noises: &'a mut Vec<(String, Normal)> }
impl RuleBuilder<'_> {
    fn noise(&mut self, key: &str) -> Result<usize, String> {
        if let Some(i) = self.noises.iter().position(|(k, _)| k == key) { return Ok(i); }
        self.noises.push((key.to_string(), make_noise(self.random, key)?));
        Ok(self.noises.len() - 1)
    }
    fn cond(&mut self, j: &J) -> Result<Cond, String> {
        let t = j.get("type").s().trim_start_matches("minecraft:");
        let int = |k: &str| j.get(k).i() as i32;
        Ok(match t {
            "biome" => Cond::Biome(j.get("biome_is").arr().iter().map(|b| biome_id(b.s())).collect()),
            "noise_threshold" => Cond::Noise { n: self.noise(j.get("noise").s())?, min: j.get("min_threshold").f(), max: j.get("max_threshold").f() },
            "vertical_gradient" => {
                let name = j.get("random_name").s();
                let name = if name.contains(':') { name.to_string() } else { format!("minecraft:{name}") };
                // RandomState.getOrCreateRandomFactory: random.fromHashOf(name).forkPositional()
                Cond::VGrad { r: self.random.from_hash_of(&name).fork_positional(), t: anchor(j.get("true_at_and_below"), self.min_y, self.depth)?,
                    f: anchor(j.get("false_at_and_above"), self.min_y, self.depth)? }
            }
            "y_above" => Cond::YAbove { y: anchor(j.get("anchor"), self.min_y, self.depth)?, mul: int("surface_depth_multiplier"), add: j.get("add_stone_depth").b() },
            "water" => Cond::Water { off: int("offset"), mul: int("surface_depth_multiplier"), add: j.get("add_stone_depth").b() },
            "temperature" => Cond::Temperature,
            "steep" => Cond::Steep,
            "hole" => Cond::Hole,
            "above_preliminary_surface" => Cond::AbovePrelim,
            "not" => Cond::Not(Box::new(self.cond(j.get("invert"))?)),
            "stone_depth" => Cond::StoneDepth { off: int("offset"), add: j.get("add_surface_depth").b(), range: int("secondary_depth_range"),
                ceiling: j.get("surface_type").s() == "ceiling" },
            _ => return Err(format!("unknown surface condition {t}")),
        })
    }
    fn rule(&mut self, j: &J) -> Result<Rule, String> {
        let t = j.get("type").s().trim_start_matches("minecraft:");
        Ok(match t {
            "bandlands" => Rule::Bands,
            "block" => Rule::Block(state_name(j.get("result_state"))),
            "sequence" => {
                let v = j.get("sequence").arr();
                if v.is_empty() { return Err("empty surface rule sequence".into()); }
                // SequenceRuleSource.apply: a single rule is applied alone
                if v.len() == 1 { return self.rule(&v[0]); }
                Rule::Seq(v.iter().map(|r| self.rule(r)).collect::<Result<_, _>>()?)
            }
            "condition" => Rule::If(self.cond(j.get("if_true"))?, Box::new(self.rule(j.get("then_run"))?)),
            _ => return Err(format!("unknown surface rule {t}")),
        })
    }
}

/// Noises.instantiate: NormalNoise.create(random.fromHashOf(key), parameters) (modern octaves, also on legacy settings).
fn make_noise(random: Pos, key: &str) -> Result<Normal, String> {
    let key = if key.contains(':') { key.to_string() } else { format!("minecraft:{key}") };
    let p = data().get("noise").get(&key);
    if p.is_null() { return Err(format!("no noise {key}")); }
    let amps: Vec<f64> = p.at(1).arr().iter().map(|a| a.f()).collect();
    Ok(Normal::new(&mut random.from_hash_of(&key), p.at(0).i() as i32, &amps, true))
}

/// SurfaceRules.Context: the column and block state the conditions read, with the lazy results that can change inside a column memoized
/// as vanilla does (steep reads the heightmap; the other lazy conditions are pure, their memos only save work).
struct Ctx {
    block_x: i32, block_z: i32, surface_depth: i32, secondary: Option<f64>, min_surface: Option<i32>, prelim_cell: Option<(i32, i32)>,
    prelim: [i32; 4], steep: Option<bool>, noise: Vec<Option<f64>>,
    block_y: i32, water_height: i32, stone_below: i32, stone_above: i32, biome: Option<u16>,
}
/// What the conditions read besides the context: the chunk, its NoiseChunk, the biome manager.
struct Env<'e, 'a, 'b> { p: &'e Proto, nc: &'e mut NoiseChunk<'a>, bl: &'e mut BiomeLookup<'b> }

// ---------------------------------------------------------------- SurfaceSystem

const BAND_NAMES: [&str; 8] = ["minecraft:terracotta", "minecraft:orange_terracotta", "minecraft:yellow_terracotta", "minecraft:brown_terracotta",
    "minecraft:red_terracotta", "minecraft:white_terracotta", "minecraft:light_gray_terracotta", ""];
const PACKED_ICE: &str = "minecraft:packed_ice";
const SNOW_BLOCK: &str = "minecraft:snow_block";

/// SurfaceSystem with the dimension's surface rule applied (RandomState.surfaceSystem, NoiseGeneratorSettings.surfaceRule).
#[derive(Debug)]
pub struct SurfaceSystem {
    pub default_block: String, sea_level: i32, random: Pos, legacy: bool, pub min_gen_y: i32, pub gen_depth: i32,
    clay_bands: Vec<u8>, clay_off: Normal, pillar: Normal, pillar_roof: Normal, bad_surface: Normal, ice_pillar: Normal, ice_roof: Normal,
    ice_surface: Normal, surface: Normal, secondary: Normal, noises: Vec<(String, Normal)>, pub rule: Rule,
}

/// SurfaceSystem.generateBands (indices into BAND_NAMES).
pub fn generate_bands(r: &mut Rng) -> Vec<u8> {
    let mut b = vec![0u8; 192];
    let mut i = 0i32;
    while (i as usize) < b.len() {
        i += r.next_int_b(5) + 1;
        if (i as usize) < b.len() { b[i as usize] = 1; }
        i += 1;
    }
    let make = |r: &mut Rng, b: &mut Vec<u8>, i: i32, s: u8| {
        let j = r.next_int_b(15 - 6 + 1) + 6;
        for _ in 0..j {
            let l = i + r.next_int_b(3);
            let m = r.next_int_b(b.len() as i32);
            let mut n = 0;
            while ((m + n) as usize) < b.len() && n < l { b[(m + n) as usize] = s; n += 1; }
        }
    };
    make(r, &mut b, 1, 2);
    make(r, &mut b, 2, 3);
    make(r, &mut b, 1, 4);
    let ix = r.next_int_b(15 - 9 + 1) + 9;
    let mut j = 0;
    let mut k = 0usize;
    while j < ix && k < b.len() {
        b[k] = 5;
        if k >= 2 && r.next_bool() { b[k - 1] = 6; }
        if k + 1 < b.len() && r.next_bool() { b[k + 1] = 6; }
        j += 1;
        k += (r.next_int_b(16) + 4) as usize;
    }
    b
}
/// Java's Math.round(double) (half up, exact).
pub fn java_round(d: f64) -> i64 {
    if d.is_nan() { return 0; }
    let f = d.floor();
    (if d - f >= 0.5 { f + 1.0 } else { f }) as i64
}

impl SurfaceSystem {
    /// The surface system of a generator: its RandomState's noises and random, the settings' default block, sea level and surface rule.
    pub fn new(rs: &super::RandomState, level_min_y: i32, level_height: i32, settings_id: &str) -> Result<SurfaceSystem, String> {
        let s = &rs.settings;
        let random = rs.random;
        // WorldGenerationContext: the level's height clipped to the generator's
        let min_gen_y = level_min_y.max(s.min_y);
        let gen_depth = level_height.min(s.height);
        let mut noises = vec![];
        let rule_json = data().get("surface_rule").get(settings_id);
        if rule_json.is_null() { return Err(format!("no surface rule for {settings_id}")); }
        let rule = RuleBuilder { random, min_y: min_gen_y, depth: gen_depth, noises: &mut noises }.rule(rule_json)?;
        Ok(SurfaceSystem {
            default_block: s.default_block.clone(), sea_level: s.sea_level, random, legacy: s.legacy, min_gen_y, gen_depth,
            clay_off: make_noise(random, "clay_bands_offset")?,
            clay_bands: generate_bands(&mut random.from_hash_of("minecraft:clay_bands")),
            surface: make_noise(random, "surface")?, secondary: make_noise(random, "surface_secondary")?,
            pillar: make_noise(random, "badlands_pillar")?, pillar_roof: make_noise(random, "badlands_pillar_roof")?,
            bad_surface: make_noise(random, "badlands_surface")?, ice_pillar: make_noise(random, "iceberg_pillar")?,
            ice_roof: make_noise(random, "iceberg_pillar_roof")?, ice_surface: make_noise(random, "iceberg_surface")?, noises, rule,
        })
    }
    pub fn surface_depth(&self, i: i32, j: i32) -> i32 {
        let d = self.surface.get_value(i as f64, 0.0, j as f64);
        (d * 2.75 + 3.0 + self.random.at(i, 0, j).next_double() * 0.25) as i32
    }
    /// SurfaceSystem.getBand.
    pub fn band(&self, i: i32, j: i32, k: i32) -> &'static str {
        let l = java_round(self.clay_off.get_value(i as f64, 0.0, k as f64) * 4.0) as i32;
        let n = self.clay_bands.len() as i32;
        BAND_NAMES[self.clay_bands[(j.wrapping_add(l).wrapping_add(n)).rem_euclid(n) as usize] as usize]
    }
    fn new_ctx(&self) -> Ctx {
        Ctx { block_x: 0, block_z: 0, surface_depth: 0, secondary: None, min_surface: None, prelim_cell: None, prelim: [0; 4], steep: None,
            noise: vec![None; self.noises.len()], block_y: 0, water_height: 0, stone_below: 0, stone_above: 0, biome: None }
    }
    fn update_xz(&self, c: &mut Ctx, i: i32, j: i32) {
        c.block_x = i;
        c.block_z = j;
        c.surface_depth = self.surface_depth(i, j);
        c.secondary = None;
        c.min_surface = None;
        c.steep = None;
        c.noise.iter_mut().for_each(|n| *n = None);
        c.biome = None;
    }
    fn update_y(&self, c: &mut Ctx, i: i32, j: i32, k: i32, m: i32) {
        c.biome = None;
        c.block_y = m;
        c.water_height = k;
        c.stone_below = j;
        c.stone_above = i;
    }
    fn min_surface(&self, c: &mut Ctx, nc: &mut NoiseChunk) -> i32 {
        if let Some(v) = c.min_surface { return v; }
        let (i, j) = (c.block_x >> 4, c.block_z >> 4);
        if c.prelim_cell != Some((i, j)) {
            c.prelim_cell = Some((i, j));
            c.prelim = [nc.preliminary_surface_level(i << 4, j << 4), nc.preliminary_surface_level((i + 1) << 4, j << 4),
                nc.preliminary_surface_level(i << 4, (j + 1) << 4), nc.preliminary_surface_level((i + 1) << 4, (j + 1) << 4)];
        }
        let p = c.prelim;
        let k = floor(lerp2(((c.block_x & 15) as f32 / 16.0f32) as f64, ((c.block_z & 15) as f32 / 16.0f32) as f64, p[0] as f64, p[1] as f64, p[2] as f64, p[3] as f64));
        let v = k.wrapping_add(c.surface_depth).wrapping_sub(8);
        c.min_surface = Some(v);
        v
    }
    fn biome(c: &mut Ctx, e: &mut Env) -> u16 {
        if let Some(b) = c.biome { return b; }
        let b = e.bl.get(c.block_x, c.block_y, c.block_z);
        c.biome = Some(b);
        b
    }
    fn test(&self, cond: &Cond, c: &mut Ctx, e: &mut Env) -> bool {
        match cond {
            Cond::Biome(list) => { let b = SurfaceSystem::biome(c, e); list.contains(&b) }
            Cond::Noise { n, min, max } => {
                let d = match c.noise[*n] { Some(d) => d, None => {
                    let d = self.noises[*n].1.get_value(c.block_x as f64, 0.0, c.block_z as f64);
                    c.noise[*n] = Some(d);
                    d
                } };
                d >= *min && d <= *max
            }
            Cond::VGrad { r, t, f } => {
                let i = c.block_y;
                if i <= *t { true } else if i >= *f { false } else {
                    let d = map(i as f64, *t as f64, *f as f64, 1.0, 0.0);
                    (r.at(c.block_x, i, c.block_z).next_float() as f64) < d
                }
            }
            Cond::YAbove { y, mul, add } => c.block_y + if *add { c.stone_above } else { 0 } >= y + c.surface_depth * mul,
            Cond::Water { off, mul, add } => c.water_height == i32::MIN
                || c.block_y + if *add { c.stone_above } else { 0 } >= c.water_height + off + c.surface_depth * mul,
            Cond::Temperature => {
                let b = SurfaceSystem::biome(c, e);
                biome_info(b).map(|bi| cold_enough_to_snow(bi, c.block_x, c.block_y, c.block_z)).unwrap_or(false)
            }
            Cond::Steep => {
                if let Some(s) = c.steep { return s; }
                let (i, j) = (c.block_x & 15, c.block_z & 15);
                let (k, l) = ((j - 1).max(0), (j + 1).min(15));
                let s = if e.p.height_ws(i, l) >= e.p.height_ws(i, k) + 4 { true } else {
                    let (o, p) = ((i - 1).max(0), (i + 1).min(15));
                    e.p.height_ws(o, j) >= e.p.height_ws(p, j) + 4
                };
                c.steep = Some(s);
                s
            }
            Cond::Hole => c.surface_depth <= 0,
            Cond::AbovePrelim => c.block_y >= self.min_surface(c, e.nc),
            Cond::Not(x) => !self.test(x, c, e),
            Cond::StoneDepth { off, add, range, ceiling } => {
                let i = if *ceiling { c.stone_below } else { c.stone_above };
                let j = if *add { c.surface_depth } else { 0 };
                let k = if *range == 0 { 0 } else {
                    let s = match c.secondary { Some(s) => s, None => {
                        let s = self.secondary.get_value(c.block_x as f64, 0.0, c.block_z as f64);
                        c.secondary = Some(s);
                        s
                    } };
                    map(s, -1.0, 1.0, 0.0, *range as f64) as i32
                };
                i <= 1 + off + j + k
            }
        }
    }
    fn apply<'s>(&'s self, r: &'s Rule, c: &mut Ctx, e: &mut Env, x: i32, y: i32, z: i32) -> Option<&'s str> {
        match r {
            Rule::Bands => Some(self.band(x, y, z)),
            Rule::Block(s) => Some(s),
            Rule::Seq(v) => v.iter().find_map(|r| self.apply(r, c, e, x, y, z)),
            Rule::If(cond, then) => if self.test(cond, c, e) { self.apply(then, c, e, x, y, z) } else { None },
        }
    }

    /// SurfaceSystem.buildSurface over the chunk after NOISE.
    pub fn build_surface(&self, wg: &WorldGen, nc: &mut NoiseChunk, p: &mut Proto) {
        let (i, j) = (p.cx << 4, p.cz << 4);
        let mut bl = BiomeLookup::chunks(wg, p.cx, p.cz, &p.biomes);
        let mut c = self.new_ctx();
        let default = p.id(&self.default_block);
        let (eroded, frozen, deep_frozen) = (biome_id("minecraft:eroded_badlands"), biome_id("minecraft:frozen_ocean"), biome_id("minecraft:deep_frozen_ocean"));
        let t = p.min_y;
        let mut ids: Vec<(usize, usize, u16)> = vec![];
        for k in 0..16 {
            for l in 0..16 {
                let (m, n) = (i + k, j + l);
                let o = p.height_ws(k, l) + 1;
                let holder = bl.get(m, if self.legacy { 0 } else { o }, n);
                if holder == eroded { self.eroded_badlands(p, k, l, m, n, o); }
                let pp = p.height_ws(k, l) + 1;
                self.update_xz(&mut c, m, n);
                let (mut q, mut r, mut s) = (0, i32::MIN, i32::MAX);
                let mut u = pp;
                while u >= t {
                    if p.is_air(k, u, l) {
                        q = 0;
                        r = i32::MIN;
                    } else if p.has_fluid(k, u, l) {
                        if r == i32::MIN { r = u + 1; }
                    } else {
                        if s >= u {
                            s = WAY_BELOW_MIN_Y;
                            let mut v = u - 1;
                            while v >= t - 1 {
                                if p.is_air(k, v, l) || p.has_fluid(k, v, l) { s = v + 1; break; }
                                v -= 1;
                            }
                        }
                        q += 1;
                        let vx = u - s + 1;
                        self.update_y(&mut c, q, vx, r, u);
                        if p.get_id(k, u, l) == Some(default) {
                            let got = { let mut e = Env { p, nc: &mut *nc, bl: &mut bl }; self.apply(&self.rule, &mut c, &mut e, m, u, n) };
                            if let Some(b) = got {
                                // the rule's states are a few strings: their palette ids by address, the palette's map once each
                                let key = (b.as_ptr() as usize, b.len());
                                let id = match ids.iter().find(|e| (e.0, e.1) == key) { Some(e) => e.2, None => { let id = p.id(b); ids.push((key.0, key.1, id)); id } };
                                p.set_id(k, u, l, id);
                            }
                        }
                    }
                    u -= 1;
                }
                if holder == frozen || holder == deep_frozen {
                    let ms = self.min_surface(&mut c, nc);
                    if let Some(bi) = biome_info(holder) { self.frozen_ocean(ms, bi, p, k, l, m, n, o); }
                }
            }
        }
    }

    /// SurfaceSystem.erodedBadlandsExtension.
    fn eroded_badlands(&self, p: &mut Proto, lx: i32, lz: i32, i: i32, j: i32, k: i32) {
        let e = jmin((self.bad_surface.get_value(i as f64, 0.0, j as f64) * 8.25).abs(), self.pillar.get_value(i as f64 * 0.2, 0.0, j as f64 * 0.2) * 15.0);
        if e <= 0.0 { return; }
        let h = (self.pillar_roof.get_value(i as f64 * 0.75, 0.0, j as f64 * 0.75) * 1.5).abs();
        let l = 64.0 + jmin(e * e * 2.5, (h * 50.0).ceil() + 24.0);
        let m = floor(l);
        if k > m { return; }
        let def = block_of(&self.default_block).to_string();
        let mut n = m;
        while n >= p.min_y {
            let b = block_of(p.get(lx, n, lz));
            if b == def { break; }
            if b == "minecraft:water" { return; }
            n -= 1;
        }
        let mut n = m;
        while n >= p.min_y && p.is_air(lx, n, lz) { let d = self.default_block.clone(); p.set(lx, n, lz, &d); n -= 1; }
    }

    /// SurfaceSystem.frozenOceanExtension.
    #[allow(clippy::too_many_arguments)]
    fn frozen_ocean(&self, i: i32, biome: &BiomeInfo, p: &mut Proto, lx: i32, lz: i32, j: i32, k: i32, l: i32) {
        let e = jmin((self.ice_surface.get_value(j as f64, 0.0, k as f64) * 8.25).abs(), self.ice_pillar.get_value(j as f64 * 1.28, 0.0, k as f64 * 1.28) * 15.0);
        if e <= 1.8 { return; }
        let h = (self.ice_roof.get_value(j as f64 * 1.17, 0.0, k as f64 * 1.17) * 1.5).abs();
        let mut m = jmin(e * e * 1.2, (h * 40.0).ceil() + 14.0);
        if biome_temperature(biome, j, 63, k) > 0.1f32 { m -= 2.0; }
        let n;
        if m > 2.0 { n = self.sea_level as f64 - m - 7.0; m += self.sea_level as f64; } else { m = 0.0; n = 0.0; }
        let o = m;
        let mut r = self.random.at(j, 0, k);
        let pp = 2 + r.next_int_b(4);
        let q = self.sea_level + 18 + r.next_int_b(10);
        let mut rr = 0;
        let mut s = l.max(m as i32 + 1);
        while s >= i {
            if (p.is_air(lx, s, lz) && s < o as i32 && r.next_double() > 0.01)
                || (p.is_water(lx, s, lz) && s > n as i32 && s < self.sea_level && n != 0.0 && r.next_double() > 0.15) {
                if rr <= pp && s > q { p.set(lx, s, lz, SNOW_BLOCK); rr += 1; } else { p.set(lx, s, lz, PACKED_ICE); }
            }
            s -= 1;
        }
    }

    /// SurfaceSystem.topMaterial (CarvingContext.topMaterial): the rule's state for the block at (x, y, z) as the top of a column.
    #[allow(clippy::too_many_arguments)]
    pub fn top_material(&self, nc: &mut NoiseChunk, p: &Proto, bl: &mut BiomeLookup, x: i32, y: i32, z: i32, fluid: bool) -> Option<&str> {
        let mut c = self.new_ctx();
        self.update_xz(&mut c, x, z);
        self.update_y(&mut c, 1, 1, if fluid { y + 1 } else { i32::MIN }, y);
        let mut e = Env { p, nc, bl };
        self.apply(&self.rule, &mut c, &mut e, x, y, z)
    }
}

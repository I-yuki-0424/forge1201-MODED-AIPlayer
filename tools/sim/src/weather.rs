//! Weather as vanilla 1.21.1 runs it (unit U9), the level side (the server side, lightning bolts and what they hit, is
//! serve/mob/lightning.rs):
//!   ServerLevelData's clearWeatherTime, rainTime, thunderTime, raining, thundering; Level's rainLevel / thunderLevel and their old values
//!     (Level.isRaining: rainLevel > 0.2; isThundering: thunderLevel x rainLevel > 0.9, only with sky light and no ceiling).
//!   ServerLevel.advanceWeatherCycle (doWeatherCycle, the UniformInt delays and durations drawn from Level.random, the +- 0.01 level steps)
//!     with the game events it broadcasts (rain_level_change, thunder_level_change, start_raining / stop_raining), setWeatherParameters (the
//!     weather command), the level constructor's levels from the saved flags.
//!   Level.updateSkyBrightness with rain and thunder; Level.isRainingAt (canSeeSky, MOTION_BLOCKING, the biome's precipitation at the cell).
//!   Biome climate: the base temperature and has_precipitation from the game's tables (data/mobs-1.21.1.json), the FROZEN temperature
//!     modifier of the frozen oceans, getHeightAdjustedTemperature above y 80 with TEMPERATURE_NOISE (PerlinSimplexNoise, seed 1234),
//!     warmEnoughToRain (>= 0.15), getPrecipitationAt, shouldFreeze, shouldSnow.
//!   ServerLevel.tickChunk's thunder roll (nextInt(100000) while it rains and thunders: the strike goes to the server) and tickPrecipitation
//!     (ice on cold water, snow layers up to snowAccumulationHeight, the cauldrons' handlePrecipitation: water 1 in 20, powder snow 1 in 10).
//! Not modelled: Block.pushEntitiesUp when a snow layer grows (entities standing in it), the precipitation's game events (sculk).
use crate::jrand::{self, JRandom};
use crate::redstone as rs;
use crate::sim::Sim;
use crate::tile::{HEIGHT, MINY};
use std::collections::HashMap;
use std::sync::OnceLock;

pub type P = [i32; 3];

/// ServerLevel.RAIN_DELAY, RAIN_DURATION, THUNDER_DELAY, THUNDER_DURATION (UniformInt, inclusive).
pub const RAIN_DELAY: (i32, i32) = (12000, 180000);
pub const RAIN_DURATION: (i32, i32) = (12000, 24000);
pub const THUNDER_DELAY: (i32, i32) = (12000, 180000);
pub const THUNDER_DURATION: (i32, i32) = (3600, 15600);
/// UniformInt.sample: Mth.randomBetweenInclusive.
pub fn sample(r: &mut JRandom, u: (i32, i32)) -> i32 { r.next_int_b(u.1 - u.0 + 1) + u.0 }

/// The level's weather (ServerLevelData + Level's levels) and the copy of the biomes it reads (the server keeps it in step).
#[derive(Clone, Default)]
pub struct Weather {
    pub clear_time: i32, pub rain_time: i32, pub thunder_time: i32, pub raining: bool, pub thundering: bool,
    pub rain: f32, pub o_rain: f32, pub thunder: f32, pub o_thunder: f32,
    /// The dimension has no sky light (the nether): no cycle, never thundering.
    pub no_sky: bool,
    /// Game rules doWeatherCycle (false keeps the times) and snowAccumulationHeight.
    pub no_cycle: bool, pub snow_height: i32,
    /// The biomes of the loaded chunks (a copy of the server's, mob/spawn.rs).
    pub biomes: crate::serve::mob::spawn::Biomes,
    /// A strike rolled in ServerLevel.tickChunk's thunder step, for the server (level.rs Step::Thunder), and whether the chunk at the
    /// front of the queue has rolled its thunder.
    pub strike: Option<P>, pub thunder_rolled: bool,
}
/// A game event of advanceWeatherCycle for every player (ClientboundGameEventPacket).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ev { RainLevel(f32), ThunderLevel(f32), Start, Stop }

impl Weather {
    /// Level.getRainLevel(1.0).
    pub fn rain_level(&self) -> f32 { self.rain }
    /// Level.getThunderLevel(1.0): the thunder level times the rain level.
    pub fn thunder_level(&self) -> f32 { self.thunder * self.rain }
    /// Level.isRaining.
    pub fn is_raining(&self) -> bool { self.rain as f64 > 0.2 }
    /// Level.isThundering.
    pub fn is_thundering(&self) -> bool { !self.no_sky && self.thunder_level() as f64 > 0.9 }
    /// The level constructor: rain and thunder levels 1 when the saved data says it rains / thunders.
    pub fn load(&mut self, clear: i32, rain_time: i32, raining: bool, thunder_time: i32, thundering: bool) {
        self.clear_time = clear; self.rain_time = rain_time; self.raining = raining; self.thunder_time = thunder_time; self.thundering = thundering;
        if raining { self.rain = 1.0; self.o_rain = 1.0; if thundering { self.thunder = 1.0; self.o_thunder = 1.0; } }
    }
    /// ServerLevel.setWeatherParameters(clear, time, raining, thundering): the rain and thunder times both set.
    pub fn set_parameters(&mut self, clear: i32, time: i32, raining: bool, thundering: bool) {
        self.clear_time = clear; self.rain_time = time; self.thunder_time = time; self.raining = raining; self.thundering = thundering;
    }
    /// ServerLevel.resetWeatherCycle (sleeping through the night): the times 0, the flags off.
    pub fn reset_cycle(&mut self) { self.rain_time = 0; self.raining = false; self.thunder_time = 0; self.thundering = false; }
}

/// ServerLevel.advanceWeatherCycle with Level.random; the game events for the players in vanilla's order.
pub fn advance(wx: &mut Weather, r: &mut JRandom) -> Vec<Ev> {
    let bl = wx.is_raining();
    if !wx.no_sky {
        if !wx.no_cycle {
            let (mut i, mut j, mut k) = (wx.clear_time, wx.thunder_time, wx.rain_time);
            let (mut bl2, mut bl3) = (wx.thundering, wx.raining);
            if i > 0 {
                i -= 1;
                j = if bl2 { 0 } else { 1 };
                k = if bl3 { 0 } else { 1 };
                bl2 = false; bl3 = false;
            } else {
                if j > 0 { j -= 1; if j == 0 { bl2 = !bl2; } } else if bl2 { j = sample(r, THUNDER_DURATION); } else { j = sample(r, THUNDER_DELAY); }
                if k > 0 { k -= 1; if k == 0 { bl3 = !bl3; } } else if bl3 { k = sample(r, RAIN_DURATION); } else { k = sample(r, RAIN_DELAY); }
            }
            wx.thunder_time = j; wx.rain_time = k; wx.clear_time = i; wx.thundering = bl2; wx.raining = bl3;
        }
        wx.o_thunder = wx.thunder;
        wx.thunder = (if wx.thundering { wx.thunder + 0.01 } else { wx.thunder - 0.01 }).clamp(0.0, 1.0);
        wx.o_rain = wx.rain;
        wx.rain = (if wx.raining { wx.rain + 0.01 } else { wx.rain - 0.01 }).clamp(0.0, 1.0);
    }
    let mut ev = vec![];
    if wx.o_rain != wx.rain { ev.push(Ev::RainLevel(wx.rain)); }
    if wx.o_thunder != wx.thunder { ev.push(Ev::ThunderLevel(wx.thunder)); }
    if bl != wx.is_raining() {
        ev.push(if bl { Ev::Stop } else { Ev::Start });
        ev.push(Ev::RainLevel(wx.rain));
        ev.push(Ev::ThunderLevel(wx.thunder));
    }
    ev
}

/// Level.updateSkyBrightness: (1 - f x d x e) x 11 with d = 1 - rain x 5 / 16, e = 1 - thunder x 5 / 16.
pub fn sky_darken(day: i64, wx: &Weather) -> i32 {
    let d = 1.0 - (wx.rain_level() * 5.0) as f64 / 16.0;
    let e = 1.0 - (wx.thunder_level() * 5.0) as f64 / 16.0;
    let t = jrand::frac(day as f64 / 24000.0 - 0.25);                         // DimensionType.timeOfDay
    let g = 0.5 - (t * std::f64::consts::PI).cos() / 2.0;
    let tod = ((t * 2.0 + g) / 3.0) as f32;
    let f = 0.5 + 2.0 * (jrand::mth_cos(tod * (std::f32::consts::PI * 2.0)) as f64).clamp(-0.25, 0.25);
    ((1.0 - f * d * e) * 11.0) as i32
}

// ---- noise (SimplexNoise, PerlinSimplexNoise) ----
const GRADIENT: [[i32; 3]; 16] = [[1, 1, 0], [-1, 1, 0], [1, -1, 0], [-1, -1, 0], [1, 0, 1], [-1, 0, 1], [1, 0, -1], [-1, 0, -1], [0, 1, 1], [0, -1, 1], [0, 1, -1], [0, -1, -1], [1, 1, 0], [0, -1, 1], [-1, 1, 0], [0, -1, -1]];
/// SimplexNoise: the permutation and the offsets, from a random source.
pub struct Simplex { p: [i32; 512], pub xo: f64, pub yo: f64, pub zo: f64 }
impl Simplex {
    pub fn new(r: &mut JRandom) -> Simplex {
        let (xo, yo, zo) = (r.next_double() * 256.0, r.next_double() * 256.0, r.next_double() * 256.0);
        let mut p = [0i32; 512];
        for (i, v) in p.iter_mut().enumerate().take(256) { *v = i as i32; }
        for i in 0..256usize { let j = r.next_int_b(256 - i as i32) as usize; p.swap(i, j + i); }
        Simplex { p, xo, yo, zo }
    }
    fn pp(&self, i: i32) -> i32 { self.p[(i & 0xFF) as usize] }
    fn corner(i: i32, d: f64, e: f64, f: f64, g: f64) -> f64 {
        let h = g - d * d - e * e - f * f;
        if h < 0.0 { 0.0 } else { let h = h * h; let gr = GRADIENT[i as usize]; h * h * (gr[0] as f64 * d + gr[1] as f64 * e + gr[2] as f64 * f) }
    }
    /// SimplexNoise.getValue(x, y): the 2D noise.
    pub fn value2(&self, d: f64, e: f64) -> f64 {
        let s3 = 3.0f64.sqrt();
        let (f2, g2) = (0.5 * (s3 - 1.0), (3.0 - s3) / 6.0);
        let f = (d + e) * f2;
        let (i, j) = ((d + f).floor() as i32, (e + f).floor() as i32);
        let g = (i + j) as f64 * g2;
        let (l, m) = (d - (i as f64 - g), e - (j as f64 - g));
        let (n, o) = if l > m { (1, 0) } else { (0, 1) };
        let (p, q) = (l - n as f64 + g2, m - o as f64 + g2);
        let (r, s) = (l - 1.0 + 2.0 * g2, m - 1.0 + 2.0 * g2);
        let (t, u) = (i & 0xFF, j & 0xFF);
        let v = self.pp(t + self.pp(u)) % 12;
        let w = self.pp(t + n + self.pp(u + o)) % 12;
        let x = self.pp(t + 1 + self.pp(u + 1)) % 12;
        70.0 * (Self::corner(v, l, m, 0.0, 0.5) + Self::corner(w, p, q, 0.0, 0.5) + Self::corner(x, r, s, 0.0, 0.5))
    }
}
/// PerlinSimplexNoise over a sorted octave set (the constructor's draws, getValue with useOffsets false).
pub struct PerlinSimplex { levels: Vec<Option<Simplex>>, in_f: f64, val_f: f64 }
impl PerlinSimplex {
    pub fn new(r: &mut JRandom, octaves: &[i32]) -> PerlinSimplex {
        let i = -octaves[0]; let j = *octaves.last().unwrap_or(&0); let k = i + j + 1;
        let first = Simplex::new(r);
        let l = j;
        let mut levels: Vec<Option<Simplex>> = (0..k).map(|_| None).collect();
        let mut first = Some(first);
        if j >= 0 && j < k && octaves.contains(&0) { levels[j as usize] = first.take(); }
        for m in (j + 1)..k { if m >= 0 && octaves.contains(&(l - m)) { levels[m as usize] = Some(Simplex::new(r)); } else { r.consume(262); } }
        // j > 0 never happens for the climate noises (their highest octave is 0)
        PerlinSimplex { levels, in_f: 2f64.powi(j), val_f: 1.0 / (2f64.powi(k) - 1.0) }
    }
    pub fn value(&self, d: f64, e: f64) -> f64 {
        let (mut f, mut g, mut h) = (0.0, self.in_f, self.val_f);
        for s in &self.levels { if let Some(s) = s { f += s.value2(d * g, e * g) * h; } g /= 2.0; h *= 2.0; }
        f
    }
}
/// Biome.TEMPERATURE_NOISE, FROZEN_TEMPERATURE_NOISE, BIOME_INFO_NOISE (WorldgenRandom over LegacyRandomSource: java.util.Random's steps).
struct Noises { temp: PerlinSimplex, frozen: PerlinSimplex, info: PerlinSimplex }
fn noises() -> &'static Noises {
    static N: OnceLock<Noises> = OnceLock::new();
    N.get_or_init(|| Noises { temp: PerlinSimplex::new(&mut JRandom::new(1234), &[0]), frozen: PerlinSimplex::new(&mut JRandom::new(3456), &[-2, -1, 0]), info: PerlinSimplex::new(&mut JRandom::new(2345), &[0]) })
}

// ---- climate ----
/// Biome.ClimateSettings from the game's tables: has_precipitation and the base temperature per biome.
fn climates() -> &'static HashMap<String, (bool, f32)> {
    static C: OnceLock<HashMap<String, (bool, f32)>> = OnceLock::new();
    C.get_or_init(|| {
        let j = crate::json::parse(include_str!("../data/mobs-1.21.1.json")).unwrap_or(crate::json::J::Null);
        j.get("biomes").obj().iter().map(|(b, v)| (b.clone(), (v.get("precipitation").b(), v.get("temperature").f() as f32))).collect()
    })
}
/// The climate of a biome (plains when unknown).
pub fn climate(biome: &str) -> (bool, f32) { climates().get(biome).copied().unwrap_or((true, 0.8)) }
/// Biome.TemperatureModifier: FROZEN for the frozen oceans.
fn frozen_modifier(biome: &str) -> bool { matches!(biome, "frozen_ocean" | "deep_frozen_ocean") }
/// TemperatureModifier.FROZEN.modifyTemperature.
fn frozen_temp(p: P, f: f32) -> f32 {
    let n = noises();
    let d = n.frozen.value(p[0] as f64 * 0.05, p[2] as f64 * 0.05) * 7.0;
    let e = n.info.value(p[0] as f64 * 0.2, p[2] as f64 * 0.2);
    if d + e < 0.3 && n.info.value(p[0] as f64 * 0.09, p[2] as f64 * 0.09) < 0.8 { return 0.2; }
    f
}
/// Biome.getTemperature (getHeightAdjustedTemperature; the cache gives the same value).
pub fn temperature(biome: &str, p: P) -> f32 {
    let base = climate(biome).1;
    let f = if frozen_modifier(biome) { frozen_temp(p, base) } else { base };
    if p[1] > 80 {
        let g = (noises().temp.value((p[0] as f32 / 8.0) as f64, (p[2] as f32 / 8.0) as f64) * 8.0) as f32;
        f - (g + p[1] as f32 - 80.0) * 0.05 / 40.0
    } else { f }
}
/// Biome.warmEnoughToRain.
pub fn warm_enough_to_rain(biome: &str, p: P) -> bool { temperature(biome, p) >= 0.15 }
/// Biome.Precipitation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Precip { None, Rain, Snow }
/// Biome.getPrecipitationAt.
pub fn precipitation(biome: &str, p: P) -> Precip {
    if !climate(biome).0 { Precip::None } else if !warm_enough_to_rain(biome, p) { Precip::Snow } else { Precip::Rain }
}
fn biome_at(s: &Sim, p: P) -> String { s.rt.wx.biomes.at(p).to_string() }
/// Level.getBiome(p).getPrecipitationAt(p).
pub fn precipitation_at(s: &Sim, p: P) -> Precip { let b = biome_at(s, p); precipitation(&b, p) }

// ---- heightmaps ----
fn blocks_motion_or_fluid(s: &Sim, id: u16) -> bool {
    if id == s.d.air { return false; }                                         // unit E3: the column's air above the ground, without the name tests
    let n = s.d.block(id).name.as_str();
    s.d.fact(id).motion || matches!(n, "water" | "lava" | "bubble_column") || rs::pr(&s.d, id, "waterlogged") == "true"
}
/// Heightmap MOTION_BLOCKING: the cell above the highest that blocks motion or holds a fluid (MINY when none).
pub fn motion_blocking(s: &Sim, x: i32, z: i32) -> i32 {
    let mut y = MINY + HEIGHT - 1;
    while y >= MINY {
        // unit E5: a section the tile holds as one state that neither blocks motion nor holds a fluid (the air above the ground): only
        // its edited cells are read, top down as before
        if (y - MINY) & 15 == 15 {
            if let Some(crate::tile::Section::Uniform(b)) = tile_section(&s.tile, x, y, z) { if !blocks_motion_or_fluid(s, *b) {
                if !s.edits.is_empty() { for yy in (y - 15..=y).rev() { if let Some(&e) = s.edits.get(&(x, yy, z)) { if blocks_motion_or_fluid(s, e) { return yy + 1; } } } }
                y -= 16; continue;
            } }
        }
        if let Some(id) = s.blk(x, y, z) { if blocks_motion_or_fluid(s, id) { return y + 1; } }
        y -= 1;
    }
    MINY
}
/// The tile's section holding (x, y, z), y in the level (Tile::get's indexing); None for a chunk outside the tile or not loaded.
fn tile_section(t: &crate::tile::Tile, x: i32, y: i32, z: i32) -> Option<&crate::tile::Section> {
    let (cx, cz) = (x.div_euclid(16) - t.cx0, z.div_euclid(16) - t.cz0);
    if cx < 0 || cz < 0 || cx >= t.w || cz >= t.h { return None; }
    t.chunks[(cz * t.w + cx) as usize].as_ref()?.secs.get(((y - MINY) >> 4) as usize)
}
/// Heightmap WORLD_SURFACE: the cell above the highest non-air block (MINY when none).
pub fn world_surface(s: &Sim, x: i32, z: i32) -> i32 {
    let mut y = MINY + HEIGHT - 1;
    while y >= MINY { if let Some(id) = s.blk(x, y, z) { if !matches!(s.d.block(id).name.as_str(), "air" | "cave_air" | "void_air") { return y + 1; } } y -= 1; }
    MINY
}
/// Level.getHeightmapPos(MOTION_BLOCKING, p).
pub fn heightmap_pos(s: &Sim, p: P) -> P { [p[0], motion_blocking(s, p[0], p[2]), p[2]] }
/// BlockAndTintGetter.canSeeSky: the sky light at full.
pub fn can_see_sky(s: &mut Sim, p: P) -> bool { crate::ticking::sky_light(s, p) >= 15 }
/// Level.isRainingAt.
pub fn raining_at(s: &mut Sim, p: P) -> bool {
    if !s.rt.wx.is_raining() || !can_see_sky(s, p) { return false; }
    if motion_blocking(s, p[0], p[2]) > p[1] { return false; }
    precipitation_at(s, p) == Precip::Rain
}

// ---- tickChunk's weather ----
/// ServerLevel.tickChunk's thunder: while it rains and thunders nextInt(100000) == 0 gives a strike position (getBlockRandomPos) for the
/// server's findLightningTargetAround.
pub fn thunder_roll(s: &mut Sim, cx: i32, cz: i32) -> Option<P> {
    if !(s.rt.wx.is_raining() && s.rt.wx.is_thundering()) { return None; }
    if s.rt.random.next_int_b(100000) != 0 { return None; }
    Some(crate::ticking::block_random_pos(&mut s.rt, cx * 16, 0, cz * 16, 15))
}
fn name(s: &Sim, p: P) -> String { s.name(p[0], p[1], p[2]).to_string() }
fn get(s: &Sim, p: P) -> u16 { s.blk(p[0], p[1], p[2]).unwrap_or(s.d.air) }
fn is_water_at(s: &Sim, p: P) -> bool { let id = get(s, p); let n = s.d.block(id).name.as_str(); n == "water" || n == "bubble_column" || matches!(n, "kelp" | "kelp_plant" | "seagrass" | "tall_seagrass") || rs::pr(&s.d, id, "waterlogged") == "true" }
/// Biome.shouldFreeze(level, pos, true).
pub fn should_freeze(s: &mut Sim, biome: &str, p: P) -> bool {
    if warm_enough_to_rain(biome, p) { return false; }
    if p[1] >= MINY && p[1] < MINY + HEIGHT && crate::ticking::block_light(s, p) < 10 {
        let id = get(s, p);
        // FluidState WATER (a source) in a LiquidBlock
        if s.d.block(id).name == "water" && rs::pr(&s.d, id, "level") == "0" {
            let all = is_water_at(s, [p[0] - 1, p[1], p[2]]) && is_water_at(s, [p[0] + 1, p[1], p[2]]) && is_water_at(s, [p[0], p[1], p[2] - 1]) && is_water_at(s, [p[0], p[1], p[2] + 1]);
            if !all { return true; }
        }
    }
    false
}
/// SnowLayerBlock.canSurvive of the default snow layer at p.
fn snow_survives(s: &Sim, p: P) -> bool {
    let b = get(s, [p[0], p[1] - 1, p[2]]);
    let n = s.d.block(b).name.as_str();
    if matches!(n, "ice" | "packed_ice" | "barrier") { return false; }                 // CANNOT_SUPPORT_SNOW_LAYER
    if matches!(n, "honey_block" | "soul_sand" | "mud") { return true; }              // SUPPORT_OVERRIDE_SNOW_LAYER
    s.d.sturdy(b, 1) || (n == "snow" && rs::pr(&s.d, b, "layers") == "8")
}
/// Biome.shouldSnow.
pub fn should_snow(s: &mut Sim, biome: &str, p: P) -> bool {
    if warm_enough_to_rain(biome, p) { return false; }
    if p[1] >= MINY && p[1] < MINY + HEIGHT && crate::ticking::block_light(s, p) < 10 {
        let n = name(s, p);
        if (matches!(n.as_str(), "air" | "cave_air" | "void_air") || n == "snow") && snow_survives(s, p) { return true; }
    }
    false
}
/// ServerLevel.tickPrecipitation.
pub fn tick_precipitation(s: &mut Sim, p: P) {
    let p2 = heightmap_pos(s, p);
    let p3 = [p2[0], p2[1] - 1, p2[2]];
    let biome = biome_at(s, p2);
    if should_freeze(s, &biome, p3) { let ice = s.d.bid("ice"); rs::level_set(s, p3, ice, 3); }
    if s.rt.wx.is_raining() {
        let i = s.rt.wx.snow_height;
        if i > 0 && should_snow(s, &biome, p2) {
            let st = get(s, p2);
            if s.d.block(st).name == "snow" {
                let j: i32 = rs::pr(&s.d, st, "layers").parse().ok().unwrap_or(1);
                if j < i.min(8) { let u = rs::with(&s.d, st, "layers", &(j + 1).to_string()); rs::level_set(s, p2, u, 3); }   // pushEntitiesUp: not modelled
            } else { let sn = s.d.bid("snow"); rs::level_set(s, p2, sn, 3); }
        }
        let pr = precipitation(&biome, p3);
        if pr != Precip::None { handle_precipitation(s, p3, pr); }
    }
}
/// CauldronBlock.shouldHandlePrecipitation: Level.random's nextFloat against 0.05 (rain) or 0.1 (snow).
fn should_handle(s: &mut Sim, pr: Precip) -> bool {
    match pr { Precip::Rain => s.rt.random.next_float() < 0.05, Precip::Snow => s.rt.random.next_float() < 0.1, Precip::None => false }
}
/// Block.handlePrecipitation: the empty cauldron (CauldronBlock) fills with water or powder snow; the water and powder snow cauldrons
/// (LayeredCauldronBlock) rise a level with their own precipitation.
pub fn handle_precipitation(s: &mut Sim, p: P, pr: Precip) {
    let st = get(s, p);
    let n = s.d.block(st).name.clone();
    match n.as_str() {
        "cauldron" => if should_handle(s, pr) {
            let to = match pr { Precip::Rain => "water_cauldron", _ => "powder_snow_cauldron" };
            let u = s.d.bid(to); rs::level_set(s, p, u, 3);
        },
        "water_cauldron" | "powder_snow_cauldron" => {
            let own = if n == "water_cauldron" { Precip::Rain } else { Precip::Snow };
            let lv: i32 = rs::pr(&s.d, st, "level").parse().ok().unwrap_or(1);
            if should_handle(s, pr) && lv != 3 && pr == own { let u = rs::with(&s.d, st, "level", &(lv + 1).to_string()); rs::level_set(s, p, u, 3); }
        }
        _ => {}
    }
}

// ---- copper ----
const COPPER: [&str; 9] = ["copper_block", "cut_copper", "cut_copper_stairs", "cut_copper_slab", "chiseled_copper", "copper_door", "copper_trapdoor", "copper_grate", "copper_bulb"];
const AGES: [&str; 4] = ["", "exposed_", "weathered_", "oxidized_"];
/// WeatheringCopper: the base block and the age of a copper block (not waxed), None for anything else.
pub fn copper_age(n: &str) -> Option<(usize, usize)> {
    for (a, pre) in AGES.iter().enumerate().rev() {
        let Some(rest) = n.strip_prefix(pre) else { continue };
        if a > 0 && rest == "copper" { return Some((0, a)); }
        if let Some(b) = COPPER.iter().position(|c| *c == rest) { if a == 0 || b != 0 { return Some((b, a)); } }
    }
    None
}
fn copper_name(b: usize, a: usize) -> String { if b == 0 && a > 0 { format!("{}copper", AGES[a]) } else { format!("{}{}", AGES[a], COPPER[b]) } }
/// The state of the same copper block at another age, its properties kept (withPropertiesOf).
pub fn copper_with_age(s: &Sim, st: u16, age: usize) -> Option<u16> {
    let (b, _) = copper_age(&s.d.block(st).name)?;
    s.d.state_of(&copper_name(b, age), &s.d.props_of_state(st))
}

#[cfg(test)]
mod tests {
    use super::*;
    /// advanceWeatherCycle from a fresh level: the clear time counts down first with no draw; at 0 the thunder delay and the rain delay are
    /// drawn (thunder first) from Level.random; a running rain time flips raining at 0; the levels step by 0.01 and the events follow.
    #[test]
    fn weather_cycle_draws_and_flips_u9fam() {
        let mut wx = Weather::default();
        wx.clear_time = 2;
        let mut r = JRandom::new(5);
        let mut chk = JRandom::new(5);
        assert!(advance(&mut wx, &mut r).is_empty());
        assert_eq!((wx.clear_time, wx.thunder_time, wx.rain_time), (1, 1, 1));
        assert_eq!(r.state(), chk.state(), "no draw while clear");
        advance(&mut wx, &mut r);
        advance(&mut wx, &mut r);
        // clear 0: the thunder time (1) runs out -> thundering flips on; the rain time (1) runs out -> raining
        assert!(wx.thundering && wx.raining && wx.clear_time == 0);
        let ev = advance(&mut wx, &mut r);
        let j = sample(&mut chk, THUNDER_DURATION); let k = sample(&mut chk, RAIN_DURATION);
        assert_eq!((wx.thunder_time, wx.rain_time), (j, k));
        assert_eq!(ev, vec![Ev::RainLevel(0.02), Ev::ThunderLevel(0.02)]);
        assert!(!wx.is_raining());
        for _ in 0..20 { advance(&mut wx, &mut r); }
        assert!(wx.is_raining() && !wx.is_thundering());
    }
    /// isRaining crosses 0.2 on the 21st step up and the crossing sends start_raining with both levels; isThundering needs the product
    /// thunder x rain over 0.9.
    #[test]
    fn rain_start_event_and_thunder_threshold_u9fam() {
        let mut wx = Weather::default();
        wx.set_parameters(0, 100000, true, true);
        let mut r = JRandom::new(1);
        let mut start = None;
        for t in 0..100 { let ev = advance(&mut wx, &mut r); if ev.contains(&Ev::Start) { start = Some((t, ev)); break; } }
        let (t, ev) = start.expect("rain starts");
        let mut x = 0f32; let mut k = 0; loop { x += 0.01; if x as f64 > 0.2 { break; } k += 1; }
        assert_eq!(t, k);
        assert_eq!(ev.len(), 5);
        assert_eq!(ev[2], Ev::Start);
        wx.load(0, 10, true, 10, true);
        assert!(wx.is_thundering());
        wx.thunder = 0.95; wx.rain = 0.9;
        assert!(!wx.is_thundering(), "0.855 is not over 0.9");
        wx.no_sky = true; wx.thunder = 1.0; wx.rain = 1.0;
        assert!(!wx.is_thundering());
    }
    /// updateSkyBrightness: noon clear 0, full rain at noon 3 ((1 - 1 x 11/16) x 11 = 3.4375), rain and thunder at noon 5.
    #[test]
    fn sky_darken_with_rain_and_thunder_u9fam() {
        let mut wx = Weather::default();
        assert_eq!(sky_darken(6000, &wx), crate::ticking::sky_darken(6000));
        assert_eq!(sky_darken(18000, &wx), crate::ticking::sky_darken(18000));
        wx.rain = 1.0;
        assert_eq!(sky_darken(6000, &wx), 3);
        wx.thunder = 1.0;
        assert_eq!(sky_darken(6000, &wx), 5);
    }
    /// The climate: plains rain, snowy plains snow, desert none; the height adjustment cools a plains column high up (0.8 needs y far above
    /// 80 to drop under 0.15: about 600 blocks, beyond the build limit), and a mountain peak at 0.2 snows above about y 112.
    #[test]
    fn biome_precipitation_and_height_u9fam() {
        assert_eq!(precipitation("plains", [0, 64, 0]), Precip::Rain);
        assert_eq!(precipitation("snowy_plains", [0, 64, 0]), Precip::Snow);
        assert_eq!(precipitation("desert", [0, 64, 0]), Precip::None);
        assert_eq!(precipitation("plains", [0, 300, 0]), Precip::Rain);
        let t = temperature("windswept_hills", [0, 80, 0]);
        assert_eq!(t, climate("windswept_hills").1);
        assert!(temperature("windswept_hills", [0, 200, 0]) < 0.15);
        assert!(noises().temp.value(0.0, 0.0).abs() <= 1.0);
    }
    /// SimplexNoise from a known seed is reproducible and bounded; the frozen noise has three octaves (one constructor draw set each).
    #[test]
    fn simplex_noise_shape_u9fam() {
        let a = PerlinSimplex::new(&mut JRandom::new(1234), &[0]);
        let b = PerlinSimplex::new(&mut JRandom::new(1234), &[0]);
        for i in 0..50 { let (x, z) = (i as f64 * 1.37, i as f64 * -0.71); assert_eq!(a.value(x, z), b.value(x, z)); assert!(a.value(x, z).abs() <= 1.0); }
        let f = PerlinSimplex::new(&mut JRandom::new(3456), &[-2, -1, 0]);
        assert_eq!(f.levels.iter().filter(|l| l.is_some()).count(), 3);
        assert!((f.val_f - 1.0 / 7.0).abs() < 1e-12);
    }
    /// WeatheringCopper's chains: every age of every block, the waxed ones and the lightning rod are none.
    #[test]
    fn copper_chain_names_u9fam() {
        assert_eq!(copper_age("copper_block"), Some((0, 0)));
        assert_eq!(copper_age("exposed_copper"), Some((0, 1)));
        assert_eq!(copper_age("oxidized_cut_copper_stairs"), Some((2, 3)));
        assert_eq!(copper_age("weathered_copper_bulb"), Some((8, 2)));
        assert_eq!(copper_age("waxed_copper_block"), None);
        assert_eq!(copper_age("lightning_rod"), None);
        assert_eq!(copper_name(0, 2), "weathered_copper");
        assert_eq!(copper_name(5, 3), "oxidized_copper_door");
    }
}

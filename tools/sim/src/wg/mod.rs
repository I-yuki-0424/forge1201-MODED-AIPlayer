//! World generation (TASK-20261203-089, docs/proposed/fabric-engine/unit-w1.md): vanilla 1.21.1's chunk pipeline as a library. Unit W1 holds
//! the terrain shape and the biomes, ChunkStatus BIOMES and NOISE: the random sources (rand.rs), the noises (noise.rs), the density
//! functions and RandomState (density.rs), NoiseChunk with the aquifer and the ore veins (chunk.rs), and the biome sources (biome.rs). The
//! data (noises, density functions, noise settings, biome parameter lists) is data/wg-1.21.1.json, made by gen_wg.py from the server jar.
// UNIT surface/carvers/features/structures: the later stages take a chunk from `WorldGen::generate` (the NOISE stage's blocks and biomes).
pub mod biome;
pub mod carver;
pub mod chunk;
pub mod density;
pub mod feature;
pub mod fx;
pub mod gcache;
pub mod noise;
pub mod rand;
pub mod structure;
pub mod surface;
#[cfg(test)]
mod e2_bench;
#[cfg(test)]
mod e6_bench;
#[cfg(test)]
mod e6_tests;
#[cfg(test)]
mod e7_tests;
#[cfg(test)]
mod wg1_tests;
#[cfg(test)]
mod wg2_tests;
#[cfg(test)]
mod wg3a_tests;
#[cfg(test)]
mod wg3b_tests;
#[cfg(test)]
mod wg7_tests;

use crate::json::J;
pub use chunk::{Adapt, Beard, NoiseChunk, NoiseOut};
pub use density::RandomState;

const RAW: &str = include_str!("../../data/wg-1.21.1.json");
/// The world generation data (data/wg-1.21.1.json), parsed once.
pub fn data() -> &'static J {
    static D: std::sync::OnceLock<J> = std::sync::OnceLock::new();
    D.get_or_init(|| crate::json::parse(RAW).unwrap_or(J::Null))
}

/// A dimension's generator: its RandomState (from the noise settings and the seed), its biome source, its level height.
#[derive(Debug)]
pub struct WorldGen {
    pub dim: String, pub rs: RandomState, pub biomes: biome::Source, pub level_min_y: i32, pub level_height: i32,
    /// Unit W2: the surface system with the settings' surface rule, and the configured carvers.
    pub surface: surface::SurfaceSystem, pub carvers: carver::Carvers,
    /// Unit E2: recorded BIOMES fills of recent chunks (`biome::Recorded`), for the neighbours' grids the surface's BiomeManager reads.
    pub grids: std::cell::RefCell<GridCache>,
    /// Unit W9: FlatLevelSource in place of the noise (None: noise).
    pub flat: Option<Flat>,
}
/// Unit W9: a FlatLevelSource with structure overrides: its layers as one state per y from the level's bottom (getLayers), its biome
/// (FixedBiomeSource), the structure sets it generates (structure_overrides) and its sea level (-63).
#[derive(Debug, Clone)]
pub struct Flat { pub column: Vec<String>, pub biome: String, pub sets: Vec<String> }
/// Recorded BIOMES fills by chunk, the oldest dropped beyond `GridCache::CAP` (a dropped one is filled again when asked for).
#[derive(Debug, Default)]
pub struct GridCache { map: std::collections::HashMap<(i32, i32), std::rc::Rc<biome::Recorded>>, order: std::collections::VecDeque<(i32, i32)>, pub index: Vec<usize> }
impl GridCache {
    const CAP: usize = 128;
    pub fn get(&self, c: (i32, i32)) -> Option<std::rc::Rc<biome::Recorded>> { self.map.get(&c).cloned() }
    pub fn put(&mut self, c: (i32, i32), r: biome::Recorded) {
        if self.map.insert(c, std::rc::Rc::new(r)).is_some() { return; }
        self.order.push_back(c);
        while self.order.len() > Self::CAP { if let Some(o) = self.order.pop_front() { self.map.remove(&o); } }
    }
}
/// The chunk statuses the library generates up to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Status { Noise, Surface, Carvers }
impl WorldGen {
    /// The generator of `dim` ("minecraft:overworld", "minecraft:the_nether", "minecraft:the_end") for a world seed, with the default
    /// noise settings of the dimension (`settings` overrides them, e.g. "minecraft:large_biomes" or "minecraft:amplified").
    pub fn new(seed: i64, dim: &str, settings: Option<&str>) -> Result<WorldGen, String> {
        let (def, min_y, h) = match dim {
            "minecraft:the_nether" => ("minecraft:nether", 0, 256),
            "minecraft:the_end" => ("minecraft:end", 0, 256),
            _ => ("minecraft:overworld", -64, 384),
        };
        let sid = settings.unwrap_or(def);
        let rs = RandomState::new(data(), sid, seed)?;
        let biomes = biome::Source::for_dimension(data(), dim);
        let surface = surface::SurfaceSystem::new(&rs, min_y, h, sid)?;
        let carvers = carver::Carvers::new(&biomes, surface.min_gen_y, surface.gen_depth)?;
        let grids = std::cell::RefCell::new(GridCache { index: biome::fill_order(min_y, h), ..Default::default() });
        Ok(WorldGen { dim: dim.to_string(), rs, biomes, level_min_y: min_y, level_height: h, surface, carvers, grids, flat: None })
    }
    /// The NoiseChunk of chunk (cx, cz) (NoiseChunk.forChunk) with the Beardifier's inputs of its structures.
    pub fn noise_chunk(&self, cx: i32, cz: i32, beard: Beard) -> NoiseChunk<'_> {
        NoiseChunk::new(16 / self.rs.settings.cell_width, &self.rs, cx << 4, cz << 4, beard)
    }
    /// Chunk (cx, cz) through BIOMES and NOISE (one NoiseChunk for both, as ChunkAccess.getOrCreateNoiseChunk): the blocks and the quart
    /// biome grid (index (qy * 4 + qz) * 4 + qx, qy from the level's bottom).
    pub fn generate(&self, cx: i32, cz: i32, beard: Beard) -> (NoiseOut, Vec<String>) {
        let mut nc = self.noise_chunk(cx, cz, beard);
        let b = self.fill_biomes(&mut nc, cx, cz);
        let out = nc.fill(self.level_min_y, self.level_height);
        (out, b)
    }
    /// Chunk (cx, cz) through BIOMES, NOISE and, up to `status`, SURFACE and CARVERS (unit W2), on one NoiseChunk as ProtoChunk keeps it.
    pub fn generate_to(&self, cx: i32, cz: i32, beard: Beard, status: Status) -> surface::Proto {
        let mut nc = self.noise_chunk(cx, cz, beard);
        let b = self.fill_biomes(&mut nc, cx, cz);
        let out = nc.fill(self.level_min_y, self.level_height);
        let mut p = surface::Proto::from_noise(cx, cz, &out, b);
        if status >= Status::Surface { self.surface.build_surface(self, &mut nc, &mut p); }
        if status >= Status::Carvers { carver::apply_carvers(self, &mut nc, &mut p); }
        p
    }
    /// Unit W3a: chunk (cx, cz) through CARVERS with its AIR carving mask (the features stage's carving_mask placement reads it).
    pub fn generate_carved(&self, cx: i32, cz: i32, beard: Beard) -> (surface::Proto, Vec<bool>) { let (p, m, _) = self.generate_carved_post(cx, cz, beard); (p, m) }
    /// Unit W9: the overworld generator turned into FlatLevelSource (`flat`): the noise router stays for the random state only.
    pub fn new_flat(seed: i64, flat: Flat) -> Result<WorldGen, String> {
        let mut g = WorldGen::new(seed, "minecraft:overworld", None)?;
        g.flat = Some(flat);
        Ok(g)
    }
    /// Unit W6: `generate_carved` with the postprocessing marks NOISE and CARVERS made (block positions, in call order).
    pub fn generate_carved_post(&self, cx: i32, cz: i32, beard: Beard) -> (surface::Proto, Vec<bool>, Vec<(i32, i32, i32)>) {
        if let Some(f) = &self.flat {
            // FlatLevelSource.fillFromNoise (the layers in every column; no beards), no surface, applyCarvers does nothing
            let mut palette: Vec<String> = vec!["minecraft:air".into()];
            let mut col: Vec<u8> = vec![];
            for y in 0..self.level_height as usize {
                let st = f.column.get(y).cloned().unwrap_or_else(|| "minecraft:air".into());
                let k = palette.iter().position(|p| *p == st).unwrap_or_else(|| { palette.push(st); palette.len() - 1 });
                col.push(k as u8);
            }
            let mut blocks = vec![0u8; self.level_height as usize * 256];
            for (y, &k) in col.iter().enumerate() { for i in 0..256 { blocks[y * 256 + i] = k; } }
            let out = NoiseOut { min_y: self.level_min_y, height: self.level_height, palette, blocks };
            let b = vec![f.biome.clone(); (self.level_height as usize / 4) * 16];
            let p = surface::Proto::from_noise(cx, cz, &out, b);
            return (p, vec![false; self.level_height as usize * 256], vec![]);
        }
        let mut nc = self.noise_chunk(cx, cz, beard);
        let b = self.fill_biomes(&mut nc, cx, cz);
        let out = nc.fill(self.level_min_y, self.level_height);
        let mut p = surface::Proto::from_noise(cx, cz, &out, b);
        self.surface.build_surface(self, &mut nc, &mut p);
        let mask = carver::apply_carvers(self, &mut nc, &mut p);
        let post = std::mem::take(&mut nc.post);
        (p, mask, post)
    }
    /// BIOMES of chunk (cx, cz) on its NoiseChunk (biome::fill_biomes), the fill recorded for the neighbours' surface (`grid_of`).
    pub fn fill_biomes(&self, nc: &mut NoiseChunk, cx: i32, cz: i32) -> Vec<String> {
        // unit E5: a neighbour's surface already recorded this chunk's fill: replayed (the same names and RTree last result; exact while
        // every Cache2D ignores y, see NoiseChunk::cache2d_y_free)
        let rec = self.grids.borrow().get((cx, cz));
        if let Some(r) = rec { if nc.cache2d_y_free() { let g = self.grids.borrow(); if let Some(b) = r.replay_names(&self.biomes, &g.index) { return b; } } }
        let mut rec = biome::Recorded::default();
        let b = biome::fill_biomes_rec(&self.biomes, nc, cx, cz, self.level_min_y, self.level_height, Some(&mut rec));
        self.grids.borrow_mut().put((cx, cz), rec);
        b
    }
    /// The biome ids of chunk (cx, cz)'s BIOMES grid as its own NoiseChunk fills them now (the climate RTree's last result as such a fill
    /// leaves it): the recorded fill replayed, else filled on a new NoiseChunk.
    pub fn grid_of(&self, cx: i32, cz: i32) -> Vec<u16> {
        let rec = self.grids.borrow().get((cx, cz));
        if let Some(r) = rec { let g = self.grids.borrow(); return r.replay(&self.biomes, &g.index); }
        let mut nc = self.noise_chunk(cx, cz, Beard::default());
        self.fill_biomes(&mut nc, cx, cz).iter().map(|s| surface::biome_id(s)).collect()
    }
    /// The six climate values at a quart (Climate.Sampler.sample on RandomState.sampler(): the router without its caches).
    pub fn climate(&self, qx: i32, qy: i32, qz: i32) -> [i64; 6] {
        let r = &self.rs.router;
        let ids = [r.temperature, r.vegetation, r.continents, r.erosion, r.depth, r.ridges];
        ids.map(|id| biome::quantize(self.rs.g.point(id, qx << 2, qy << 2, qz << 2) as f32))
    }
    /// BiomeSource.getNoiseBiome(qx, qy, qz, randomState.sampler()).
    pub fn biome_at(&self, qx: i32, qy: i32, qz: i32) -> String {
        if let Some(f) = &self.flat { return f.biome.clone(); }
        let r = &self.rs.router;
        let ids = [r.temperature, r.vegetation, r.continents, r.erosion, r.depth, r.ridges];
        self.biomes.noise_biome(&ids, &mut |id, x, y, z| self.rs.g.point(id, x, y, z), qx, qy, qz)
    }
    /// NoiseBasedChunkGenerator.getBaseHeight with the opaque or the motion-blocking predicate given as `stop` (no structures).
    pub fn base_height(&self, x: i32, z: i32, stop: &dyn Fn(&str) -> bool) -> i32 {
        // FlatLevelSource.getBaseHeight: the highest layer the heightmap's predicate stops at, + 1
        if let Some(f) = &self.flat { return (0..f.column.len().min(self.level_height as usize)).rev().find(|&k| stop(&f.column[k])).map_or(self.level_min_y, |k| self.level_min_y + k as i32 + 1); }
        let w = self.rs.settings.cell_width;
        let mut nc = NoiseChunk::new(1, &self.rs, x.div_euclid(w) * w, z.div_euclid(w) * w, Beard::default());
        nc.column(x, z, stop).0.unwrap_or(self.level_min_y)
    }
}

//! The chunks of the features stage and WorldGenRegion (unit W3a): ProtoChunks at CARVERS or FEATURES with their heightmaps (the two
//! worldgen ones frozen at CARVERS, the four final ones primed lazily as ChunkAccess.getHeight / ProtoChunk.setBlockState prime them and
//! then kept by Heightmap.update), the carving mask, the postprocessing marks; the region around the chunk being decorated (writes
//! outside its 3 x 3 refused as WorldGenRegion.ensureCanWrite refuses them) and its biome manager over the chunks' BIOMES grids.
use super::bs::{bs, S, F_AIR, F_LEAVES, F_MOTION, F_WATER, F_LAVA};
use crate::wg::surface::{biome_id, fiddled_distance, Proto};
use crate::wg::WorldGen;

/// Heightmap.Types in their enum order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hm { WorldSurfaceWg, WorldSurface, OceanFloorWg, OceanFloor, MotionBlocking, MotionBlockingNoLeaves }
impl Hm {
    pub fn parse(s: &str) -> Option<Hm> {
        Some(match s {
            "WORLD_SURFACE_WG" => Hm::WorldSurfaceWg, "WORLD_SURFACE" => Hm::WorldSurface, "OCEAN_FLOOR_WG" => Hm::OceanFloorWg,
            "OCEAN_FLOOR" => Hm::OceanFloor, "MOTION_BLOCKING" => Hm::MotionBlocking, "MOTION_BLOCKING_NO_LEAVES" => Hm::MotionBlockingNoLeaves,
            _ => return None,
        })
    }
    pub fn name(self) -> &'static str {
        match self { Hm::WorldSurfaceWg => "WORLD_SURFACE_WG", Hm::WorldSurface => "WORLD_SURFACE", Hm::OceanFloorWg => "OCEAN_FLOOR_WG",
            Hm::OceanFloor => "OCEAN_FLOOR", Hm::MotionBlocking => "MOTION_BLOCKING", Hm::MotionBlockingNoLeaves => "MOTION_BLOCKING_NO_LEAVES" }
    }
    /// The heightmap's isOpaque predicate.
    pub fn opaque(self, s: S) -> bool {
        let f = bs().flags(s);
        match self {
            Hm::WorldSurfaceWg | Hm::WorldSurface => f & F_AIR == 0,
            Hm::OceanFloorWg | Hm::OceanFloor => f & F_MOTION != 0,
            Hm::MotionBlocking => f & (F_MOTION | F_WATER | F_LAVA) != 0,
            Hm::MotionBlockingNoLeaves => f & (F_MOTION | F_WATER | F_LAVA) != 0 && f & F_LEAVES == 0,
        }
    }
    fn slot(self) -> usize { match self { Hm::WorldSurfaceWg => 0, Hm::OceanFloorWg => 1, Hm::WorldSurface => 2, Hm::OceanFloor => 3, Hm::MotionBlocking => 4, Hm::MotionBlockingNoLeaves => 5 } }
    pub const FINAL: [Hm; 4] = [Hm::MotionBlocking, Hm::MotionBlockingNoLeaves, Hm::OceanFloor, Hm::WorldSurface];
}

/// A chunk at CARVERS or FEATURES.
#[derive(Clone, Debug)]
pub struct FChunk {
    pub cx: i32, pub cz: i32, pub min_y: i32, pub height: i32,
    /// index ((y - min_y) * 16 + z) * 16 + x
    pub blocks: Vec<S>,
    /// the BIOMES quart grid, index (qy * 4 + qz) * 4 + qx
    pub biomes: Vec<u16>,
    /// heightmaps by Hm::slot: first available y (getFirstAvailable); None = not primed yet
    hm: [Option<Vec<i32>>; 6],
    /// the AIR carving mask of CARVERS (index ((y - min_y) * 16 + z) * 16 + x... as CarvingMask: x | z << 4 | (y - min) << 8)
    pub carving: Vec<bool>,
    /// ProtoChunk.markPosForPostprocessing, in call order with repeats (its ShortLists; unit W6 reads them per section in this order)
    pub post: Vec<(i32, i32, i32)>,
    /// ProtoChunkTicks of the fluids: WorldGenRegion.scheduleTick(pos, fluid, 0) during generation (SpringFeature, GeodeFeature's cracks,
    /// StructurePiece.placeBlock), as SavedTick with delay 0, once per (position, fluid) in call order; LevelChunkTicks.unpack schedules
    /// them when the chunk starts ticking (unit r5fluid). Fluid index: 0 water, 1 flowing_water, 2 lava, 3 flowing_lava.
    pub fluid_ticks: Vec<((i32, i32, i32), u8)>,
    pub decorated: bool,
}
impl FChunk {
    /// The chunk after CARVERS (unit W2) with its carving mask; the worldgen heightmaps primed from its blocks (they equal what the earlier
    /// stages kept by Heightmap.update).
    pub fn from_proto(p: &Proto, carving: Vec<bool>) -> FChunk {
        let b = bs();
        let map: Vec<S> = p.palette.iter().map(|s| b.from_str(s).unwrap_or(b.air)).collect();
        let blocks = p.blocks.iter().map(|&i| map.get(i as usize).copied().unwrap_or(b.air)).collect();
        let mut c = FChunk { cx: p.cx, cz: p.cz, min_y: p.min_y, height: p.height, blocks, biomes: p.biomes.iter().map(|s| biome_id(s)).collect(),
            hm: [None, None, None, None, None, None], carving, post: vec![], fluid_ticks: vec![], decorated: false };
        c.prime(&[Hm::WorldSurfaceWg, Hm::OceanFloorWg]);
        c
    }
    /// Unit speed (wg/gcache.rs): a chunk at CARVERS from its stored parts, nothing primed (the caller primes as `from_proto` does).
    pub fn from_parts(cx: i32, cz: i32, min_y: i32, height: i32, blocks: Vec<S>, biomes: Vec<u16>, carving: Vec<bool>) -> FChunk {
        FChunk { cx, cz, min_y, height, blocks, biomes, hm: [None, None, None, None, None, None], carving, post: vec![], fluid_ticks: vec![], decorated: false }
    }
    /// Unit DT2: a decorated chunk over the rows min_y .. min_y + height filled with `fill`, no heightmaps primed yet (a window of the live
    /// level that a feature is placed into: grow.rs).
    pub fn window(cx: i32, cz: i32, min_y: i32, height: i32, fill: S) -> FChunk {
        FChunk { cx, cz, min_y, height, blocks: vec![fill; (height.max(0) * 256) as usize], biomes: vec![], hm: [None, None, None, None, None, None], carving: vec![], post: vec![], fluid_ticks: vec![], decorated: true }
    }
    fn idx(&self, x: i32, y: i32, z: i32) -> Option<usize> {
        if y < self.min_y || y >= self.min_y + self.height { return None; }
        Some((((y - self.min_y) * 16 + (z & 15)) * 16 + (x & 15)) as usize)
    }
    pub fn get(&self, x: i32, y: i32, z: i32) -> S { match self.idx(x, y, z) { Some(i) => self.blocks[i], None => bs().void_air } }
    /// Heightmap.primeHeightmaps: from the top down, the first block that is not AIR and passes each predicate (a column without one
    /// keeps its value).
    pub fn prime(&mut self, types: &[Hm]) {
        let air = bs().air;
        for t in types { if self.hm[t.slot()].is_none() { self.hm[t.slot()] = Some(vec![self.min_y; 256]); } }
        for x in 0..16 { for z in 0..16 {
            let mut left: Vec<Hm> = types.to_vec();
            let mut y = self.min_y + self.height - 1;
            while y >= self.min_y && !left.is_empty() {
                let s = self.get(x, y, z);
                if s != air {
                    let mut k = 0;
                    while k < left.len() {
                        if left[k].opaque(s) {
                            if let Some(h) = self.hm[left[k].slot()].as_mut() { h[(z * 16 + x) as usize] = y + 1; }
                            left.remove(k);
                        } else { k += 1; }
                    }
                }
                y -= 1;
            }
        } }
    }
    /// ChunkAccess.getHeight(type, x, z) + 1 (getFirstAvailable), priming the heightmap when missing.
    pub fn first_available(&mut self, t: Hm, x: i32, z: i32) -> i32 {
        if self.hm[t.slot()].is_none() { self.prime(&[t]); }
        self.hm[t.slot()].as_ref().map_or(self.min_y, |h| h[((z & 15) * 16 + (x & 15)) as usize])
    }
    pub fn heightmap(&mut self, t: Hm) -> Vec<i32> {
        if self.hm[t.slot()].is_none() { self.prime(&[t]); }
        self.hm[t.slot()].clone().unwrap_or_default()
    }
    /// Unit W6 (saving a proto chunk): a heightmap as kept (None when not primed), and one read back.
    pub fn hm_kept(&self, t: Hm) -> Option<&Vec<i32>> { self.hm[t.slot()].as_ref() }
    pub fn set_hm(&mut self, t: Hm, v: Vec<i32>) { if v.len() == 256 { self.hm[t.slot()] = Some(v); } }
    /// LevelChunkSection.setBlockState only (BulkSectionAccess writers such as OreFeature): no heightmap update.
    pub fn set_raw(&mut self, x: i32, y: i32, z: i32, s: S) { if let Some(i) = self.idx(x, y, z) { self.blocks[i] = s; } }
    /// ProtoChunk.setBlockState at CARVERS or FEATURES (heightmapsAfter = the final heightmaps: primed when missing, then
    /// Heightmap.update). Returns false outside the build height (vanilla answers void_air there).
    pub fn set(&mut self, x: i32, y: i32, z: i32, s: S) -> bool {
        let Some(i) = self.idx(x, y, z) else { return false };
        let b = bs();
        if s == b.air {
            let base = i / 4096 * 4096;
            if self.blocks[base..base + 4096].iter().all(|&v| b.air(v)) { return true; }
        }
        self.blocks[i] = s;
        let missing: Vec<Hm> = Hm::FINAL.iter().copied().filter(|t| self.hm[t.slot()].is_none()).collect();
        if !missing.is_empty() { self.prime(&missing); }
        for t in Hm::FINAL { self.update(t, x & 15, y, z & 15, s); }
        true
    }
    /// Heightmap.update.
    fn update(&mut self, t: Hm, x: i32, y: i32, z: i32, s: S) {
        let hi = (z * 16 + x) as usize;
        let Some(l) = self.hm[t.slot()].as_ref().map(|h| h[hi]) else { return };
        if y <= l - 2 { return; }
        if t.opaque(s) {
            if y >= l { if let Some(h) = self.hm[t.slot()].as_mut() { h[hi] = y + 1; } }
        } else if l - 1 == y {
            let mut m = y - 1;
            let mut v = self.min_y;
            while m >= self.min_y { if t.opaque(self.get(x, m, z)) { v = m + 1; break; } m -= 1; }
            if let Some(h) = self.hm[t.slot()].as_mut() { h[hi] = v; }
        }
    }
    pub fn mark_post(&mut self, x: i32, y: i32, z: i32) { if y >= self.min_y && y < self.min_y + self.height { self.post.push((x, y, z)); } }
}

/// FluidState.getType of a block state as the server's fluid index (0 water, 1 flowing_water, 2 lava, 3 flowing_lava; waterlogged and
/// always-water blocks hold a water source); None without a fluid.
pub fn fluid_type(s: S) -> Option<u8> {
    let b = bs();
    let flowing = !b.source(s) as u8;
    if b.water(s) { Some(flowing) } else if b.lava(s) { Some(2 + flowing) } else { None }
}

/// The chunks of a world being decorated, and WorldGenRegion around `center`.
pub struct World<'a> {
    pub wg: &'a WorldGen,
    pub chunks: crate::wg::fx::FxMap<(i32, i32), FChunk>,
    pub center: (i32, i32),
    biome_seed: i64,
    src_cache: crate::wg::fx::FxMap<(i32, i32, i32), u16>,
    /// writes refused by ensureCanWrite (vanilla logs them)
    pub refused: u64,
    /// Unit DT2: every accepted write in order, when Some (a feature placed on the live level replays them: grow.rs).
    pub log: Option<Vec<((i32, i32, i32), S)>>,
    /// Unit DT2: the faces StructureTemplate.updateShapeAtEdge visits (cell, Direction index), when Some (tree.rs; grow.rs replays them).
    pub faces: Option<Vec<((i32, i32, i32), usize)>>,
    /// Unit W8: the block entities features set (RandomizableContainer.setBlockEntityLootTable, SpawnerBlockEntity.setEntityId), in order
    pub bes: Vec<([i32; 3], crate::nbt::N)>,
}
impl<'a> World<'a> {
    pub fn new(wg: &'a WorldGen) -> World<'a> {
        World { wg, chunks: Default::default(), center: (0, 0), biome_seed: crate::rsupport::obfuscate_seed(wg.rs.seed), src_cache: Default::default(), refused: 0, log: None, faces: None, bes: vec![] }
    }
    pub fn min_y(&self) -> i32 { self.wg.level_min_y }
    pub fn max_y(&self) -> i32 { self.wg.level_min_y + self.wg.level_height }
    pub fn outside(&self, y: i32) -> bool { y < self.min_y() || y >= self.max_y() }
    pub fn get(&self, p: (i32, i32, i32)) -> S {
        match self.chunks.get(&(p.0 >> 4, p.2 >> 4)) { Some(c) => c.get(p.0, p.1, p.2), None => bs().void_air }
    }
    pub fn chunk_mut(&mut self, x: i32, z: i32) -> Option<&mut FChunk> { self.chunks.get_mut(&(x >> 4, z >> 4)) }
    /// WorldGenRegion.ensureCanWrite (blockStateWriteRadius 1 of the FEATURES step).
    pub fn can_write(&self, p: (i32, i32, i32)) -> bool { ((p.0 >> 4) - self.center.0).abs() <= 1 && ((p.2 >> 4) - self.center.1).abs() <= 1 }
    /// WorldGenRegion.setBlock: refused outside the 3 x 3; ProtoChunk.setBlockState; the postprocessing mark of hasPostProcess states.
    pub fn set(&mut self, p: (i32, i32, i32), s: S) -> bool {
        if !self.can_write(p) { self.refused += 1; return false; }
        let pp = bs().post_process(s);
        let Some(c) = self.chunks.get_mut(&(p.0 >> 4, p.2 >> 4)) else { return false };
        c.set(p.0, p.1, p.2, s);
        if let Some(l) = self.log.as_mut() { l.push((p, s)); }
        if pp && p.1 >= c.min_y && p.1 < c.min_y + c.height { c.mark_post(p.0, p.1, p.2); }
        true
    }
    /// A LevelChunkSection write (BulkSectionAccess): no heightmaps, no marks.
    pub fn set_raw(&mut self, p: (i32, i32, i32), s: S) { if let Some(c) = self.chunks.get_mut(&(p.0 >> 4, p.2 >> 4)) { c.set_raw(p.0, p.1, p.2, s); } }
    pub fn mark_post(&mut self, p: (i32, i32, i32)) { if let Some(c) = self.chunks.get_mut(&(p.0 >> 4, p.2 >> 4)) { c.mark_post(p.0, p.1, p.2); } }
    /// LevelAccessor.scheduleTick(pos, state.getFluidState().getType(), 0) through WorldGenTickAccess: into the ProtoChunkTicks of the chunk
    /// holding `p` (no write-radius check), dropped when that (position, fluid) waits already; nothing for a state without a fluid.
    pub fn schedule_fluid(&mut self, p: (i32, i32, i32), s: S) {
        let Some(ty) = fluid_type(s) else { return };
        if let Some(c) = self.chunks.get_mut(&(p.0 >> 4, p.2 >> 4)) { if !c.fluid_ticks.contains(&(p, ty)) { c.fluid_ticks.push((p, ty)); } }
    }
    /// WorldGenRegion.getHeight(type, x, z): the chunk's getHeight + 1.
    pub fn height(&mut self, t: Hm, x: i32, z: i32) -> i32 {
        let min = self.min_y();
        match self.chunks.get_mut(&(x >> 4, z >> 4)) { Some(c) => c.first_available(t, x, z), None => min }
    }
    pub fn is_empty(&self, p: (i32, i32, i32)) -> bool { bs().air(self.get(p)) }
    /// LevelReader.getNoiseBiome: the chunk's BIOMES grid (quart y clamped to the chunk) or, without the chunk, the biome source.
    pub fn noise_biome(&mut self, i: i32, j: i32, k: i32) -> u16 {
        if let Some(c) = self.chunks.get(&(i >> 2, k >> 2)) {
            let lo = c.min_y >> 2;
            let jj = j.clamp(lo, lo + (c.height >> 2) - 1);
            return c.biomes.get((((jj - lo) * 4 + (k & 3)) * 4 + (i & 3)) as usize).copied().unwrap_or(u16::MAX);
        }
        if let Some(&b) = self.src_cache.get(&(i, j, k)) { return b; }
        let b = biome_id(&self.wg.biome_at(i, j, k));
        self.src_cache.insert((i, j, k), b);
        b
    }
    /// BiomeManager.getBiome(pos).
    pub fn biome(&mut self, x: i32, y: i32, z: i32) -> u16 {
        let (i, j, k) = (x - 2, y - 2, z - 2);
        let (l, m, n) = (i >> 2, j >> 2, k >> 2);
        let (d, e, f) = ((i & 3) as f64 / 4.0, (j & 3) as f64 / 4.0, (k & 3) as f64 / 4.0);
        let mut o = 0;
        let mut g = f64::INFINITY;
        for p in 0..8 {
            let (bl, bl2, bl3) = (p & 4 == 0, p & 2 == 0, p & 1 == 0);
            let v = fiddled_distance(self.biome_seed, if bl { l } else { l + 1 }, if bl2 { m } else { m + 1 }, if bl3 { n } else { n + 1 },
                if bl { d } else { d - 1.0 }, if bl2 { e } else { e - 1.0 }, if bl3 { f } else { f - 1.0 });
            if g > v { o = p; g = v; }
        }
        self.noise_biome(if o & 4 == 0 { l } else { l + 1 }, if o & 2 == 0 { m } else { m + 1 }, if o & 1 == 0 { n } else { n + 1 })
    }
}

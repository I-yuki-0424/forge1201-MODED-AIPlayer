//! The light engine of vanilla 1.21.1 (net.minecraft.world.level.lighting): LevelLightEngine with its BlockLightEngine and SkyLightEngine,
//! LightEngine's two FIFO queues of (position, QueueEntry) and its propagation (opacity max(1, getLightBlock), the face occlusion of
//! LightEngine.shapeOccludes from the game's own shapes), the per-section DataLayer storage of LayerLightSectionStorage (section states with
//! their neighbour counts, layers created and removed with them, queued data from region files, SkyLightSectionStorage's top sections and
//! its reads through empty sections), and the chunks' ChunkSkyLightSources. Every function names the vanilla class:method it follows.
//!
//! Timing (ThreadedLevelLightEngine): LevelChunk.setBlockState updates the section status and the column's sky sources at once and queues
//! checkBlock; the queue runs (`run`) between ticks, where the server polls tryScheduleUpdate, so reads during a tick see the light of the
//! previous one, as the server's visible section map does. The test server runs it at the start of each level tick (level.rs).
//!
//! The world is the tile (its loaded chunks): a chunk outside it or missing is LightChunkGetter's null chunk (bedrock to the engine, no sky
//! sources, no sections). Initial light: a chunk saved with isLightOn takes its SkyLight / BlockLight arrays from the region file
//! (ChunkSerializer.read -> queueSectionData, initializeLight); any other chunk is lit as ChunkStatus LIGHT does (propagateLightSources).
//!
//! Not modelled: the order of LightEngine.blockNodesToCheck (a LongOpenHashSet: here insertion order; results do not depend on it), the
//! client light packets (the front ends send none), chunk unloading.
use crate::sim::Sim;
use crate::tile::{MINY, SECS};
use std::collections::{HashMap, HashSet, VecDeque};

pub type P = [i32; 3];
/// Saved light per chunk (x, z): its sections' (y, SkyLight, BlockLight).
pub type Disk = HashMap<(i32, i32), Vec<(i32, Option<Layer>, Option<Layer>)>>;
/// Light sections of a column: the build height's sections plus one below and one above (LevelLightEngine.LIGHT_SECTION_PADDING).
const LSECS: i32 = SECS as i32 + 2;
const MIN_LSEC: i32 = (MINY >> 4) - 1;
/// ChunkSkyLightSources.minY (getMinBuildHeight - 1).
const SRC_MIN_Y: i32 = MINY - 1;
/// Direction.values(): DOWN, UP, NORTH, SOUTH, WEST, EAST.
const DIRS: [P; 6] = [[0, -1, 0], [0, 1, 0], [0, 0, -1], [0, 0, 1], [-1, 0, 0], [1, 0, 0]];
const fn opp(d: usize) -> usize { d ^ 1 }

/// LightEngine.QueueEntry: level in bits 0-3, one direction bit each at 4-9, FLAG_FROM_EMPTY_SHAPE 1024, FLAG_INCREASE_FROM_EMISSION 2048.
mod qe {
    pub const ALL: u64 = 1008;
    pub fn with_level(l: u64, i: i32) -> u64 { l & !15 | (i as u64 & 15) }
    pub fn dir(d: usize) -> u64 { 1 << (d + 4) }
    pub fn decrease_skip_one(i: i32, d: usize) -> u64 { with_level(ALL & !dir(d), i) }
    pub fn decrease_all(i: i32) -> u64 { with_level(ALL, i) }
    pub fn increase_from_emission(i: i32, empty: bool) -> u64 { with_level(ALL | 2048 | if empty { 1024 } else { 0 }, i) }
    pub fn increase_skip_one(i: i32, empty: bool, d: usize) -> u64 { with_level(ALL & !dir(d) | if empty { 1024 } else { 0 }, i) }
    pub fn increase_only_one(i: i32, empty: bool, d: usize) -> u64 { with_level(dir(d) | if empty { 1024 } else { 0 }, i) }
    pub fn level(m: u64) -> i32 { (m & 15) as i32 }
    pub fn from_empty(m: u64) -> bool { m & 1024 != 0 }
    pub fn from_emission(m: u64) -> bool { m & 2048 != 0 }
    pub fn goes(m: u64, d: usize) -> bool { m & dir(d) != 0 }
}
/// LightEngine.PULL_LIGHT_IN_ENTRY.
const PULL: u64 = 1008 | 1;
/// SkyLightEngine's REMOVE_TOP_SKY_SOURCE_ENTRY, REMOVE_SKY_SOURCE_ENTRY, ADD_SKY_SOURCE_ENTRY.
const REMOVE_TOP: u64 = 1008 | 15;
const REMOVE_SRC: u64 = (1008 & !(1 << 5)) | 15;
const ADD_SRC: u64 = (1008 & !(1 << 5)) | 15;

/// DataLayer: 2048 bytes of nibbles (index y << 8 | z << 4 | x), or none yet with a default value.
#[derive(Clone, Debug)]
pub struct Layer { data: Option<Box<[u8; 2048]>>, def: u8 }
impl Layer {
    pub fn new(v: u8) -> Layer { Layer { data: None, def: v } }
    pub fn from_bytes(b: &[u8]) -> Option<Layer> { let a: [u8; 2048] = b.try_into().ok()?; Some(Layer { data: Some(Box::new(a)), def: 0 }) }
    #[inline] fn ix(p: P) -> usize { ((p[1] & 15) << 8 | (p[2] & 15) << 4 | (p[0] & 15)) as usize }
    #[inline] pub fn get_i(&self, i: usize) -> i32 { match &self.data { None => self.def as i32, Some(d) => (d[i >> 1] >> (4 * (i & 1)) & 15) as i32 } }
    #[inline] fn get(&self, p: P) -> i32 { self.get_i(Self::ix(p)) }
    fn set(&mut self, p: P, v: i32) {
        let i = Self::ix(p);
        let def = self.def;
        let d = self.data.get_or_insert_with(|| Box::new([def | def << 4; 2048]));
        let s = 4 * (i & 1);
        d[i >> 1] = d[i >> 1] & !(15 << s) | ((v as u8 & 15) << s);
    }
    fn fill(&mut self, v: u8) { self.def = v; self.data = None; }
    pub fn is_empty(&self) -> bool { self.data.is_none() && self.def == 0 }
    /// The nibbles as region files store them (DataLayer.getData).
    pub fn bytes(&self) -> Vec<u8> { match &self.data { Some(d) => d.to_vec(), None => vec![self.def | self.def << 4; 2048] } }
}

/// One light layer's storage and engine (LayerLightSectionStorage + LightEngine; `sky` selects SkyLightSectionStorage / SkyLightEngine).
#[derive(Default)]
struct Eng {
    sky: bool,
    /// Per light section: SectionState (HAS_DATA_BIT 32, neighbour count in bits 0-4) and its DataLayer.
    states: Vec<u8>, layers: Vec<Option<Layer>>,
    queued: HashMap<usize, Layer>, retain: HashSet<usize>, to_remove: Vec<usize>, inconsistent: bool,
    /// columnsWithSources.
    lit: Vec<bool>,
    /// SkyDataLayerStorageMap: topSections per column (None = the default, currentLowestY) and currentLowestY.
    top: Vec<Option<i32>>, lowest: i32,
    check: Vec<P>, check_set: HashSet<P>,
    dec: VecDeque<(P, u64)>, inc: VecDeque<(P, u64)>,
}

/// The light of the level (LevelLightEngine) and the chunks' ChunkSkyLightSources.
#[derive(Default)]
pub struct Light {
    pub built: bool,
    /// The dimension has no sky light (the nether, the end: LevelLightEngine without a sky engine reads 0; unit U16).
    pub no_sky: bool,
    cx0: i32, cz0: i32, w: i32, h: i32,
    present: Vec<bool>,
    /// Unit W10: the columns of the chunks beyond the window (indexes after the window's `w * h`) and the indexes freed by unloading.
    extra: crate::wg::fx::FxMap<(i32, i32), usize>, free: Vec<usize>,
    /// LevelChunkSection.nonEmptyBlockCount per (column, section index); during the build also whether a section may hold an emitter
    /// (LevelChunkSection.maybeHas).
    non_air: Vec<u32>, emits: Vec<bool>,
    /// ChunkSkyLightSources per column: 256 lowest source y (index x + z * 16), actual values.
    sources: Vec<Vec<i32>>,
    block: Eng, skyl: Eng,
    /// LevelChunk.setBlockState's light tasks waiting for the next run: section status changes and checkBlock, in order.
    tasks: Vec<Task>,
    /// Chunks saved with isLightOn: their light sections from the region file (section y, SkyLight, BlockLight), until the build.
    pub disk: Disk,
}
enum Task { Status(i32, i32, i32, bool), Check(P) }

fn is_air(s: &Sim, id: u16) -> bool { matches!(s.d.block(id).name.as_str(), "air" | "cave_air" | "void_air") }
/// LightEngine.getState: a cell of a chunk the getter has not (or outside the tile) is bedrock.
#[inline] fn state(s: &Sim, l: &Light, p: P) -> u16 {
    if !l.has_chunk(p[0] >> 4, p[2] >> 4) { return BEDROCK; }
    s.blk(p[0], p[1], p[2]).unwrap_or(BEDROCK)
}
/// A stand-in id for LightEngine.getState's bedrock: never a real state (opaque, empty shape, no emission).
const BEDROCK: u16 = u16::MAX;
#[inline] fn light_block(s: &Sim, id: u16) -> i32 { if id == BEDROCK { 15 } else { s.d.fact(id).light_block as i32 } }
#[inline] fn emission_of(s: &Sim, id: u16) -> i32 { if id == BEDROCK { 0 } else { s.d.fact(id).light as i32 } }
/// LightEngine.isEmptyShape: !canOcclude || !useShapeForLightOcclusion.
#[inline] pub fn empty_shape(s: &Sim, id: u16) -> bool { id == BEDROCK || s.d.fact(id).occ == 0 }
/// LightEngine.getOcclusionShape(state, dir) as a face coverage (None = empty).
#[inline] fn face(s: &Sim, id: u16, d: usize) -> Option<&[u64; 4]> { if empty_shape(s, id) { None } else { Some(&s.d.occ[s.d.fact(id).occ as usize][d]) } }
/// Shapes.faceShapeOccludes of the two face shapes (the near one's face `d`, the far one's opposite face).
pub fn face_occludes(s: &Sim, a: u16, b: u16, d: usize) -> bool {
    let (fa, fb) = (face(s, a, d), face(s, b, opp(d)));
    let z = [0u64; 4];
    if fa.is_none() && fb.is_none() { return false; }
    let (fa, fb) = (fa.unwrap_or(&z), fb.unwrap_or(&z));
    (0..4).all(|i| fa[i] | fb[i] == u64::MAX)
}
/// LightEngine.getLightBlockInto(from, to, dir, default): 16 when the merged faces between them cover the face, else `default`
/// (Shapes.mergedFaceOccludes reduces to the face slices).
pub fn light_block_into(s: &Sim, from: u16, to: u16, d: usize, default: i32) -> i32 {
    if empty_shape(s, from) && empty_shape(s, to) { return default; }
    if face_occludes(s, from, to, d) { 16 } else { default }
}
/// LightEngine.hasDifferentLightProperties.
pub fn different_light(s: &Sim, old: u16, new: u16) -> bool {
    if old == new { return false; }
    let (a, b) = (s.d.fact(old), s.d.fact(new));
    a.light_block != b.light_block || a.light != b.light || a.use_shape || b.use_shape
}
/// ChunkSkyLightSources.isEdgeOccluded(upper, lower).
fn edge_occluded(s: &Sim, upper: u16, lower: u16) -> bool { light_block(s, lower) != 0 || face_occludes(s, upper, lower, 0) }
fn src_ext(v: i32) -> i32 { if v == SRC_MIN_Y { i32::MIN } else { v } }

impl Light {
    #[inline] fn col(&self, cx: i32, cz: i32) -> Option<usize> {
        let (x, z) = (cx - self.cx0, cz - self.cz0);
        let c = if x < 0 || z < 0 || x >= self.w || z >= self.h { if self.extra.is_empty() { return None; } *self.extra.get(&(cx, cz))? } else { (z * self.w + x) as usize };
        if self.present[c] { Some(c) } else { None }
    }
    #[inline] fn has_chunk(&self, cx: i32, cz: i32) -> bool { self.col(cx, cz).is_some() }
    /// The light section index of (section x, y, z).
    #[inline] fn sec(&self, cx: i32, sy: i32, cz: i32) -> Option<usize> {
        let c = self.col(cx, cz)?;
        let k = sy.wrapping_sub(MIN_LSEC);
        if (0..LSECS).contains(&k) { Some(c * LSECS as usize + k as usize) } else { None }
    }
    #[inline] fn sec_of(&self, p: P) -> Option<usize> { self.sec(p[0] >> 4, p[1] >> 4, p[2] >> 4) }
    /// ChunkSkyLightSources.getLowestSourceY of the chunk holding (x, z), `default` for a null chunk (SkyLightEngine.getLowestSourceY).
    fn lowest_source(&self, x: i32, z: i32, default: i32) -> i32 {
        match self.col(x >> 4, z >> 4) { None => default, Some(c) => src_ext(self.sources[c][((x & 15) + (z & 15) * 16) as usize]) }
    }

    // ---- LayerLightSectionStorage ----
    fn eng(&mut self, sky: bool) -> &mut Eng { if sky { &mut self.skyl } else { &mut self.block } }
    #[inline] fn storing(&self, e: &Eng, k: Option<usize>) -> bool { k.map_or(false, |k| e.layers[k].is_some()) }
    #[inline] fn stored(e: &Eng, k: usize, p: P) -> i32 { e.layers[k].as_ref().map_or(0, |l| l.get(p)) }
    #[inline] fn set_stored(e: &mut Eng, k: usize, p: P, v: i32) { if let Some(l) = e.layers[k].as_mut() { l.set(p, v); } }
    fn col_of_sec(k: usize) -> usize { k / LSECS as usize }
    fn sy_of_sec(k: usize) -> i32 { (k % LSECS as usize) as i32 + MIN_LSEC }
    /// SkyDataLayerStorageMap.topSections.get (default currentLowestY).
    fn top(e: &Eng, c: usize) -> i32 { e.top[c].unwrap_or(e.lowest) }
    /// SkyLightSectionStorage.hasLightDataAtOrBelow.
    fn data_at_or_below(e: &Eng, sy: i32) -> bool { sy >= e.lowest }
    /// SkyLightSectionStorage.isAboveData.
    fn above_data(e: &Eng, c: usize, sy: i32) -> bool { let t = Self::top(e, c); t == e.lowest || sy >= t }
    /// createDataLayer (LayerLightSectionStorage / SkyLightSectionStorage).
    fn create_layer(&mut self, sky: bool, k: usize) -> Layer {
        let e = self.eng(sky);
        if let Some(q) = e.queued.remove(&k) { return q; }
        if !sky { return Layer::new(0); }
        let c = Self::col_of_sec(k);
        let t = Self::top(e, c);
        let sy = Self::sy_of_sec(k);
        if t != e.lowest && sy < t {
            // the first layer above, its bottom row repeated (repeatFirstLayer)
            let mut m = k + 1;
            while m < (c + 1) * LSECS as usize {
                if let Some(l) = e.layers[m].as_ref() {
                    return match &l.data {
                        None => l.clone(),
                        Some(d) => { let mut a = [0u8; 2048]; for i in 0..16 { a[i * 128..i * 128 + 128].copy_from_slice(&d[..128]); } Layer { data: Some(Box::new(a)), def: 0 } }
                    };
                }
                m += 1;
            }
            Layer::new(15)
        } else if e.lit[c] { Layer::new(15) } else { Layer::new(0) }
    }
    /// SkyLightSectionStorage.onNodeAdded.
    fn node_added(e: &mut Eng, k: usize) {
        if !e.sky { return; }
        let sy = Self::sy_of_sec(k);
        if e.lowest > sy { e.lowest = sy; }
        let c = Self::col_of_sec(k);
        if Self::top(e, c) < sy + 1 { e.top[c] = Some(sy + 1); }
    }
    /// SkyLightSectionStorage.onNodeRemoved.
    fn node_removed(e: &mut Eng, k: usize) {
        if !e.sky { return; }
        let c = Self::col_of_sec(k);
        let mut sy = Self::sy_of_sec(k);
        if Self::top(e, c) != sy + 1 { return; }
        let base = c * LSECS as usize;
        let has = |e: &Eng, sy: i32| { let i = sy - MIN_LSEC; (0..LSECS).contains(&i) && e.layers[base + i as usize].is_some() };
        while !has(e, sy) && Self::data_at_or_below(e, sy) { sy -= 1; }
        if has(e, sy) { e.top[c] = Some(sy + 1); } else { e.top[c] = None; }
    }
    /// putSectionState with initializeSection / removeSection.
    fn put_state(&mut self, sky: bool, k: usize, b: u8) {
        let old = self.eng(sky).states[k];
        if b != 0 {
            self.eng(sky).states[k] = b;
            if old == 0 {
                let e = self.eng(sky);
                if let Some(i) = e.to_remove.iter().position(|&x| x == k) { e.to_remove.remove(i); return; }
                let l = self.create_layer(sky, k);
                let e = self.eng(sky);
                e.layers[k] = Some(l);
                Self::node_added(e, k);
                e.inconsistent = true;
            }
        } else if old != 0 {
            let e = self.eng(sky);
            e.states[k] = 0;
            if !e.to_remove.contains(&k) { e.to_remove.push(k); }
            e.inconsistent = true;
        }
    }
    /// LayerLightSectionStorage.updateSectionStatus (both layers, LevelLightEngine.updateSectionStatus).
    fn section_status(&mut self, cx: i32, sy: i32, cz: i32, empty: bool) {
        for sky in [false, true] {
            let Some(k) = self.sec(cx, sy, cz) else { continue };
            let b = self.eng(sky).states[k];
            let c = if empty { b & !32 } else { b | 32 };
            if b == c { continue; }
            self.put_state(sky, k, c);
            let delta: i32 = if empty { -1 } else { 1 };
            for a in -1..=1 { for bb in -1..=1 { for cc in -1..=1 {
                if a == 0 && bb == 0 && cc == 0 { continue; }
                let Some(n) = self.sec(cx + a, sy + bb, cz + cc) else { continue };
                let d = self.eng(sky).states[n];
                let cnt = (d & 31) as i32 + delta;
                if !(0..=26).contains(&cnt) { continue; }
                self.put_state(sky, n, d & !31 | cnt as u8);
            } } }
        }
    }
    /// LayerLightSectionStorage.markNewInconsistencies.
    fn mark_inconsistencies(&mut self, sky: bool) {
        let e = self.eng(sky);
        if !e.inconsistent { return; }
        e.inconsistent = false;
        let rm = std::mem::take(&mut e.to_remove);
        for &k in &rm {
            let q = e.queued.remove(&k);
            let l = e.layers[k].take();
            if e.retain.contains(&Self::col_of_sec(k)) { if let Some(q) = q { e.queued.insert(k, q); } else if let Some(l) = l { e.queued.insert(k, l); } }
        }
        for &k in &rm { Self::node_removed(e, k); }
        let keys: Vec<usize> = e.queued.keys().copied().filter(|&k| e.layers[k].is_some()).collect();
        for k in keys { let q = e.queued.remove(&k).unwrap_or(Layer::new(0)); e.layers[k] = Some(q); }
    }

    // ---- LightEngine ----
    fn check_node(&mut self, s: &Sim, sky: bool, p: P) {
        if sky { self.sky_check(p) } else { self.block_check(s, p) }
    }
    /// BlockLightEngine.getEmission.
    fn emission(&self, s: &Sim, p: P, id: u16) -> i32 {
        let i = emission_of(s, id);
        if i > 0 && self.col(p[0] >> 4, p[2] >> 4).map_or(false, |c| self.block.lit[c]) { i } else { 0 }
    }
    /// BlockLightEngine.checkNode.
    fn block_check(&mut self, s: &Sim, p: P) {
        let Some(k) = self.sec_of(p).filter(|&k| self.block.layers[k].is_some()) else { return };
        let st = state(s, self, p);
        let i = self.emission(s, p, st);
        let j = Self::stored(&self.block, k, p);
        if i < j { Self::set_stored(&mut self.block, k, p, 0); self.block.dec.push_back((p, qe::decrease_all(j))); } else { self.block.dec.push_back((p, PULL)); }
        if i > 0 { self.block.inc.push_back((p, qe::increase_from_emission(i, empty_shape(s, st)))); }
    }
    /// SkyLightEngine.checkNode.
    fn sky_check(&mut self, p: P) {
        let (x, y, z) = (p[0], p[1], p[2]);
        let lit = self.col(x >> 4, z >> 4).map_or(false, |c| self.skyl.lit[c]);
        let n = if lit { self.lowest_source(x, z, i32::MAX) } else { i32::MAX };
        if n != i32::MAX { self.update_sources_in_column(x, z, n); }
        let Some(k) = self.sec_of(p).filter(|&k| self.skyl.layers[k].is_some()) else { return };
        if y >= n {
            self.skyl.dec.push_back((p, REMOVE_SRC));
            self.skyl.inc.push_back((p, ADD_SRC));
        } else {
            let o = Self::stored(&self.skyl, k, p);
            if o > 0 { Self::set_stored(&mut self.skyl, k, p, 0); self.skyl.dec.push_back((p, qe::decrease_all(o))); } else { self.skyl.dec.push_back((p, PULL)); }
        }
    }
    /// SkyLightEngine.updateSourcesInColumn.
    fn update_sources_in_column(&mut self, x: i32, z: i32, n: i32) {
        let l = self.skyl.lowest.wrapping_shl(4);
        self.remove_sources_below(x, z, n, l);
        self.add_sources_above(x, z, n, l);
    }
    /// SkyLightEngine.removeSourcesBelow.
    fn remove_sources_below(&mut self, x: i32, z: i32, k: i32, l: i32) {
        if k <= l { return; }
        let o = k - 1;
        let mut sy = o >> 4;
        while Self::data_at_or_below(&self.skyl, sy) {
            if let Some(sk) = self.sec(x >> 4, sy, z >> 4).filter(|&sk| self.skyl.layers[sk].is_some()) {
                let q = sy * 16;
                let mut y = (q + 15).min(o);
                while y >= q {
                    let t = [x, y, z];
                    if Self::stored(&self.skyl, sk, t) != 15 { return; }
                    Self::set_stored(&mut self.skyl, sk, t, 0);
                    self.skyl.dec.push_back((t, if y == k - 1 { REMOVE_TOP } else { REMOVE_SRC }));
                    y -= 1;
                }
            }
            sy -= 1;
        }
    }
    /// SkyLightEngine.addSourcesAbove.
    fn add_sources_above(&mut self, x: i32, z: i32, k: i32, l: i32) {
        let o = self.lowest_source(x - 1, z, i32::MIN).max(self.lowest_source(x + 1, z, i32::MIN)).max(self.lowest_source(x, z - 1, i32::MIN).max(self.lowest_source(x, z + 1, i32::MIN)));
        let p = k.max(l);
        let Some(c) = self.col(x >> 4, z >> 4) else { return };
        let mut sy = p >> 4;
        while !Self::above_data(&self.skyl, c, sy) {
            if let Some(sk) = self.sec(x >> 4, sy, z >> 4).filter(|&sk| self.skyl.layers[sk].is_some()) {
                let r = sy * 16;
                for t in r.max(p)..=r + 15 {
                    let u = [x, t, z];
                    if Self::stored(&self.skyl, sk, u) == 15 { return; }
                    Self::set_stored(&mut self.skyl, sk, u, 15);
                    if t < o || t == k { self.skyl.inc.push_back((u, ADD_SRC)); }
                }
            }
            sy += 1;
        }
    }
    /// LightEngine.propagateIncrease of both engines (SkyLightEngine adds propagateFromEmptySections).
    fn propagate_increase(&mut self, s: &Sim, sky: bool, l: P, m: u64, i: i32) {
        let mut from: Option<u16> = None;
        let j = if sky { self.count_empty_below_if_border(l) } else { 0 };
        for d in 0..6 {
            if !qe::goes(m, d) { continue; }
            let n = [l[0] + DIRS[d][0], l[1] + DIRS[d][1], l[2] + DIRS[d][2]];
            let Some(nk) = self.sec_of(n) else { continue };
            let e = if sky { &self.skyl } else { &self.block };
            if e.layers[nk].is_none() { continue; }
            let k = Self::stored(e, nk, n);
            if i - 1 <= k { continue; }
            let st2 = state(s, self, n);
            let p = i - light_block(s, st2).max(1);
            if p <= k { continue; }
            let st1 = *from.get_or_insert_with(|| if qe::from_empty(m) { s.d.air } else { state(s, self, l) });
            if face_occludes(s, st1, st2, d) { continue; }
            let e = self.eng(sky);
            Self::set_stored(e, nk, n, p);
            if p > 1 { e.inc.push_back((n, qe::increase_skip_one(p, empty_shape(s, st2), opp(d)))); }
            if sky { self.from_empty_sections(n, d, p, true, j); }
        }
    }
    /// BlockLightEngine.propagateDecrease / SkyLightEngine.propagateDecrease.
    fn propagate_decrease(&mut self, s: &Sim, sky: bool, l: P, m: u64) {
        let cnt = if sky { self.count_empty_below_if_border(l) } else { 0 };
        let i = qe::level(m);
        for d in 0..6 {
            if !qe::goes(m, d) { continue; }
            let n = [l[0] + DIRS[d][0], l[1] + DIRS[d][1], l[2] + DIRS[d][2]];
            let Some(nk) = self.sec_of(n) else { continue };
            let e = if sky { &self.skyl } else { &self.block };
            if e.layers[nk].is_none() { continue; }
            let j = Self::stored(e, nk, n);
            if j == 0 { continue; }
            if j <= i - 1 {
                if sky {
                    let e = &mut self.skyl;
                    Self::set_stored(e, nk, n, 0);
                    e.dec.push_back((n, qe::decrease_skip_one(j, opp(d))));
                    self.from_empty_sections(n, d, j, false, cnt);
                } else {
                    let st = state(s, self, n);
                    let k = self.emission(s, n, st);
                    let e = &mut self.block;
                    Self::set_stored(e, nk, n, 0);
                    if k < j { e.dec.push_back((n, qe::decrease_skip_one(j, opp(d)))); }
                    if k > 0 { e.inc.push_back((n, qe::increase_from_emission(k, empty_shape(s, st)))); }
                }
            } else {
                self.eng(sky).inc.push_back((n, qe::increase_only_one(j, false, opp(d))));
            }
        }
    }
    /// SkyLightEngine.countEmptySectionsBelowIfAtBorder.
    fn count_empty_below_if_border(&self, l: P) -> i32 {
        if l[1] & 15 != 0 { return 0; }
        let (n, o) = (l[0] & 15, l[2] & 15);
        if n != 0 && n != 15 && o != 0 && o != 15 { return 0; }
        let q = l[1] >> 4;
        let mut s = 0;
        while !self.storing(&self.skyl, self.sec(l[0] >> 4, q - s - 1, l[2] >> 4)) && Self::data_at_or_below(&self.skyl, q - s - 1) { s += 1; }
        s
    }
    /// SkyLightEngine.propagateFromEmptySections.
    fn from_empty_sections(&mut self, l: P, d: usize, i: i32, up: bool, j: i32) {
        if j == 0 { return; }
        let (k, m) = (l[0], l[2]);
        let crossed = match d { 2 => m & 15 == 15, 3 => m & 15 == 0, 4 => k & 15 == 15, 5 => k & 15 == 0, _ => false };
        if !crossed { return; }
        let mut q = (l[1] >> 4) - 1;
        let r = q - j + 1;
        while q >= r {
            if let Some(sk) = self.sec(k >> 4, q, m >> 4).filter(|&sk| self.skyl.layers[sk].is_some()) {
                let base = q * 16;
                for t in (0..16).rev() {
                    let u = [k, base + t, m];
                    if up {
                        Self::set_stored(&mut self.skyl, sk, u, i);
                        if i > 1 { self.skyl.inc.push_back((u, qe::increase_skip_one(i, true, opp(d)))); }
                    } else {
                        Self::set_stored(&mut self.skyl, sk, u, 0);
                        self.skyl.dec.push_back((u, qe::decrease_skip_one(i, opp(d))));
                    }
                }
            }
            q -= 1;
        }
    }
    /// LightEngine.runLightUpdates of one layer.
    fn run_layer(&mut self, s: &Sim, sky: bool) -> usize {
        let e = self.eng(sky);
        let check = std::mem::take(&mut e.check);
        e.check_set.clear();
        for p in check { self.check_node(s, sky, p); }
        let mut n = 0;
        // propagateDecreases
        while let Some((l, m)) = self.eng(sky).dec.pop_front() { n += 1; self.propagate_decrease(s, sky, l, m); }
        // propagateIncreases
        while let Some((l, m)) = self.eng(sky).inc.pop_front() {
            n += 1;
            let Some(k) = self.sec_of(l) else { continue };
            let e = self.eng(sky);
            if e.layers[k].is_none() { continue; }
            let mut j = Self::stored(e, k, l);
            let lv = qe::level(m);
            if qe::from_emission(m) && j < lv { Self::set_stored(e, k, l, lv); j = lv; }
            if j == lv { self.propagate_increase(s, sky, l, m, j); }
        }
        self.mark_inconsistencies(sky);
        n
    }
    /// LevelLightEngine.runLightUpdates: block, then sky.
    fn run_updates(&mut self, s: &Sim) -> usize { self.run_layer(s, false) + self.run_layer(s, true) }
    fn check_block(&mut self, p: P) {
        for e in [&mut self.block, &mut self.skyl] { if e.check_set.insert(p) { e.check.push(p); } }
    }

    // ---- light sources ----
    /// LightEngine.setLightEnabled (SkyLightEngine's override fills empty layers above the highest source with 15).
    fn set_light_enabled(&mut self, c: usize, on: bool) {
        self.block.lit[c] = on;
        self.skyl.lit[c] = on;
        if !on { return; }
        let i = self.sources[c].iter().copied().max().map_or(i32::MIN, src_ext).wrapping_sub(1);
        let j = (i >> 4) + 1;
        let k = Self::top(&self.skyl, c);
        let m = self.skyl.lowest.max(j);
        let mut n = k - 1;
        while n >= m {
            let sk = c * LSECS as usize + (n - MIN_LSEC) as usize;
            if (0..LSECS).contains(&(n - MIN_LSEC)) { if let Some(l) = self.skyl.layers[sk].as_mut() { if l.is_empty() { l.fill(15); } } }
            n -= 1;
        }
    }
    /// BlockLightEngine.propagateLightSources and SkyLightEngine.propagateLightSources of one chunk.
    fn propagate_sources(&mut self, s: &Sim, cx: i32, cz: i32) {
        let Some(c) = self.col(cx, cz) else { return };
        self.block.lit[c] = true;
        // ChunkAccess.findBlockLightSources: sections bottom up, then y, z, x
        for si in 0..SECS as i32 {
            if self.non_air[c * SECS + si as usize] == 0 || !self.emits.get(c * SECS + si as usize).copied().unwrap_or(true) { continue; }
            for y in 0..16 { for z in 0..16 { for x in 0..16 {
                let p = [cx * 16 + x, MINY + si * 16 + y, cz * 16 + z];
                let st = state(s, self, p);
                let i = emission_of(s, st);
                if i != 0 { self.block.inc.push_back((p, qe::increase_from_emission(i, empty_shape(s, st)))); }
            } } }
        }
        self.skyl.lit[c] = true;
        let src = |l: &Light, cx: i32, cz: i32, x: i32, z: i32| -> i32 { match l.col(cx, cz) { Some(c) => src_ext(l.sources[c][(x + z * 16) as usize]), None => i32::MIN } };
        let i = Self::top(&self.skyl, c);
        let j = self.skyl.lowest;
        let (k, m) = (cx * 16, cz * 16);
        let mut n = i - 1;
        while n >= j {
            let Some(sk) = self.sec(cx, n, cz) else { n -= 1; continue };
            if self.skyl.layers[sk].is_some() {
                let p = n * 16;
                let q = p + 15;
                let mut below = false;
                for r in 0..16 { for sx in 0..16 {
                    let t = src(self, cx, cz, sx, r);
                    if t > q { continue; }
                    let u = if r == 0 { src(self, cx, cz - 1, sx, 15) } else { src(self, cx, cz, sx, r - 1) };
                    let v = if r == 15 { src(self, cx, cz + 1, sx, 0) } else { src(self, cx, cz, sx, r + 1) };
                    let w = if sx == 0 { src(self, cx - 1, cz, 15, r) } else { src(self, cx, cz, sx - 1, r) };
                    let x = if sx == 15 { src(self, cx + 1, cz, 0, r) } else { src(self, cx, cz, sx + 1, r) };
                    let y = u.max(v).max(w.max(x));
                    let mut zz = q;
                    while zz >= p.max(t) {
                        let pos = [k + sx, zz, m + r];
                        if let Some(l) = self.skyl.layers[sk].as_mut() { l.set(pos, 15); }
                        if zz == t || zz < y {
                            let mut e = qe::with_level(0, 15);
                            if zz == t { e |= qe::dir(0); }
                            if zz < u { e |= qe::dir(2); }
                            if zz < v { e |= qe::dir(3); }
                            if zz < w { e |= qe::dir(4); }
                            if zz < x { e |= qe::dir(5); }
                            self.skyl.inc.push_back((pos, e));
                        }
                        zz -= 1;
                    }
                    if t < p { below = true; }
                } }
                if !below { break; }
            }
            n -= 1;
        }
    }
    /// Unit W11 (docs/proposed/fabric-engine/unit-W11.md): a chunk lit after its neighbours. Vanilla lights a chunk once its neighbours'
    /// sections exist (ChunkStatus.LIGHT after INITIALIZE_LIGHT around it), so light crosses each border both ways; a chunk that comes in
    /// after its neighbours were lit gets theirs here: each lit neighbour's face cells with a stored level above 1 propagate once toward
    /// the chunk (LightEngine.QueueEntry.increaseOnlyOneDirection), the chunk's own light having gone out into them by propagate_sources.
    fn pull_from_neighbours(&mut self, s: &Sim, cx: i32, cz: i32) {
        // (the neighbour, the direction from its face into this chunk, its face's local x or z)
        for (ox, oz, d) in [(0, -1, 3usize), (0, 1, 2), (-1, 0, 5), (1, 0, 4)] {
            let (nx, nz) = (cx + ox, cz + oz);
            let Some(nc) = self.col(nx, nz) else { continue };
            if !self.block.lit[nc] && !self.skyl.lit[nc] { continue; }
            for sky in [false, true] {
                if sky && self.no_sky { continue; }
                for sy in MIN_LSEC..MIN_LSEC + LSECS {
                    let Some(k) = self.sec(nx, sy, nz) else { continue };
                    if self.eng(sky).layers[k].is_none() { continue; }
                    for y in 0..16 { for t in 0..16 {
                        let p = match d { 3 => [nx * 16 + t, sy * 16 + y, nz * 16 + 15], 2 => [nx * 16 + t, sy * 16 + y, nz * 16], 5 => [nx * 16 + 15, sy * 16 + y, nz * 16 + t], _ => [nx * 16, sy * 16 + y, nz * 16 + t] };
                        let v = Self::stored(self.eng(sky), k, p);
                        if v <= 1 { continue; }
                        let st = state(s, self, p);
                        self.eng(sky).inc.push_back((p, qe::increase_only_one(v, empty_shape(s, st), d)));
                    } }
                }
            }
        }
    }
    /// ChunkSkyLightSources.fillFrom.
    fn fill_sources(&mut self, s: &Sim, c: usize, cx: i32, cz: i32) {
        let hi = (0..SECS).rev().find(|&i| self.non_air[c * SECS + i] > 0);
        let mut v = vec![SRC_MIN_Y; 256];
        if let Some(hi) = hi {
            for z in 0..16 { for x in 0..16 {
                // findLowestSourceY
                let (wx, wz) = (cx * 16 + x, cz * 16 + z);
                let mut pos = MINY + (hi as i32 + 1) * 16;
                let mut upper = s.d.air;
                let mut found = SRC_MIN_Y;
                'secs: for m in (0..=hi).rev() {
                    if self.non_air[c * SECS + m] == 0 { upper = s.d.air; pos = MINY + m as i32 * 16; continue; }
                    for n in (0..16).rev() {
                        let st = s.blk(wx, MINY + m as i32 * 16 + n, wz).unwrap_or(s.d.air);
                        if edge_occluded(s, upper, st) { found = pos; break 'secs; }
                        upper = st; pos -= 1;
                    }
                }
                v[(x + z * 16) as usize] = found.max(SRC_MIN_Y);
            } }
        }
        self.sources[c] = v;
    }
    /// ChunkSkyLightSources.update(chunk, x, y, z) after a cell of the column changed.
    fn update_sources(&mut self, s: &Sim, c: usize, p: P) {
        let i = ((p[0] & 15) + (p[2] & 15) * 16) as usize;
        let n = self.sources[c][i];
        let l = p[1] + 1;
        if l < n { return; }
        let get = |y: i32| -> u16 { if (MINY..MINY + crate::tile::HEIGHT).contains(&y) { s.blk(p[0], y, p[2]).unwrap_or(s.d.air) } else { s.d.air } };
        // updateEdge(upper at y + 1, lower at y), then (y, y - 1)
        for (uy, ly) in [(p[1] + 1, p[1]), (p[1], p[1] - 1)] {
            let (a, b) = (get(uy), get(ly));
            if edge_occluded(s, a, b) {
                if uy > n { self.sources[c][i] = uy; return; }
            } else if uy == n {
                // findLowestSourceBelow
                let (mut y, mut up) = (ly, b);
                let mut r = SRC_MIN_Y;
                while y - 1 >= SRC_MIN_Y {
                    let lo = get(y - 1);
                    if edge_occluded(s, up, lo) { r = y; break; }
                    up = lo; y -= 1;
                }
                self.sources[c][i] = r;
                return;
            }
        }
    }

    // ---- reads ----
    /// BlockLightSectionStorage.getLightValue.
    pub fn block_value(&self, p: P) -> i32 { self.sec_of(p).and_then(|k| self.block.layers[k].as_ref()).map_or(0, |l| l.get(p)) }
    /// SkyLightSectionStorage.getLightValue(pos, false).
    pub fn sky_value(&self, p: P) -> i32 {
        if self.no_sky { return 0; }
        let Some(c) = self.col(p[0] >> 4, p[2] >> 4) else { return 15 };
        let e = &self.skyl;
        let mut sy = p[1] >> 4;
        let t = Self::top(e, c);
        if t == e.lowest || sy >= t { return 15; }
        let mut q = p;
        loop {
            let k = sy - MIN_LSEC;
            if (0..LSECS).contains(&k) { if let Some(l) = e.layers[c * LSECS as usize + k as usize].as_ref() { return l.get(q); } }
            sy += 1;
            if sy >= t { return 15; }
            q[1] = 0;
        }
    }
    /// The stored layer of a section (for comparisons with region files): (sky, block).
    pub fn layers(&self, cx: i32, sy: i32, cz: i32) -> (Option<&Layer>, Option<&Layer>) {
        match self.sec(cx, sy, cz) { None => (None, None), Some(k) => (self.skyl.layers[k].as_ref(), self.block.layers[k].as_ref()) }
    }
}

/// Builds the light of the loaded world: the sections and sky sources of every chunk, then ThreadedLevelLightEngine's start of a chunk:
/// region light queued (queueSectionData, retainData) and initializeLight (section statuses; then setLightEnabled), and for chunks without
/// saved light lightChunk (propagateLightSources); cells edited before the build are checked against the file's light.
pub fn build(s: &mut Sim) {
    let mut l = std::mem::take(&mut s.rt.light);
    let t = s.tile.clone();
    l.cx0 = t.cx0; l.cz0 = t.cz0; l.w = t.w; l.h = t.h;
    let wh = (t.w * t.h) as usize;
    let n = wh + t.extra.seq.len();                                             // unit W10: the extra chunks' columns after the window's
    l.present = t.chunks.iter().map(|c| c.is_some()).chain(t.extra.seq.iter().map(|_| true)).collect();
    l.extra = t.extra.seq.iter().enumerate().map(|(i, &c)| (c, wh + i)).collect(); l.free.clear();
    l.non_air = vec![0; n * SECS];
    l.sources = vec![vec![SRC_MIN_Y; 256]; n];
    for (sky, e) in [(false, &mut l.block), (true, &mut l.skyl)] {
        *e = Eng { sky, states: vec![0; n * LSECS as usize], layers: vec![None; n * LSECS as usize], lit: vec![false; n], top: vec![None; n], lowest: i32::MAX, ..Eng::default() };
    }
    let mut cols: Vec<(usize, i32, i32)> = (0..t.h).flat_map(|z| (0..t.w).map(move |x| (z, x))).filter_map(|(z, x)| { let c = (z * t.w + x) as usize; if l.present[c] { Some((c, t.cx0 + x, t.cz0 + z)) } else { None } }).collect();
    cols.extend(t.extra.seq.iter().enumerate().map(|(i, &(cx, cz))| (wh + i, cx, cz)));
    // LevelChunkSection.recalcBlockCounts over the current blocks: the tile's palettes, cell by cell in chunks with edits
    l.emits = vec![false; n * SECS];
    let edited: HashSet<(i32, i32)> = s.edits.keys().map(|&(x, _, z)| (x >> 4, z >> 4)).collect();
    let (air_of, emit_of) = (|s: &Sim, id: u16| is_air(s, id), |s: &Sim, id: u16| emission_of(s, id) > 0);
    for &(c, cx, cz) in &cols {
        let Some(ch) = t.chunk(cx, cz) else { continue };
        for si in 0..SECS {
            let (cnt, em) = if edited.contains(&(cx, cz)) {
                let (mut cnt, mut em) = (0, false);
                for y in 0..16 { for z in 0..16 { for x in 0..16 {
                    if let Some(id) = s.blk(cx * 16 + x, MINY + si as i32 * 16 + y, cz * 16 + z) { if !air_of(s, id) { cnt += 1; } em |= emit_of(s, id); }
                } } }
                (cnt, em)
            } else {
                match &ch.secs[si] {
                    crate::tile::Section::Uniform(b) => (if air_of(s, *b) { 0 } else { 4096 }, emit_of(s, *b)),
                    crate::tile::Section::Pal(pal, idx) => {
                        let solid: Vec<bool> = pal.iter().map(|&b| !air_of(s, b)).collect();
                        (idx.iter().filter(|&&k| solid[k as usize]).count() as u32, pal.iter().any(|&b| emit_of(s, b)))
                    }
                    crate::tile::Section::Raw(v) => (v.iter().filter(|&&b| !air_of(s, b)).count() as u32, v.iter().any(|&b| emit_of(s, b))),
                }
            };
            l.non_air[c * SECS + si] = cnt;
            l.emits[c * SECS + si] = em;
        }
        l.fill_sources(s, c, cx, cz);
    }
    let disk = std::mem::take(&mut l.disk);
    let saved: HashSet<usize> = cols.iter().filter(|(_, cx, cz)| disk.contains_key(&(*cx, *cz))).map(|v| v.0).collect();
    // PRE: ChunkSerializer.read's queueSectionData + retainData, initializeLight's section statuses
    for &(c, cx, cz) in &cols {
        if let Some(secs) = disk.get(&(cx, cz)) {
            for e in [&mut l.block, &mut l.skyl] { e.retain.insert(c); }
            for (sy, sky, blk) in secs {
                let Some(k) = l.sec(cx, *sy, cz) else { continue };
                if let Some(b) = blk { l.block.queued.insert(k, b.clone()); l.block.inconsistent = true; }
                if let Some(b) = sky { l.skyl.queued.insert(k, b.clone()); l.skyl.inconsistent = true; }
            }
        }
        for si in 0..SECS { if l.non_air[c * SECS + si] > 0 { l.section_status(cx, si as i32 + (MINY >> 4), cz, false); } }
    }
    l.run_updates(s);
    // POST: setLightEnabled(isLightOn), retainData(false)
    for &(c, _, _) in &cols {
        l.set_light_enabled(c, saved.contains(&c));
        for e in [&mut l.block, &mut l.skyl] { e.retain.remove(&c); }
    }
    // lightChunk: propagateLightSources of the chunks without saved light
    for &(c, cx, cz) in &cols { if !saved.contains(&c) { l.propagate_sources(s, cx, cz); } }
    // cells changed since the file was written
    if !saved.is_empty() {
        let mut edits: Vec<P> = s.edits.keys().map(|&(x, y, z)| [x, y, z]).collect();
        edits.sort_unstable();                                                  // unit E3: the check queue in an order that does not depend on the hasher
        for p in edits {
            let Some(c) = l.col(p[0] >> 4, p[2] >> 4) else { continue };
            if !saved.contains(&c) { continue; }
            if let (Some(a), Some(b)) = (t.get(p[0], p[1], p[2]), s.blk(p[0], p[1], p[2])) { if different_light(s, a, b) { l.check_block(p); } }
        }
    }
    l.run_updates(s);
    l.emits = vec![];
    l.built = true;
    s.rt.light = l;
}

/// Unit W6 (serve/gen.rs): a chunk the server generated after the build, as ThreadedLevelLightEngine starts a chunk without saved light:
/// its sections and sky sources, initializeLight's section statuses, setLightEnabled(false), then lightChunk (propagateLightSources).
pub fn add_chunk(s: &mut Sim, cx: i32, cz: i32) { add_chunk_lit(s, cx, cz, None) }
/// Unit W10: a chunk that came into the level after the build, read from a region file with its saved light (`disk`: ChunkSerializer.read
/// with isLightOn: queueSectionData + retainData, the section statuses, setLightEnabled(true), no lightChunk) or without (as `add_chunk`);
/// a chunk beyond the window gets a new column. Before the build its saved light waits in `disk` for the build.
pub fn add_chunk_lit(s: &mut Sim, cx: i32, cz: i32, disk: Option<Vec<(i32, Option<Layer>, Option<Layer>)>>) {
    if !s.rt.light.built { if let Some(d) = disk { s.rt.light.disk.insert((cx, cz), d); } return; }
    let mut l = std::mem::take(&mut s.rt.light);
    let (x, z) = (cx - l.cx0, cz - l.cz0);
    let inside = x >= 0 && z >= 0 && x < l.w && z < l.h;
    if !inside && !l.extra.contains_key(&(cx, cz)) {
        let c = match l.free.pop() { Some(c) => c, None => {
            let c = l.present.len();
            l.present.push(false); l.non_air.extend([0; SECS]); l.sources.push(vec![SRC_MIN_Y; 256]);
            for e in [&mut l.block, &mut l.skyl] { e.states.extend([0; LSECS as usize]); e.layers.extend((0..LSECS).map(|_| None)); e.lit.push(false); e.top.push(None); }
            c
        } };
        l.extra.insert((cx, cz), c);
    }
    let slot = if inside { Some((z * l.w + x) as usize) } else { l.extra.get(&(cx, cz)).copied() };
    if let Some(c) = slot.filter(|&c| !l.present[c]) {
        l.present[c] = true;
        l.emits = vec![false; l.present.len() * SECS];
        // unit E2: a chunk without edits counted from its sections' palettes (as `build` does), else cell by cell
        let edited = s.edits.keys().any(|&(x, _, z)| x >> 4 == cx && z >> 4 == cz);
        let ch = if edited { None } else { s.tile.chunks.get(c).and_then(|o| o.as_ref()) };
        for si in 0..SECS {
            let (mut cnt, mut em) = (0, false);
            match ch.map(|ch| &ch.secs[si]) {
                Some(crate::tile::Section::Uniform(b)) => { cnt = if is_air(s, *b) { 0 } else { 4096 }; em = emission_of(s, *b) > 0; }
                Some(crate::tile::Section::Pal(pal, idx)) => {
                    let solid: Vec<bool> = pal.iter().map(|&b| !is_air(s, b)).collect();
                    cnt = idx.iter().filter(|&&k| solid[k as usize]).count() as u32;
                    em = pal.iter().any(|&b| emission_of(s, b) > 0);
                }
                _ => {
                    for y in 0..16 { for zz in 0..16 { for xx in 0..16 {
                        if let Some(id) = s.blk(cx * 16 + xx, MINY + si as i32 * 16 + y, cz * 16 + zz) { if !is_air(s, id) { cnt += 1; } em |= emission_of(s, id) > 0; }
                    } } }
                }
            }
            l.non_air[c * SECS + si] = cnt;
            l.emits[c * SECS + si] = em;
        }
        l.fill_sources(s, c, cx, cz);
        let saved = disk.is_some();
        if let Some(secs) = disk {
            for e in [&mut l.block, &mut l.skyl] { e.retain.insert(c); }
            for (sy, sky, blk) in secs {
                let Some(k) = l.sec(cx, sy, cz) else { continue };
                if let Some(b) = blk { l.block.queued.insert(k, b); l.block.inconsistent = true; }
                if let Some(b) = sky { l.skyl.queued.insert(k, b); l.skyl.inconsistent = true; }
            }
        }
        for si in 0..SECS { if l.non_air[c * SECS + si] > 0 { l.section_status(cx, si as i32 + (MINY >> 4), cz, false); } }
        l.run_updates(s);
        l.set_light_enabled(c, saved);
        if saved { for e in [&mut l.block, &mut l.skyl] { e.retain.remove(&c); } } else { l.propagate_sources(s, cx, cz); l.pull_from_neighbours(s, cx, cz); }
        l.run_updates(s);
        l.emits = vec![];
    }
    s.rt.light = l;
}
/// Unit W10: a chunk beyond the window leaves the level (ThreadedLevelLightEngine.updateChunkStatus on unload: every section empty,
/// setLightEnabled(false), its data dropped); its column is freed for the next chunk.
pub fn remove_chunk(s: &mut Sim, cx: i32, cz: i32) {
    if !s.rt.light.built { s.rt.light.disk.remove(&(cx, cz)); return; }
    let mut l = std::mem::take(&mut s.rt.light);
    if let Some(c) = l.col(cx, cz).filter(|_| l.extra.contains_key(&(cx, cz))) {
        for sy in MIN_LSEC..MIN_LSEC + LSECS { l.section_status(cx, sy, cz, true); }
        l.run_updates(s);
        l.set_light_enabled(c, false);
        let r = c * LSECS as usize..(c + 1) * LSECS as usize;
        for e in [&mut l.block, &mut l.skyl] {
            for k in r.clone() { e.states[k] = 0; e.layers[k] = None; e.queued.remove(&k); e.to_remove.retain(|&x| x != k); }
            e.retain.remove(&c); e.top[c] = None; e.lit[c] = false;
        }
        for si in 0..SECS { l.non_air[c * SECS + si] = 0; }
        l.sources[c] = vec![SRC_MIN_Y; 256];
        l.present[c] = false;
        l.extra.remove(&(cx, cz));
        l.free.push(c);
    }
    s.rt.light = l;
}

/// LevelChunk.setBlockState's light part after `old` became `new` at p: updateSectionStatus when the section's emptiness flips, and with
/// hasDifferentLightProperties the column's ChunkSkyLightSources.update and checkBlock. Both wait for `run`.
pub fn on_set(s: &mut Sim, p: P, old: u16, new: u16) {
    if !s.rt.light.built || old == new { return; }
    let l = &mut s.rt.light;
    let Some(c) = l.col(p[0] >> 4, p[2] >> 4) else { return };
    let si = (p[1] - MINY) >> 4;
    if !(0..SECS as i32).contains(&si) { return; }
    let i = c * SECS + si as usize;
    let (a, b) = (is_air(s, old), is_air(s, new));
    let l = &mut s.rt.light;
    let before = l.non_air[i] == 0;
    if !a { l.non_air[i] = l.non_air[i].saturating_sub(1); }
    if !b { l.non_air[i] += 1; }
    let after = l.non_air[i] == 0;
    if before != after { l.tasks.push(Task::Status(p[0] >> 4, p[1] >> 4, p[2] >> 4, after)); }
    if different_light(s, old, new) {
        let mut l = std::mem::take(&mut s.rt.light);
        l.update_sources(s, c, p);
        l.tasks.push(Task::Check(p));
        s.rt.light = l;
    }
}

/// ThreadedLevelLightEngine.runUpdate: the queued tasks in order, then LevelLightEngine.runLightUpdates. Builds the light first if needed.
pub fn run(s: &mut Sim) {
    if !s.rt.light.built { build(s); return; }
    if s.rt.light.tasks.is_empty() { return; }
    let mut l = std::mem::take(&mut s.rt.light);
    for t in std::mem::take(&mut l.tasks) {
        match t { Task::Status(cx, sy, cz, empty) => l.section_status(cx, sy, cz, empty), Task::Check(p) => l.check_block(p) }
    }
    l.run_updates(s);
    s.rt.light = l;
}

/// The light sections of one region-file chunk (ChunkSerializer.read): (section y, SkyLight, BlockLight) when the chunk isLightOn (`any`:
/// whatever arrays it holds, e.g. a Starlight / ScalableLux server's, which saves isLightOn false so that vanilla relights the chunk).
pub fn chunk_light(root: &crate::nbt::N, any: bool) -> Option<Vec<(i32, Option<Layer>, Option<Layer>)>> {
    use crate::nbt::N;
    if !any && root.get("isLightOn").map_or(0, |v| v.int()) == 0 { return None; }
    let arr = |n: Option<&N>| -> Option<Layer> { if let Some(N::Bytes(b)) = n { Layer::from_bytes(&b.iter().map(|&x| x as u8).collect::<Vec<u8>>()) } else { None } };
    Some(root.get("sections")?.list().iter().filter_map(|sec| {
        let y = sec.get("Y")?.int() as i32;
        let (sk, bl) = (arr(sec.get("SkyLight")), arr(sec.get("BlockLight")));
        if sk.is_none() && bl.is_none() { None } else { Some((y, sk, bl)) }
    }).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ticking::tests::world;

    fn lit(s: &mut Sim) { run(s); }
    /// A torch: 14 in its cell, one less per step, through air in all directions (taxicab distance).
    #[test]
    fn torch_falloff() {
        let (mut s, c) = world();
        let torch = s.d.bid("torch");
        s.set(c, 64, c, torch);
        lit(&mut s);
        let l = &s.rt.light;
        assert_eq!(l.block_value([c, 64, c]), 14);
        assert_eq!(l.block_value([c + 3, 64, c]), 11);
        assert_eq!(l.block_value([c + 2, 66, c + 3]), 7);
        assert_eq!(l.block_value([c, 63, c]), 0, "stone takes all light");
        assert_eq!(l.block_value([c + 14, 64, c]), 0);
        assert_eq!(l.block_value([c + 13, 64, c]), 1);
        // removed: the light goes again
        let air = s.d.air;
        s.set(c, 64, c, air);
        lit(&mut s);
        assert_eq!(s.rt.light.block_value([c + 3, 64, c]), 0);
        assert_eq!(s.rt.light.block_value([c, 64, c]), 0);
    }
    /// Slabs by their faces: a top slab closes the cell below from the sky, a bottom slab's cell takes the sky but its full bottom face
    /// keeps it from the cell below; the open roof lights it again (a removed block re-lights).
    #[test]
    fn slabs_occlude_by_face() {
        let (mut s, c) = world();
        let stone = s.d.bid("stone");
        let air = s.d.air;
        for x in -1..=1 { for y in 65..=67 { for z in -1..=1 { if (x, y, z) != (0, 66, 0) { s.set(c + x, y, c + z, stone); } } } }
        let st = |s: &Sim, t: &str| s.d.state_of("stone_slab", &[("type".into(), t.into()), ("waterlogged".into(), "false".into())]).expect("slab");
        let (top, bottom) = (st(&s, "top"), st(&s, "bottom"));
        s.set(c, 67, c, top);
        lit(&mut s);
        assert_eq!(s.rt.light.sky_value([c, 66, c]), 0, "a top slab covers the cell below");
        s.set(c, 67, c, bottom);
        lit(&mut s);
        assert_eq!(s.rt.light.sky_value([c, 67, c]), 15, "the sky goes into the bottom slab's cell (its top face is open)");
        assert_eq!(s.rt.light.sky_value([c, 66, c]), 0, "the bottom face of a bottom slab is full");
        s.set(c, 67, c, air);
        lit(&mut s);
        assert_eq!(s.rt.light.sky_value([c, 66, c]), 15, "open roof: the sky goes straight down");
        // getLightBlockInto (grass under a slab): 16 when the faces close
        let grass = s.d.bid("grass_block");
        assert_eq!(light_block_into(&s, grass, bottom, 1, 0), 16);
        assert_eq!(light_block_into(&s, grass, top, 1, 0), 0);
        assert_eq!(light_block_into(&s, grass, stone, 1, 15), 15);
    }
    /// A torch in a sealed pocket, its east wall a stair: the light passes a stair facing south (its east face is L-shaped), enters but
    /// does not leave one facing east (full east face), and does not enter one facing west (full west face).
    #[test]
    fn stairs_occlude_by_face() {
        for (facing, stair, beyond) in [("south", 13, 12), ("east", 13, 0), ("west", 0, 0)] {
            let (mut s, c) = world();
            let (stone, torch, air) = (s.d.bid("stone"), s.d.bid("torch"), s.d.air);
            for x in -1..=3 { for y in 64..=66 { for z in -1..=1 { s.set(c + x, y, c + z, stone); } } }
            let props = [("facing", facing), ("half", "bottom"), ("shape", "straight"), ("waterlogged", "false")].map(|(k, v)| (k.to_string(), v.to_string()));
            let stairs = s.d.state_of("stone_stairs", &props).expect("stairs");
            s.set(c, 65, c, torch); s.set(c + 1, 65, c, stairs); s.set(c + 2, 65, c, air);
            lit(&mut s);
            let l = &s.rt.light;
            assert_eq!((l.block_value([c, 65, c]), l.block_value([c + 1, 65, c]), l.block_value([c + 2, 65, c])), (14, stair, beyond), "facing {facing}");
            assert_eq!(l.sky_value([c + 2, 65, c]), 0);
        }
    }
    /// Under a roof sky light comes in from the side, one less per cell; leaves (light block 1) take one.
    #[test]
    fn sky_under_roof_and_leaves() {
        let (mut s, c) = world();
        let stone = s.d.bid("stone");
        for x in -3..=3 { for z in -3..=3 { s.set(c + x, 66, c + z, stone); } }
        lit(&mut s);
        assert_eq!(s.rt.light.sky_value([c, 65, c]), 11, "4 cells in from the open edge");
        assert_eq!(s.rt.light.sky_value([c, 64, c]), 11);
        assert_eq!(s.rt.light.sky_value([c, 67, c]), 15);
        let leaves = s.d.state_of("oak_leaves", &[("distance".into(), "7".into()), ("persistent".into(), "true".into()), ("waterlogged".into(), "false".into())]).expect("leaves");
        for x in -3..=3 { for z in -3..=3 { s.set(c + x, 66, c + z, leaves); } }
        lit(&mut s);
        assert_eq!(s.rt.light.sky_value([c, 66, c]), 14, "leaves take one");
        assert_eq!(s.rt.light.sky_value([c, 65, c]), 13, "and one more step below");
        assert_eq!(s.rt.light.sky_value([c + 3, 65, c]), 14, "beside the open edge");
    }
    /// A loaded region chunk keeps the light of its file; computing the same chunks from scratch (ChunkStatus LIGHT) gives the same
    /// values in the middle chunks. Needs SIM_LIGHT_WORLD (a 1.21.1 world's region directory, e.g. a sim CI world).
    #[test]
    fn region_light_equals_a_recompute() {
        let Ok(dir) = std::env::var("SIM_LIGHT_WORLD") else { eprintln!("SIM_LIGHT_WORLD not set: skipped"); return };
        let d = std::rc::Rc::new(crate::data::Data::from_file(concat!(env!("CARGO_MANIFEST_DIR"), "/data/data-1.21.1.json")).expect("tables"));
        let (r, mut total, mut diff) = (3, 0usize, Vec::new());
        let (tile, mut disk) = crate::serve::load_regions_lit(&dir, &d, 0, 0, r).expect("regions");
        if disk.is_empty() {
            // a ScalableLux server's file: its own light arrays (vanilla ignores them and relights)
            for cx in -r..=r { for cz in -r..=r {
                let Ok(mut reg) = crate::anvil::Region::open(&format!("{}/r.{}.{}.mca", dir, cx.div_euclid(32), cz.div_euclid(32))) else { continue };
                if let Ok(Some(root)) = reg.chunk_nbt(cx.rem_euclid(32) as usize, cz.rem_euclid(32) as usize) { if let Some(l) = chunk_light(&root, true) { disk.insert((cx, cz), l); } }
            } }
        }
        assert!(!disk.is_empty(), "no saved light in {dir}");
        let tile = std::rc::Rc::new(tile);
        let mut a = Sim::new(d.clone(), tile.clone(), 1);
        a.rt.light.disk = disk;
        build(&mut a);
        let mut b = Sim::new(d.clone(), tile, 1);
        let t0 = std::time::Instant::now();
        build(&mut b);
        eprintln!("recompute of {} chunks: {:?}", (2 * r + 1) * (2 * r + 1), t0.elapsed());
        for cx in -1..=1 { for cz in -1..=1 { for x in 0..16 { for z in 0..16 { for y in MINY..MINY + crate::tile::HEIGHT {
            let p = [cx * 16 + x, y, cz * 16 + z];
            let (va, vb) = ((a.rt.light.sky_value(p), a.rt.light.block_value(p)), (b.rt.light.sky_value(p), b.rt.light.block_value(p)));
            total += 1;
            if va != vb { diff.push((p, va, vb)); }
        } } } } }
        eprintln!("{} of {} cells differ; first: {:?}", diff.len(), total, &diff[..diff.len().min(8)]);
        assert!(diff.is_empty(), "{} of {} cells differ from the file: {:?}", diff.len(), total, &diff[..diff.len().min(8)]);
    }
    /// The cost of light on a busy build: per tick 400 cells of a growing house (stone walls, glass, slabs, a torch every 16 cells)
    /// placed over 3 x 3 chunks, then one level tick, whose start runs the light queue. Prints the times (the parity doc reports them).
    #[test]
    fn busy_build_tick_cost() {
        let (mut s, c) = world();
        crate::light::run(&mut s);
        let names = ["stone", "glass", "oak_planks", "torch"];
        let ids: Vec<u16> = names.iter().map(|n| s.d.bid(n)).collect();
        let slab = s.d.state_of("oak_slab", &[("type".into(), "bottom".into()), ("waterlogged".into(), "false".into())]).expect("slab");
        let (mut light_t, mut tick_t, mut k) = (std::time::Duration::ZERO, std::time::Duration::ZERO, 0usize);
        let mut rng = crate::jrand::JRandom::new(5);
        for _ in 0..40 {
            for _ in 0..400 {
                let (x, y, z) = (c - 22 + rng.next_int_b(45), 64 + rng.next_int_b(20), c - 22 + rng.next_int_b(45));
                k += 1;
                let id = if k % 16 == 0 { ids[3] } else if k % 7 == 0 { slab } else { ids[k % 3] };
                s.set(x, y, z, id);
            }
            let t0 = std::time::Instant::now();
            crate::light::run(&mut s);
            light_t += t0.elapsed();
            let t1 = std::time::Instant::now();
            crate::level::tick(&mut s);
            tick_t += t1.elapsed();
        }
        eprintln!("busy build: light run {:?} per tick (400 changes), the rest of the level tick {:?}", light_t / 40, tick_t / 40);
    }
}

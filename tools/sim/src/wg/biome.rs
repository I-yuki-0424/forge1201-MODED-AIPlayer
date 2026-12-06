//! Biome sources (unit W1): Climate (ParameterPoint, the RTree with its last-result start, quantizeCoord), Climate.Sampler,
//! MultiNoiseBiomeSource with the overworld and nether presets (data/wg-1.21.1.json biome_params, dumped from the game), TheEndBiomeSource,
//! and the BIOMES status: ChunkAccess.fillBiomesFromNoise through NoiseChunk.cachedClimateSampler.
use super::chunk::NoiseChunk;
use super::density::Id;
use crate::json::J;
use std::cell::Cell;

/// Climate.Parameter (quantized).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Param { pub min: i64, pub max: i64 }
impl Param {
    fn distance(&self, l: i64) -> i64 { let m = l - self.max; let n = self.min - l; if m > 0 { m } else { n.max(0) } }
    fn span(&self, o: Option<Param>) -> Param { match o { None => *self, Some(p) => Param { min: self.min.min(p.min), max: self.max.max(p.max) } } }
}

#[derive(Clone, Debug)]
enum RNode { Leaf { space: [Param; 7], value: u16, idx: u16 }, Sub { space: [Param; 7], children: Vec<RNode> } }
impl RNode {
    fn space(&self) -> &[Param; 7] { match self { RNode::Leaf { space, .. } | RNode::Sub { space, .. } => space } }
    fn distance(&self, ls: &[i64; 7]) -> i64 { let s = self.space(); (0..7).map(|i| { let d = s[i].distance(ls[i]); d.wrapping_mul(d) }).fold(0i64, |a, b| a.wrapping_add(b)) }
    fn sub(children: Vec<RNode>) -> RNode {
        let mut sp: [Option<Param>; 7] = [None; 7];
        for c in &children { for (k, s) in sp.iter_mut().enumerate() { *s = Some(c.space()[k].span(*s)); } }
        let space = sp.map(|p| p.unwrap_or(Param { min: 0, max: 0 }));
        RNode::Sub { space, children }
    }
    /// RTree.Node.search: the last result as the starting bound; a child is searched only when its distance beats the best so far.
    fn search<'a>(&'a self, ls: &[i64; 7], leaf: Option<&'a RNode>) -> &'a RNode {
        match self {
            RNode::Leaf { .. } => self,
            RNode::Sub { children, .. } => {
                let mut l = leaf.map(|n| n.distance(ls)).unwrap_or(i64::MAX);
                let mut best = leaf;
                for node in children {
                    let m = node.distance(ls);
                    if l > m {
                        let leaf3 = node.search(ls, best);
                        let n = if std::ptr::eq(node, leaf3) { m } else { leaf3.distance(ls) };
                        if l > n { l = n; best = Some(leaf3); }
                    }
                }
                best.unwrap_or(self)
            }
        }
    }
}

fn mid(p: &Param) -> i64 { (p.min + p.max) / 2 }
/// RTree.build.
fn build(mut list: Vec<RNode>) -> RNode {
    if list.len() == 1 { return list.pop().unwrap_or(RNode::Sub { space: [Param { min: 0, max: 0 }; 7], children: vec![] }); }
    if list.len() <= 6 {
        list.sort_by_key(|n| { let mut l = 0i64; for p in n.space() { l += mid(p).abs(); } l });
        return RNode::sub(list);
    }
    let mut best_cost = i64::MAX;
    let mut best_k = 0;
    let mut subs: Vec<RNode> = vec![];
    for k in 0..7 {
        sort(&mut list, k, false);
        let b: Vec<RNode> = bucketize(&list).into_iter().map(RNode::sub).collect();
        let cost: i64 = b.iter().map(|s| s.space().iter().map(|p| (p.max - p.min).abs()).sum::<i64>()).sum();
        if best_cost > cost { best_cost = cost; best_k = k; subs = b; }
    }
    sort(&mut subs, best_k, true);
    RNode::sub(subs.into_iter().map(|s| if let RNode::Sub { children, .. } = s { build(children) } else { s }).collect())
}
fn sort(list: &mut [RNode], j: usize, abs: bool) {
    list.sort_by(|a, b| {
        for k in 0..7 {
            let i = (j + k) % 7;
            let (x, y) = (mid(&a.space()[i]), mid(&b.space()[i]));
            let (x, y) = if abs { (x.abs(), y.abs()) } else { (x, y) };
            match x.cmp(&y) { std::cmp::Ordering::Equal => continue, o => return o }
        }
        std::cmp::Ordering::Equal
    });
}
fn bucketize(list: &[RNode]) -> Vec<Vec<RNode>> {
    let i = 6f64.powf(((list.len() as f64 - 0.01).ln() / 6f64.ln()).floor()) as usize;
    let mut out = vec![];
    let mut cur = vec![];
    for n in list {
        cur.push(n.clone());
        if cur.len() >= i { out.push(std::mem::take(&mut cur)); }
    }
    if !cur.is_empty() { out.push(cur); }
    out
}

/// Climate.ParameterList with its RTree and the biome names; `last` is the RTree's lastResult (thread-local in vanilla), as an index into
/// `leaves` (copies of the tree's leaves: a start leaf is never a node of the tree, as RTree.search's lastResult copy).
#[derive(Debug)]
pub struct ParamList { pub biomes: Vec<String>, root: RNode, leaves: Vec<RNode>, last: Cell<Option<u16>> }
impl ParamList {
    pub fn from_json(entries: &J) -> ParamList {
        let mut biomes: Vec<String> = vec![];
        let mut leaves = vec![];
        for e in entries.arr() {
            let n: Vec<i64> = (0..13).map(|i| e.at(i).i()).collect();
            let name = e.at(13).s().to_string();
            let v = match biomes.iter().position(|b| *b == name) { Some(i) => i, None => { biomes.push(name); biomes.len() - 1 } };
            let p = |i: usize| Param { min: n[2 * i], max: n[2 * i + 1] };
            let idx = leaves.len() as u16;
            leaves.push(RNode::Leaf { space: [p(0), p(1), p(2), p(3), p(4), p(5), Param { min: n[12], max: n[12] }], value: v as u16, idx });
        }
        ParamList { biomes, root: build(leaves.clone()), leaves, last: Cell::new(None) }
    }
    /// RTree.search from leaf `start`: the leaf found (its index) and its distance.
    fn search_from(&self, ls: &[i64; 7], start: Option<u16>) -> (u16, i64) {
        let prev = start.and_then(|i| self.leaves.get(i as usize));
        let leaf = self.root.search(ls, prev);
        (if let RNode::Leaf { idx, .. } = leaf { *idx } else { u16::MAX }, leaf.distance(ls))
    }
    fn value(&self, leaf: u16) -> &str {
        let v = if let Some(RNode::Leaf { value, .. }) = self.leaves.get(leaf as usize) { *value as usize } else { usize::MAX };
        self.biomes.get(v).map(|s| s.as_str()).unwrap_or("")
    }
    /// Climate.ParameterList.findValue (RTree.search from the last result).
    pub fn find(&self, t: &[i64; 6]) -> &str { self.find_rec(t).0 }
    /// `find` with what a replay needs (unit E2, `Replay`): the leaf and its distance, and whether the leaf is the start leaf.
    fn find_rec(&self, t: &[i64; 6]) -> (&str, u16, i64, bool) {
        let ls = [t[0], t[1], t[2], t[3], t[4], t[5], 0];
        let prev = self.last.get();
        let (leaf, d) = self.search_from(&ls, prev);
        self.last.set(Some(leaf));
        (self.value(leaf), leaf, d, prev == Some(leaf))
    }
}

/// Unit E2: one quart of a recorded BIOMES fill, enough to replay `ParamList::find` from any last result without the climate noises or
/// the tree. RTree.search from a start leaf returns the start leaf when its distance equals the minimum distance `d`, else the first leaf
/// of minimum distance in the tree's order (`canon`, independent of the start: a subtree holding such a leaf is never pruned before it
/// is found, and a later one at the same distance never replaces it).
#[derive(Clone, Debug)]
pub enum Rec { Multi { ls: [i64; 6], d: i64, canon: Option<u16> }, End(u16) }
/// A recorded fill: the quarts in fill order, the grid (biome ids by `surface::biome_id`, index as fill_biomes's).
#[derive(Debug, Default)]
pub struct Recorded { pub recs: Vec<Rec>, pub grid: Vec<u16> }
impl Recorded {
    /// The fill again from the source's current last result: the same grid and the same last result as running it (the grid's biome
    /// ids only differ from the recorded ones where a tie keeps a different start leaf).
    pub fn replay(&self, src: &Source, grid_index: &[usize]) -> Vec<u16> {
        let Source::Multi(p) = src else { return self.grid.clone() };
        let mut out = self.grid.clone();
        for (rec, &gi) in self.recs.iter().zip(grid_index) {
            let Rec::Multi { ls, d, canon } = rec else { continue };
            let ls7 = [ls[0], ls[1], ls[2], ls[3], ls[4], ls[5], 0];
            let prev = p.last.get();
            let keep = prev.and_then(|i| p.leaves.get(i as usize)).is_some_and(|n| n.distance(&ls7) == *d);
            let leaf = if keep { prev.unwrap_or(0) } else { match canon { Some(c) => *c, None => p.search_from(&ls7, None).0 } };
            p.last.set(Some(leaf));
            if let Some(o) = out.get_mut(gi) { *o = super::surface::biome_id(p.value(leaf)); }
        }
        out
    }
}

impl Recorded {
    /// Unit E5: `replay` with the biome names in the fill's layout (what fill_biomes_rec returns); None for a source without records.
    pub fn replay_names(&self, src: &Source, grid_index: &[usize]) -> Option<Vec<String>> {
        let Source::Multi(p) = src else { return None };
        if self.recs.len() != grid_index.len() { return None; }
        let mut out = vec![String::new(); self.grid.len()];
        for (rec, &gi) in self.recs.iter().zip(grid_index) {
            let Rec::Multi { ls, d, canon } = rec else { return None };
            let ls7 = [ls[0], ls[1], ls[2], ls[3], ls[4], ls[5], 0];
            let prev = p.last.get();
            let keep = prev.and_then(|i| p.leaves.get(i as usize)).is_some_and(|n| n.distance(&ls7) == *d);
            let leaf = if keep { prev.unwrap_or(0) } else { match canon { Some(c) => *c, None => p.search_from(&ls7, None).0 } };
            p.last.set(Some(leaf));
            if let Some(o) = out.get_mut(gi) { *o = p.value(leaf).to_string(); }
        }
        Some(out)
    }
}

/// Climate.quantizeCoord: (long)(f * 10000.0F).
pub fn quantize(f: f32) -> i64 { (f * 10000.0f32) as i64 }

/// A BiomeSource: multi-noise (overworld, nether) or the End's.
#[derive(Debug)]
pub enum Source { Multi(ParamList), End }
impl Source {
    pub fn for_dimension(data: &J, dim: &str) -> Source {
        match dim {
            "minecraft:the_end" => Source::End,
            "minecraft:the_nether" => Source::Multi(ParamList::from_json(data.get("biome_params").get("minecraft:nether"))),
            _ => Source::Multi(ParamList::from_json(data.get("biome_params").get("minecraft:overworld"))),
        }
    }
    /// getNoiseBiome(qx, qy, qz, sampler) with the sampler's six functions evaluated by `f(id, x, y, z)` (ids: `climate`).
    pub fn noise_biome(&self, climate: &[Id; 6], f: &mut dyn FnMut(Id, i32, i32, i32) -> f64, qx: i32, qy: i32, qz: i32) -> String {
        self.noise_biome_rec(climate, f, qx, qy, qz).0
    }
    /// `noise_biome` with the quart's replay record.
    pub fn noise_biome_rec(&self, climate: &[Id; 6], f: &mut dyn FnMut(Id, i32, i32, i32) -> f64, qx: i32, qy: i32, qz: i32) -> (String, Rec) {
        let (l, m, n) = (qx << 2, qy << 2, qz << 2);
        match self {
            Source::Multi(p) => {
                // Climate.Sampler.sample
                let mut t = [0i64; 6];
                for (v, &id) in t.iter_mut().zip(climate) { *v = quantize(f(id, l, m, n) as f32); }
                let (b, leaf, d, kept) = p.find_rec(&t);
                (b.to_string(), Rec::Multi { ls: t, d, canon: if kept { None } else { Some(leaf) } })
            }
            Source::End => {
                let (o, p) = (l >> 4, n >> 4);
                let b = if (o as i64) * (o as i64) + (p as i64) * (p as i64) <= 4096 { "minecraft:the_end" } else {
                    let q = ((l >> 4) * 2 + 1) * 8;
                    let r = ((n >> 4) * 2 + 1) * 8;
                    let d = f(climate[3], q, m, r);
                    if d > 0.25 { "minecraft:end_highlands" } else if d >= -0.0625 { "minecraft:end_midlands" } else if d < -0.21875 { "minecraft:small_end_islands" } else { "minecraft:end_barrens" }
                };
                (b.to_string(), Rec::End(super::surface::biome_id(b)))
            }
        }
    }
}

/// The BIOMES status: the chunk's quart grid, index (qy * 4 + qz) * 4 + qx with qy from the level's bottom (`level_min_y`, `level_height`),
/// filled section by section, x, y, z (LevelChunkSection.fillBiomesFromNoise) through the NoiseChunk's cached climate sampler.
pub fn fill_biomes(src: &Source, nc: &mut NoiseChunk, cx: i32, cz: i32, level_min_y: i32, level_height: i32) -> Vec<String> {
    fill_biomes_rec(src, nc, cx, cz, level_min_y, level_height, None)
}
/// The grid index of each quart in fill order.
pub fn fill_order(level_min_y: i32, level_height: i32) -> Vec<usize> {
    let mut v = Vec::with_capacity((level_height / 4 * 16).max(0) as usize);
    let min_sec = level_min_y >> 4;
    for k in min_sec..min_sec + level_height / 16 {
        let l = k << 2;
        for m in 0..4 { for n in 0..4 { for o in 0..4 { v.push((((l + n - (level_min_y >> 2)) * 4 + o) * 4 + m) as usize); } } }
    }
    v
}
/// `fill_biomes`, recording each quart for `Recorded::replay` when `rec` is given.
pub fn fill_biomes_rec(src: &Source, nc: &mut NoiseChunk, cx: i32, cz: i32, level_min_y: i32, level_height: i32, mut rec: Option<&mut Recorded>) -> Vec<String> {
    let r = nc.router;
    let ids = [r.temperature, r.vegetation, r.continents, r.erosion, r.depth, r.ridges];
    let (i, j) = (cx << 2, cz << 2);
    let qh = level_height / 4;
    let mut out = vec![String::new(); (qh * 16) as usize];
    let min_sec = level_min_y >> 4;
    for k in min_sec..min_sec + level_height / 16 {
        let l = k << 2;
        for m in 0..4 { for n in 0..4 { for o in 0..4 {
            let (b, q) = src.noise_biome_rec(&ids, &mut |id, x, y, z| nc.point(id, x, y, z), i + m, l + n, j + o);
            if let Some(r) = rec.as_mut() { r.recs.push(q); }
            let qy = l + n - (level_min_y >> 2);
            out[((qy * 4 + o) * 4 + m) as usize] = b;
        } } }
    }
    if let Some(r) = rec { r.grid = out.iter().map(|s| super::surface::biome_id(s)).collect(); }
    out
}

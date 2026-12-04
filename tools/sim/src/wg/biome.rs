//! Biome sources (unit W1): Climate (ParameterPoint, the RTree with its last-result start, quantizeCoord), Climate.Sampler,
//! MultiNoiseBiomeSource with the overworld and nether presets (data/wg-1.21.1.json biome_params, dumped from the game), TheEndBiomeSource,
//! and the BIOMES status: ChunkAccess.fillBiomesFromNoise through NoiseChunk.cachedClimateSampler.
use super::chunk::NoiseChunk;
use super::density::Id;
use crate::json::J;
use std::cell::RefCell;

/// Climate.Parameter (quantized).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Param { pub min: i64, pub max: i64 }
impl Param {
    fn distance(&self, l: i64) -> i64 { let m = l - self.max; let n = self.min - l; if m > 0 { m } else { n.max(0) } }
    fn span(&self, o: Option<Param>) -> Param { match o { None => *self, Some(p) => Param { min: self.min.min(p.min), max: self.max.max(p.max) } } }
}

#[derive(Clone, Debug)]
enum RNode { Leaf { space: [Param; 7], value: u16 }, Sub { space: [Param; 7], children: Vec<RNode> } }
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

/// Climate.ParameterList with its RTree and the biome names; `last` is the RTree's lastResult (thread-local in vanilla).
#[derive(Debug)]
pub struct ParamList { pub biomes: Vec<String>, root: RNode, last: RefCell<Option<RNode>> }
impl ParamList {
    pub fn from_json(entries: &J) -> ParamList {
        let mut biomes: Vec<String> = vec![];
        let mut leaves = vec![];
        for e in entries.arr() {
            let n: Vec<i64> = (0..13).map(|i| e.at(i).i()).collect();
            let name = e.at(13).s().to_string();
            let v = match biomes.iter().position(|b| *b == name) { Some(i) => i, None => { biomes.push(name); biomes.len() - 1 } };
            let p = |i: usize| Param { min: n[2 * i], max: n[2 * i + 1] };
            leaves.push(RNode::Leaf { space: [p(0), p(1), p(2), p(3), p(4), p(5), Param { min: n[12], max: n[12] }], value: v as u16 });
        }
        ParamList { biomes, root: build(leaves), last: RefCell::new(None) }
    }
    /// Climate.ParameterList.findValue (RTree.search from the last result).
    pub fn find(&self, t: &[i64; 6]) -> &str {
        let ls = [t[0], t[1], t[2], t[3], t[4], t[5], 0];
        let prev = self.last.borrow().clone();
        let leaf = self.root.search(&ls, prev.as_ref()).clone();
        let v = if let RNode::Leaf { value, .. } = &leaf { *value as usize } else { usize::MAX };
        *self.last.borrow_mut() = Some(leaf);
        self.biomes.get(v).map(|s| s.as_str()).unwrap_or("")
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
        let (l, m, n) = (qx << 2, qy << 2, qz << 2);
        match self {
            Source::Multi(p) => {
                // Climate.Sampler.sample
                let t: Vec<i64> = climate.iter().map(|&id| quantize(f(id, l, m, n) as f32)).collect();
                p.find(&[t[0], t[1], t[2], t[3], t[4], t[5]]).to_string()
            }
            Source::End => {
                let (o, p) = (l >> 4, n >> 4);
                if (o as i64) * (o as i64) + (p as i64) * (p as i64) <= 4096 { return "minecraft:the_end".into(); }
                let q = ((l >> 4) * 2 + 1) * 8;
                let r = ((n >> 4) * 2 + 1) * 8;
                let d = f(climate[3], q, m, r);
                if d > 0.25 { "minecraft:end_highlands" } else if d >= -0.0625 { "minecraft:end_midlands" } else if d < -0.21875 { "minecraft:small_end_islands" } else { "minecraft:end_barrens" }.into()
            }
        }
    }
}

/// The BIOMES status: the chunk's quart grid, index (qy * 4 + qz) * 4 + qx with qy from the level's bottom (`level_min_y`, `level_height`),
/// filled section by section, x, y, z (LevelChunkSection.fillBiomesFromNoise) through the NoiseChunk's cached climate sampler.
pub fn fill_biomes(src: &Source, nc: &mut NoiseChunk, cx: i32, cz: i32, level_min_y: i32, level_height: i32) -> Vec<String> {
    let r = nc.router;
    let ids = [r.temperature, r.vegetation, r.continents, r.erosion, r.depth, r.ridges];
    let (i, j) = (cx << 2, cz << 2);
    let qh = level_height / 4;
    let mut out = vec![String::new(); (qh * 16) as usize];
    let min_sec = level_min_y >> 4;
    for k in min_sec..min_sec + level_height / 16 {
        let l = k << 2;
        for m in 0..4 { for n in 0..4 { for o in 0..4 {
            let b = src.noise_biome(&ids, &mut |id, x, y, z| nc.point(id, x, y, z), i + m, l + n, j + o);
            let qy = l + n - (level_min_y >> 2);
            out[((qy * 4 + o) * 4 + m) as usize] = b;
        } } }
    }
    out
}

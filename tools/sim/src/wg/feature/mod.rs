//! Unit W3a (TASK-20261203-089, docs/proposed/fabric-engine/unit-W3a.md): ChunkStatus FEATURES. ChunkGenerator.applyBiomeDecoration (the
//! biomes of the chunk and its eight neighbours, FeatureSorter.buildFeaturesPerStep over the dimension's possible biomes, the decoration
//! and feature seeds per step and index), PlacedFeature with every placement modifier, the configured features of the jar, the region
//! (writes limited to the 3 x 3, heightmaps, postprocessing marks) and every non-tree feature type of 1.21.1. Trees, huge mushrooms and huge
//! fungi are unit W3b (tree.rs, w3b.rs); structure pieces are unit W4 (`place_structures`).
pub mod bs;
pub mod features;
pub mod features2;
pub mod fossil;
pub mod jhash;
pub mod place;
pub mod region;
pub mod survive;
pub mod tree;
pub mod w3b;

use crate::wg::rand::Rng;
use crate::wg::surface::{biome_id, biome_table};
use crate::wg::{Beard, WorldGen};
use place::{registry, Placed};
use region::{FChunk, Hm, World};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

/// GenerationStep.Decoration has 11 steps.
pub const STEPS: usize = 11;

/// The features of one step in FeatureSorter's order (StepFeatureData: the list and the index of each feature).
pub struct Step { pub features: Vec<Arc<Placed>>, pub index: HashMap<String, usize> }

/// The dimension's possible biomes in BiomeSource.possibleBiomes()'s order.
pub fn possible_biomes(wg: &WorldGen) -> Vec<String> {
    if let Some(f) = &wg.flat { return vec![f.biome.clone()]; }
    match &wg.biomes {
        crate::wg::biome::Source::Multi(l) => l.biomes.clone(),
        crate::wg::biome::Source::End => ["minecraft:the_end", "minecraft:end_highlands", "minecraft:end_midlands", "minecraft:small_end_islands", "minecraft:end_barrens"]
            .iter().map(|s| s.to_string()).collect(),
    }
}
fn biome_steps(b: &str) -> Vec<Vec<String>> {
    crate::wg::data().get("biome_features").get(b).arr().iter().map(|l| l.arr().iter().map(|e| e.s().to_string()).collect()).collect()
}
/// BiomeGenerationSettings.hasFeature (the flat set of every step's placed features).
pub fn biome_has(b: u16, placed: &str) -> bool {
    static S: std::sync::OnceLock<Vec<HashSet<String>>> = std::sync::OnceLock::new();
    let sets = S.get_or_init(|| biome_table().0.iter().map(|bi| biome_steps(&bi.name).into_iter().flatten().collect()).collect());
    sets.get(b as usize).map_or(false, |s| s.contains(placed))
}

/// FeatureSorter.buildFeaturesPerStep(possible biomes, features, true): a node per (feature index, step) in first-seen order, an edge from
/// each feature of a biome's flattened list to the next, a depth-first topological sort over the nodes in (step, index) order, reversed.
pub fn features_per_step(biomes: &[String]) -> Result<Vec<Step>, String> {
    let mut ids: HashMap<String, usize> = HashMap::new();
    let mut names: Vec<String> = vec![];
    // node = (step, featureIndex); TreeMap / TreeSet order = that tuple's order
    let mut map: BTreeMap<(usize, usize), BTreeSet<(usize, usize)>> = BTreeMap::new();
    let mut steps = 0;
    for b in biomes {
        let l3 = biome_steps(b);
        steps = steps.max(l3.len());
        let mut l2: Vec<(usize, usize)> = vec![];
        for (j, l) in l3.iter().enumerate() {
            for f in l {
                let k = *ids.entry(f.clone()).or_insert_with(|| { names.push(f.clone()); names.len() - 1 });
                l2.push((j, k));
            }
        }
        for j in 0..l2.len() {
            let set = map.entry(l2[j]).or_default();
            if j + 1 < l2.len() { set.insert(l2[j + 1]); }
        }
    }
    let mut done: BTreeSet<(usize, usize)> = BTreeSet::new();
    let mut prog: BTreeSet<(usize, usize)> = BTreeSet::new();
    let mut out: Vec<(usize, usize)> = vec![];
    fn dfs(map: &BTreeMap<(usize, usize), BTreeSet<(usize, usize)>>, done: &mut BTreeSet<(usize, usize)>, prog: &mut BTreeSet<(usize, usize)>,
           out: &mut Vec<(usize, usize)>, o: (usize, usize)) -> bool {
        if done.contains(&o) { return false; }
        if prog.contains(&o) { return true; }
        prog.insert(o);
        if let Some(next) = map.get(&o) { for &n in next { if dfs(map, done, prog, out, n) { return true; } } }
        prog.remove(&o);
        done.insert(o);
        out.push(o);
        false
    }
    let keys: Vec<(usize, usize)> = map.keys().copied().collect();
    for k in keys {
        if !done.contains(&k) && dfs(&map, &mut done, &mut prog, &mut out, k) { return Err("Feature order cycle found".into()); }
    }
    out.reverse();
    let reg = registry();
    let mut res = vec![];
    for j in 0..steps {
        let mut features = vec![];
        let mut index = HashMap::new();
        for &(s, k) in &out {
            if s != j { continue; }
            let n = &names[k];
            let Some(p) = reg.placed.get(n) else { return Err(format!("unknown placed feature {n}")) };
            index.insert(n.clone(), features.len());
            features.push(p.clone());
        }
        res.push(Step { features, index });
    }
    Ok(res)
}

/// UNIT structures (W4, W5): StructureStart.placeInChunk for every start of the structures of `step` intersecting chunk (cx, cz), each
/// structure seeded with random.setFeatureSeed(decoration_seed, its index among the step's structures, step) (structure::place::place_step).
/// Without a Placer (Decorator.structures None) nothing is placed.
pub fn place_structures(w: &mut World, pl: Option<&crate::wg::structure::place::Placer>, r: &mut Rng, decoration_seed: i64, step: usize, chunk: (i32, i32)) {
    if let Some(pl) = pl { crate::wg::structure::place::place_step(pl, w, r, decoration_seed, step, chunk.0, chunk.1); }
}

/// A world being decorated: chunks brought to CARVERS on demand, decorated in a given order.
pub struct Decorator<'a> {
    pub w: World<'a>,
    pub steps: Vec<Step>,
    /// Beardifier inputs per chunk (the structures unit provides them; tests read the oracle's beard.json)
    pub beards: HashMap<(i32, i32), Beard>,
    /// The structures whose pieces the features stage places (unit W5); None places none.
    pub structures: Option<crate::wg::structure::place::Placer<'a>>,
    /// Unit speed: the persistent CARVERS cache (wg/gcache.rs, SIM_GEN_CACHE); None makes every chunk.
    pub cache: Option<crate::wg::gcache::Cache>,
}
impl<'a> Decorator<'a> {
    pub fn new(wg: &'a WorldGen) -> Result<Decorator<'a>, String> {
        let steps = features_per_step(&possible_biomes(wg))?;
        Ok(Decorator { w: World::new(wg), steps, beards: HashMap::new(), structures: None, cache: None })
    }
    /// The chunk at CARVERS (generated when missing).
    pub fn ensure(&mut self, cx: i32, cz: i32) {
        if self.w.chunks.contains_key(&(cx, cz)) { return; }
        let beard = self.beards.get(&(cx, cz)).cloned().unwrap_or_default();
        let hit = self.cache.as_mut().and_then(|k| k.get((cx, cz), &beard));
        if let Some(h) = hit {
            if self.cache.as_ref().is_some_and(|k| k.check()) {
                let made = self.make((cx, cz), beard);
                assert!(crate::wg::gcache::same(&h, &made), "SIM_GEN_CACHE_CHECK: cached chunk {cx},{cz} differs from a fresh one");
            }
            self.w.chunks.insert((cx, cz), h);
            return;
        }
        let c = self.make((cx, cz), beard.clone());
        if let Some(k) = &self.cache { k.put(&c, &beard); }
        self.w.chunks.insert((cx, cz), c);
    }
    /// A chunk at CARVERS made by the generator (`ensure`'s work without the cache).
    fn make(&self, (cx, cz): (i32, i32), beard: Beard) -> FChunk {
        let (p, mask, post) = self.w.wg.generate_carved_post(cx, cz, beard);
        let mut c = FChunk::from_proto(&p, mask);
        for (x, y, z) in post { c.mark_post(x, y, z); }
        c
    }
    /// ChunkStatusTasks.generateFeatures for chunk (cx, cz): its 3 x 3 at CARVERS, the final heightmaps primed, applyBiomeDecoration.
    pub fn decorate(&mut self, cx: i32, cz: i32) {
        for dx in -1..=1 { for dz in -1..=1 { self.ensure(cx + dx, cz + dz); } }
        if let Some(c) = self.w.chunks.get_mut(&(cx, cz)) { c.prime(&[Hm::MotionBlocking, Hm::MotionBlockingNoLeaves, Hm::OceanFloor, Hm::WorldSurface]); }
        self.w.center = (cx, cz);
        let wg = self.w.wg;
        let (bx, bz) = (cx << 4, cz << 4);
        let origin = (bx, wg.level_min_y.div_euclid(16) * 16, bz);
        let mut r = Rng::worldgen(0);
        let l = r.set_decoration_seed(wg.rs.seed, bx, bz);
        let mut set: HashSet<u16> = HashSet::new();
        for dx in -1..=1 { for dz in -1..=1 {
            if let Some(c) = self.w.chunks.get(&(cx + dx, cz + dz)) { set.extend(c.biomes.iter().copied()); }
        } }
        let names: Vec<String> = set.iter().filter_map(|&b| biome_table().0.get(b as usize).map(|i| i.name.clone())).collect();
        let n = self.steps.len();
        for k in 0..STEPS.max(n) {
            // UNIT structures: the step's structure pieces come first
            place_structures(&mut self.w, self.structures.as_ref(), &mut r, l, k, (cx, cz));
            if k >= n { continue; }
            let mut is: BTreeSet<usize> = BTreeSet::new();
            for b in &names {
                let st = biome_steps(b);
                if let Some(list) = st.get(k) { for f in list { if let Some(&i) = self.steps[k].index.get(f) { is.insert(i); } } }
            }
            for p in is {
                let pl = self.steps[k].features[p].clone();
                r.set_feature_seed(l, p as i32, k as i32);
                features::place_placed(&pl, &mut self.w, &mut r, origin, true);
            }
        }
        if let Some(c) = self.w.chunks.get_mut(&(cx, cz)) { c.decorated = true; }
    }
}
/// The biome id of a name (u16::MAX when unknown).
pub fn biome(name: &str) -> u16 { biome_id(name) }

//! World generation inside the server (unit W6 of TASK-20261203-089, docs/proposed/fabric-engine/unit-W6.md): the level's ChunkGenerator from
//! level.dat's WorldGenSettings (noise with its settings, flat with its layers, debug) and the seed, and the chunks the server needs that no
//! saved region holds, generated through every ChunkStatus with the wg/ library (units W1-W4):
//!   STRUCTURE_STARTS / STRUCTURE_REFERENCES (wg/structure: the starts within 8 chunks, the Beardifier input of NOISE), BIOMES, NOISE,
//!   SURFACE, CARVERS (wg::WorldGen::generate_carved_post, with ChunkAccess.markPosForPostprocessing of doFill and carveBlock), FEATURES
//!   (wg::feature::Decorator over the 3 x 3), INITIALIZE_LIGHT / LIGHT (light.rs), SPAWN (NaturalSpawner.spawnMobsForChunkGeneration), FULL
//!   (the chunk into the level's tile, its biomes, structure starts and references, heightmaps read from the blocks) and the post-processing
//!   LevelChunk.postProcessGeneration runs when the chunk first ticks (the marks' fluid ticks and Block.updateFromNeighbourShapes, flags 20).
//! A chunk is needed when it lies within a player's generation radius (SIM_GEN_RADIUS, default SIM_VIEW, the chunks the front end serves),
//! is forced (forceload), is a portal's destination or the End's dragon arena, or a client asks for it; only chunks of the level's window
//! (dims.rs, serve::open) are generated (the tile is a window). A world whose every needed chunk is saved never makes a generator: the
//! WorldGen, the structure state and the decorator are made at the first missing chunk (SIM_WORLDGEN=0 turns generation off).
//! Order: the chunks to decorate in one batch are decorated sorted by (cz, cx), row by row from the north-west, as the oracle
//! (wg-oracle.md) decorates its requested chunks and their ring; vanilla's own order is a race between its worker threads.
use super::Server;
use crate::nbt::{comp, N};
use crate::tile::{Chunk, Section, MINY, SECS};
use crate::wg::feature::bs::{bs, S};
use crate::wg::feature::region::{FChunk, Hm};
use crate::wg::feature::Decorator;
use crate::wg::rand::Rng;
use crate::wg::structure::Structures;
use crate::wg::WorldGen;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;
#[path = "wgen_w8.rs"]
mod w8;
#[path = "wgen_w9.rs"]
mod w9;
#[path = "wgen_pool.rs"]
pub mod pool;
#[path = "wgen_w10.rs"]
pub mod w10;
#[path = "wgen_w11.rs"]
pub mod w11;
pub use w8::be_type;

/// The fluid index of FChunk.fluid_ticks as the registry names ticks are saved with.
const FLUID_NAMES: [&str; 4] = ["minecraft:water", "minecraft:flowing_water", "minecraft:lava", "minecraft:flowing_lava"];
const RAW: &str = include_str!("../../data/wg6-1.21.1.json");
/// data/wg6-1.21.1.json (gen_wg6.py): the biomes' creature_spawn_probability, the noise settings' disable_mob_generation, the flat default.
pub fn data() -> &'static crate::json::J {
    static D: std::sync::OnceLock<crate::json::J> = std::sync::OnceLock::new();
    D.get_or_init(|| crate::json::parse(RAW).unwrap_or(crate::json::J::Null))
}

/// The level's ChunkGenerator (WorldGenSettings.dimensions' generator).
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    /// NoiseBasedChunkGenerator with its noise settings id.
    Noise(String),
    /// FlatLevelSource: the layers bottom-up as (state, height) and the biome.
    Flat(Vec<(String, i32)>, String),
    /// DebugLevelSource.
    Debug,
}

/// A level's generation: its settings, and once a chunk is missing the generator with its decorator and structure state.
pub struct Gen {
    pub dim: u8, pub seed: i64, pub source: Source, pub features: bool,
    wg: Option<&'static WorldGen>,
    dec: Option<Decorator<'static>>,
    /// Unit W8: what structure pieces and features left beside the blocks (block entities, entities) for chunks not FULL yet, by chunk,
    /// and the block entities of the chunks made FULL (ChunkSerializer writes them with the chunk; `be_tags`).
    pending_bes: HashMap<(i32, i32), Vec<([i32; 3], N)>>, pending_ents: HashMap<(i32, i32), Vec<(String, [f64; 3], crate::wg::structure::tmpl::How)>>,
    pub bes: HashMap<(i32, i32), Vec<N>>,
    /// Unit W8: the CARVERS workers (wgen_pool.rs), made with the generator.
    pool: Option<pool::Pool>,
    /// The number of CARVERS workers (None: `pool::threads()`, SIM_GEN_THREADS).
    pub threads: Option<usize>,
    /// The chunks this level generated into its tile (FULL), in order.
    pub full: Vec<(i32, i32)>, full_set: HashSet<(i32, i32)>,
    /// Milliseconds spent: [setting up, structures + beards, CARVERS + FEATURES, FULL (tile, light, spawn, post)], and chunks made FULL.
    pub ms: [f64; 4], pub chunks: usize,
    /// The generation radius around a player (None: `radius()`), and the chunks a tick makes FULL for the players (None: `per_tick()`).
    pub radius: Option<i32>, pub per_tick: Option<usize>,
    /// The world folder, and whether the level's saved proto chunks were read (once, before the first generation).
    pub root: String, protos_read: bool,
    /// Unit W9: the exploration maps' search state (loot_map.rs).
    pub maps: super::loot_map::Maps,
}

/// WorldGenSettings of `root`/level.dat (the seed, generate_features, the dimension's generator), else the server's seed and the default
/// preset (minecraft:normal: noise with the dimension's settings).
pub fn settings(root: &str, dim: u8, server_seed: i64) -> (i64, Source, bool) {
    let key = super::dims::KEYS[dim as usize];
    let def = match dim { super::dims::NETHER => "minecraft:nether", super::dims::END => "minecraft:end", _ => "minecraft:overworld" };
    let l = if root.is_empty() { None } else { crate::rsupport::read_gz_nbt(&format!("{}/level.dat", root)) };
    let Some(w) = l.as_ref().and_then(|l| l.get("Data")).and_then(|d| d.get("WorldGenSettings")) else { return (server_seed, Source::Noise(def.into()), true) };
    let seed = w.get("seed").map_or(server_seed, |s| s.int());
    let features = w.get("generate_features").map_or(true, |v| v.int() != 0);
    let g = w.get("dimensions").and_then(|d| d.get(key)).and_then(|d| d.get("generator"));
    let src = match g {
        None => Source::Noise(def.into()),
        Some(g) => match g.get("type").map_or("", |t| t.str()) {
            "minecraft:flat" => {
                let s = g.get("settings");
                let layers = s.and_then(|s| s.get("layers")).map_or(vec![], |l| l.list().iter().map(|e| (e.get("block").map_or("minecraft:air", |b| b.str()).to_string(), e.get("height").map_or(1, |h| h.int() as i32))).collect());
                Source::Flat(layers, s.and_then(|s| s.get("biome")).map_or("minecraft:plains", |b| b.str()).to_string())
            }
            "minecraft:debug" => Source::Debug,
            _ => Source::Noise(match g.get("settings") { Some(N::Str(s)) => s.clone(), _ => def.into() }),
        },
    };
    (seed, src, features)
}

impl Gen {
    pub fn new(dim: u8, seed: i64, source: Source, features: bool) -> Gen {
        Gen { dim, seed, source, features, wg: None, dec: None, pending_bes: HashMap::new(), pending_ents: HashMap::new(), bes: HashMap::new(), pool: None, threads: None, full: vec![], full_set: HashSet::new(), ms: [0.0; 4], chunks: 0, radius: None, per_tick: None, root: String::new(), protos_read: false, maps: Default::default() }
    }
    fn dim_key(&self) -> &'static str { super::dims::KEYS[self.dim as usize] }
    /// The noise generator, its decorator and its structure state, made once (the WorldGen lives as long as the process: the decorator
    /// and the structure state borrow it).
    fn init(&mut self) -> Result<(), String> {
        if self.wg.is_some() { return Ok(()); }
        let Source::Noise(s) = &self.source else { return Ok(()) };
        let t = std::time::Instant::now(); // wall: profiling only (generation timing stats)
        let wg: &'static WorldGen = Box::leak(Box::new(WorldGen::new(self.seed, self.dim_key(), Some(s))?));
        // one pipeline with the library (wg7's oracle): the decorator places the structures of its own Placer (W5), whose starts give the
        // beards, the chunk's structures and the saved starts (generate_features false: no structures)
        let mut dec = Decorator::new(wg)?;
        dec.cache = crate::wg::gcache::Cache::open(self.seed, self.dim_key(), s);   // unit speed: SIM_GEN_CACHE (wg/gcache.rs)
        if self.features { dec.structures = Some(crate::wg::structure::place::Placer::new(wg)); }
        self.dec = Some(dec);
        self.pool = pool::Pool::new(self.threads.unwrap_or_else(pool::threads), self.seed, self.dim_key(), s.clone());
        self.wg = Some(wg);
        self.ms[0] += t.elapsed().as_secs_f64() * 1000.0;
        Ok(())
    }
    pub fn is_generated(&self, c: (i32, i32)) -> bool { self.full_set.contains(&c) }
    /// Unit speed: the CARVERS cache's (hits, misses) so far (SIM_PROF report).
    pub fn cache_stats(&self) -> (u64, u64) { self.dec.as_ref().and_then(|d| d.cache.as_ref()).map_or((0, 0), |k| (k.hits, k.misses)) }
    /// The level's structure state (the decorator's Placer).
    fn st(&self) -> Option<&Structures<'static>> { self.dec.as_ref().and_then(|d| d.structures.as_ref()).map(|p| &p.st) }
    /// The generated block entities of chunk (cx, cz) (None: the chunk was not generated here or has none).
    /// Unit W9: the marked exploration maps of a filled container (loot_map::resolve on this level's structures).
    pub fn w9_maps(&mut self, slots: &mut [super::items::Slot], origin: [f64; 3]) {
        let st = self.dec.as_ref().and_then(|d| d.structures.as_ref()).map(|p| &p.st);
        super::loot_map::resolve(st, slots, origin, &mut self.maps, &self.root);
    }
    pub fn be_tags(&self, cx: i32, cz: i32) -> Option<&Vec<N>> { self.bes.get(&(cx, cz)) }
    /// Whether the noise generator was made (a chunk was missing).
    pub fn made_generator(&self) -> bool { self.wg.is_some() }
    /// The structure starts of chunk (cx, cz) and the starts it references, as the chunk's NBT "structures" (ChunkSerializer.packStructureData:
    /// starts by structure id with id, ChunkX, ChunkZ, references 0, Children {id, BB, O, GD}; References as ChunkPos longs).
    pub fn structures_tag(&self, cx: i32, cz: i32) -> N {
        let (mut starts, mut refs): (Vec<(String, N)>, Vec<(String, N)>) = (vec![], vec![]);
        if let Some(st) = self.st() {
            for s in st.starts_in(cx, cz) {
                let ch: Vec<N> = s.pieces.iter().map(|p| {
                    let mut v = vec![("id", N::Str(p.id.to_string())), ("BB", N::Ints(p.bb.to_vec())), ("GD", N::Int(p.depth))];
                    if let Some(o) = p.o { v.push(("O", N::Int(match o.name() { "south" => 0, "west" => 1, "north" => 2, _ => 3 }))); }
                    comp(v)
                }).collect();
                starts.push((s.id.clone(), comp(vec![("id", N::Str(s.id.clone())), ("ChunkX", N::Int(cx)), ("ChunkZ", N::Int(cz)), ("references", N::Int(0)), ("Children", N::List(ch))])));
            }
            let mut by: Vec<(String, Vec<i64>)> = vec![];
            for s in st.references(cx, cz) {
                let l = (s.cx as u32 as i64) | ((s.cz as u32 as i64) << 32);
                match by.iter_mut().find(|e| e.0 == s.id) { Some(e) => { if !e.1.contains(&l) { e.1.push(l); } } None => by.push((s.id.clone(), vec![l])) }
            }
            refs = by.into_iter().map(|(k, v)| (k, N::Longs(v))).collect();
        }
        N::Comp(vec![("References".into(), N::Comp(refs)), ("starts".into(), N::Comp(starts))])
    }
}

/// FlatLevelSource.fillFromNoise of one chunk: each layer's state for its height from the level's bottom.
fn flat_column(d: &crate::data::Data, layers: &[(String, i32)], min_y: i32) -> Vec<(i32, u16)> {
    let mut out = vec![];
    let mut y = min_y;
    for (b, h) in layers {
        let id = d.bid(b.trim_start_matches("minecraft:"));
        for _ in 0..*h { if id != d.air { out.push((y, id)); } y += 1; }
    }
    out
}
/// DebugLevelSource.getBlockStateFor: every block state in registry order on a grid of odd x and z at y 70.
pub fn debug_state(d: &crate::data::Data, x: i32, z: i32) -> u16 {
    let n = d.unknown as usize;
    let w = (n as f64).sqrt().ceil() as i32;
    let h = (n as f32 / w as f32).ceil() as i32;
    if x > 0 && z > 0 && x % 2 != 0 && z % 2 != 0 {
        let (i, j) = (x / 2, z / 2);
        if i <= w && j <= h { let k = (i * w + j).abs() as usize; if k < n { return k as u16; } }
    }
    d.air
}

/// The generation radius around a player in chunks: SIM_GEN_RADIUS, else SIM_VIEW (the chunks the front end serves), else 4.
/// The chunks one tick makes FULL around the players: SIM_GEN_PER_TICK, else 1 (a chunk costs about 50 to 100 ms; a walking player
/// enters a new row of chunks about every 60 ticks).
pub fn per_tick() -> usize { static V: std::sync::OnceLock<usize> = std::sync::OnceLock::new(); *V.get_or_init(|| std::env::var("SIM_GEN_PER_TICK").ok().and_then(|v| v.parse().ok()).unwrap_or(1)) }
pub fn radius() -> i32 { static V: std::sync::OnceLock<i32> = std::sync::OnceLock::new(); *V.get_or_init(|| std::env::var("SIM_GEN_RADIUS").ok().or_else(|| std::env::var("SIM_VIEW").ok()).and_then(|v| v.parse::<f64>().ok()).unwrap_or(4.0) as i32) }

impl Server {
    /// The level's generation settings, set when the world is opened from a folder (serve::open) or a level is made (dims.rs): nothing
    /// is read or made until a chunk is missing. SIM_WORLDGEN=0 keeps the old behaviour (missing chunks stay unloaded).
    pub fn gen_enable(&mut self, root: &str, dim: u8) {
        if std::env::var("SIM_WORLDGEN").map_or(false, |v| v == "0") { return; }
        let seed = self.seed.trim().parse::<i64>().unwrap_or(self.saved.seqs.world_seed);
        let (seed, src, features) = settings(root, dim, seed);
        let mut g = Gen::new(dim, seed, src, features);
        g.root = root.to_string();
        self.wgen = Some(Box::new(g));
    }
    /// The chunks a level needs this tick (ChunkMap's tickets): each player's square of the generation radius, nearest first and at most
    /// `per_tick` of them (vanilla generates them on worker threads; they arrive over the next ticks), then the forced chunks and the
    /// dragon arena of the End (TicketType.DRAGON, radius 9 at 0, 0) while a player is there, all of them; generated where missing.
    pub fn gen_tick(&mut self) {
        let Some(g) = self.wgen.as_ref() else { return };
        let (r, budget, end) = (g.radius.unwrap_or_else(radius), g.per_tick.unwrap_or_else(per_tick), g.dim == super::dims::END);
        let grows = self.w10_grows();
        let t = self.s.tile.clone();
        let missing = |c: (i32, i32)| (grows || t.in_window(c.0, c.1)) && !t.has(c.0, c.1);   // unit W10: beyond the window too
        let centres: Vec<(i32, i32)> = self.players.iter().map(|p| ((p.pos[0].floor() as i32) >> 4, (p.pos[2].floor() as i32) >> 4)).collect();
        let mut near: Vec<(i32, (i32, i32))> = vec![];
        for &(cx, cz) in &centres { for z in cz - r..=cz + r { for x in cx - r..=cx + r {
            if !missing((x, z)) || near.iter().any(|e| e.1 == (x, z)) { continue; }
            let dist = centres.iter().map(|&(a, b)| (x - a).abs().max((z - b).abs())).min().unwrap_or(0);
            near.push((dist, (x, z)));
        } } }
        near.sort_by_key(|e| (e.0, e.1 .1, e.1 .0));
        let mut want: Vec<(i32, i32)> = near.into_iter().take(budget).map(|e| e.1).collect();
        want.extend(self.forced.iter().copied().filter(|&c| missing(c)));
        if end && !self.players.is_empty() { for z in -9..=9 { for x in -9..=9 { if missing((x, z)) { want.push((x, z)); } } } }
        drop(t);
        if !want.is_empty() { self.gen_chunks(&want); }
        self.w8_prefetch(&centres, r);
    }
    /// Before a player joins: the chunks around the world spawn (MinecraftServer.prepareLevels' spawn chunks, here the generation radius).
    pub fn gen_join(&mut self) {
        if self.wgen.is_none() { return; }
        let (x, z) = (self.spawn[0].floor() as i32, self.spawn[2].floor() as i32);
        let r = self.wgen.as_ref().and_then(|g| g.radius).unwrap_or_else(radius);
        self.gen_around(x >> 4, z >> 4, r);
    }
    /// The chunks within `r` of chunk (cx, cz) (a portal's destination, a joining player's spawn).
    pub fn gen_around(&mut self, cx: i32, cz: i32, r: i32) -> usize {
        if self.wgen.is_none() { return 0; }
        let want: Vec<(i32, i32)> = (cz - r..=cz + r).flat_map(|z| (cx - r..=cx + r).map(move |x| (x, z))).collect();
        self.gen_chunks(&want)
    }
    /// Brings every chunk of `want` that the window holds and no region file gave to FULL (module doc); the number made.
    pub fn gen_chunks(&mut self, want: &[(i32, i32)]) -> usize {
        if self.wgen.is_none() { return 0; }
        let grows = self.w10_grows();
        let t = self.s.tile.clone();
        let missing = |c: (i32, i32)| (grows || t.in_window(c.0, c.1)) && !t.has(c.0, c.1);   // unit W10: beyond the window too
        let mut todo: Vec<(i32, i32)> = want.iter().copied().filter(|&c| missing(c)).collect::<BTreeSet<_>>().into_iter().collect();
        drop(t);   // the tile is changed in place below (Rc::make_mut must not copy it)
        if todo.is_empty() { return 0; }
        todo.sort_by_key(|c| (c.1, c.0));
        let Some(mut g) = self.wgen.take() else { return 0 };
        let made = match g.source.clone() {
            Source::Noise(_) => match g.init() { Ok(()) => { if !g.protos_read { self.load_protos(&mut g); } self.w10_before_gen(&mut g, &todo); todo.retain(|c| !self.s.tile.has(c.0, c.1)); self.gen_noise(&mut g, &todo) } Err(_) => 0 },
            Source::Flat(..) if g.init_flat() => { if !g.protos_read { self.load_protos(&mut g); } self.w10_before_gen(&mut g, &todo); todo.retain(|c| !self.s.tile.has(c.0, c.1)); self.gen_noise(&mut g, &todo) }   // unit W9
            src => {
                let t0 = std::time::Instant::now(); // wall: profiling only (generation timing stats)
                let n = todo.len();
                for &c in &todo { let ch = self.gen_simple(&src, c); self.put_chunk(&mut g, c, ch, None); }
                for &c in &todo { self.finish_chunk(&g, c, vec![], None, vec![]); self.w8_full(&mut g, c); }
                g.ms[3] += t0.elapsed().as_secs_f64() * 1000.0;
                n
            }
        };
        g.chunks += made;
        self.wgen = Some(g);
        made
    }
    /// A flat or debug chunk (they have no features: FlatLevelSource with features off, the default flat preset).
    fn gen_simple(&self, src: &Source, c: (i32, i32)) -> Chunk {
        let d = &self.d;
        let mut secs = vec![Section::Uniform(d.air); SECS];
        let mut blocks = vec![d.air; 4096 * SECS];
        match src {
            Source::Flat(layers, _) => {
                let min_y = super::dims::dim_type(self.dims.dim).min_y;
                for (y, id) in flat_column(d, layers, min_y) {
                    if !(MINY..MINY + crate::tile::HEIGHT).contains(&y) { continue; }
                    let base = ((y - MINY) * 256) as usize;
                    for i in 0..256 { blocks[base + i] = id; }
                }
            }
            Source::Debug => {
                let barrier = d.bid("barrier");
                for z in 0..16 { for x in 0..16 {
                    let (ax, az) = (c.0 * 16 + x, c.1 * 16 + z);
                    blocks[((60 - MINY) * 256 + z * 16 + x) as usize] = barrier;
                    blocks[((70 - MINY) * 256 + z * 16 + x) as usize] = debug_state(d, ax, az);
                } }
            }
            Source::Noise(_) => {}
        }
        for (si, sec) in secs.iter_mut().enumerate() { *sec = Section::from_blocks(&blocks[si * 4096..(si + 1) * 4096]); }
        Chunk { secs }
    }

    // ---- the noise generator ----
    fn gen_noise(&mut self, g: &mut Gen, todo: &[(i32, i32)]) -> usize {
        let (cx0, cz0, w, h) = (self.s.tile.cx0, self.s.tile.cz0, self.s.tile.w, self.s.tile.h);
        let present: Vec<bool> = self.s.tile.chunks.iter().map(|c| c.is_some()).collect();
        let extra: crate::wg::fx::FxSet<(i32, i32)> = self.s.tile.extra.map.keys().copied().collect();   // unit W10
        let saved = |c: (i32, i32)| -> bool { if c.0 >= cx0 && c.1 >= cz0 && c.0 < cx0 + w && c.1 < cz0 + h { present[((c.1 - cz0) * w + c.0 - cx0) as usize] } else { extra.contains(&c) } };
        type Made = ((i32, i32), Chunk, (i32, i32, Vec<String>), Vec<(i32, i32, i32)>, Vec<i32>, Vec<((i32, i32, i32), u8)>);
        let mut made: Vec<Made> = vec![];
        // unit W8: what the decoration wrote into saved FULL neighbours (WorldGenRegion.setBlock into a LevelChunk), and those chunks
        let (mut writes, mut neighbours): (Vec<([i32; 3], u16)>, Vec<(i32, i32)>) = (vec![], vec![]);
        {
            let features = g.features;
            let Some(dec) = g.dec.as_mut() else { return 0 };
            // FEATURES needs the 3 x 3 of every chunk made FULL decorated (a FULL chunk of the tile counts as decorated)
            let mut need: BTreeSet<(i32, i32)> = BTreeSet::new();
            for &(cx, cz) in todo { for dz in -1..=1 { for dx in -1..=1 {
                let c = (cx + dx, cz + dz);
                if saved(c) || dec.w.chunks.get(&c).map_or(false, |f| f.decorated) { continue; }
                need.insert(c);
            } } }
            let mut order: Vec<(i32, i32)> = need.into_iter().collect();
            order.sort_by_key(|c| (c.1, c.0));
            // what each decoration reads: saved FULL chunks as decorated proto chunks (their writes are not kept: module doc), the rest
            // generated to CARVERS with the Beardifier input of their structures
            let t0 = std::time::Instant::now(); // wall: profiling only (generation timing stats)
            let mut loaded: Vec<(i32, i32)> = vec![];
            for &(cx, cz) in &order { for dz in -1..=1 { for dx in -1..=1 {
                let c = (cx + dx, cz + dz);
                if dec.w.chunks.contains_key(&c) { continue; }
                if saved(c) {
                    if let Some(f) = self.fchunk_of_tile(c, dec.w.wg) { dec.w.chunks.insert(c, f); loaded.push(c); }
                    continue;
                }
                if features && !dec.beards.contains_key(&c) { if let Some(pl) = dec.structures.as_ref() { dec.beards.insert(c, pl.st.beard(c.0, c.1)); } }
            } } }
            // the oracle's procedure (wg-oracle.md "Stages", wg7's set_oracle): the chunks made FULL are at CARVERS before the first chunk
            // is decorated, so a feature reading two chunks away sees their blocks (WorldGenRegion.getChunk: the chunk at its status)
            // unit W8: the CARVERS chunks this batch makes, on the workers (wgen_pool.rs), taken where `ensure` would make them
            let mut cv: Vec<(i32, i32)> = todo.iter().copied().filter(|&c| !saved(c)).collect();
            for &(cx, cz) in &order { for dz in -1..=1 { for dx in -1..=1 { let c = (cx + dx, cz + dz); if !saved(c) && !cv.contains(&c) { cv.push(c); } } } }
            g.ask_carvers(&cv);
            let pre: Vec<(i32, i32)> = todo.iter().copied().filter(|&c| !saved(c)).collect();
            g.carvers_on_workers(&pre);
            let Some(dec) = g.dec.as_mut() else { return 0 };
            for &c in todo { if !saved(c) { dec.ensure(c.0, c.1); } }
            g.ms[1] += t0.elapsed().as_secs_f64() * 1000.0;
            let t1 = std::time::Instant::now(); // wall: profiling only (generation timing stats)
            for &(cx, cz) in &order {
                let nine: Vec<(i32, i32)> = (-1..=1).flat_map(|dx| (-1..=1).map(move |dz| (cx + dx, cz + dz))).collect();
                g.carvers_on_workers(&nine);
                if let Some(dec) = g.dec.as_mut() { dec.decorate(cx, cz); }
            }
            let Some(dec) = g.dec.as_mut() else { return 0 };
            g.ms[2] += t1.elapsed().as_secs_f64() * 1000.0;
            // what the pieces left beside the blocks, by the chunk holding it (ProtoChunk.setBlockEntity / addEntity of the WorldGenRegion)
            for (p, n) in dec.w.bes.drain(..) { g.pending_bes.entry((p[0] >> 4, p[2] >> 4)).or_default().push((p, n)); }
            if let Some(pl) = dec.structures.as_ref() {
                let mut sink = pl.sink.borrow_mut();
                for (p, n) in sink.block_entities.drain(..) { g.pending_bes.entry((p[0] >> 4, p[2] >> 4)).or_default().push((p, n)); }
                for (id, v, h) in sink.entities.drain(..) { g.pending_ents.entry(((v[0].floor() as i32) >> 4, (v[2].floor() as i32) >> 4)).or_default().push((id, v, h)); }
            }
            for &c in todo {
                let Some(mut f) = dec.w.chunks.remove(&c) else { continue };
                dec.beards.remove(&c);
                let ch = self.tile_chunk(&f);
                let biomes: Vec<String> = f.biomes.iter().map(|&b| crate::wg::surface::biome_table().0.get(b as usize).map_or("plains".to_string(), |i| i.name.trim_start_matches("minecraft:").to_string())).collect();
                let hm = f.heightmap(Hm::MotionBlockingNoLeaves);
                made.push((c, ch, (f.min_y, f.height, biomes), std::mem::take(&mut f.post), hm, std::mem::take(&mut f.fluid_ticks)));
            }
            for &c in &loaded { if let Some(f) = dec.w.chunks.get(&c) { writes.extend(self.w8_diff(f, c)); } }
            for c in loaded { dec.w.chunks.remove(&c); neighbours.push(c); }
        }
        self.w8_write_saved(g, &writes, &neighbours);
        // FULL: the chunks into the tile, their structures, then light, spawn and post in the same order
        let t2 = std::time::Instant::now(); // wall: profiling only (generation timing stats)
        let mut rest = vec![];
        for (c, ch, bio, post, hm, ft) in made { self.put_chunk(g, c, ch, Some(bio)); rest.push((c, post, hm, ft)); }
        if g.features { if let Some(st) = g.st() { for (c, _, _, _) in &rest { add_structs(&mut self.saved.structs, st, *c); } } }
        let n = rest.len();
        for (c, post, hm, ft) in rest { self.finish_chunk(g, c, post, Some(hm), ft); self.w8_full(g, c); }
        g.ms[3] += t2.elapsed().as_secs_f64() * 1000.0;
        n
    }
    /// A saved chunk of the tile as a proto chunk at FEATURES (decorated), for its neighbours' decoration to read.
    fn fchunk_of_tile(&self, c: (i32, i32), wg: &WorldGen) -> Option<FChunk> {
        let b = bs();
        let same = b.d.blocks.len() == self.d.blocks.len();
        let (min_y, h) = (wg.level_min_y, wg.level_height);
        let n = crate::wg::chunk::NoiseOut { min_y, height: h, palette: vec!["minecraft:air".into()], blocks: vec![0; (h * 256) as usize] };
        let p = crate::wg::surface::Proto::from_noise(c.0, c.1, &n, vec![]);
        let mut f = FChunk::from_proto(&p, vec![]);
        // unit E2: a chunk without edits read from its tile sections (Sim::blk's own fallback), else cell by cell
        let edited = self.s.edits.keys().any(|&(x, _, z)| x >> 4 == c.0 && z >> 4 == c.1);
        for y in min_y..min_y + h { for z in 0..16 { for x in 0..16 {
            let id = if edited { self.s.blk(c.0 * 16 + x, y, c.1 * 16 + z)? } else { self.s.tile.get(c.0 * 16 + x, y, c.1 * 16 + z)? };
            let s = if same { id } else { b.from_str(&format!("minecraft:{}", self.d.block(id).name)).unwrap_or(b.air) };
            f.set_raw(x, y, z, s);
        } } }
        f.prime(&[Hm::WorldSurfaceWg, Hm::OceanFloorWg]);
        let bio = self.ents.biomes.map.get(&c);
        f.biomes = (0..(h >> 2) * 16).map(|i| {
            let (qy, q) = (i / 16, i % 16);
            let si = (((min_y + qy * 4) - MINY) >> 4).clamp(0, SECS as i32 - 1) as usize;
            let k = (((((min_y + qy * 4) - MINY) & 15) >> 2) << 4 | q) as usize;
            bio.and_then(|v| v.get(si)).and_then(|s| self.ents.biomes.names.get(s[k] as usize)).map_or(u16::MAX, |nm| crate::wg::surface::biome_id(&format!("minecraft:{nm}")))
        }).collect();
        f.decorated = true;
        Some(f)
    }
    /// The blocks of a decorated proto chunk as a tile chunk (the tile's sections from y -64; the cells outside the dimension's height air).
    fn tile_chunk(&self, f: &FChunk) -> Chunk {
        let b = bs();
        let same = b.d.blocks.len() == self.d.blocks.len();
        let mut map: HashMap<S, u16> = HashMap::new();
        let mut conv = |s: S| -> u16 {
            if same { return s; }
            *map.entry(s).or_insert_with(|| { let name = b.to_str(s); self.parse_state(&name).unwrap_or(self.d.air) })
        };
        let secs = (0..SECS).map(|si| {
            let y0 = MINY + si as i32 * 16;
            if y0 + 16 <= f.min_y || y0 >= f.min_y + f.height { return Section::Uniform(self.d.air); }
            let mut v = vec![self.d.air; 4096];
            for (i, c) in v.iter_mut().enumerate() { *c = conv(f.get((i & 15) as i32, y0 + (i >> 8) as i32, ((i >> 4) & 15) as i32)); }
            crate::anvil::section_from_blocks(&v)
        }).collect();
        Chunk { secs }
    }
    /// FULL: the chunk into the level's tile (the window holds it) and its biomes into the level's biome map (the quart grid per tile
    /// section, the dimension's quarts clamped as ChunkAccess.getNoiseBiome clamps them).
    fn put_chunk(&mut self, g: &mut Gen, c: (i32, i32), ch: Chunk, biomes: Option<(i32, i32, Vec<String>)>) {
        {
            let t = Rc::make_mut(&mut self.s.tile);
            if !t.in_window(c.0, c.1) { self.w10.seen.insert(c, self.now); }   // unit W10: beyond the window, after the extra chunks
            t.put(c.0, c.1, ch);
        }
        let (min_y, h, names) = match biomes {
            Some(b) => b,
            None => { let dt = super::dims::dim_type(g.dim); let b = match &g.source { Source::Flat(_, b) => b.trim_start_matches("minecraft:").to_string(), _ => "plains".into() }; (dt.min_y, dt.height, vec![b; (dt.height as usize / 4) * 16]) }
        };
        let bm = &mut self.ents.biomes;
        let mut ix = |n: &str| -> u16 { match bm.names.iter().position(|x| x == n) { Some(i) => i as u16, None => { bm.names.push(n.to_string()); (bm.names.len() - 1) as u16 } } };
        let qh = (h >> 2).max(1);
        let mut secs = vec![[0u16; 64]; SECS];
        for (si, sec) in secs.iter_mut().enumerate() { for k in 0..64 {
            let (qx, qy, qz) = (k & 3, k >> 4, (k >> 2) & 3);
            let y = MINY + si as i32 * 16 + qy as i32 * 4;
            let q = ((y - min_y) >> 2).clamp(0, qh - 1) as usize;
            sec[k] = ix(names.get((q * 4 + qz) * 4 + qx).map_or("plains", |s| s.as_str()));
        } }
        bm.map.insert(c, secs);
        crate::serve::mob::spawn::forget_cols(&self.s, c);                             // unit fast-spawn: only this chunk's columns (was every column)
        g.full.push(c);
        g.full_set.insert(c);
    }
    /// LIGHT (when the level's light is already built: otherwise its build lights every chunk), SPAWN, then the post-processing and
    /// ServerLevel.startTickingChunk (ChunkMap.prepareTickingChunk runs it right after postProcessGeneration): LevelChunkTicks.unpack of the
    /// fluid ticks generation scheduled (`ft`, ProtoChunkTicks order, delay 0: due at the current game time). Vanilla gives them the
    /// sub-tick orders -n..-1; the level's counter is unsigned here, so they take the next ones (as ticks read from a saved chunk do).
    fn finish_chunk(&mut self, g: &Gen, c: (i32, i32), post: Vec<(i32, i32, i32)>, hm: Option<Vec<i32>>, ft: Vec<((i32, i32, i32), u8)>) {
        crate::light::add_chunk(&mut self.s, c.0, c.1);
        crate::ticking::add_chunk(&mut self.s, c.0, c.1);                      // unit W10: its sections in the random tick index
        if let (Source::Noise(set), Some(hm)) = (&g.source, hm) {
            let off = data().get("disable_mob_generation").get(set).b();
            if !off { self.spawn_original_mobs(g, c, &hm); }
        }
        self.post_process(g, post);
        let now = self.s.rs.time.max(self.s.tick);
        for ((x, y, z), ty) in ft {
            let sub = self.s.rs.next_sub();
            self.s.fl.ticks.schedule([x, y, z], ty, now, 0, sub);
        }
    }
    /// LevelChunk.postProcessGeneration: the marks section by section in their order; a cell holding a fluid ticks it, a cell that is not
    /// a LiquidBlock gets Block.updateFromNeighbourShapes, set with flags 20.
    fn post_process(&mut self, g: &Gen, mut post: Vec<(i32, i32, i32)>) {
        post.sort_by_key(|p| p.1 >> 4);
        for (x, y, z) in post {
            let p = [x, y, z];
            let Some(st) = self.s.blk(x, y, z) else { continue };
            if crate::fluid::fluid_at(&mut self.s, p).is_some() { crate::fluid::tick_at(&mut self.s, p); }
            let Some(st2) = self.s.blk(x, y, z) else { continue };
            let _ = st;
            let name = self.d.block(st2).name.as_str();
            if name == "water" || name == "lava" { continue; }
            let ns = crate::redstone::shaped(&mut self.s, st2, p);
            let ns = self.w8_side_shapes(g, ns, p);
            crate::redstone::level_set(&mut self.s, p, ns, 20);
        }
    }
    /// NoiseBasedChunkGenerator.spawnOriginalMobs with NaturalSpawner.spawnMobsForChunkGeneration: a WorldgenRandom over a
    /// LegacyRandomSource seeded with setDecorationSeed(seed, minX, minZ); the biome at the chunk's corner at the top of the build height;
    /// packs of the biome's creatures while nextFloat < its creature probability. `hm`: the chunk's MOTION_BLOCKING_NO_LEAVES heightmap
    /// (getFirstAvailable, index z * 16 + x) as generation left it.
    fn spawn_original_mobs(&mut self, g: &Gen, c: (i32, i32), hm: &[i32]) {
        let (seed, dim) = (g.seed, g.dim);
        let dt = super::dims::dim_type(dim);
        let (i, j) = (c.0 * 16, c.1 * 16);
        let biome = self.w8_spawn_biome(g, i, dt.min_y + dt.height - 1, j);
        let list: Vec<(String, i32, i32, i32)> = self.ents.data.spawners.get(&biome).and_then(|b| b.get("creature")).cloned().unwrap_or_default();
        if list.is_empty() { return; }
        let prob = data().get("creature_probability").get(&biome).f() as f32;
        let mut r = Rng::legacy(0);
        r.set_decoration_seed(seed, i, j);
        // unit W8: the checks and finalizeSpawn draw on the WorldGenRegion's random (RandomState.getOrCreateRandomFactory(
        // "minecraft:worldgen_region_random").at(the chunk's world position)), standing in for the level's while the chunk's mobs spawn
        let region = g.wg.map(|wg| wg.rs.random.from_hash_of("minecraft:worldgen_region_random").fork_positional().at(i, 0, j));
        let had = region.is_some();
        if let Some(rr) = region { self.s.rt.random.swap_alt(Some(rr)); }
        self.spawn_packs(&list, prob, &mut r, c, hm, &dt);
        if had { self.s.rt.random.swap_alt(None); }
    }
    #[allow(clippy::too_many_arguments)]
    fn spawn_packs(&mut self, list: &[(String, i32, i32, i32)], prob: f32, r: &mut Rng, c: (i32, i32), hm: &[i32], dt: &super::dims::DimType) {
        use super::mob::{bb_of, collides, meets, spawn, Kind};
        let (i, j) = (c.0 * 16, c.1 * 16);
        let total: i32 = list.iter().map(|e| e.1).sum();
        while r.next_float() < prob {
            // WeightedRandomList.getRandom
            if total <= 0 { continue; }
            let mut w = r.next_int_b(total);
            let mut pick = None;
            for e in list.iter() { w -= e.1; if w < 0 { pick = Some(e.clone()); break; } }
            let Some((ty, _, minc, maxc)) = pick else { continue };
            let k = minc + r.next_int_b(1 + maxc - minc);
            let mut group: Option<spawn::Group> = None;
            let (mut l, mut m) = (i + r.next_int_b(16), j + r.next_int_b(16));
            let (n, o) = (l, m);
            let kind = Kind::of(&ty);
            for _p in 0..k {
                let mut done = false;
                let mut q = 0;
                while !done && q < 4 {
                    q += 1;
                    let Some(kind) = kind else { continue };   // a type the server does not model: never created
                    let pos = self.top_non_colliding(kind, l, m, hm, c, dt.ceiling, dt.min_y);
                    if !spawn::placement_ok(self, kind, pos) { continue; }
                    let (fw, fh, _) = kind.dims();
                    let d = (l as f64).clamp(i as f64 + fw as f64, i as f64 + 16.0 - fw as f64);
                    let e = (m as f64).clamp(j as f64 + fw as f64, j as f64 + 16.0 - fw as f64);
                    if collides(&self.s, &bb_of([d, pos[1] as f64, e], fw, fh)) { continue; }
                    if !spawn::spawn_rules(self, kind, [d.floor() as i32, pos[1], e.floor() as i32], "chunk_generation") { continue; }
                    let yaw = r.next_float() * 360.0;
                    let mut mob = self.new_mob(kind, [d, pos[1] as f64, e], yaw);
                    // Mob.checkSpawnRules (the walk target value) and checkSpawnObstruction
                    if super::mob::goals::walk_target(self, &mob, mob.cell()) < 0.0 { continue; }
                    let b = mob.bb();
                    if self.box_liquid(&b) && kind != Kind::Strider { continue; }
                    if self.entities_in(b, None).iter().any(|x| x.alive && meets(&x.bb(), &b)) { continue; }
                    self.finalize_spawn(&mut mob, "chunk_generation", &mut group);
                    self.add_mob(mob);
                    done = true;
                }
                l += r.next_int_b(5) - r.next_int_b(5);
                m += r.next_int_b(5) - r.next_int_b(5);
                while l < i || l >= i + 16 || m < j || m >= j + 16 {
                    l = n + r.next_int_b(5) - r.next_int_b(5);
                    m = o + r.next_int_b(5) - r.next_int_b(5);
                }
            }
        }
    }
    /// NaturalSpawner.getTopNonCollidingPos: the heightmap (MOTION_BLOCKING_NO_LEAVES for every creature), under a ceiling the first air
    /// below it then the first non-air below that, and the placement type's adjustSpawnPosition (ON_GROUND: one down when that cell is
    /// pathfindable by land: not a full collision cube).
    #[allow(clippy::too_many_arguments)]
    fn top_non_colliding(&self, kind: super::mob::Kind, x: i32, z: i32, hm: &[i32], c: (i32, i32), ceiling: bool, min_y: i32) -> [i32; 3] {
        let mut y = if (x >> 4, z >> 4) == c { hm.get(((z & 15) * 16 + (x & 15)) as usize).copied().unwrap_or(min_y) } else { min_y };
        let air = |s: &Server, y: i32| s.s.blk(x, y, z).map_or(true, |b| matches!(s.d.block(b).name.as_str(), "air" | "cave_air" | "void_air"));
        if ceiling {
            loop { y -= 1; if air(self, y) || y < min_y { break; } }
            loop { y -= 1; if !(air(self, y) && y > min_y) { break; } }
        }
        if kind == super::mob::Kind::Strider { return [x, y, z]; }
        let below = self.s.blk(x, y - 1, z).unwrap_or(self.d.air);
        if !crate::fluid::full_cube(&self.d, below) { [x, y - 1, z] } else { [x, y, z] }
    }
}

// ---- proto chunks on disk ----
/// The level's region folder under the world folder.
fn region_dir(root: &str, dim: u8) -> String {
    let f = super::dims::FOLDERS[dim as usize];
    if f.is_empty() { format!("{}/region", root) } else { format!("{}/{}/region", root, f) }
}
/// Heightmap's packed longs (SimpleBitStorage: ceillog2(height + 1) bits, values not spanning two longs) read back as first-available y.
fn unpack_heightmap(l: &[i64], min_y: i32, height: i32) -> Vec<i32> {
    let bits = (32 - (height as u32).leading_zeros()) as usize;
    let per = 64 / bits;
    (0..256).map(|i| (((l.get(i / per).copied().unwrap_or(0) as u64) >> ((i % per) * bits)) & ((1u64 << bits) - 1)) as i32 + min_y).collect()
}
const HMS: [Hm; 6] = [Hm::WorldSurfaceWg, Hm::WorldSurface, Hm::OceanFloorWg, Hm::OceanFloor, Hm::MotionBlocking, Hm::MotionBlockingNoLeaves];

impl Server {
    /// ChunkSerializer.write of the generated ProtoChunks that are not FULL (decorated: Status features; at CARVERS: Status carvers with
    /// CarvingMasks.AIR) into the level's region folder `dir`: sections (block states, biomes), Heightmaps (those the chunk keeps),
    /// PostProcessing, structures. A slot that holds a FULL chunk is never replaced.
    pub fn save_protos(&self, dir: &str, stamp: u32) -> Result<(), String> {
        let Some(g) = self.wgen.as_ref() else { return Ok(()) };
        let Some(dec) = g.dec.as_ref() else { return Ok(()) };
        let t = &self.s.tile;
        let loaded = |c: (i32, i32)| t.has(c.0, c.1);
        let mut by_reg: HashMap<(i32, i32), Vec<(i32, i32)>> = HashMap::new();
        for &c in dec.w.chunks.keys() { if !loaded(c) { by_reg.entry((c.0.div_euclid(32), c.1.div_euclid(32))).or_default().push(c); } }
        let b = bs();
        let same = b.d.blocks.len() == self.d.blocks.len();
        for ((rx, rz), list) in by_reg {
            let path = format!("{}/r.{}.{}.mca", dir, rx, rz);
            let mut raw = crate::anvil_save::read_raw(&path).unwrap_or_else(|| vec![None; 1024]);
            for c in list {
                let Some(f) = dec.w.chunks.get(&c) else { continue };
                let i = (c.1.rem_euclid(32) * 32 + c.0.rem_euclid(32)) as usize;
                if let Some(old) = raw[i].as_ref().and_then(|r| crate::anvil_save::decompress(&r.0)) {
                    if old.get("Status").map_or("", |s| s.str()) == "minecraft:full" { continue; }
                }
                let (min_s, max_s) = (f.min_y >> 4, (f.min_y + f.height) >> 4);
                let names: Vec<String> = crate::wg::surface::biome_table().0.iter().map(|i| i.name.clone()).collect();
                let mut secs = vec![];
                for sy in min_s..max_s {
                    let blocks: Vec<u16> = (0..4096).map(|k| { let s = f.get((k & 15) as i32, sy * 16 + (k >> 8) as i32, ((k >> 4) & 15) as i32); if same { s } else { self.parse_state(&b.to_str(s)).unwrap_or(self.d.air) } }).collect();
                    let q0 = ((sy * 16 - f.min_y) >> 2) as usize;
                    let cells: Vec<u16> = (0..64).map(|k| f.biomes.get((q0 + (k >> 4)) * 16 + (k & 15)).copied().unwrap_or(0)).collect();
                    secs.push(comp(vec![("Y", N::Byte(sy as i8)), ("block_states", crate::anvil_save::states_tag(&self.d, &blocks)), ("biomes", crate::anvil_save::biomes_tag(&names, &cells))]));
                }
                let mut hms = vec![];
                for h in HMS { if let Some(v) = f.hm_kept(h) { let mut a = [0i32; 256]; a.copy_from_slice(&v[..256]); hms.push((h.name(), crate::anvil_save::heightmap(&a, f.min_y, f.height))); } }
                let mut post: Vec<Vec<N>> = vec![vec![]; (max_s - min_s) as usize];
                for &(x, y, z) in &f.post { if let Some(l) = post.get_mut(((y >> 4) - min_s) as usize) { l.push(N::Short(((x & 15) | (y & 15) << 4 | (z & 15) << 8) as i16)); } }
                let mut v = vec![("DataVersion", N::Int(super::save::DATA_VERSION)), ("xPos", N::Int(c.0)), ("yPos", N::Int(min_s)), ("zPos", N::Int(c.1)),
                    ("LastUpdate", N::Long(self.s.tick)), ("InhabitedTime", N::Long(0)),
                    ("Status", N::Str(if f.decorated { "minecraft:features" } else { "minecraft:carvers" }.into())), ("sections", N::List(secs)),
                    ("Heightmaps", comp(hms)), ("PostProcessing", N::List(post.into_iter().map(N::List).collect())), ("structures", g.structures_tag(c.0, c.1))];
                // ProtoChunkTicks.save: the fluid ticks generation scheduled (SavedTick: i, x, y, z, t = 0, p = 0); written only when there are some
                if !f.fluid_ticks.is_empty() {
                    v.push(("fluid_ticks", N::List(f.fluid_ticks.iter().map(|&((x, y, z), k)| comp(vec![("i", N::Str(FLUID_NAMES[(k as usize).min(3)].into())),
                        ("x", N::Int(x)), ("y", N::Int(y)), ("z", N::Int(z)), ("t", N::Int(0)), ("p", N::Int(0))])).collect())));
                }
                if !f.decorated {
                    let mut words = vec![0i64; f.carving.len().div_ceil(64)];
                    for (k, &on) in f.carving.iter().enumerate() { if on { words[k / 64] |= 1 << (k % 64); } }
                    while words.last() == Some(&0) { words.pop(); }
                    v.push(("CarvingMasks", comp(vec![("AIR", N::Longs(words))])));
                }
                raw[i] = Some((crate::anvil_save::compress(&comp(v)), stamp));
            }
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            crate::anvil_save::write_region(&path, &raw)?;
        }
        Ok(())
    }
    /// The level's saved ProtoChunks at CARVERS or FEATURES within its window (ChunkSerializer.read), into the decorator: generation goes
    /// on from them as from the chunks it made itself (vanilla never decorates a chunk twice).
    fn load_protos(&mut self, g: &mut Gen) {
        g.protos_read = true;
        let Some(dec) = g.dec.as_mut() else { return };
        let dir = region_dir(&g.root, g.dim);
        if g.root.is_empty() || !std::path::Path::new(&dir).exists() { return; }
        let t = self.s.tile.clone();
        let (min_y, h) = (dec.w.wg.level_min_y, dec.w.wg.level_height);
        let mut regs: HashMap<(i32, i32), Option<crate::anvil::Region>> = HashMap::new();
        for z in 0..t.h { for x in 0..t.w {
            if t.chunks[(z * t.w + x) as usize].is_some() { continue; }
            let c = (t.cx0 + x, t.cz0 + z);
            let reg = regs.entry((c.0.div_euclid(32), c.1.div_euclid(32))).or_insert_with(|| crate::anvil::Region::open(&format!("{}/r.{}.{}.mca", dir, c.0.div_euclid(32), c.1.div_euclid(32))).ok());
            let Some(reg) = reg.as_mut() else { continue };
            let (lx, lz) = (c.0.rem_euclid(32) as usize, c.1.rem_euclid(32) as usize);
            if !reg.has(lx, lz) { continue; }
            let Ok(Some(root)) = reg.chunk_nbt(lx, lz) else { continue };
            if let Some(f) = self.proto_of(root, c, min_y, h) { dec.w.chunks.insert(c, f); }
        } }
    }
    /// ChunkSerializer.read of a stored proto chunk (Status features or carvers) as the decorator's FChunk (None for another status).
    fn proto_of(&self, mut root: N, c: (i32, i32), min_y: i32, h: i32) -> Option<FChunk> {
        {
            let status = root.get("Status").map_or("", |s| s.str()).to_string();
            if status != "minecraft:features" && status != "minecraft:carvers" { return None; }
            root.put("Status", N::Str("minecraft:full".into()));
            let mut unknown = HashMap::new();
            let ch = crate::anvil::chunk_sections(&root, &self.d, &mut unknown)?;
            let mut names = vec![];
            let bio = crate::anvil::chunk_biomes(&root, &mut names).unwrap_or_default();
            let n = crate::wg::chunk::NoiseOut { min_y, height: h, palette: vec!["minecraft:air".into()], blocks: vec![0; (h * 256) as usize] };
            let p = crate::wg::surface::Proto::from_noise(c.0, c.1, &n, vec![]);
            let mut f = FChunk::from_proto(&p, vec![false; (h * 256) as usize]);
            let b = bs();
            let same = b.d.blocks.len() == self.d.blocks.len();
            for y in min_y..min_y + h {
                let (si, yy) = (((y - MINY) >> 4) as usize, (y - MINY) & 15);
                let Some(sec) = ch.secs.get(si) else { continue };
                for k in 0..256usize {
                    let id = sec.get(((yy as usize) << 8) | k);
                    let s = if same { id } else { b.from_str(&format!("minecraft:{}", self.d.block(id).name)).unwrap_or(b.air) };
                    f.set_raw((k & 15) as i32, y, (k >> 4) as i32, s);
                }
            }
            f.biomes = (0..(h >> 2) * 16).map(|i| {
                let y = min_y + (i / 16) * 4;
                let (si, k) = (((y - MINY) >> 4).clamp(0, SECS as i32 - 1) as usize, ((((y - MINY) & 15) >> 2) << 4 | (i % 16)) as usize);
                bio.get(si).and_then(|s| names.get(s[k] as usize)).map_or(u16::MAX, |nm| crate::wg::surface::biome_id(&format!("minecraft:{nm}")))
            }).collect();
            if let Some(N::Comp(hm)) = root.get("Heightmaps") { for (k, v) in hm { if let (Some(t), N::Longs(l)) = (Hm::parse(k), v) { f.set_hm(t, unpack_heightmap(l, min_y, h)); } } }
            f.fluid_ticks.clear();
            for e in root.get("fluid_ticks").map_or(&[][..], |l| l.list()) {
                let (Some(i), Some(x), Some(y), Some(z)) = (e.get("i"), e.get("x"), e.get("y"), e.get("z")) else { continue };
                let Some(k) = FLUID_NAMES.iter().position(|n| *n == i.str()) else { continue };
                let t = ((x.int() as i32, y.int() as i32, z.int() as i32), k as u8);
                if !f.fluid_ticks.contains(&t) { f.fluid_ticks.push(t); }
            }
            f.post.clear();
            for (si, l) in root.get("PostProcessing").map_or(&[][..], |l| l.list()).iter().enumerate() {
                for v in l.list() { let k = v.int() as i32; f.post.push((c.0 * 16 + (k & 15), (min_y >> 4) * 16 + si as i32 * 16 + ((k >> 4) & 15), c.1 * 16 + ((k >> 8) & 15))); }
            }
            if let Some(N::Longs(w)) = root.get("CarvingMasks").and_then(|m| m.get("AIR")) {
                for (k, on) in f.carving.iter_mut().enumerate() { *on = w.get(k / 64).map_or(false, |x| (*x >> (k % 64)) & 1 != 0); }
            }
            f.decorated = status == "minecraft:features";
            Some(f)
        }
    }
}

/// The starts within reach of chunk `c` and the structures it references into the level's structure table (structs.rs).
fn add_structs(t: &mut super::structs::Structs, st: &Structures, c: (i32, i32)) {
    let mut refs: Vec<(String, Vec<(i32, i32)>)> = vec![];
    for s in st.references(c.0, c.1) {
        let name = s.id.trim_start_matches("minecraft:").to_string();
        let pieces: Vec<[i32; 6]> = s.pieces.iter().map(|p| p.bb).collect();
        if pieces.is_empty() { continue; }
        let mut bb = pieces[0];
        for p in &pieces[1..] { for i in 0..3 { bb[i] = bb[i].min(p[i]); bb[i + 3] = bb[i + 3].max(p[i + 3]); } }
        if crate::wg::structure::adaptation(&s.id) != crate::wg::Adapt::None { for i in 0..3 { bb[i] -= 12; bb[i + 3] += 12; } }
        t.starts.insert((name.clone(), s.cx, s.cz), super::structs::Start { pieces, bb });
        match refs.iter_mut().find(|e| e.0 == name) { Some(e) => { if !e.1.contains(&(s.cx, s.cz)) { e.1.push((s.cx, s.cz)); } } None => refs.push((name, vec![(s.cx, s.cz)])) }
    }
    if !refs.is_empty() { t.refs.insert(c, refs); }
}

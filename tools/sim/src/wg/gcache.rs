//! Unit speed (TASK-20261208-094, docs/proposed/sim-real/unit-speed.md): a persistent cache of chunks at CARVERS, so that a rerun of a
//! seed (and every other run on it) skips NOISE, SURFACE and CARVERS of the chunks an earlier run made. A chunk at CARVERS is a pure
//! function of the code, the seed, the dimension and its settings, the chunk and its Beardifier input (wgen_pool.rs makes the same blocks
//! on worker threads for that reason), so one entry is keyed by all of them: the directory by SIM_SRC_HASH (build.rs: every source and
//! data file of tools/sim), seed, dimension and a hash of the settings; the file by the chunk; inside it the beard's hash, checked on read.
//! What is stored is what FChunk::from_proto and the post marks make of WorldGen::generate_carved_post's result (the block states, the
//! biome ids, the carving mask, the post-processing marks in order); a hit rebuilds the same FChunk and primes the same heightmaps.
//! SIM_GEN_CACHE=dir turns it on; SIM_GEN_CACHE_CHECK=1 also generates every hit and stops the process when the two differ (the proof).
//! Nothing here reads a clock or changes a random draw: a hit and a miss leave the decorator in the same state.
use super::chunk::Beard;
use super::feature::region::{FChunk, Hm};
use std::path::PathBuf;

pub struct Cache { dir: PathBuf, check: bool, pub hits: u64, pub misses: u64 }

fn fnv(b: &[u8]) -> u64 { let mut h: u64 = 0xcbf29ce484222325; for &x in b { h ^= x as u64; h = h.wrapping_mul(0x100000001b3); } h }
pub fn beard_hash(b: &Beard) -> u64 { fnv(format!("{b:?}").as_bytes()) }

const MAGIC: &[u8; 8] = b"AIPGC\x01\0\0";

impl Cache {
    /// The cache of (seed, dimension, settings) under SIM_GEN_CACHE, None when the variable is unset or the folder cannot be made.
    pub fn open(seed: i64, dim: &str, settings: &str) -> Option<Cache> {
        let root = std::env::var("SIM_GEN_CACHE").ok().filter(|v| !v.is_empty())?;
        let dir = PathBuf::from(root).join(format!("{}-{seed}-{}-{:016x}", env!("SIM_SRC_HASH"), dim.replace([':', '/'], "_"), fnv(settings.as_bytes())));
        std::fs::create_dir_all(&dir).ok()?;
        Some(Cache { dir, check: std::env::var("SIM_GEN_CACHE_CHECK").is_ok_and(|v| v == "1"), hits: 0, misses: 0 })
    }
    /// A cache in `dir` (tests).
    pub fn at(dir: PathBuf, check: bool) -> Cache { Cache { dir, check, hits: 0, misses: 0 } }
    pub fn check(&self) -> bool { self.check }
    /// An entry for `c` exists (its beard is checked only when it is read).
    pub fn has(&self, c: (i32, i32)) -> bool { self.path(c).exists() }
    fn path(&self, c: (i32, i32)) -> PathBuf { self.dir.join(format!("c.{}.{}", c.0, c.1)) }
    /// The chunk at CARVERS made with `beard`, if an earlier run stored it.
    pub fn get(&mut self, c: (i32, i32), beard: &Beard) -> Option<FChunk> {
        let f = std::fs::read(self.path(c)).ok().and_then(|z| crate::inflate::zlib(&z).ok()).and_then(|d| decode(&d, c, beard_hash(beard)));
        if f.is_some() { self.hits += 1; } else { self.misses += 1; }
        f
    }
    /// Stores a chunk just made at CARVERS (before anything primed or decorated it): written to a temporary file and renamed, so a
    /// parallel run reads a whole entry or none.
    pub fn put(&self, f: &FChunk, beard: &Beard) {
        let d = encode(f, beard_hash(beard));
        let p = self.path((f.cx, f.cz));
        if p.exists() { return; }
        let tmp = self.dir.join(format!(".t{}.{}.{}", std::process::id(), f.cx, f.cz));
        if std::fs::write(&tmp, crate::deflate::zlib(&d)).is_ok() { let _ = std::fs::rename(&tmp, &p); }
    }
}

fn encode(f: &FChunk, bh: u64) -> Vec<u8> {
    let mut o = MAGIC.to_vec();
    for v in [f.cx, f.cz, f.min_y, f.height] { o.extend_from_slice(&v.to_le_bytes()); }
    o.extend_from_slice(&bh.to_le_bytes());
    let u16s = |o: &mut Vec<u8>, v: &[u16]| { o.extend_from_slice(&(v.len() as u32).to_le_bytes()); for x in v { o.extend_from_slice(&x.to_le_bytes()); } };
    u16s(&mut o, &f.blocks);
    u16s(&mut o, &f.biomes);
    o.extend_from_slice(&(f.carving.len() as u32).to_le_bytes());
    o.extend(f.carving.iter().map(|&b| b as u8));
    o.extend_from_slice(&(f.post.len() as u32).to_le_bytes());
    for &(x, y, z) in &f.post { for v in [x, y, z] { o.extend_from_slice(&v.to_le_bytes()); } }
    o
}

struct Rd<'a> { d: &'a [u8], i: usize }
impl<'a> Rd<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> { let s = self.d.get(self.i..self.i + n)?; self.i += n; Some(s) }
    fn u32(&mut self) -> Option<usize> { Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?) as usize) }
    fn i32(&mut self) -> Option<i32> { Some(i32::from_le_bytes(self.take(4)?.try_into().ok()?)) }
    fn u16s(&mut self) -> Option<Vec<u16>> { let n = self.u32()?; Some(self.take(n * 2)?.chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect()) }
}

fn decode(d: &[u8], c: (i32, i32), bh: u64) -> Option<FChunk> {
    let mut r = Rd { d, i: 0 };
    if r.take(8)? != MAGIC { return None; }
    let (cx, cz, min_y, height) = (r.i32()?, r.i32()?, r.i32()?, r.i32()?);
    if (cx, cz) != c || u64::from_le_bytes(r.take(8)?.try_into().ok()?) != bh { return None; }
    let blocks = r.u16s()?;
    let biomes = r.u16s()?;
    let n = r.u32()?; let carving: Vec<bool> = r.take(n)?.iter().map(|&b| b != 0).collect();
    let n = r.u32()?; let mut post = Vec::with_capacity(n);
    for _ in 0..n { post.push((r.i32()?, r.i32()?, r.i32()?)); }
    if r.i != d.len() { return None; }
    let mut f = FChunk::from_parts(cx, cz, min_y, height, blocks, biomes, carving);
    // FChunk::from_proto primes these two, then the post marks follow (Decorator::ensure)
    f.prime(&[Hm::WorldSurfaceWg, Hm::OceanFloorWg]);
    for (x, y, z) in post { f.mark_post(x, y, z); }
    Some(f)
}

/// The fields a cache entry holds, compared (SIM_GEN_CACHE_CHECK).
pub fn same(a: &FChunk, b: &FChunk) -> bool {
    (a.cx, a.cz, a.min_y, a.height) == (b.cx, b.cz, b.min_y, b.height) && a.blocks == b.blocks && a.biomes == b.biomes && a.carving == b.carving && a.post == b.post
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wg::WorldGen;

    /// A stored chunk reads back as the chunk FChunk::from_proto and the post marks make (blocks, biomes, mask, marks, primed
    /// heightmaps); another beard, or a damaged file, is a miss.
    #[test]
    fn sim_speed_gcache_roundtrip() {
        let g = WorldGen::new(7231798053515843605, "minecraft:overworld", None).expect("worldgen");
        let dir = std::env::temp_dir().join(format!("gcache-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut k = Cache::at(dir.clone(), false);
        for c in [(125, 125), (-3, 7)] {
            let (p, mask, post) = g.generate_carved_post(c.0, c.1, Beard::default());
            let mut f = FChunk::from_proto(&p, mask);
            for (x, y, z) in post { f.mark_post(x, y, z); }
            assert!(k.get(c, &Beard::default()).is_none());
            k.put(&f, &Beard::default());
            let r = k.get(c, &Beard::default()).expect("hit");
            assert!(same(&f, &r));
            for t in [Hm::WorldSurfaceWg, Hm::OceanFloorWg] { assert_eq!(f.hm_kept(t), r.hm_kept(t)); }
            let other = Beard { rigids: vec![], junctions: vec![(1, 2, 3)] };
            assert!(k.get(c, &other).is_none());
        }
        std::fs::write(dir.join("c.-3.7"), b"broken").unwrap();
        assert!(k.get((-3, 7), &Beard::default()).is_none());
        assert_eq!((k.hits, k.misses), (2, 5));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

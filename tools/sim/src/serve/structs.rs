//! Structures as the spawner reads them, and BiomeManager's zoom:
//!   the structure starts and references saved in the chunks (ChunkSerializer: "structures" -> "starts" (id, ChunkX, ChunkZ, Children with
//!   their BB) and "References" (per structure the start chunks as ChunkPos longs)); StructureStart.getBoundingBox (the pieces' box,
//!   Structure.adjustBoundingBox inflates it by 12 when the structure adapts the terrain); StructureManager.structureHasPieceAt;
//!   ChunkGenerator.getMobsAt (the first structure referenced at the position whose spawn_overrides has the category and one of whose
//!   starts holds the position: by piece or by the whole box) and NaturalSpawner.mobsAt (isInNetherFortressBounds: a monster over nether
//!   bricks inside a fortress piece takes the fortress list) and canSpawnMobAt.
//!   The overrides come from the game (data/loot-1.21.1.json `structures`): swamp hut (witch, cat), monument (guardian), fortress (blaze,
//!   zombified piglin, wither skeleton, skeleton, magma cube), pillager outpost (pillager), ancient city and trial chambers (nothing). The lists
//!   name every type; NaturalSpawner draws from them as vanilla does and spawns only the types the server models (Kind::of), so a family
//!   ported later spawns there without a change here.
//!   BiomeManager.getBiome: the seed-fuzzed choice among the 8 quart corners (getFiddledDistance with obfuscateSeed of the world seed), then
//!   ChunkAccess.getNoiseBiome (the quart y clamped to the build height).
//! Not modelled: starts in chunks outside the loaded area, the HashMap order of several structures referenced in one chunk (NBT order here).
use super::mob::spawn::Biomes;
use crate::nbt::N;
use crate::rsupport::lcg_next;
use std::collections::HashMap;

/// One structure start: its pieces' boxes and its own (adjusted) box, [minX, minY, minZ, maxX, maxY, maxZ].
#[derive(Clone, Debug, PartialEq)]
pub struct Start { pub pieces: Vec<[i32; 6]>, pub bb: [i32; 6] }
/// The starts by (structure, start chunk) and, per chunk, the structures referenced there with their start chunks.
#[derive(Default, Clone, Debug)]
pub struct Structs { pub starts: HashMap<(String, i32, i32), Start>, pub refs: HashMap<(i32, i32), Vec<(String, Vec<(i32, i32)>)>> }
fn inside(b: &[i32; 6], p: [i32; 3]) -> bool { p[0] >= b[0] && p[0] <= b[3] && p[2] >= b[2] && p[2] <= b[5] && p[1] >= b[1] && p[1] <= b[4] }
fn bare(s: &str) -> &str { s.trim_start_matches("minecraft:") }
impl Structs {
    /// ChunkSerializer.unpackStructureStart / unpackStructureReferences of one chunk.
    pub fn read(&mut self, root: &N, cx: i32, cz: i32) {
        let Some(st) = root.get("structures") else { return };
        if let Some(N::Comp(v)) = st.get("starts") {
            for (k, s) in v {
                if s.get("id").map_or("", |x| x.str()) == "INVALID" { continue; }
                let pieces: Vec<[i32; 6]> = s.get("Children").map_or(&[][..], |c| c.list()).iter().filter_map(|p| match p.get("BB") { Some(N::Ints(b)) if b.len() == 6 => Some([b[0], b[1], b[2], b[3], b[4], b[5]]), _ => None }).collect();
                if pieces.is_empty() { continue; }
                let mut bb = pieces[0];
                for p in &pieces[1..] { for i in 0..3 { bb[i] = bb[i].min(p[i]); bb[i + 3] = bb[i + 3].max(p[i + 3]); } }
                let name = bare(k).to_string();
                let adapt = super::loot::loot().structures.get(&name).get("terrain_adaptation").s().to_string();
                if !adapt.is_empty() && adapt != "none" { for i in 0..3 { bb[i] -= 12; bb[i + 3] += 12; } }
                let (sx, sz) = (s.get("ChunkX").map_or(cx as i64, |x| x.int()) as i32, s.get("ChunkZ").map_or(cz as i64, |x| x.int()) as i32);
                self.starts.insert((name, sx, sz), Start { pieces, bb });
            }
        }
        if let Some(N::Comp(v)) = st.get("References") {
            let mut out = vec![];
            for (k, r) in v {
                let l: Vec<(i32, i32)> = match r { N::Longs(l) => l.iter().map(|&x| (x as i32, (x >> 32) as i32)).collect(), _ => vec![] };
                if !l.is_empty() { out.push((bare(k).to_string(), l)); }
            }
            if !out.is_empty() { self.refs.insert((cx, cz), out); }
        }
    }
    /// StructureManager.fillStartsForStructure + the override's predicate: a start of `name` referenced from the position's chunk holds it.
    fn holds(&self, name: &str, starts: &[(i32, i32)], p: [i32; 3], piece: bool) -> bool {
        starts.iter().any(|c| self.starts.get(&(name.to_string(), c.0, c.1)).map_or(false, |s| if piece { s.pieces.iter().any(|b| inside(b, p)) } else { inside(&s.bb, p) }))
    }
    /// NaturalSpawner.mobsAt without the biome: the structure's list ([type, weight, min, max]) or None for the biome's.
    pub fn mobs_at(&self, cat: &str, p: [i32; 3], over_nether_bricks: bool) -> Option<Vec<(String, i32, i32, i32)>> {
        let refs = self.refs.get(&(p[0] >> 4, p[2] >> 4))?;
        let all = &super::loot::loot().structures;
        let list = |o: &crate::json::J| o.get("spawns").arr().iter().map(|e| (e.at(0).s().to_string(), e.at(1).i() as i32, e.at(2).i() as i32, e.at(3).i() as i32)).collect::<Vec<_>>();
        // isInNetherFortressBounds
        if cat == "monster" && over_nether_bricks {
            if let Some((_, s)) = refs.iter().find(|r| r.0 == "fortress") { if self.holds("fortress", s, p, true) { return Some(list(all.get("fortress").get("overrides").get("monster"))); } }
        }
        for (name, s) in refs {
            let o = all.get(name).get("overrides").get(cat);
            if o.is_null() { continue; }
            if self.holds(name, s, p, o.get("bounding_box").s() == "piece") { return Some(list(o)); }
        }
        None
    }
}

impl Biomes {
    /// ChunkAccess.getNoiseBiome through Level.getNoiseBiome at a quart position (plains where no chunk was read).
    pub fn noise_at_quart(&self, qx: i32, qy: i32, qz: i32) -> &str {
        let Some(c) = self.map.get(&(qx >> 2, qz >> 2)) else { return "plains" };
        let lo = crate::tile::MINY >> 2;
        let hi = lo + ((crate::tile::SECS as i32 * 16) >> 2) - 1;
        let n = qy.clamp(lo, hi);
        let si = (((n << 2) - crate::tile::MINY) >> 4).clamp(0, crate::tile::SECS as i32 - 1) as usize;
        let i = (((n & 3) << 4) | ((qz & 3) << 2) | (qx & 3)) as usize;
        self.names.get(c[si][i] as usize).map_or("plains", |s| s.as_str())
    }
    /// BiomeManager.getBiome with the obfuscated seed.
    pub fn zoomed(&self, p: [i32; 3], seed: i64) -> &str {
        let (i, j, k) = (p[0] - 2, p[1] - 2, p[2] - 2);
        let (l, m, n) = (i >> 2, j >> 2, k >> 2);
        let (d, e, f) = ((i & 3) as f64 / 4.0, (j & 3) as f64 / 4.0, (k & 3) as f64 / 4.0);
        let mut o = 0; let mut g = f64::INFINITY;
        for q in 0..8 {
            let (b1, b2, b3) = (q & 4 == 0, q & 2 == 0, q & 1 == 0);
            let v = fiddled_distance(seed, if b1 { l } else { l + 1 }, if b2 { m } else { m + 1 }, if b3 { n } else { n + 1 }, if b1 { d } else { d - 1.0 }, if b2 { e } else { e - 1.0 }, if b3 { f } else { f - 1.0 });
            if g > v { o = q; g = v; }
        }
        self.noise_at_quart(if o & 4 == 0 { l } else { l + 1 }, if o & 2 == 0 { m } else { m + 1 }, if o & 1 == 0 { n } else { n + 1 })
    }
}
/// BiomeManager.getFiddledDistance.
pub fn fiddled_distance(l: i64, i: i32, j: i32, k: i32, d: f64, e: f64, f: f64) -> f64 {
    let mut m = lcg_next(l, i as i64);
    m = lcg_next(m, j as i64); m = lcg_next(m, k as i64); m = lcg_next(m, i as i64); m = lcg_next(m, j as i64); m = lcg_next(m, k as i64);
    let g = fiddle(m);
    m = lcg_next(m, l);
    let h = fiddle(m);
    m = lcg_next(m, l);
    let n = fiddle(m);
    (f + n) * (f + n) + (e + h) * (e + h) + (d + g) * (d + g)
}
/// BiomeManager.getFiddle.
fn fiddle(l: i64) -> f64 { let d = (l >> 24).rem_euclid(1024) as f64 / 1024.0; (d - 0.5) * 0.9 }

#[cfg(test)]
mod tests {
    use super::*;
    fn comp(v: Vec<(&str, N)>) -> N { N::Comp(v.into_iter().map(|(k, x)| (k.to_string(), x)).collect()) }
    /// A swamp hut's start and reference: inside its piece the monster list is the witch's (and the creature list the cat's), outside the
    /// biome's; a fortress over nether bricks; an outpost's full box is inflated by 12 (beard_thin).
    #[test]
    fn structure_spawn_overrides_loot9j() {
        let mut s = Structs::default();
        let hut = comp(vec![("id", N::Str("minecraft:swamp_hut".into())), ("ChunkX", N::Int(2)), ("ChunkZ", N::Int(3)), ("Children", N::List(vec![comp(vec![("BB", N::Ints(vec![32, 64, 48, 38, 70, 56]))])]))]);
        let r = ((3i64) << 32) | 2;
        let root = comp(vec![("structures", comp(vec![("starts", comp(vec![("minecraft:swamp_hut", hut)])), ("References", comp(vec![("minecraft:swamp_hut", N::Longs(vec![r]))]))]))]);
        s.read(&root, 2, 3);
        assert_eq!(s.mobs_at("monster", [34, 65, 50], false), Some(vec![("witch".to_string(), 1, 1, 1)]));
        assert_eq!(s.mobs_at("creature", [34, 65, 50], false), Some(vec![("cat".to_string(), 1, 1, 1)]));
        assert_eq!(s.mobs_at("ambient", [34, 65, 50], false), None);
        assert_eq!(s.mobs_at("monster", [34, 80, 50], false), None);
        assert_eq!(s.mobs_at("monster", [0, 65, 0], false), None);
        let fort = comp(vec![("id", N::Str("minecraft:fortress".into())), ("ChunkX", N::Int(0)), ("ChunkZ", N::Int(0)), ("Children", N::List(vec![comp(vec![("BB", N::Ints(vec![0, 60, 0, 10, 70, 10]))])]))]);
        let root = comp(vec![("structures", comp(vec![("starts", comp(vec![("minecraft:fortress", fort)])), ("References", comp(vec![("minecraft:fortress", N::Longs(vec![0]))]))]))]);
        s.read(&root, 0, 0);
        let l = s.mobs_at("monster", [5, 65, 5], true).unwrap_or_default();
        assert_eq!(l.iter().map(|e| e.0.as_str()).collect::<Vec<_>>(), vec!["blaze", "zombified_piglin", "wither_skeleton", "skeleton", "magma_cube"]);
        assert_eq!(l.iter().map(|e| e.1).sum::<i32>(), 28);
        let out = comp(vec![("id", N::Str("minecraft:pillager_outpost".into())), ("ChunkX", N::Int(10)), ("ChunkZ", N::Int(10)), ("Children", N::List(vec![comp(vec![("BB", N::Ints(vec![160, 70, 160, 170, 90, 170]))])]))]);
        let root = comp(vec![("structures", comp(vec![("starts", comp(vec![("minecraft:pillager_outpost", out)]))]))]);
        s.read(&root, 10, 10);
        assert_eq!(s.starts.get(&("pillager_outpost".to_string(), 10, 10)).map(|x| x.bb), Some([148, 58, 148, 182, 102, 182]));
    }
    /// BiomeManager: the fiddle is (floorMod(l >> 24, 1024) / 1024 - 0.5) * 0.9; the zoom picks one of the 8 corner quarts, close to the
    /// block's own; ChunkAccess clamps the quart y.
    #[test]
    fn biome_zoom_loot9j() {
        assert_eq!(fiddle(0), -0.45);
        assert_eq!(fiddle(512 << 24), 0.0);
        let mut b = Biomes::default();
        b.names = vec!["plains".into(), "desert".into()];
        let mut secs = vec![[0u16; 64]; crate::tile::SECS];
        // chunk (0, 0): desert in the quart x = 1 column of every section
        for s in secs.iter_mut() { for i in 0..64 { if i & 3 == 1 { s[i] = 1; } } }
        b.map.insert((0, 0), secs);
        assert_eq!(b.noise_at_quart(1, -100, 0), "desert");
        assert_eq!(b.noise_at_quart(1, 1000, 0), "desert");
        assert_eq!(b.noise_at_quart(0, 16, 0), "plains");
        let seed = crate::rsupport::obfuscate_seed(12345);
        // deep inside the desert quart column (x 5..6) the zoom stays there for most cells; outside the chunk it is plains
        let n = (0..16).filter(|&z| b.zoomed([6, 64, z], seed) == "desert").count();
        assert!(n >= 8, "{}", n);
        assert_eq!(b.zoomed([100, 64, 100], seed), "plains");
        // the choice is a function of the seed: two seeds disagree somewhere on the column's edge
        let s2 = crate::rsupport::obfuscate_seed(999);
        assert!((0..64).any(|i| b.zoomed([3 + (i & 3), 60 + (i >> 2), 7], seed) != b.zoomed([3 + (i & 3), 60 + (i >> 2), 7], s2)));
    }
}

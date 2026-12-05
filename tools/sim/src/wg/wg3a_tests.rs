//! Unit W3a tests: the feature engine against vanilla's rules (random sources, providers, the sorter, the region) and the oracle comparison
//! of the FEATURES stage in the oracle's own decoration order (SIM_WG_ORACLE; docs/proposed/fabric-engine/wg-oracle.md), without the
//! cells of trees (unit W3b).
use super::chunk::{Adapt, Beard};
use super::feature::bs::{bs, Dir};
use super::feature::features::{hash_order, java_round};
use super::feature::place::{registry, Anchor, HeightP, IntP, Pred};
use super::feature::region::{FChunk, Hm, World};
use super::feature::{features_per_step, possible_biomes, Decorator};
use super::rand::Rng;
use super::*;
use crate::json::{self, J};
use std::collections::HashMap;

#[test]
fn wg3a_worldgen_random_is_bit_random_over_xoroshiro() {
    // WorldgenRandom(Xoroshiro).next(bits) = nextLong() >>> (64 - bits); nextLong = next(32) << 32 + next(32)
    let mut a = Rng::worldgen(42);
    let mut x = crate::rsupport::Xoro::new(42);
    let hi = ((x.next_long() as u64) >> 32) as i32;
    let lo = ((x.next_long() as u64) >> 32) as i32;
    assert_eq!(a.next_long(), ((hi as i64) << 32).wrapping_add(lo as i64));
    let mut b = Rng::worldgen(7);
    let v: Vec<i32> = (0..100).map(|_| b.next_int_b(10)).collect();
    assert!(v.iter().all(|&k| (0..10).contains(&k)));
    // setSeed keeps the cached gaussian
    let mut g = Rng::worldgen(3);
    let _ = g.next_gaussian();
    let mut h = g.clone();
    h.set_seed(99);
    let mut g2 = Rng::worldgen(3);
    let first = g2.next_gaussian();
    let second = g2.next_gaussian();
    assert_ne!(first, second);
    assert_eq!(h.next_gaussian(), second);
}

#[test]
fn wg3a_decoration_and_feature_seeds() {
    let mut r = Rng::worldgen(0);
    let l = r.set_decoration_seed(42, 16, -32);
    let mut r2 = Rng::worldgen(42);
    let m = r2.next_long() | 1;
    let n = r2.next_long() | 1;
    assert_eq!(l, (16i64.wrapping_mul(m)).wrapping_add((-32i64).wrapping_mul(n)) ^ 42);
    r.set_feature_seed(l, 3, 6);
    let mut r3 = Rng::worldgen(l + 3 + 60000);
    assert_eq!(r.next_long(), r3.next_long());
}

#[test]
fn wg3a_block_states_round_trip_and_facts() {
    let b = bs();
    for s in ["minecraft:stone", "minecraft:water[level=0]", "minecraft:grass_block[snowy=false]", "minecraft:oak_leaves[distance=7,persistent=false,waterlogged=false]",
        "minecraft:glow_lichen[down=false,east=false,north=true,south=false,up=false,waterlogged=false,west=false]"] {
        let id = b.from_str(s).unwrap_or_else(|| panic!("{s}"));
        assert_eq!(b.to_str(id), s);
    }
    let water = b.water;
    assert!(b.water(water) && b.source(water) && b.has(water, super::feature::bs::F_LIQUID));
    assert!(b.has(b.id("stone"), super::feature::bs::F_SOLID));
    assert!(!b.has(b.id("short_grass"), super::feature::bs::F_SOLID));
    assert!(b.has(b.id("short_grass"), super::feature::bs::F_REPL));
    assert!(b.sturdy(b.id("stone"), Dir::Up));
    assert!(b.tag(b.id("deepslate"), "minecraft:deepslate_ore_replaceables"));
    assert!(b.tag(b.id("grass_block"), "minecraft:dirt"));
    assert_eq!(b.tag_list("minecraft:coral_blocks").len(), 5);
    assert!(b.water(b.id("kelp")) && b.water(b.from_str("minecraft:oak_stairs[facing=north,half=bottom,shape=straight,waterlogged=true]").unwrap_or(0)));
}

#[test]
fn wg3a_value_and_height_providers() {
    let j = |s: &str| json::parse(s).unwrap_or(J::Null);
    let mut r = Rng::worldgen(5);
    let u = IntP::parse(&j(r#"{"type":"minecraft:uniform","min_inclusive":2,"max_inclusive":6}"#));
    for _ in 0..200 { let v = u.sample(&mut r); assert!((2..=6).contains(&v)); }
    assert!(matches!(IntP::parse(&j("4")), IntP::C(4)));
    let t = HeightP::parse(&j(r#"{"type":"minecraft:trapezoid","min_inclusive":{"absolute":-24},"max_inclusive":{"absolute":56},"plateau":0}"#));
    for _ in 0..200 { let v = t.sample(&mut r, (-64, 384)); assert!((-24..=56).contains(&v)); }
    assert_eq!(Anchor::parse(&j(r#"{"below_top":0}"#)).resolve((-64, 384)), 319);
    assert_eq!(Anchor::parse(&j(r#"{"above_bottom":5}"#)).resolve((0, 128)), 5);
    assert_eq!(java_round(2.5), 3);
    assert_eq!(java_round(-2.5), -2);
}

#[test]
fn wg3a_feature_order_matches_vanilla_rules() {
    let g = WorldGen::new(1, "minecraft:overworld", None).unwrap_or_else(|e| panic!("{e}"));
    let steps = features_per_step(&possible_biomes(&g)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(steps.len(), 11);
    // within every biome, the features of a step keep the biome's own order
    for b in possible_biomes(&g) {
        for (k, l) in data().get("biome_features").get(&b).arr().iter().enumerate() {
            let ix: Vec<usize> = l.arr().iter().map(|f| steps[k].index[f.s()]).collect();
            assert!(ix.windows(2).all(|w| w[0] < w[1]), "{b} step {k}");
        }
    }
    assert!(registry().placed.contains_key("minecraft:ore_diamond"));
    let n = WorldGen::new(1, "minecraft:the_nether", None).unwrap_or_else(|e| panic!("{e}"));
    assert!(features_per_step(&possible_biomes(&n)).is_ok());
}

#[test]
fn wg3a_hash_set_order_follows_blockpos_hash() {
    let v = vec![(0, 64, 0), (1, 64, 0), (0, 64, 1)];
    let o = hash_order(v.clone());
    assert_eq!(o.len(), 3);
    // Vec3i.hashCode (y + z * 31) * 31 + x: (0,64,0) = 1984, (1,64,0) = 1985, (0,64,1) = 2945; buckets 1984 & 15 = 0, 1, 2945 & 15 = 1
    assert_eq!(o, vec![(0, 64, 0), (1, 64, 0), (0, 64, 1)]);
}

#[test]
fn wg3a_region_refuses_writes_outside_three_by_three_and_keeps_heightmaps() {
    let g = WorldGen::new(1, "minecraft:overworld", None).unwrap_or_else(|e| panic!("{e}"));
    let mut w = World::new(&g);
    let n = NoiseOut { min_y: -64, height: 384, palette: vec!["minecraft:air".into(), "minecraft:stone".into()], blocks: {
        let mut v = vec![0u8; 384 * 256];
        for y in 0..100 { for i in 0..256 { v[y * 256 + i] = 1; } }
        v
    } };
    for cx in -2..=2 { for cz in -2..=2 {
        let p = super::surface::Proto::from_noise(cx, cz, &n, vec![]);
        w.chunks.insert((cx, cz), FChunk::from_proto(&p, vec![]));
    } }
    w.center = (0, 0);
    let b = bs();
    assert!(w.set((15, 40, 15), b.id("stone")));
    assert!(w.set((-16, 40, 31), b.id("stone")));
    assert!(!w.set((32, 40, 0), b.id("stone")));
    assert_eq!(w.refused, 1);
    assert_eq!(w.height(Hm::WorldSurfaceWg, 3, 3), 36);
    assert_eq!(w.height(Hm::MotionBlocking, 3, 3), 36);
    w.set((3, 50, 3), b.water);
    assert_eq!(w.height(Hm::MotionBlocking, 3, 3), 51);
    assert_eq!(w.height(Hm::OceanFloor, 3, 3), 36);
    // the worldgen heightmaps stay as CARVERS left them
    assert_eq!(w.height(Hm::WorldSurfaceWg, 3, 3), 36);
    // a section write (ore) does not move the heightmaps
    w.set_raw((4, 60, 4), b.id("stone"));
    assert_eq!(w.height(Hm::WorldSurface, 4, 4), 36);
    assert!(Pred::parse(&json::parse(r#"{"type":"minecraft:matching_blocks","blocks":"minecraft:air"}"#).unwrap_or(J::Null)).test(&mut w, (5, 37, 5)));
}

#[test]
fn wg3a_can_survive_rules() {
    let g = WorldGen::new(1, "minecraft:overworld", None).unwrap_or_else(|e| panic!("{e}"));
    let mut w = World::new(&g);
    let n = NoiseOut { min_y: -64, height: 384, palette: vec!["minecraft:air".into(), "minecraft:grass_block[snowy=false]".into(), "minecraft:sand".into()], blocks: {
        let mut v = vec![0u8; 384 * 256];
        for i in 0..256 { v[127 * 256 + i] = if i % 16 < 8 { 1 } else { 2 }; }
        v
    } };
    let p = super::surface::Proto::from_noise(0, 0, &n, vec![]);
    w.chunks.insert((0, 0), FChunk::from_proto(&p, vec![]));
    let b = bs();
    use super::feature::survive::can_survive;
    assert!(can_survive(&w, b.id("poppy"), (2, 64, 2)));
    assert!(!can_survive(&w, b.id("poppy"), (12, 64, 2)));
    assert!(can_survive(&w, b.id("cactus"), (12, 64, 2)));
    assert!(!can_survive(&w, b.id("sugar_cane"), (2, 64, 2)));
    w.set((3, 63, 2), b.water);
    assert!(can_survive(&w, b.id("sugar_cane"), (2, 64, 2)));
    assert!(can_survive(&w, b.id("stone"), (2, 100, 2)));
}

// ---------------------------------------------------------------- the oracle

fn oracle_dir(name: &str) -> Option<String> {
    let root = std::env::var("SIM_WG_ORACLE").ok()?;
    let d = format!("{root}/{name}");
    if std::path::Path::new(&format!("{d}/done.json")).exists() { Some(d) } else { None }
}
fn read(p: &str) -> Option<J> { json::parse(&std::fs::read_to_string(p).ok()?).ok() }
fn beard_of(b: &J, key: &str) -> Beard {
    let e = b.get(key);
    Beard {
        rigids: e.get("rigids").arr().iter().map(|r| ([0, 1, 2, 3, 4, 5].map(|i| r.at(i).i() as i32), Adapt::parse(r.at(6).s()), r.at(7).i() as i32)).collect(),
        junctions: e.get("junctions").arr().iter().map(|j| (j.at(0).i() as i32, j.at(1).i() as i32, j.at(2).i() as i32)).collect(),
    }
}
/// Blocks that belong to trees, huge mushrooms and huge fungi (unit W3b): masked out of the comparison.
fn tree_block(n: &str) -> bool {
    let n = n.trim_start_matches("minecraft:");
    let n = n.split('[').next().unwrap_or(n);
    n.ends_with("_log") || n.ends_with("_wood") || n.ends_with("_leaves") || n.ends_with("_stem") || n.ends_with("_hyphae") || n == "mushroom_stem"
        || n == "brown_mushroom_block" || n == "red_mushroom_block" || n == "nether_wart_block" || n == "warped_wart_block" || n == "shroomlight"
        || n == "vine" || n == "bee_nest" || n == "cocoa" || n == "mangrove_roots" || n == "muddy_mangrove_roots" || n == "moss_carpet"
        || n == "weeping_vines" || n == "weeping_vines_plant" || n == "podzol"
}

/// Decorates the oracle's chunks and their ring in done.json's featuresOrder and compares every requested chunk's blocks, leaving out the
/// cells of trees (oracle cells holding a tree block, and the dirt a trunk put under itself).
fn features_oracle(name: &str, dim: &str) {
    let Some(dir) = oracle_dir(name) else { println!("SKIP features {name}: SIM_WG_ORACLE unset or no {name}"); return };
    let done = read(&format!("{dir}/done.json")).unwrap_or(J::Null);
    let seed_s = done.get("seed").s().to_string();
    let seed: i64 = seed_s.parse().unwrap_or(0);
    let beard = read(&format!("{dir}/beard.json")).unwrap_or(J::Null);
    let req = read(&format!("{dir}/request.json")).unwrap_or(J::Null);
    let g = WorldGen::new(seed, dim, None).unwrap_or_else(|e| panic!("{e}"));
    let mut d = Decorator::new(&g).unwrap_or_else(|e| panic!("{e}"));
    for (k, _) in beard.obj() {
        let mut it = k.split('_');
        if let (Some(a), Some(c)) = (it.next().and_then(|v| v.parse::<i32>().ok()), it.next().and_then(|v| v.parse::<i32>().ok())) { d.beards.insert((a, c), beard_of(&beard, k)); }
    }
    let t0 = std::time::Instant::now();
    let order = done.get("featuresOrder").arr();
    for c in order { d.decorate(c.at(0).i() as i32, c.at(1).i() as i32); }
    let ms = t0.elapsed().as_secs_f64() * 1000.0 / order.len().max(1) as f64;
    let b = bs();
    let (mut exact_cells, mut cells, mut exact_chunks, mut chunks) = (0u64, 0u64, 0, 0);
    let mut pairs: HashMap<(String, String), u64> = HashMap::new();
    let mut per_chunk = vec![];
    // chunks with no structure start referenced in the requested chunks of their 3 x 3 (structure pieces are unit W4)
    let sj = read(&format!("{dir}/structures.json")).unwrap_or(J::Null);
    let has_ref = |x: i32, z: i32| !sj.get(&format!("{x}_{z}")).arr().is_empty();
    let (mut free_exact, mut free_cells, mut free_chunks, mut free_ok) = (0u64, 0u64, 0, 0);
    let dbg = std::env::var("W3A_DEBUG_CHUNK").unwrap_or_default();
    for c in req.get("chunks").arr() {
        let (cx, cz) = (c.at(0).i() as i32, c.at(1).i() as i32);
        let Some(o) = read(&format!("{dir}/features/{cx}_{cz}.json")) else { continue };
        let Some(ch) = d.w.chunks.get(&(cx, cz)) else { continue };
        chunks += 1;
        let pal: Vec<&str> = o.get("palette").arr().iter().map(|p| p.s()).collect();
        let min_y = o.get("minY").i() as i32;
        let secs = o.get("sections").arr();
        let at = |x: i32, y: i32, z: i32| -> &str {
            let si = ((y - min_y) >> 4) as usize;
            let Some(sec) = secs.get(si) else { return "minecraft:void_air" };
            let i = (((y - min_y) & 15) * 256 + z * 16 + x) as usize;
            pal.get(if sec.arr().is_empty() { sec.i() } else { sec.at(i).i() } as usize).copied().unwrap_or("?")
        };
        let mut bad = 0u64;
        let free = (-1..=1).all(|dx| (-1..=1).all(|dz| !has_ref(cx + dx, cz + dz)));
        let (e0, c0) = (exact_cells, cells);
        for si in 0..secs.len() as i32 { for i in 0..4096i32 {
            let (x, y, z) = (i & 15, min_y + si * 16 + (i >> 8), (i >> 4) & 15);
            let want = at(x, y, z);
            if tree_block(want) { continue; }
            if want == "minecraft:dirt" && tree_block(at(x, (y + 1).min(min_y + secs.len() as i32 * 16 - 1), z)) && at(x, y + 1, z).contains("_log") { continue; }
            cells += 1;
            let got = b.to_str(ch.get(x, y, z));
            if got == want { exact_cells += 1; } else {
                if dbg.split(';').any(|c| c == format!("{cx},{cz}")) && bad < 3000 { println!("  DIFF {} {} {} want {want} got {got}", (cx << 4) + x, y, (cz << 4) + z); }
                bad += 1;
                *pairs.entry((want.to_string(), got)).or_default() += 1;
            }
        } }
        if bad == 0 { exact_chunks += 1; } else { per_chunk.push(format!("{cx},{cz}:{bad}")); }
        if free { free_chunks += 1; free_exact += exact_cells - e0; free_cells += cells - c0; if bad == 0 { free_ok += 1; } }
    }
    let mut pv: Vec<_> = pairs.into_iter().collect();
    pv.sort_by(|a, b| b.1.cmp(&a.1));
    for ((want, got), n) in pv.iter().take(40) { println!("  {name} want {want} got {got}: {n}"); }
    println!("  {name} chunks with differences: {}", per_chunk.join(" "));
    println!("  {name} {ms:.1} ms per decorated chunk (incl. generation to CARVERS), refused writes {}", d.w.refused);
    println!("  {name} chunks without structures in their 3x3: {free_exact}/{free_cells} cells ({free_ok}/{free_chunks} chunks exact)");
    println!("\nORACLE features-nontree {seed_s} {exact_cells}/{cells} ({exact_chunks}/{chunks}) {name} {dim}");
}

#[test]
fn wg3a_oracle_features_42() { features_oracle("42", "minecraft:overworld"); }
#[test]
fn wg3a_oracle_features_ci_seed() { features_oracle("1082013240725284109", "minecraft:overworld"); }
#[test]
fn wg3a_oracle_features_42_nether() { features_oracle("42-nether", "minecraft:the_nether"); }
#[test]
fn wg3a_oracle_features_42_end() { features_oracle("42-end", "minecraft:the_end"); }
#[test]
fn wg3a_oracle_features_w2_42() { features_oracle("w2/42", "minecraft:overworld"); }

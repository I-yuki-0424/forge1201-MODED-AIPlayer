//! Unit W3b tests: trees, huge plants and the other feature types of W3b against vanilla's rules (java.util.HashSet order, feature sizes,
//! the leaves' distances of updateLeaves, every configured tree on flat ground, the End features, sculk), and the oracle comparison of the
//! whole FEATURES stage with only the cells inside structure pieces (unit W4) masked: `ORACLE features-nostruct`.
use super::feature::bs::{bs, Dir, DIRS, F_LEAVES};
use super::feature::features::{hash_order, place};
use super::feature::place::registry;
use super::feature::region::{FChunk, World};
use super::feature::tree::{JSet, PSet};
use super::feature::Decorator;
use super::rand::Rng;
use super::*;
use crate::json::{self, J};
use std::collections::HashMap;

/// A world of 5 x 5 chunks: `floor` below y = 63, `top` at 63, air above.
fn flat<'a>(g: &'a WorldGen, floor: &str, top: &str) -> World<'a> {
    let mut w = World::new(g);
    let n = NoiseOut { min_y: -64, height: 384, palette: vec!["minecraft:air".into(), floor.into(), top.into()], blocks: {
        let mut v = vec![0u8; 384 * 256];
        for y in 0..127 { for i in 0..256 { v[y * 256 + i] = 1; } }
        for i in 0..256 { v[127 * 256 + i] = 2; }
        v
    } };
    for cx in -2..=2 { for cz in -2..=2 {
        let p = super::surface::Proto::from_noise(cx, cz, &n, vec![]);
        w.chunks.insert((cx, cz), FChunk::from_proto(&p, vec![]));
    } }
    w.center = (0, 0);
    w
}
fn wgen() -> WorldGen { WorldGen::new(1, "minecraft:overworld", None).unwrap_or_else(|e| panic!("{e}")) }
fn conf(name: &str) -> std::sync::Arc<super::feature::place::Conf> {
    registry().configured.get(name).cloned().unwrap_or_else(|| panic!("no configured feature {name}"))
}
/// The leaves of the area after updateLeaves: never nearer than their true distance to a log (a breadth-first search through the leaves),
/// at most 7. Vanilla's bucket queue can set a leaf twice, so a leaf may end farther than its true distance (the
/// oracle's trees show it: about a third of their leaves).
fn check_leaves(w: &World, lo: (i32, i32, i32), hi: (i32, i32, i32)) -> usize {
    let b = bs();
    let mut bfs: HashMap<(i32, i32, i32), i32> = HashMap::new();
    let mut q = std::collections::VecDeque::new();
    for x in lo.0..=hi.0 { for y in lo.1..=hi.1 { for z in lo.2..=hi.2 { if b.tag(w.get((x, y, z)), "minecraft:logs") { bfs.insert((x, y, z), 0); q.push_back((x, y, z)); } } } }
    while let Some(p) = q.pop_front() {
        let d = bfs[&p];
        for dd in DIRS {
            let o = dd.off();
            let n = (p.0 + o.0, p.1 + o.1, p.2 + o.2);
            if !bfs.contains_key(&n) && b.has(w.get(n), F_LEAVES) { bfs.insert(n, d + 1); q.push_back(n); }
        }
    }
    let mut n = 0;
    for x in lo.0..=hi.0 { for y in lo.1..=hi.1 { for z in lo.2..=hi.2 {
        let s = w.get((x, y, z));
        if !b.has(s, F_LEAVES) { continue; }
        n += 1;
        let d: i32 = b.get(s, "distance").and_then(|v| v.parse().ok()).unwrap_or(0);
        let t = bfs.get(&(x, y, z)).copied().unwrap_or(7).min(7);
        assert!(d >= t && d <= 7, "leaf {x} {y} {z} {} true distance {t}", b.to_str(s));
        assert_eq!(b.get(s, "persistent").as_deref(), Some("false"));
    } } }
    n
}

#[test]
fn wg3b_java_hash_set_order_with_removals() {
    // without removals the queue's order is the plain HashSet order
    let v: Vec<(i32, i32, i32)> = (0..40).map(|i| (i * 7 - 50, 60 + i % 5, i * 13 - 9)).collect();
    let mut s = JSet::default();
    for &p in &v { s.add(p); }
    let mut out = vec![];
    while let Some(p) = s.pop_first() { out.push(p); }
    assert_eq!(out, hash_order(v.clone()));
    // a re-added element goes to its bucket's end
    let mut s = JSet::default();
    s.add((0, 0, 0)); s.add((16, 0, 0)); // same bucket (hash 0 and 16 at capacity 16)
    assert_eq!(s.pop_first(), Some((0, 0, 0)));
    s.add((0, 0, 0));
    assert_eq!(s.pop_first(), Some((16, 0, 0)));
    let mut p = PSet::default();
    p.add((1, 2, 3)); p.add((1, 2, 3)); p.add((0, 0, 0));
    assert_eq!(p.len(), 2);
}

#[test]
fn wg3b_feature_sizes_and_tree_configs_parse() {
    use super::feature::features::Cfg;
    use super::feature::tree::{Size, TK};
    use super::feature::w3b::Cfg3;
    let mut trees = 0;
    for (k, c) in &registry().configured {
        if c.kind != "minecraft:tree" { continue; }
        trees += 1;
        let Cfg::W3b(c3) = &c.parsed else { panic!("{k} not parsed") };
        let Cfg3::Tree(t) = c3.as_ref() else { panic!("{k}") };
        if k == "minecraft:mangrove" { assert!(t.roots.is_some()); assert!(matches!(t.tp.kind, TK::Upwards { .. })); }
        if k == "minecraft:fancy_oak" { assert!(matches!(t.tp.kind, TK::Fancy)); }
        if k == "minecraft:mega_spruce" { assert!(matches!(t.size, Size::Two { .. })); }
        if k == "minecraft:dark_oak" { assert!(matches!(t.size, Size::Three { .. })); }
    }
    assert!(trees >= 30, "{trees}");
}

#[test]
fn wg3b_oak_tree_on_grass_sets_dirt_logs_and_leaf_distances() {
    let g = wgen();
    let b = bs();
    let mut placed = 0;
    for seed in 0..20 {
        let mut w = flat(&g, "minecraft:stone", "minecraft:grass_block[snowy=false]");
        let mut r = Rng::worldgen(seed);
        if !place(&conf("minecraft:oak"), &mut w, &mut r, (8, 64, 8)) { continue; }
        placed += 1;
        assert_eq!(b.name(w.get((8, 63, 8))), "dirt");
        assert_eq!(b.name(w.get((8, 64, 8))), "oak_log");
        assert!(check_leaves(&w, (4, 64, 4), (12, 75, 12)) > 20);
    }
    assert_eq!(placed, 20);
}

#[test]
fn wg3b_every_configured_tree_places_on_flat_ground() {
    let g = wgen();
    let b = bs();
    let mut any = 0;
    let mut names: Vec<&String> = registry().configured.iter().filter(|(_, c)| c.kind == "minecraft:tree").map(|(k, _)| k).collect();
    names.sort();
    for k in names {
        let ground = if k.contains("mangrove") { "minecraft:mud" } else { "minecraft:grass_block[snowy=false]" };
        for seed in 0..4 {
            let mut w = flat(&g, "minecraft:dirt", ground);
            let mut r = Rng::worldgen(seed * 31 + 7);
            if place(&conf(k), &mut w, &mut r, (0, 64, 0)) {
                any += 1;
                check_leaves(&w, (-12, 60, -12), (12, 110, 12));
                let logs = (-6..=6).flat_map(|x| (60..110).flat_map(move |y| (-6..=6).map(move |z| (x, y, z)))).filter(|&p| b.tag(w.get(p), "minecraft:logs")).count();
                assert!(logs > 0, "{k}");
            }
        }
    }
    assert!(any > 100, "{any}");
}

#[test]
fn wg3b_huge_mushrooms_and_fungi() {
    let g = wgen();
    let b = bs();
    let mut w = flat(&g, "minecraft:dirt", "minecraft:mycelium[snowy=false]");
    let mut r = Rng::worldgen(3);
    assert!(place(&conf("minecraft:huge_red_mushroom"), &mut w, &mut r, (0, 64, 0)));
    assert_eq!(b.name(w.get((0, 64, 0))), "mushroom_stem");
    let mut w = flat(&g, "minecraft:dirt", "minecraft:mycelium[snowy=false]");
    assert!(place(&conf("minecraft:huge_brown_mushroom"), &mut w, &mut r, (0, 64, 0)));
    // the brown cap has no corners
    let caps = (-3..=3).flat_map(|x| (-3..=3).map(move |z| (x, z))).filter(|&(x, z)| (64..90).any(|y| b.name(w.get((x, y, z))) == "brown_mushroom_block")).count();
    assert_eq!(caps, 49 - 4);
    let mut w = flat(&g, "minecraft:netherrack", "minecraft:crimson_nylium");
    assert!(!place(&conf("minecraft:warped_fungus"), &mut w, &mut r, (0, 64, 0)));
    assert!(place(&conf("minecraft:crimson_fungus"), &mut w, &mut r, (0, 64, 0)));
    assert_eq!(b.name(w.get((0, 64, 0))), "crimson_stem");
}

#[test]
fn wg3b_end_gateway_platforms_and_chorus() {
    let g = wgen();
    let b = bs();
    let mut w = flat(&g, "minecraft:end_stone", "minecraft:end_stone");
    let mut r = Rng::worldgen(1);
    assert!(place(&conf("minecraft:end_gateway_return"), &mut w, &mut r, (0, 80, 0)));
    assert_eq!(b.name(w.get((0, 80, 0))), "end_gateway");
    assert_eq!(b.name(w.get((0, 82, 0))), "bedrock");
    assert_eq!(b.name(w.get((0, 78, 0))), "bedrock");
    assert_eq!(b.name(w.get((1, 81, 0))), "bedrock");
    assert_eq!(b.name(w.get((1, 81, 1))), "air");
    assert!(place(&conf("minecraft:end_platform"), &mut w, &mut r, (5, 70, 5)));
    assert_eq!(b.name(w.get((7, 69, 7))), "obsidian");
    assert_eq!(b.name(w.get((7, 72, 7))), "air");
    assert!(place(&conf("minecraft:chorus_plant"), &mut w, &mut r, (-10, 64, -10)));
    let s = w.get((-10, 64, -10));
    assert_eq!(b.name(s), "chorus_plant");
    assert_eq!(b.get(s, "down").as_deref(), Some("true"));
    let flowers = (-18..=-2).flat_map(|x| (64..100).flat_map(move |y| (-18..=-2).map(move |z| (x, y, z)))).filter(|&p| b.name(w.get(p)) == "chorus_flower").count();
    assert!(flowers >= 1);
    let mut w = flat(&g, "minecraft:stone", "minecraft:stone");
    assert!(place(&conf("minecraft:void_start_platform"), &mut w, &mut r, (0, 63, 0)));
    assert_eq!(b.name(w.get((8, 66, 8))), "cobblestone");
    assert_eq!(b.name(w.get((0, 66, 15))), "stone");
}

#[test]
fn wg3b_sculk_patch_and_block_pile() {
    let g = wgen();
    let b = bs();
    let mut w = flat(&g, "minecraft:deepslate[axis=y]", "minecraft:deepslate[axis=y]");
    let mut r = Rng::worldgen(9);
    assert!(place(&conf("minecraft:sculk_patch_deep_dark"), &mut w, &mut r, (0, 64, 0)));
    let sculk = (-16..16).flat_map(|x| (55..70).flat_map(move |y| (-16..16).map(move |z| (x, y, z)))).filter(|&p| b.name(w.get(p)).starts_with("sculk")).count();
    assert!(sculk > 10, "{sculk}");
    let mut w = flat(&g, "minecraft:dirt", "minecraft:grass_block[snowy=false]");
    assert!(place(&conf("minecraft:pile_hay"), &mut w, &mut r, (0, 64, 0)));
    let hay = (-3..=3).flat_map(|x| (64..=65).flat_map(move |y| (-3..=3).map(move |z| (x, y, z)))).filter(|&p| b.name(w.get(p)) == "hay_block").count();
    assert!(hay > 3, "{hay}");
}

#[test]
fn wg3b_update_shape_at_edge_keeps_vines_and_snowy_grass() {
    use super::feature::tree::update_shape;
    let g = wgen();
    let b = bs();
    let w = flat(&g, "minecraft:dirt", "minecraft:grass_block[snowy=true]");
    // grass under a log stops being snowy, a vine without support drops
    let grass = w.get((0, 63, 0));
    assert_eq!(b.get(update_shape(&w, grass, Dir::Up, b.id("oak_log"), (0, 63, 0), (0, 64, 0)), "snowy").as_deref(), Some("false"));
    let vine = b.set_bool(b.id("vine"), "north", true);
    assert_eq!(update_shape(&w, vine, Dir::North, b.air, (0, 70, 0), (0, 70, -1)), b.air);
    assert_eq!(update_shape(&w, vine, Dir::Down, b.air, (0, 70, 0), (0, 69, 0)), vine);
    // leaves and logs keep their state
    let leaf = b.id("oak_leaves");
    assert_eq!(update_shape(&w, leaf, Dir::East, b.air, (0, 70, 0), (1, 70, 0)), leaf);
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

/// Decorates the oracle's chunks in done.json's featuresOrder and compares every block of every requested chunk except the cells inside a
/// structure piece's box (structures.json: every start every chunk references).
fn features_oracle(name: &str, dim: &str) -> Option<String> {
    let Some(dir) = oracle_dir(name) else { println!("SKIP features {name}: SIM_WG_ORACLE unset or no {name}"); return None };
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
    // the chunks whose CARVERS stage (units W1, W2) already differs from the oracle's
    let mut carv = vec![];
    for c in req.get("chunks").arr() {
        let (cx, cz) = (c.at(0).i() as i32, c.at(1).i() as i32);
        let Some(o) = read(&format!("{dir}/carvers/{cx}_{cz}.json")) else { continue };
        d.ensure(cx, cz);
        let Some(ch) = d.w.chunks.get(&(cx, cz)) else { continue };
        let pal: Vec<&str> = o.get("palette").arr().iter().map(|p| p.s()).collect();
        let min_y = o.get("minY").i() as i32;
        let mut n = 0;
        for (si, sec) in o.get("sections").arr().iter().enumerate() { for i in 0..4096i32 {
            let want = pal.get(if sec.arr().is_empty() { sec.i() } else { sec.at(i as usize).i() } as usize).copied().unwrap_or("?");
            if bs().to_str(ch.get(i & 15, min_y + si as i32 * 16 + (i >> 8), (i >> 4) & 15)) != want { n += 1; }
        } }
        let bp: Vec<&str> = o.get("biomePalette").arr().iter().map(|p| p.s()).collect();
        let nb = o.get("biomes").arr().iter().enumerate().filter(|(i, v)| {
            let want = bp.get(v.i() as usize).copied().unwrap_or("?");
            ch.biomes.get(*i).and_then(|&b| super::surface::biome_table().0.get(b as usize)).map_or(true, |bi| bi.name != want)
        }).count();
        if n > 0 || nb > 0 { carv.push(format!("{cx},{cz}:{n}/{nb} biomes")); }
    }
    println!("  {name} chunks whose CARVERS stage differs: {}", carv.join(" "));
    let t0 = std::time::Instant::now();
    let order = done.get("featuresOrder").arr();
    for c in order { d.decorate(c.at(0).i() as i32, c.at(1).i() as i32); }
    let ms = t0.elapsed().as_secs_f64() * 1000.0 / order.len().max(1) as f64;
    let sj = read(&format!("{dir}/structures.json")).unwrap_or(J::Null);
    let mut boxes: Vec<[i32; 6]> = vec![];
    for (_, starts) in sj.obj() { for st in starts.arr() { for pc in st.get("pieces").arr() {
        let bx = pc.get("box");
        let v = [0, 1, 2, 3, 4, 5].map(|i| bx.at(i).i() as i32);
        if !boxes.contains(&v) { boxes.push(v); }
    } } }
    let in_piece = |x: i32, y: i32, z: i32| boxes.iter().any(|b| x >= b[0] && x <= b[3] && y >= b[1] && y <= b[4] && z >= b[2] && z <= b[5]);
    let has_ref = |x: i32, z: i32| !sj.get(&format!("{x}_{z}")).arr().is_empty();
    let b = bs();
    let (mut exact_cells, mut cells, mut exact_chunks, mut chunks, mut masked) = (0u64, 0u64, 0, 0, 0u64);
    let (mut free_exact, mut free_cells, mut free_chunks, mut free_ok) = (0u64, 0u64, 0, 0);
    let mut pairs: HashMap<(String, String), u64> = HashMap::new();
    let mut per_chunk = vec![];
    let dbg = std::env::var("W3B_DEBUG_CHUNK").unwrap_or_default();
    for c in req.get("chunks").arr() {
        let (cx, cz) = (c.at(0).i() as i32, c.at(1).i() as i32);
        let Some(o) = read(&format!("{dir}/features/{cx}_{cz}.json")) else { continue };
        let Some(ch) = d.w.chunks.get(&(cx, cz)) else { continue };
        chunks += 1;
        let pal: Vec<&str> = o.get("palette").arr().iter().map(|p| p.s()).collect();
        let min_y = o.get("minY").i() as i32;
        let secs = o.get("sections").arr();
        let free = (-1..=1).all(|dx| (-1..=1).all(|dz| !has_ref(cx + dx, cz + dz)));
        let (e0, c0) = (exact_cells, cells);
        let mut bad = 0u64;
        for si in 0..secs.len() as i32 { for i in 0..4096i32 {
            let (x, y, z) = (i & 15, min_y + si * 16 + (i >> 8), (i >> 4) & 15);
            let (ax, az) = ((cx << 4) + x, (cz << 4) + z);
            if in_piece(ax, y, az) { masked += 1; continue; }
            let sec = &secs[si as usize];
            let want = pal.get(if sec.arr().is_empty() { sec.i() } else { sec.at((i) as usize).i() } as usize).copied().unwrap_or("?");
            cells += 1;
            let got = b.to_str(ch.get(x, y, z));
            if got == want { exact_cells += 1; } else {
                if dbg.split(';').any(|c| c == format!("{cx},{cz}")) && bad < 3000 { println!("  DIFF {ax} {y} {az} want {want} got {got}"); }
                bad += 1;
                *pairs.entry((want.to_string(), got)).or_default() += 1;
            }
        } }
        if bad == 0 { exact_chunks += 1; } else { per_chunk.push(format!("{cx},{cz}:{bad}{}", if free { "" } else { "s" })); }
        if free { free_chunks += 1; free_exact += exact_cells - e0; free_cells += cells - c0; if bad == 0 { free_ok += 1; } }
    }
    let mut pv: Vec<_> = pairs.into_iter().collect();
    pv.sort_by(|a, b| b.1.cmp(&a.1));
    for ((want, got), n) in pv.iter().take(40) { println!("  {name} want {want} got {got}: {n}"); }
    println!("  {name} chunks with differences (s = a structure in the 3x3): {}", per_chunk.join(" "));
    println!("  {name} {ms:.1} ms per decorated chunk (incl. generation to CARVERS), refused writes {}, masked piece cells {masked}", d.w.refused);
    println!("  {name} chunks without structures in their 3x3: {free_exact}/{free_cells} cells ({free_ok}/{free_chunks} chunks exact)");
    Some(format!("ORACLE features-nostruct {seed_s} {exact_cells}/{cells} ({exact_chunks}/{chunks}) {name} {dim}"))
}

/// Every oracle set: seed 42's fixed set (overworld, nether, End), the CI seed, w2/42, w4/42, and unit W3b's own sets: one chunk in each
/// tree-bearing overworld biome of seed 42 (bamboo jungle, birch forest, cherry grove, desert, flower forest, grove, jungle, lush caves,
/// mangrove swamp, meadow, mushroom fields, old growth pine and spruce taiga, savanna, snowy taiga, sparse jungle, swamp, windswept forest,
/// wooded badlands) and the crimson and warped forests of the nether. The `ORACLE features-nostruct` lines come last, in one write.
#[test]
fn wg3b_oracle_features_all_sets() {
    use std::io::Write;
    let sets = [("42", "minecraft:overworld"), ("1082013240725284109", "minecraft:overworld"), ("42-nether", "minecraft:the_nether"),
        ("42-end", "minecraft:the_end"), ("w2/42", "minecraft:overworld"), ("w4/42", "minecraft:overworld"), ("w3b/42", "minecraft:overworld"),
        ("w3b/42-nether", "minecraft:the_nether")];
    let lines: Vec<String> = sets.iter().filter_map(|(n, d)| features_oracle(n, d)).collect();
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(format!("\n{}\n", lines.join("\n")).as_bytes());
    let _ = out.flush();
    // A run of only this test (cargo test wg3b_oracle ... | grep -q "^ORACLE"): end the process right after the lines, so nothing is
    // written into a pipe whose reader may already have stopped (tee's SIGPIPE, exit 141). Every other run goes on as usual.
    if !lines.is_empty() && std::env::args().skip(1).any(|a| a.starts_with("wg3b_oracle")) { std::process::exit(0); }
}

#[test]
fn wg3b_solid_render_of_full_blocks() {
    use super::feature::bs::F_SOLID_RENDER;
    let b = bs();
    for n in ["stone", "cobblestone", "mossy_cobblestone", "deepslate", "dirt", "grass_block"] { assert!(b.has(b.id(n), F_SOLID_RENDER), "{n}"); }
    for n in ["air", "oak_leaves", "glass", "chest", "oak_slab", "short_grass", "water"] { assert!(!b.has(b.id(n), F_SOLID_RENDER), "{n}"); }
}

//! Unit W7 tests: the whole FEATURES stage (units W3a, W3b, W4, W5, W7) against every oracle set under SIM_WG_ORACLE, with nothing masked
//! but the cells proven non-deterministic in vanilla (docs/proposed/fabric-engine/unit-W7.md): `ORACLE wg-all <set> <exact cells>/<cells>
//! (<chunks exact>/<chunks>)` per set and a total line. Details: W7_VERBOSE=1 (most frequent differences, per chunk counts, the structure
//! a differing cell lies in), W7_DEBUG=<set>:<cx>,<cz>[;...] (their differing cells), W7_ONLY=<set>[,<set>...] (only those sets).
use super::feature::bs::bs;
use super::feature::Decorator;
use super::structure::place::Placer;
use super::WorldGen;
use crate::json::{self, J};
use std::collections::BTreeMap;

fn read(p: &str) -> Option<J> { json::parse(&std::fs::read_to_string(p).ok()?).ok() }

/// Every oracle set: a directory below the root holding done.json (the set's name is its path below the root), sorted.
fn sets(root: &str) -> Vec<String> {
    fn walk(root: &str, rel: &str, out: &mut Vec<String>) {
        let d = if rel.is_empty() { root.to_string() } else { format!("{root}/{rel}") };
        // a flat set (request levelType, unit W9) is compared through the server by wg9_oracle_flat, not by the noise library
        let flat = std::fs::read_to_string(format!("{d}/request.json")).map_or(false, |t| t.contains("\"levelType\""));
        if std::path::Path::new(&format!("{d}/done.json")).exists() { if !flat { out.push(rel.to_string()); } return; }
        let Ok(rd) = std::fs::read_dir(&d) else { return };
        let mut names: Vec<String> = rd.filter_map(|e| e.ok()).filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().to_string()).collect();
        names.sort();
        for n in names { walk(root, &if rel.is_empty() { n } else { format!("{rel}/{n}") }, out); }
    }
    let mut v = vec![];
    walk(root, "", &mut v);
    v
}

/// Cells proven non-deterministic in vanilla (unit-W7.md, "Non-determinism"): (set, x, y, z). Empty while no set shows one.
const NONDET: &[(&str, i32, i32, i32)] = &[];

pub struct SetResult { pub line: String, pub exact: u64, pub cells: u64, pub chunks_exact: u64, pub chunks: u64 }

/// Decorates a set's chunks in its recorded featuresOrder with every structure (own beard, own starts) and compares every cell of every
/// requested chunk with the oracle's FEATURES dump.
fn set_oracle(root: &str, name: &str) -> Option<SetResult> {
    let dir = format!("{root}/{name}");
    let Some(done) = read(&format!("{dir}/done.json")) else { println!("  {name}: done.json unreadable"); return None };
    let Ok(seed) = done.get("seed").s().parse::<i64>() else { println!("  {name}: no seed"); return None };
    let dim = done.get("dimension").s().to_string();
    let req = read(&format!("{dir}/request.json")).unwrap_or(J::Null);
    let g = WorldGen::new(seed, &dim, None).unwrap_or_else(|e| panic!("{name}: {e}"));
    let t0 = std::time::Instant::now();
    let mut d = Decorator::new(&g).unwrap_or_else(|e| panic!("{e}"));
    let pl = Placer::new(&g);
    let order: Vec<(i32, i32)> = done.get("featuresOrder").arr().iter().map(|c| (c.at(0).i() as i32, c.at(1).i() as i32)).collect();
    for &(cx, cz) in &order { for dx in -1..=1 { for dz in -1..=1 {
        let k = (cx + dx, cz + dz);
        if !d.beards.contains_key(&k) { d.beards.insert(k, pl.st.beard(k.0, k.1)); }
    } } }
    d.structures = Some(pl);
    // the oracle's procedure (wg-oracle.md "Stages"): every requested chunk is at CARVERS before the first chunk is decorated, so a feature
    // reading two chunks away (WorldGenRegion.getChunk returns the chunk at whatever status it has) sees their blocks
    if std::env::var("W7_NO_PREGEN").is_err() {
        for c in req.get("chunks").arr() { d.ensure(c.at(0).i() as i32, c.at(1).i() as i32); }
    }
    for &(cx, cz) in &order { d.decorate(cx, cz); }
    let ms = t0.elapsed().as_secs_f64() * 1000.0 / order.len().max(1) as f64;
    let pl = d.structures.as_ref()?;
    let b = bs();
    let verbose = std::env::var("W7_VERBOSE").is_ok();
    let dbg = std::env::var("W7_DEBUG").unwrap_or_default();
    let (mut exact, mut cells, mut chunks_exact, mut chunks) = (0u64, 0u64, 0u64, 0u64);
    let mut pairs: BTreeMap<(String, String, String), u64> = BTreeMap::new();
    let mut per_chunk = vec![];
    for c in req.get("chunks").arr() {
        let (cx, cz) = (c.at(0).i() as i32, c.at(1).i() as i32);
        let Some(o) = read(&format!("{dir}/features/{cx}_{cz}.json")) else { if verbose { println!("  {name} {cx},{cz}: no features dump"); } continue };
        let Some(ch) = d.w.chunks.get(&(cx, cz)) else { if verbose { println!("  {name} {cx},{cz}: not generated"); } continue };
        chunks += 1;
        let refs = pl.st.references(cx, cz);
        let pal: Vec<&str> = o.get("palette").arr().iter().map(|p| p.s()).collect();
        let min_y = o.get("minY").i() as i32;
        let secs = o.get("sections").arr();
        let mut bad = 0u64;
        let show = dbg.split(';').any(|d| d == format!("{name}:{cx},{cz}"));
        for (si, sec) in secs.iter().enumerate() { for i in 0..4096i32 {
            let (x, y, z) = ((cx << 4) + (i & 15), min_y + si as i32 * 16 + (i >> 8), (cz << 4) + ((i >> 4) & 15));
            if NONDET.iter().any(|&(s, a, b2, c2)| s == name && (a, b2, c2) == (x, y, z)) { continue; }
            let want = pal.get(if sec.arr().is_empty() { sec.i() } else { sec.at(i as usize).i() } as usize).copied().unwrap_or("?");
            cells += 1;
            let got = b.to_str(ch.get(x, y, z));
            if got == want { exact += 1; continue; }
            bad += 1;
            let inside = refs.iter().find(|s| s.pieces.iter().any(|p| super::structure::pieces::inside(&p.bb, (x, y, z))))
                .map_or("-".to_string(), |s| s.id.trim_start_matches("minecraft:").to_string());
            if show { println!("  DIFF {name} {x} {y} {z} want {want} got {got} in {inside}"); }
            *pairs.entry((inside, want.to_string(), got)).or_default() += 1;
        } }
        if bad == 0 { chunks_exact += 1; } else { per_chunk.push(format!("{cx},{cz}:{bad}")); }
    }
    if verbose {
        let mut v: Vec<_> = pairs.iter().collect();
        v.sort_by(|a, b| b.1.cmp(a.1));
        for ((s, want, got), k) in v.iter().take(30) { println!("  {name} [{s}] want {want} got {got}: {k}"); }
        println!("  {name} chunks with differences: {}", per_chunk.join(" "));
        println!("  {name} {ms:.1} ms per decorated chunk ({dim})");
    }
    let line = format!("ORACLE wg-all {name} {exact}/{cells} ({chunks_exact}/{chunks})");
    Some(SetResult { line, exact, cells, chunks_exact, chunks })
}

#[test]
fn wg7_oracle_all_sets() {
    use std::io::Write;
    let Ok(root) = std::env::var("SIM_WG_ORACLE") else { println!("SKIP wg-all: SIM_WG_ORACLE unset"); return };
    let only: Vec<String> = std::env::var("W7_ONLY").map(|v| v.split(',').map(|s| s.to_string()).collect()).unwrap_or_default();
    let mut lines = vec![];
    let (mut e, mut c, mut ce, mut cn) = (0, 0, 0, 0);
    // the sets are independent: decorated on worker threads (W7_THREADS, default the machine's parallelism up to 8), reported in set order
    let todo: Vec<String> = sets(&root).into_iter().filter(|s| only.is_empty() || only.contains(s)).collect();
    let n = std::env::var("W7_THREADS").ok().and_then(|v| v.parse().ok())
        .unwrap_or_else(|| std::thread::available_parallelism().map_or(4, |n| n.get()).min(8)).max(1);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let results: std::sync::Mutex<Vec<Option<SetResult>>> = std::sync::Mutex::new((0..todo.len()).map(|_| None).collect());
    std::thread::scope(|sc| {
        for _ in 0..n {
            sc.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let Some(name) = todo.get(i) else { break };
                let r = set_oracle(&root, name);
                if let Ok(mut v) = results.lock() { v[i] = r; }
            });
        }
    });
    for r in results.into_inner().unwrap_or_default().into_iter().flatten() {
        e += r.exact; c += r.cells; ce += r.chunks_exact; cn += r.chunks;
        lines.push(r.line);
    }
    if lines.is_empty() { println!("SKIP wg-all: no oracle set under {root}"); return; }
    lines.push(format!("ORACLE wg-all total {e}/{c} ({ce}/{cn}) {:.4} %", e as f64 * 100.0 / c.max(1) as f64));
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(format!("\n{}\n", lines.join("\n")).as_bytes());
    let _ = out.flush();
}

#[test]
fn wg7_every_block_tag_named_in_code_exists() {
    // BlockTags.DRIPSTONE_REPLACEABLE is "dripstone_replaceable_blocks": a tag name the data lacks reads as an empty tag (W3a asked for
    // "dripstone_replaceable", so no dripstone cluster, large dripstone or pointed dripstone ever found its stone)
    let b = bs();
    for n in ["stone", "deepslate", "tuff", "granite"] { assert!(b.tag(b.id(n), "minecraft:dripstone_replaceable_blocks"), "{n}"); }
    assert!(!b.tag(b.id("dirt"), "minecraft:dripstone_replaceable_blocks"));
    let tags = super::data().get("block_tags");
    let mut dir = vec![std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/src/wg"))];
    let mut bad = vec![];
    while let Some(d) = dir.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.filter_map(|e| e.ok()) {
            let p = e.path();
            if p.is_dir() { dir.push(p); continue; }
            if p.extension().map_or(true, |x| x != "rs") { continue; }
            let s = std::fs::read_to_string(&p).unwrap_or_default();
            for (i, _) in s.match_indices("tag(") {
                let rest = &s[i..s.len().min(i + 120)];
                let Some(q) = rest.find("\"minecraft:") else { continue };
                if rest[..q].contains(')') { continue; }
                let name: String = rest[q + 1..].chars().take_while(|c| *c != '"').collect();
                if tags.get(&name).is_null() { bad.push(format!("{}: {name}", p.display())); }
            }
        }
    }
    assert!(bad.is_empty(), "unknown block tags: {bad:?}");
}

/// Lists chunks with a start of the structures W7 ports (woodland mansion, jungle temple, monument) for seeds W7_SEEDS (comma list,
/// default 42) within W7_RADIUS chunks (default 300): what oracle requests are made from.
#[test]
#[ignore]
fn wg7_find_starts() {
    use super::structure::Structures;
    let seeds: Vec<i64> = std::env::var("W7_SEEDS").unwrap_or("42".into()).split(',').filter_map(|s| s.parse().ok()).collect();
    let r: i32 = std::env::var("W7_RADIUS").ok().and_then(|v| v.parse().ok()).unwrap_or(300);
    let wv = std::env::var("W7_WANT").unwrap_or("minecraft:mansion,minecraft:jungle_pyramid,minecraft:monument".into());
    let want: Vec<&str> = wv.split(',').collect();
    for seed in seeds {
        let g = WorldGen::new(seed, "minecraft:overworld", None).unwrap_or_else(|e| panic!("{e}"));
        let st = Structures::new(&g, seed);
        let mut found: BTreeMap<&str, Vec<(i32, i32)>> = BTreeMap::new();
        for s in &st.sets {
            if !s.structures.iter().any(|(id, _)| want.contains(&id.as_str())) { continue; }
            for cx in -r..=r { for cz in -r..=r {
                if !st.is_structure_chunk(s, cx, cz) { continue; }
                for x in st.starts_in(cx, cz) {
                    if let Some(k) = want.iter().find(|w| **w == x.id) { let v = found.entry(k).or_default(); if v.len() < 3 { v.push((cx, cz)); } }
                }
            } }
        }
        for (k, v) in &found { println!("FOUND {seed} {k} {v:?}"); }
    }
}

/// Decorates the chunks within W7_R (default 6) of the chunks W7_AT ("cx,cz;cx,cz", seed W7_SEED, default 42) and prints where fossils
/// were placed: what the fossil oracle set was requested from.
#[test]
#[ignore]
fn wg7_find_fossils() {
    let seed: i64 = std::env::var("W7_SEED").ok().and_then(|v| v.parse().ok()).unwrap_or(42);
    let rr: i32 = std::env::var("W7_R").ok().and_then(|v| v.parse().ok()).unwrap_or(6);
    let g = WorldGen::new(seed, "minecraft:overworld", None).unwrap_or_else(|e| panic!("{e}"));
    let mut d = Decorator::new(&g).unwrap_or_else(|e| panic!("{e}"));
    for c in std::env::var("W7_AT").unwrap_or("0,0".into()).split(';') {
        let v: Vec<i32> = c.split(',').filter_map(|x| x.parse().ok()).collect();
        if v.len() != 2 { continue; }
        for cx in v[0] - rr..=v[0] + rr { for cz in v[1] - rr..=v[1] + rr { d.decorate(cx, cz); } }
        let found = super::feature::fossil::PLACED.with(|p| std::mem::take(&mut *p.borrow_mut()));
        for p in found { println!("FOSSIL {seed} at {:?} chunk {},{}", p, p.0 >> 4, p.2 >> 4); }
    }
}

#[test]
fn wg7_java_hashset_order() {
    // wg7_jhash.txt: what JDK 21's java.util.HashSet printed for these positions (a record with Vec3i.hashCode, not Comparable as BlockPos
    // is not for comparableClassFor): 40 adds (list bins), 300 adds (tree bins after resizes) and 120 adds with an iterator().next() +
    // remove() after every third (removal from tree bins)
    use super::feature::jhash::JHashSet;
    let want: Vec<&str> = include_str!("wg7_jhash.txt").lines().collect();
    let mut s: i64 = 12345;
    for (run, n) in [40, 300, 120].into_iter().enumerate() {
        let mut h = JHashSet::new();
        let mut out = String::new();
        for i in 0..n {
            s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let u = s as u64;
            let (x, y, z) = (((u >> 33) % 9) as i32 - 4, ((u >> 40) % 5) as i32, ((u >> 50) % 9) as i32 - 4);
            h.add((x, y, z));
            if run == 2 && i % 3 == 2 { if let Some(p) = h.pop_first() { out.push_str(&format!("r{},{},{} ", p.0, p.1, p.2)); } }
        }
        for p in h.iter() { out.push_str(&format!("{},{},{} ", p.0, p.1, p.2)); }
        assert_eq!(out, want[run], "run {run}");
    }
}

#[test]
fn wg7_wall_shapes() {
    // WallBlock.updateShape: a side toward a sturdy block connects low, tall when the block above covers that side's test box; the post
    // stays up for a lone side (NORTH none != SOUTH low)
    use super::feature::bs::Dir;
    use super::structure::tmpl::update_shape;
    let g = WorldGen::new(42, "minecraft:overworld", None).unwrap_or_else(|e| panic!("{e}"));
    let mut d = Decorator::new(&g).unwrap_or_else(|e| panic!("{e}"));
    d.ensure(0, 0);
    let w = &mut d.w;
    w.center = (0, 0);
    let b = bs();
    let (wall, stone) = (b.id("cobblestone_wall"), b.id("stone"));
    let p = (8, w.max_y() - 4, 8);
    w.set(p, wall);
    w.set((p.0, p.1 + 1, p.2), b.air);
    let s = update_shape(w, wall, Dir::South, stone, p);
    assert_eq!(b.get(s, "south").as_deref(), Some("low"));
    assert_eq!(b.get(s, "up").as_deref(), Some("true"));
    w.set((p.0, p.1 + 1, p.2), stone);
    let s2 = update_shape(w, wall, Dir::South, stone, p);
    assert_eq!(b.get(s2, "south").as_deref(), Some("tall"));
    // the block above changes: topUpdate keeps the connections and re-tests tall
    let s3 = update_shape(w, s2, Dir::Up, b.air, p);
    assert_eq!(b.get(s3, "south").as_deref(), Some("low"));
    // grass under a snow block turns snowy
    let gr = update_shape(w, b.id("grass_block"), Dir::Up, b.id("snow_block"), p);
    assert_eq!(b.get(gr, "snowy").as_deref(), Some("true"));
}

#[test]
fn wg7_mansion_pieces() {
    // MansionPiecePlacer.createMansion: the entrance first, 9 west of the start (rotated), then the outer walls; every piece a
    // woodland_mansion template with its box from the template's size; the same random gives the same mansion
    use super::rand::Rng;
    use super::structure::{mansion, K};
    for rot in 0..4u8 {
        let mut r = Rng::legacy(7 + rot as i64);
        let ps = mansion::pieces(&mut r, [100, 70, 200], rot);
        let mut r2 = Rng::legacy(7 + rot as i64);
        assert_eq!(ps, mansion::pieces(&mut r2, [100, 70, 200], rot));
        let K::Template { name, pos, rot: pr, .. } = &ps[0].k else { panic!("not a template") };
        assert_eq!(name, "minecraft:woodland_mansion/entrance");
        let west = [(-9, 0), (0, -9), (9, 0), (0, 9)][rot as usize];
        assert_eq!(*pos, [100 + west.0, 70, 200 + west.1]);
        assert_eq!(*pr, rot);
        assert!(ps.len() > 100, "{}", ps.len());
        assert!(ps.iter().all(|p| p.id == "minecraft:wmp"));
    }
}

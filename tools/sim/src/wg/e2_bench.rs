//! Unit E2 (TASK-20261206-093) benches: world generation per stage, chunk loading and saving, the light engine. Ignored tests printing
//! `BENCH <area> <stage> <dimension or case> ms_per_chunk=...` lines (docs/proposed/efficiency/unit-E2.md):
//!   cargo test --release -q e2_bench -- --ignored --nocapture --test-threads 1
//! World generation runs a fixed seed over fixed chunk sets: a cold grid (the first chunks of a new WorldGen, structure state empty) and a
//! warm grid next to it (the same WorldGen and structure state). Loading, saving and light read the cached CI world (AIPBOT_SIM_WORLD,
//! read-only; the save bench writes into a temp dir).
use super::feature::Decorator;
use super::structure::place::Placer;
use super::{carver, surface, Beard, WorldGen};
use std::time::Instant;

const SEED: i64 = 1082013240725284109;
fn ms(t: Instant) -> f64 { t.elapsed().as_secs_f64() * 1000.0 }
fn grid(x0: i32, z0: i32, n: i32) -> Vec<(i32, i32)> { (0..n).flat_map(|z| (0..n).map(move |x| (x0 + x, z0 + z))).collect() }

/// NOISE (biomes + fill), SURFACE and CARVERS of a grid, each stage timed as `generate_carved_post` runs them.
fn stages(g: &WorldGen, cs: &[(i32, i32)]) -> [f64; 4] {
    let mut t = [0.0; 4];
    for &(cx, cz) in cs {
        let a = Instant::now();
        let mut nc = g.noise_chunk(cx, cz, Beard::default());
        let b = g.fill_biomes(&mut nc, cx, cz);
        t[0] += ms(a);
        let a = Instant::now();
        let out = nc.fill(g.level_min_y, g.level_height);
        t[1] += ms(a);
        let a = Instant::now();
        let mut p = surface::Proto::from_noise(cx, cz, &out, b);
        g.surface.build_surface(g, &mut nc, &mut p);
        t[2] += ms(a);
        let a = Instant::now();
        let _ = carver::apply_carvers(g, &mut nc, &mut p);
        t[3] += ms(a);
    }
    t.map(|v| v / cs.len() as f64)
}

#[test]
#[ignore]
fn e2_bench_wg() {
    let n: i32 = std::env::var("E2_N").ok().and_then(|v| v.parse().ok()).unwrap_or(4);
    for dim in ["minecraft:overworld", "minecraft:the_nether", "minecraft:the_end"] {
        let d = dim.trim_start_matches("minecraft:");
        let t = Instant::now();
        let g = WorldGen::new(SEED, dim, None).expect("worldgen");
        println!("BENCH wg init {d} ms={:.1}", ms(t));
        let t = Instant::now();
        for i in 0..32 { let _ = g.noise_chunk(i, 3, Beard::default()); }
        println!("BENCH wg noise_chunk_new {d} ms={:.3}", ms(t) / 32.0);
        let t = Instant::now();
        let stop = |s: &str| s != "minecraft:air" && !s.starts_with("minecraft:water") && !s.starts_with("minecraft:lava");
        for i in 0..32 { let _ = g.base_height(i * 37, i * 11, &stop); }
        println!("BENCH wg base_height {d} ms={:.3}", ms(t) / 32.0);
        for (case, x0) in [("cold", 0), ("warm", 64)] {
            let s = stages(&g, &grid(x0, 0, n));
            println!("BENCH wg biomes {d} {case} ms_per_chunk={:.2}", s[0]);
            println!("BENCH wg noise {d} {case} ms_per_chunk={:.2}", s[1]);
            println!("BENCH wg surface {d} {case} ms_per_chunk={:.2}", s[2]);
            println!("BENCH wg carvers {d} {case} ms_per_chunk={:.2}", s[3]);
        }
        // structure state, beards, CARVERS for the 3 x 3 and FEATURES: a cold grid on a new state, then a warm one next to it
        let t = Instant::now();
        let mut dec = Decorator::new(&g).expect("decorator");
        let pl = Placer::new(&g);
        println!("BENCH wg decorator_init {d} ms={:.1}", ms(t));
        dec.structures = Some(pl);
        for (case, x0) in [("cold", 0), ("warm", n + 2)] {
            let cs = grid(x0, 0, n);
            let mut around: Vec<(i32, i32)> = vec![];
            for &(cx, cz) in &cs { for dz in -1..=1 { for dx in -1..=1 { let c = (cx + dx, cz + dz); if !around.contains(&c) && !dec.w.chunks.contains_key(&c) { around.push(c); } } } }
            let t = Instant::now();
            for &c in &around { if !dec.beards.contains_key(&c) { let b = dec.structures.as_ref().map(|p| p.st.beard(c.0, c.1)).unwrap_or_default(); dec.beards.insert(c, b); } }
            println!("BENCH wg structures {d} {case} ms_per_chunk={:.2} chunks={}", ms(t) / around.len().max(1) as f64, around.len());
            let t = Instant::now();
            for &(cx, cz) in &around { dec.ensure(cx, cz); }
            println!("BENCH wg to_carvers {d} {case} ms_per_chunk={:.2} chunks={}", ms(t) / around.len().max(1) as f64, around.len());
            let t = Instant::now();
            for &(cx, cz) in &cs { dec.decorate(cx, cz); }
            println!("BENCH wg features {d} {case} ms_per_chunk={:.2} chunks={}", ms(t) / cs.len() as f64, cs.len());
        }
    }
}

fn world() -> Option<String> {
    let w = std::env::var("AIPBOT_SIM_WORLD").unwrap_or_else(|_| "/mnt/data/forgeaip-play/sim/worlds/1082013240725284109".into());
    if std::path::Path::new(&format!("{w}/region/r.0.0.mca")).exists() { Some(w) } else { println!("SKIP e2 bench: no world at {w}"); None }
}
fn data() -> std::rc::Rc<crate::data::Data> { std::rc::Rc::new(crate::data::Data::from_file(concat!(env!("CARGO_MANIFEST_DIR"), "/data/data-1.21.1.json")).expect("data")) }

#[test]
#[ignore]
fn e2_bench_load_save() {
    let Some(w) = world() else { return };
    let d = data();
    let path = format!("{w}/region/r.0.0.mca");
    // load: raw read, inflate, NBT parse, sections + biomes + light (as serve::load_regions_full per chunk)
    let t = Instant::now();
    let raw = crate::anvil_save::read_raw(&path).expect("raw");
    let t_read = ms(t);
    let n = raw.iter().filter(|c| c.is_some()).count().max(1) as f64;
    let (mut t_inf, mut t_nbt, mut t_sec) = (0.0, 0.0, 0.0);
    let mut trees = vec![];
    let mut unknown = std::collections::HashMap::new();
    let mut names = vec![];
    for r in raw.iter().flatten() {
        let a = Instant::now();
        let bytes = crate::inflate::zlib(&r.0[1..]).expect("inflate");
        t_inf += ms(a);
        let a = Instant::now();
        let tree = crate::nbt::parse(&bytes).expect("nbt");
        t_nbt += ms(a);
        let a = Instant::now();
        let _ = crate::anvil::chunk_sections(&tree, &d, &mut unknown);
        let _ = crate::anvil::chunk_biomes(&tree, &mut names);
        let _ = crate::light::chunk_light(&tree, false);
        t_sec += ms(a);
        trees.push(tree);
    }
    println!("BENCH load read r.0.0 ms_per_chunk={:.3} chunks={}", t_read / n, n);
    println!("BENCH load inflate r.0.0 ms_per_chunk={:.3}", t_inf / n);
    println!("BENCH load nbt r.0.0 ms_per_chunk={:.3}", t_nbt / n);
    println!("BENCH load sections r.0.0 ms_per_chunk={:.3}", t_sec / n);
    let t = Instant::now();
    let _ = crate::serve::load_regions_full(&format!("{w}/region"), &d, 16, 16, 16).expect("load");
    println!("BENCH load regions_full r.0.0 ms_per_chunk={:.3}", ms(t) / (33.0 * 33.0));
    // save: NBT write, deflate, the region file into a temp dir
    let (mut t_w, mut t_def) = (0.0, 0.0);
    let mut out: Vec<Option<crate::anvil_save::Raw>> = vec![];
    let mut sz = (0usize, 0usize);
    for tree in &trees {
        let a = Instant::now();
        let b = crate::nbt::write(tree);
        t_w += ms(a);
        let a = Instant::now();
        let mut v = vec![2u8];
        v.extend(crate::deflate::zlib(&b));
        t_def += ms(a);
        sz.0 += b.len(); sz.1 += v.len();
        out.push(Some((v, 0)));
    }
    out.resize(1024, None);
    let dir = std::env::temp_dir().join(format!("e2-bench-{}", std::process::id()));
    let t = Instant::now();
    crate::anvil_save::write_region(&dir.join("r.0.0.mca").display().to_string(), &out).expect("write");
    let t_file = ms(t);
    let _ = std::fs::remove_dir_all(&dir);
    println!("BENCH save nbt r.0.0 ms_per_chunk={:.3}", t_w / n);
    println!("BENCH save deflate r.0.0 ms_per_chunk={:.3} ratio={:.3}", t_def / n, sz.1 as f64 / sz.0.max(1) as f64);
    println!("BENCH save region_file r.0.0 ms_per_chunk={:.3}", t_file / n);
}

#[test]
#[ignore]
fn e2_bench_light() {
    let Some(w) = world() else { return };
    let d = data();
    let r = 8;
    let (tile, disk) = crate::serve::load_regions_lit(&format!("{w}/region"), &d, 16, 16, r).expect("load");
    let tile = std::rc::Rc::new(tile);
    let n = tile.chunks.iter().filter(|c| c.is_some()).count().max(1) as f64;
    for (case, saved) in [("saved", true), ("relight", false)] {
        let mut s = crate::sim::Sim::new(d.clone(), tile.clone(), 1);
        if saved { s.rt.light.disk = disk.clone(); }
        let t = Instant::now();
        crate::light::build(&mut s);
        println!("BENCH light build {case} ms_per_chunk={:.3} chunks={}", ms(t) / n, n);
    }
}

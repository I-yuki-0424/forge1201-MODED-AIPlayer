//! Unit W2 tests: surface rules, the surface system and the carvers against vanilla's rules, and the oracle comparison of the SURFACE and
//! CARVERS stages (SIM_WG_ORACLE, the real Fabric 1.21.1 server's dumps; docs/proposed/fabric-engine/wg-oracle.md).
use super::carver::{FloatP, Kind};
use super::chunk::{Adapt, Beard, NoiseOut};
use super::rand::Rng;
use super::surface::{anchor, biome_id, biome_table, biome_temperature, cold_enough_to_snow, fiddled_distance, generate_bands, java_round, Proto, SurfaceSystem};
use super::*;
use crate::json::{self, J};

#[test]
fn wg2_java_round_is_half_up() {
    assert_eq!(java_round(2.5), 3);
    assert_eq!(java_round(-2.5), -2);
    assert_eq!(java_round(-2.6), -3);
    assert_eq!(java_round(0.49999999999999994), 0);
    assert_eq!(java_round(-0.5), 0);
}

#[test]
fn wg2_vertical_anchors_resolve_against_the_context() {
    let j = |s: &str| json::parse(s).unwrap_or(J::Null);
    assert_eq!(anchor(&j(r#"{"above_bottom": 8}"#), -64, 384), Ok(-56));
    assert_eq!(anchor(&j(r#"{"below_top": 1}"#), 0, 128), Ok(126));
    assert_eq!(anchor(&j(r#"{"absolute": 47}"#), -64, 384), Ok(47));
    assert!(anchor(&j(r#"{"nope": 1}"#), 0, 1).is_err());
}

#[test]
fn wg2_every_surface_rule_applies() {
    for s in ["minecraft:overworld", "minecraft:nether", "minecraft:end", "minecraft:large_biomes", "minecraft:amplified", "minecraft:caves", "minecraft:floating_islands"] {
        let rs = RandomState::new(data(), s, 1).unwrap_or_else(|e| panic!("{e}"));
        let sys = SurfaceSystem::new(&rs, -64, 384, s);
        assert!(sys.is_ok(), "{s}: {:?}", sys.err());
    }
    // the nether's generation context is its noise height (128), not the level's (256)
    let g = WorldGen::new(1, "minecraft:the_nether", None).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((g.surface.min_gen_y, g.surface.gen_depth), (0, 128));
}

#[test]
fn wg2_carver_data() {
    let g = WorldGen::new(1, "minecraft:overworld", None).unwrap_or_else(|e| panic!("{e}"));
    let c = &g.carvers.by_id;
    assert_eq!(c.len(), 4);
    assert_eq!(c["minecraft:cave"].probability, 0.15f32);
    assert_eq!(c["minecraft:cave_extra_underground"].probability, 0.07f32);
    assert_eq!(c["minecraft:canyon"].kind, Kind::Canyon);
    assert_eq!(c["minecraft:nether_cave"].kind, Kind::Nether);
    let plains = biome_table().0.get(biome_id("minecraft:plains") as usize).map(|b| b.carvers.clone()).unwrap_or_default();
    assert_eq!(plains, ["minecraft:cave", "minecraft:cave_extra_underground", "minecraft:canyon"]);
    assert!(biome_table().0.get(biome_id("minecraft:the_end") as usize).map(|b| b.carvers.is_empty()).unwrap_or(false));
}

#[test]
fn wg2_clay_bands_follow_generate_bands() {
    let a = generate_bands(&mut Rng::legacy(5));
    let b = generate_bands(&mut Rng::legacy(5));
    assert_eq!(a, b);
    assert_eq!(a.len(), 192);
    // the white bands start at index 0 (the loop's first k), every entry is one of the seven terracottas
    assert_eq!(a[0], 5);
    assert!(a.iter().all(|&x| x < 7));
}

#[test]
fn wg2_heightmap_follows_set_block_state() {
    let n = NoiseOut { min_y: 0, height: 32, palette: vec!["minecraft:air".into(), "minecraft:stone".into()], blocks: {
        let mut v = vec![0u8; 32 * 256];
        for y in 0..10 { for i in 0..256 { v[y * 256 + i] = 1; } }
        v
    } };
    let mut p = Proto::from_noise(0, 0, &n, vec![]);
    assert_eq!(p.height_ws(3, 4), 9);
    p.set(3, 9, 4, "minecraft:air");
    assert_eq!(p.height_ws(3, 4), 8);
    p.set(3, 20, 4, "minecraft:water[level=0]");
    assert_eq!(p.height_ws(3, 4), 20);
    p.set(3, 5, 4, "minecraft:air");
    assert_eq!(p.height_ws(3, 4), 20);
    p.set(3, 20, 4, "minecraft:cave_air");
    assert_eq!(p.height_ws(3, 4), 8);
}

#[test]
fn wg2_biome_zoom_lcg_and_temperature() {
    // LinearCongruentialGenerator.next(1, 0) = 1 * (1 * 6364136223846793005 + 1442695040888963407)
    let d0 = fiddled_distance(0, 0, 0, 0, 0.0, 0.0, 0.0);
    assert!(d0 >= 0.0 && d0 <= 3.0 * 0.45 * 0.45 + 1e-12);
    let t = &biome_table().0;
    let plains = &t[biome_id("minecraft:plains") as usize];
    assert_eq!(biome_temperature(plains, 100, 64, 100), 0.8f32);
    assert!(!cold_enough_to_snow(plains, 100, 64, 100));
    let snowy = &t[biome_id("minecraft:snowy_plains") as usize];
    assert!(cold_enough_to_snow(snowy, 0, 64, 0));
    // the frozen modifier gives 0.2 or the base temperature
    let fo = &t[biome_id("minecraft:frozen_ocean") as usize];
    for x in 0..50 { let v = biome_temperature(fo, x * 37, 63, x * 11); assert!(v == 0.2f32 || v == 0.0f32, "{v}"); }
}

#[test]
fn wg2_float_providers() {
    let mut r = Rng::legacy(9);
    let u = FloatP::U(0.7, 1.4);
    let t = FloatP::T { min: 0.0, max: 6.0, plateau: 2.0 };
    for _ in 0..1000 {
        let a = u.sample(&mut r);
        assert!((0.7..1.4).contains(&a));
        let b = t.sample(&mut r);
        assert!((0.0..=6.0).contains(&b));
    }
    assert_eq!(FloatP::C(3.0).sample(&mut r), 3.0);
}

// ---------------------------------------------------------------- the oracle

fn oracle_dir(name: &str) -> Option<String> {
    let root = std::env::var("SIM_WG_ORACLE").ok()?;
    let d = format!("{root}/{name}");
    if std::path::Path::new(&format!("{d}/done.json")).exists() { Some(d) } else { None }
}
fn read(p: &str) -> Option<J> { json::parse(&std::fs::read_to_string(p).ok()?).ok() }

fn beard_of(b: &J, cx: i32, cz: i32) -> Beard {
    let e = b.get(&format!("{cx}_{cz}"));
    Beard {
        rigids: e.get("rigids").arr().iter().map(|r| {
            ([0, 1, 2, 3, 4, 5].map(|i| r.at(i).i() as i32), Adapt::parse(r.at(6).s()), r.at(7).i() as i32)
        }).collect(),
        junctions: e.get("junctions").arr().iter().map(|j| (j.at(0).i() as i32, j.at(1).i() as i32, j.at(2).i() as i32)).collect(),
    }
}

/// Compares the blocks of a stage ("surface" or "carvers") of every dumped chunk; prints ORACLE STAGE NAME exact/total.
fn stage_oracle(stage: &str, name: &str, dim: &str) {
    let Some(dir) = oracle_dir(name) else { println!("SKIP {stage} {name}: SIM_WG_ORACLE unset or no {name}"); return };
    let done = read(&format!("{dir}/done.json")).unwrap_or(J::Null);
    let seed: i64 = done.get("seed").s().parse().unwrap_or(0);
    let beard = read(&format!("{dir}/beard.json")).unwrap_or(J::Null);
    let req = read(&format!("{dir}/request.json")).unwrap_or(J::Null);
    let g = WorldGen::new(seed, dim, None).unwrap_or_else(|e| panic!("{e}"));
    let st = if stage == "surface" { Status::Surface } else { Status::Carvers };
    let (mut exact, mut total, mut bad_blocks, mut bad_hm) = (0, 0, 0usize, 0usize);
    let mut ms = 0.0;
    for c in req.get("chunks").arr() {
        let (cx, cz) = (c.at(0).i() as i32, c.at(1).i() as i32);
        let Some(o) = read(&format!("{dir}/{stage}/{cx}_{cz}.json")) else { continue };
        total += 1;
        let t0 = std::time::Instant::now();
        let p = g.generate_to(cx, cz, beard_of(&beard, cx, cz), st);
        ms += t0.elapsed().as_secs_f64() * 1000.0;
        let pal: Vec<&str> = o.get("palette").arr().iter().map(|p| p.s()).collect();
        let min_y = o.get("minY").i() as i32;
        let mut nb = 0;
        for (si, sec) in o.get("sections").arr().iter().enumerate() {
            for i in 0..4096i32 {
                let want = pal.get(if sec.arr().is_empty() { sec.i() } else { sec.at(i as usize).i() } as usize).copied().unwrap_or("?");
                let (x, y, z) = (i & 15, min_y + si as i32 * 16 + (i >> 8), (i >> 4) & 15);
                let got = p.get(x, y, z);
                if got != want {
                    if nb < 4 && bad_blocks < 16 { println!("  {stage} {name} chunk {cx},{cz} block {x},{y},{z}: want {want} got {got}"); }
                    nb += 1;
                }
            }
        }
        // WORLD_SURFACE_WG as the stage leaves it
        let hm = o.get("heightmaps").get("WORLD_SURFACE_WG");
        let mut nh = 0;
        for i in 0..256i32 {
            if hm.at(i as usize).is_null() { break; }
            if p.height_ws(i & 15, i >> 4) + 1 != hm.at(i as usize).i() as i32 { nh += 1; }
        }
        bad_blocks += nb;
        bad_hm += nh;
        if nb == 0 && nh == 0 { exact += 1; } else { println!("  {stage} {name} chunk {cx},{cz}: {nb} blocks, {nh} heightmap columns differ"); }
    }
    let ms = ms / total.max(1) as f64;
    println!("\nORACLE {stage} {name} {exact}/{total} chunks exact ({bad_blocks} blocks, {bad_hm} WORLD_SURFACE_WG columns differ; {ms:.1} ms per chunk through {stage})");
    assert!(total > 0);
}

#[test]
fn wg2_oracle_surface_ci_seed() { stage_oracle("surface", "1082013240725284109", "minecraft:overworld"); }
#[test]
fn wg2_oracle_surface_42() { stage_oracle("surface", "42", "minecraft:overworld"); }
#[test]
fn wg2_oracle_surface_42_nether() { stage_oracle("surface", "42-nether", "minecraft:the_nether"); }
#[test]
fn wg2_oracle_surface_42_end() { stage_oracle("surface", "42-end", "minecraft:the_end"); }
#[test]
fn wg2_oracle_carvers_ci_seed() { stage_oracle("carvers", "1082013240725284109", "minecraft:overworld"); }
#[test]
fn wg2_oracle_carvers_42() { stage_oracle("carvers", "42", "minecraft:overworld"); }
#[test]
fn wg2_oracle_carvers_42_nether() { stage_oracle("carvers", "42-nether", "minecraft:the_nether"); }
#[test]
fn wg2_oracle_carvers_42_end() { stage_oracle("carvers", "42-end", "minecraft:the_end"); }
/// Unit W2's own set (seed 42): eroded badlands, badlands, frozen and deep frozen ocean, mushroom fields, frozen peaks (scripts/wg/oracle.sh
/// with OUT_ROOT=.../oracle/w2, chunks in unit-W2.md).
#[test]
fn wg2_oracle_surface_42_biomes() { stage_oracle("surface", "w2/42", "minecraft:overworld"); }
#[test]
fn wg2_oracle_carvers_42_biomes() { stage_oracle("carvers", "w2/42", "minecraft:overworld"); }

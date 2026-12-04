//! Unit W1 tests: the random sources and noises against values Java gives, the data file, and the oracle comparison (SIM_WG_ORACLE, the
//! real Fabric 1.21.1 server's NOISE stage and density.json; docs/proposed/fabric-engine/wg-oracle.md).
use super::chunk::{Adapt, Beard};
use super::density::Router;
use super::rand::{get_seed, java_hash, Pos, Rng};
use super::*;
use crate::json::{self, J};

#[test]
fn wg1_legacy_random_is_java_util_random() {
    // new java.util.Random(0): nextInt() = -1155484576, nextInt() = -723955400; new Random(42).nextInt(10) = 0, nextLong() for seed 1
    let mut r = Rng::legacy(0);
    assert_eq!(r.next_int(), -1155484576);
    assert_eq!(r.next_int(), -723955400);
    let mut r = Rng::legacy(42);
    assert_eq!(r.next_int_b(10), 0);
    let mut r = Rng::legacy(1);
    assert_eq!(r.next_long(), -4964420948893066024);
    let mut r = Rng::legacy(0);
    assert_eq!(r.next_double(), 0.730967787376657);
}

#[test]
fn wg1_java_string_hash() {
    assert_eq!(java_hash("hello"), 99162322);
    assert_eq!(java_hash("minecraft:offset"), "minecraft:offset".encode_utf16().fold(0i32, |h, c| h.wrapping_mul(31).wrapping_add(c as i32)));
    assert_eq!(java_hash(""), 0);
}

#[test]
fn wg1_mth_get_seed() {
    // Mth.getSeed(0, 0, 0) = 0; the formula on (1, 2, 3)
    assert_eq!(get_seed(0, 0, 0), 0);
    let l: i64 = (3129871i64) ^ (3i64 * 116129781) ^ 2;
    let l = l.wrapping_mul(l).wrapping_mul(42317861).wrapping_add(l.wrapping_mul(11)) >> 16;
    assert_eq!(get_seed(1, 2, 3), l);
}

#[test]
fn wg1_positional_factories_differ_by_kind() {
    let mut x = Rng::xoro(1);
    let p = x.fork_positional();
    assert!(matches!(p, Pos::X(..)));
    let mut l = Rng::legacy(1);
    let q = l.fork_positional();
    assert!(matches!(q, Pos::L(..)));
    // LegacyPositionalRandomFactory.fromHashOf: new LegacyRandomSource(hashCode ^ seed)
    if let Pos::L(s) = q {
        let mut a = q.from_hash_of("abc");
        let mut b = Rng::legacy(java_hash("abc") as i64 ^ s);
        assert_eq!(a.next_long(), b.next_long());
    }
}

#[test]
fn wg1_noise_clamp_and_minmax_follow_java() {
    use super::noise::{clamp, jmax, jmin};
    assert!(jmin(0.0, -0.0).is_sign_negative());
    assert!(jmax(-0.0, 0.0).is_sign_positive());
    assert!(jmin(f64::NAN, 1.0).is_nan());
    assert_eq!(clamp(5.0, -1.0, 1.0), 1.0);
    assert_eq!(clamp(-5.0, -1.0, 1.0), -1.0);
}

#[test]
fn wg1_data_has_the_presets() {
    let d = data();
    assert!(d.get("df").get("minecraft:overworld/continents").get("type").s().contains("flat_cache"));
    assert_eq!(d.get("biome_params").get("minecraft:overworld").arr().len(), 7593);
    assert_eq!(d.get("biome_params").get("minecraft:nether").arr().len(), 5);
    for s in ["minecraft:overworld", "minecraft:nether", "minecraft:end", "minecraft:large_biomes", "minecraft:amplified"] {
        assert!(RandomState::new(d, s, 1).is_ok(), "{s}");
    }
}

#[test]
fn wg1_end_center_is_the_end() {
    let g = WorldGen::new(42, "minecraft:the_end", None).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(g.biome_at(0, 16, 0), "minecraft:the_end");
    // the main island: end stone at the origin column near y 60
    let (out, b) = g.generate(0, 0, Beard::default());
    assert!(b.iter().all(|x| x == "minecraft:the_end"));
    assert!((40..70).any(|y| out.get(0, y, 0) == "minecraft:end_stone"));
}

#[test]
fn wg1_beardifier_encapsulate_is_positive_near_the_box() {
    let b = Beard { rigids: vec![([0, 0, 0, 10, 10, 10], Adapt::Encapsulate, 0)], junctions: vec![] };
    assert!((b.compute(5, 5, 5) - 0.8).abs() < 1e-12);
    assert_eq!(b.compute(100, 5, 5), 0.0);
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

/// Compares the NOISE stage (blocks and biomes) of every dumped chunk; prints ORACLE noise NAME exact/total.
fn noise_oracle(name: &str, dim: &str) {
    let Some(dir) = oracle_dir(name) else { println!("SKIP noise {name}: SIM_WG_ORACLE unset or no {name}"); return };
    let done = read(&format!("{dir}/done.json")).unwrap_or(J::Null);
    let seed: i64 = done.get("seed").s().parse().unwrap_or(0);
    let beard = read(&format!("{dir}/beard.json")).unwrap_or(J::Null);
    let req = read(&format!("{dir}/request.json")).unwrap_or(J::Null);
    let g = WorldGen::new(seed, dim, None).unwrap_or_else(|e| panic!("{e}"));
    let (mut exact, mut total, mut bad_blocks, mut bad_biomes) = (0, 0, 0usize, 0usize);
    let t0 = std::time::Instant::now();
    for c in req.get("chunks").arr() {
        let (cx, cz) = (c.at(0).i() as i32, c.at(1).i() as i32);
        let Some(o) = read(&format!("{dir}/noise/{cx}_{cz}.json")) else { continue };
        total += 1;
        let (out, biomes) = g.generate(cx, cz, beard_of(&beard, cx, cz));
        let pal: Vec<&str> = o.get("palette").arr().iter().map(|p| p.s()).collect();
        let min_y = o.get("minY").i() as i32;
        let mut nb = 0;
        for (si, sec) in o.get("sections").arr().iter().enumerate() {
            for i in 0..4096i32 {
                let want = pal[if sec.arr().is_empty() { sec.i() } else { sec.at(i as usize).i() } as usize];
                let (x, y, z) = (i & 15, min_y + si as i32 * 16 + (i >> 8), (i >> 4) & 15);
                let got = out.get(x, y, z);
                if got != want {
                    if nb < 3 && bad_blocks < 12 { println!("  {name} chunk {cx},{cz} block {x},{y},{z}: want {want} got {got}"); }
                    nb += 1;
                }
            }
        }
        let bpal: Vec<&str> = o.get("biomePalette").arr().iter().map(|p| p.s()).collect();
        let mut nbi = 0;
        for (i, b) in o.get("biomes").arr().iter().enumerate() {
            let want = bpal[b.i() as usize];
            if biomes.get(i).map(|s| s.as_str()) != Some(want) {
                if nbi < 2 && bad_biomes < 8 { println!("  {name} chunk {cx},{cz} biome {i}: want {want} got {:?}", biomes.get(i)); }
                nbi += 1;
            }
        }
        bad_blocks += nb;
        bad_biomes += nbi;
        if nb == 0 && nbi == 0 { exact += 1; } else { println!("  {name} chunk {cx},{cz}: {nb} blocks, {nbi} biomes differ"); }
    }
    let ms = t0.elapsed().as_secs_f64() * 1000.0 / total.max(1) as f64;
    println!("\nORACLE noise {name} {exact}/{total} chunks exact ({bad_blocks} blocks, {bad_biomes} biome cells differ; {ms:.1} ms per chunk)");
    assert!(total > 0);
}

/// Compares density.json point by point (15 router fields bit-exact, the biome and the 6 climate longs); prints ORACLE density NAME n/total.
fn density_oracle(name: &str, dim: &str) {
    let Some(dir) = oracle_dir(name) else { println!("SKIP density {name}: SIM_WG_ORACLE unset or no {name}"); return };
    let Some(d) = read(&format!("{dir}/density.json")) else { panic!("no density.json in {dir}") };
    let seed: i64 = d.get("seed").s().parse().unwrap_or(0);
    let g = WorldGen::new(seed, dim, None).unwrap_or_else(|e| panic!("{e}"));
    let ids = g.rs.router.ids();
    let (mut exact, mut total) = (0, 0);
    let mut field_bad = [0usize; 15];
    let (mut biome_bad, mut climate_bad) = (0, 0);
    for s in d.get("samples").arr() {
        total += 1;
        let (x, y, z) = (s.get("pos").at(0).i() as i32, s.get("pos").at(1).i() as i32, s.get("pos").at(2).i() as i32);
        let mut ok = true;
        for (f, &id) in ids.iter().enumerate() {
            let want = s.get("v").at(f);
            let want = match want { J::Str(t) if t == "NaN" => f64::NAN, J::Str(t) if t == "Infinity" => f64::INFINITY, J::Str(t) if t == "-Infinity" => f64::NEG_INFINITY, _ => want.f() };
            let got = g.rs.g.point(id, x, y, z);
            if got.to_bits() != want.to_bits() && !(got.is_nan() && want.is_nan()) {
                if field_bad[f] < 2 { println!("  {name} {} at {x},{y},{z}: want {want:e} got {got:e}", Router::FIELDS[f]); }
                field_bad[f] += 1;
                ok = false;
            }
        }
        let (qx, qy, qz) = (x >> 2, y >> 2, z >> 2);
        let want_b = s.get("biome").s();
        let got_b = g.biome_at(qx, qy, qz);
        if got_b != want_b { if biome_bad < 3 { println!("  {name} biome at {x},{y},{z}: want {want_b} got {got_b}"); } biome_bad += 1; ok = false; }
        let cl = g.climate(qx, qy, qz);
        let want_c: Vec<i64> = s.get("climate").arr().iter().map(|c| c.i()).collect();
        if want_c.len() == 6 && want_c != cl { if climate_bad < 3 { println!("  {name} climate at {x},{y},{z}: want {want_c:?} got {cl:?}"); } climate_bad += 1; ok = false; }
        if ok { exact += 1; }
    }
    let fb: Vec<String> = field_bad.iter().enumerate().filter(|p| *p.1 > 0).map(|(i, n)| format!("{} {n}", Router::FIELDS[i])).collect();
    println!("\nORACLE density {name} {exact}/{total} samples exact (fields off: [{}]; biomes off {biome_bad}, climate off {climate_bad})", fb.join(", "));
    assert!(total > 0);
}

#[test]
fn wg1_oracle_density_ci_seed() { density_oracle("1082013240725284109", "minecraft:overworld"); }
#[test]
fn wg1_oracle_density_42() { density_oracle("42", "minecraft:overworld"); }
#[test]
fn wg1_oracle_density_42_nether() { density_oracle("42-nether", "minecraft:the_nether"); }
#[test]
fn wg1_oracle_density_42_end() { density_oracle("42-end", "minecraft:the_end"); }
#[test]
fn wg1_oracle_noise_ci_seed() { noise_oracle("1082013240725284109", "minecraft:overworld"); }
#[test]
fn wg1_oracle_noise_42() { noise_oracle("42", "minecraft:overworld"); }
#[test]
fn wg1_oracle_noise_42_nether() { noise_oracle("42-nether", "minecraft:the_nether"); }
#[test]
fn wg1_oracle_noise_42_end() { noise_oracle("42-end", "minecraft:the_end"); }

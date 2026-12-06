//! Unit E6 (TASK-20261206-093) bench: the NOISE stage (NoiseChunk.fill = the density functions, interpolation, aquifer and ore veins) per
//! dimension, with a digest of every block and post-processing mark so a faster evaluator can be checked for identical output
//! (docs/proposed/efficiency/unit-E6.md):
//!   cargo test --release -q e6_bench -- --ignored --nocapture --test-threads 1
//!   E6_N=4 (grid side, 0 = setup only, for instruction counts)   E6_DIMS=overworld,the_nether,the_end   E6_REPS=1
//!   E6_NOFILL=1 (biomes only: the NOISE stage's instructions are the difference to a full run)
use super::{Beard, WorldGen};
use std::time::Instant;

const SEED: i64 = 1082013240725284109;

#[test]
#[ignore]
fn e6_bench_noise() {
    let n: i32 = std::env::var("E6_N").ok().and_then(|v| v.parse().ok()).unwrap_or(4);
    let reps: usize = std::env::var("E6_REPS").ok().and_then(|v| v.parse().ok()).unwrap_or(1);
    let only = std::env::var("E6_DIMS").unwrap_or_default();
    let nofill = std::env::var("E6_NOFILL").is_ok();
    for dim in ["minecraft:overworld", "minecraft:the_nether", "minecraft:the_end"] {
        let d = dim.trim_start_matches("minecraft:");
        if !only.is_empty() && !only.split(',').any(|o| o == d) { continue; }
        let g = WorldGen::new(SEED, dim, None).expect("worldgen");
        let (mut best_b, mut best_f) = (f64::MAX, f64::MAX);
        let mut h: u64 = 0xcbf29ce484222325;
        for _ in 0..reps {
            let (mut tb, mut tf) = (0.0, 0.0);
            h = 0xcbf29ce484222325;
            for cz in 0..n { for cx in 0..n {
                let t = Instant::now();
                let mut nc = g.noise_chunk(cx - 3, cz + 5, Beard::default());
                let _ = g.fill_biomes(&mut nc, cx - 3, cz + 5);
                tb += t.elapsed().as_secs_f64() * 1000.0;
                if nofill { continue; }
                let t = Instant::now();
                let out = nc.fill(g.level_min_y, g.level_height);
                tf += t.elapsed().as_secs_f64() * 1000.0;
                for &b in &out.blocks { h = (h ^ b as u64).wrapping_mul(0x100000001b3); }
                for &(x, y, z) in &nc.post { for v in [x, y, z] { h = (h ^ v as u32 as u64).wrapping_mul(0x100000001b3); } }
            } }
            let c = (n * n).max(1) as f64;
            best_b = best_b.min(tb / c);
            best_f = best_f.min(tf / c);
        }
        println!("BENCH e6 biomes {d} ms_per_chunk={best_b:.3} n={n}");
        println!("BENCH e6 noise {d} ms_per_chunk={best_f:.3} n={n} digest={h:016x}");
    }
}

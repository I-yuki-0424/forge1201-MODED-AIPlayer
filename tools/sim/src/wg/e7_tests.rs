//! Unit E7 tests: the aquifer's computeSubstance with its location scan cached per grid cell (chunk.rs, unit E7) gives the same substance,
//! the same shouldScheduleFluidUpdate and the same caches as the scan per block (`NoiseChunk::set_old_aquifer`), over three seeds.
use super::chunk::Beard;
use super::WorldGen;

const SEEDS: [i64; 3] = [1082013240725284109, 0, -4172144997902289642];

fn lcg(s: &mut u64) -> i32 { *s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (*s >> 33) as i32 }

#[test]
fn e7_aquifer_equal() {
    let mut checked = 0usize;
    let mut scheduled = 0usize;
    for &seed in &SEEDS {
        let g = WorldGen::new(seed, "minecraft:overworld", None).expect("worldgen");
        for (cx, cz) in [(0, 0), (-7, 12), (31, -20), (-90, -3)] {
            // every block doFill computes: substance and schedule flag, then the blocks, the fluid update marks and the caches
            let mut old = g.noise_chunk(cx, cz, Beard::default());
            old.set_old_aquifer(true);
            let mut new = g.noise_chunk(cx, cz, Beard::default());
            new.set_old_aquifer(false);
            let (oa, ob) = (old.fill(g.level_min_y, g.level_height), new.fill(g.level_min_y, g.level_height));
            let (la, lb) = (old.aquifer_log(), new.aquifer_log());
            assert_eq!(la.len(), lb.len(), "{seed} chunk {cx} {cz}");
            if let Some(i) = (0..la.len()).find(|&i| la[i] != lb[i]) { panic!("{seed} chunk {cx} {cz}: block {i} old {:x} new {:x}", la[i], lb[i]); }
            assert!(oa.blocks == ob.blocks, "{seed} chunk {cx} {cz}: NOISE blocks differ");
            assert_eq!(old.post, new.post, "{seed} chunk {cx} {cz}: fluid updates differ");
            assert_eq!(old.aquifer_caches(), new.aquifer_caches(), "{seed} chunk {cx} {cz}: caches differ");
            checked += la.len();
            scheduled += new.post.len();
            // single points in any order with any density (the carvers' calls), on fresh chunks
            let mut old = g.noise_chunk(cx, cz, Beard::default());
            old.set_old_aquifer(true);
            let mut new = g.noise_chunk(cx, cz, Beard::default());
            let mut r = seed as u64 ^ (cx as u64) << 20 ^ cz as u64;
            for _ in 0..20000 {
                let (x, y, z) = (cx * 16 + lcg(&mut r).rem_euclid(16), g.level_min_y + lcg(&mut r).rem_euclid(g.level_height), cz * 16 + lcg(&mut r).rem_euclid(16));
                let d = (lcg(&mut r) % 1000) as f64 / 2000.0 - 0.45;
                let (a, b) = (old.substance_at(x, y, z, d), new.substance_at(x, y, z, d));
                assert_eq!(a, b, "{seed} chunk {cx} {cz} at {x} {y} {z} d {d}");
                checked += 1;
            }
            assert_eq!(old.aquifer_caches(), new.aquifer_caches(), "{seed} chunk {cx} {cz}: caches differ after points");
        }
    }
    assert!(scheduled > 0);
    println!("E7 aquifer equal: {checked} substances, {scheduled} fluid updates");
}

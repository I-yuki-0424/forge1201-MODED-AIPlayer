//! Unit E6 tests: the density evaluator's fast paths (chunk.rs `fill_pure`, the in-cell fraction tables) give the same bits as the
//! evaluator without them (the old evaluator, `NoiseChunk::set_old_evaluator`), over three seeds and every dimension.
use super::chunk::{Adapt, Beard};
use super::WorldGen;

const SEEDS: [i64; 3] = [1082013240725284109, 0, -4172144997902289642];
const DIMS: [&str; 3] = ["minecraft:overworld", "minecraft:the_nether", "minecraft:the_end"];

fn lcg(s: &mut u64) -> i32 { *s = s.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (*s >> 33) as i32 }

#[test]
fn e6_density_equal() {
    let mut checked = 0usize;
    for &seed in &SEEDS {
        for dim in DIMS {
            let g = WorldGen::new(seed, dim, None).expect("worldgen");
            let beard = Beard { rigids: vec![([-4, 60, 2, 9, 71, 12], Adapt::BeardThin, 0), ([3, 50, -3, 8, 58, 6], Adapt::Bury, 1)], junctions: vec![(5, 64, 5)] };
            for (cx, cz, bd) in [(0, 0, Beard::default()), (-7, 12, Beard::default()), (0, 0, beard), (31, -20, Beard::default())] {
                let mut old = g.noise_chunk(cx, cz, bd.clone());
                old.set_old_evaluator(true);
                let mut new = g.noise_chunk(cx, cz, bd.clone());
                let (a, b) = (old.fill_trace(), new.fill_trace());
                assert_eq!(a.len(), b.len(), "{seed} {dim} {cx} {cz}");
                if let Some(i) = (0..a.len()).find(|&i| a[i] != b[i]) { panic!("{seed} {dim} chunk {cx} {cz}: value {i} old {} new {}", f64::from_bits(a[i]), f64::from_bits(b[i])); }
                checked += a.len();
                let mut old = g.noise_chunk(cx, cz, bd.clone());
                old.set_old_evaluator(true);
                let mut new = g.noise_chunk(cx, cz, bd.clone());
                assert_eq!(old.odd_trace(), new.odd_trace(), "{seed} {dim} chunk {cx} {cz}: calls out of order");
                let mut old = g.noise_chunk(cx, cz, bd.clone());
                old.set_old_evaluator(true);
                let mut new = g.noise_chunk(cx, cz, bd);
                let (oa, ob) = (old.fill(g.level_min_y, g.level_height), new.fill(g.level_min_y, g.level_height));
                assert!(oa.blocks == ob.blocks && old.post == new.post, "{seed} {dim} chunk {cx} {cz}: NOISE blocks differ");
            }
            // every router function at 1000 random single points (SinglePointContext through the chunk's caches)
            let mut old = g.noise_chunk(3, -2, Beard::default());
            old.set_old_evaluator(true);
            let mut new = g.noise_chunk(3, -2, Beard::default());
            let ids = new.router.ids();
            let mut r = seed as u64 ^ 0x9e3779b97f4a7c15;
            for _ in 0..1000 {
                let (x, y, z) = (lcg(&mut r) % 3000, lcg(&mut r) % 450 - 70, lcg(&mut r) % 3000);
                for (f, &id) in ids.iter().enumerate() {
                    let (a, b) = (old.point(id, x, y, z), new.point(id, x, y, z));
                    assert_eq!(a.to_bits(), b.to_bits(), "{seed} {dim} {} at {x} {y} {z}", super::density::Router::FIELDS[f]);
                    checked += 1;
                }
            }
        }
    }
    println!("E6 density equal: {checked} values");
}

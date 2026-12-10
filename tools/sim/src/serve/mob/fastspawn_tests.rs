//! Unit fast-spawn (TASK-20261211-095, docs/proposed/sim-real/unit-fast-spawn.md): the natural spawner's exact speedups keep every draw and
//! result (a digest recorded from main), and the bench of its cost:
//!   DIRTY=1 scripts/pc/rust.sh run 'cd tools/sim && cargo +1.99.1 test --release -q fastspawn_bench -- --ignored --nocapture --test-threads 1'
//! (SIM_PERF_WORLD = a seed's directory with region/, default the move_a seed's; FS_TICKS the ticks per phase.)
use super::super::tests::{cmd, put, q};
use super::*;
use crate::json::J;
use crate::tile::MINY;

fn tick(s: &mut Server) -> J { q(s, r#"{"op":"tick"}"#) }
fn fnv(h: &mut u64, v: u64) { for b in v.to_le_bytes() { *h = (*h ^ b as u64).wrapping_mul(0x100_0000_01b3); } }

/// A flat 9 x 9 chunk world with a grass field, a water pool and a dark cave, at night on Normal: the spawner has work in every category.
fn varied() -> Server {
    let mut s = super::tests::flat(9);
    for l in ["fill -60 63 -60 60 63 -10 minecraft:grass_block", "fill 20 60 20 50 63 50 minecraft:water", "fill -50 40 20 -20 45 50 minecraft:air",
        "fill -60 63 -5 -10 63 10 minecraft:grass_block", "difficulty normal", "time set 13000"] { cmd(&mut s, l); }
    s
}
/// The live mobs (id, kind, position bits) and one draw of the level's random: the spawner's results and its draw count in one number.
fn digest(s: &mut Server) -> (u64, usize) {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut n = 0;
    for m in s.ents.live() { n += 1; fnv(&mut h, m.id as u64); fnv(&mut h, m.kind as u64); for v in m.pos { fnv(&mut h, v.to_bits()); } }
    fnv(&mut h, s.s.rt.random.next_long() as u64);
    (h, n)
}

/// Exact: with fast mode off the spawner on the varied world gives the mobs and the draw count recorded before this unit's changes (main
/// eb4fcebe with only the unit's SIM_PROF counters added, which read no random and change no result).
#[test]
fn fastspawn_exact_digest_as_main() {
    let mut s = varied();
    s.s.fastsp.fast.set(Some(false));
    for _ in 0..1200 { tick(&mut s); }
    let (h, n) = digest(&mut s);
    eprintln!("FASTSPAWN digest={h:016x} mobs={n}");
    assert_eq!((format!("{h:016x}"), n), (String::from("778ee51cf024e12f"), 97));
}

/// Fast mode is deterministic: the same world twice gives the same mobs and draws; it spawns no bat; with the switch off nothing of it runs.
#[test]
fn fastspawn_fast_is_deterministic_and_has_no_bats() {
    let run = || { let mut s = varied(); s.s.fastsp.fast.set(Some(true)); let mut bats = 0; for _ in 0..1200 { tick(&mut s); bats += s.ents.live().filter(|m| m.kind.cat() == Cat::Ambient).count(); } (digest(&mut s), bats) };
    let (a, b) = (run(), run());
    assert_eq!(a, b);
    assert_eq!(a.1, 0, "no bat in fast mode");
    assert!(a.0 .1 > 0, "fast mode still spawns");
}

/// Fast mode's water gate: the water categories run in chunks within WATER_R of sea-level water (y 48-79 sections), not farther; deep water
/// alone opens only the glow squids' category; a `set` in a chunk opens every category around it; a chunk put under the flags (as the
/// loaders do) is seen after `forget_cols`. The other categories always run.
#[test]
fn fastspawn_water_gate_follows_edits_and_loads() {
    let mut s = super::tests::flat(15);
    let open = |s: &Server, cx, cz| [Cat::WaterCreature, Cat::WaterAmbient, Cat::UndergroundWater].map(|c| s.water_allows(c, cx, cz));
    assert_eq!(open(&s, 0, 0), [false; 3]);
    assert!(s.water_allows(Cat::Monster, 0, 0) && s.water_allows(Cat::Axolotls, 0, 0));
    cmd(&mut s, "fill 20 60 20 30 63 30 minecraft:water");     // chunk (1, 1): an edit
    assert_eq!(open(&s, 1, 1), [true; 3]);
    assert_eq!(open(&s, 4, 4), [true; 3]);
    assert_eq!(open(&s, -3, -3), [false; 3], "four chunks from the pool");
    assert_eq!(open(&s, 5, -3), [false; 3]);
    // chunks put into the level: one with sea-level water at (6, -6), one with deep water only at (-7, 6)
    let water = s.d.bid("water");
    let mut sea = s.s.tile.chunk(0, 0).cloned().unwrap();
    sea.secs[((48 - MINY) >> 4) as usize] = crate::tile::Section::Uniform(water);
    let mut deep = s.s.tile.chunk(0, 0).cloned().unwrap();
    deep.secs[((0 - MINY) >> 4) as usize] = crate::tile::Section::Uniform(water);
    std::rc::Rc::make_mut(&mut s.s.tile).put(6, -6, sea);
    spawn::forget_cols(&s.s, (6, -6));
    assert_eq!(open(&s, 5, -3), [true, true, false], "sea-level water three chunks away");
    std::rc::Rc::make_mut(&mut s.s.tile).put(-7, 6, deep);
    spawn::forget_cols(&s.s, (-7, 6));
    assert_eq!(open(&s, -4, 4), [false, false, true], "deep water only: glow squids");
}

/// The exact surface: section skipping and per-chunk forgetting give every column the height a full top-down scan gives, after fills, a
/// block in an all-air section, a removed block, and a chunk replaced under the cache.
#[test]
fn fastspawn_surface_equals_full_scan() {
    let mut s = varied();
    let scan = |s: &Server, x: i32, z: i32| (MINY..MINY + crate::tile::HEIGHT).rev().find(|&y| !s.bf([x, y, z]).air).unwrap_or(MINY - 1);
    let check = |s: &Server| { for x in -72..72 { for z in -72..72 { assert_eq!(s.surface(x, z), scan(s, x, z), "column {x} {z}"); } } };
    check(&s);
    cmd(&mut s, "setblock 5 250 5 minecraft:stone"); cmd(&mut s, "setblock -40 300 7 minecraft:glass");
    check(&s);
    cmd(&mut s, "setblock 5 250 5 minecraft:air"); cmd(&mut s, "fill -10 63 -10 10 63 10 minecraft:air");
    check(&s);
    let ch = s.s.tile.chunk(-3, -3).cloned().unwrap();
    std::rc::Rc::make_mut(&mut s.s.tile).put(2, 2, ch);
    spawn::forget_cols(&s.s, (2, 2));
    check(&s);
}

fn world() -> Option<String> {
    let w = std::env::var("SIM_PERF_WORLD").unwrap_or_else(|_| "/mnt/data/forgeaip-play/sim/worlds/-3948922381433624433".into());
    std::path::Path::new(&format!("{}/region", w)).exists().then_some(w)
}

/// One bench case on the move_a world (r 16), four players 240 blocks apart on Normal, after `warm` untimed ticks: `ticks` at day, at night,
/// and at day with the players moved 32 blocks every 100 ticks (chunks load and leave); spawn ms per game second, the spawner's counters,
/// the mobs spawned per category per 1000 ticks. At the end every cached column height is checked against a full scan.
fn bench_case(w: &str, case: &str, fast: bool, warm: usize, ticks: usize) {
    let d = Rc::new(crate::data::Data::parse(super::super::DATA_1211).unwrap());
    let mut s = super::super::open(d, &format!("{}/region", w), "", 0, 0, 16).unwrap();
    s.s.fastsp.fast.set(Some(fast));
    cmd(&mut s, "difficulty normal");
    let starts = [(-120, -120), (120, -120), (-120, 120), (120, 120)];
    for (i, (x, z)) in starts.into_iter().enumerate() {
        let p = format!("B{}", i);
        q(&mut s, &format!(r#"{{"op":"join","p":"{}"}}"#, p)); q(&mut s, &format!(r#"{{"op":"confirm","p":"{}","tp":1}}"#, p));
        let y = s.top(x, z) as f64; let pi = s.players.len() - 1; put(&mut s, pi, x as f64 + 0.5, y, z as f64 + 0.5);
    }
    cmd(&mut s, "time set 1000");
    for _ in 0..warm { tick(&mut s); }
    for (phase, t) in [("day", 1000), ("night", 14000), ("move", 2000)] {
        cmd(&mut s, &format!("time set {}", t));
        let before: std::collections::HashSet<i32> = s.ents.live().map(|m| m.id).collect();
        spawn::sp_take();
        let t0 = std::time::Instant::now();
        for k in 0..ticks {
            if phase == "move" && k % 100 == 0 {
                for pi in 0..s.players.len() { let (x, z) = (starts[pi].0 + 32 * (k / 100 + 1) as i32, starts[pi].1); let y = s.top(x, z) as f64; put(&mut s, pi, x as f64 + 0.5, y, z as f64 + 0.5); }
            }
            tick(&mut s);
        }
        let wall = t0.elapsed().as_secs_f64() * 1e3;
        let c = spawn::sp_take();
        let mut per: std::collections::BTreeMap<&str, usize> = Default::default();
        for m in s.ents.live().filter(|m| !before.contains(&m.id)) { *per.entry(m.kind.cat().name()).or_default() += 1; }
        let gs = ticks as f64 / 20.0;
        let ms = |ns: u64| ns as f64 / 1e6 / gs;
        println!("BENCH fastspawn {case} {phase} ticks={ticks} tick_ms_per_gs={:.1} spawn_ms_per_gs={:.2} state_ms_per_gs={:.2} pack_ms_per_gs={:.2} cats_ms_per_gs={:?} cat_attempts={:?} attempts={} refused={} tries={} mobs_at={} spawned={} surface_scans={} new_alive_per_1000={:?} mobs={}",
            wall / gs, ms(c[0]), ms(c[14]), ms(c[13]), (1..8).map(|k| (ms(c[k]) * 100.0).round() / 100.0).collect::<Vec<_>>(), &c[16..23], c[8], c[9], c[10], c[11], c[12], c[15],
            per.iter().map(|(k, v)| format!("{}:{:.1}", k, *v as f64 * 1000.0 / ticks as f64)).collect::<Vec<_>>(), s.ents.count());
    }
    let cached: Vec<((i32, i32), [i32; 2])> = s.s.cols.borrow().iter().map(|(k, v)| (*k, *v)).collect();
    let mut n = 0;
    for ((x, z), v) in cached { if v[1] != i32::MIN { s.s.cols.borrow_mut().remove(&(x, z)); assert_eq!(s.surface(x, z), v[1], "column {x} {z}"); n += 1; } }
    println!("BENCH fastspawn {case} columns_checked={n}");
}

#[test]
#[ignore]
fn fastspawn_bench() {
    let Some(w) = world() else { eprintln!("no world: skipped"); return };
    std::env::set_var("SIM_PROF", "1");
    let n = |k: &str, d: usize| std::env::var(k).ok().and_then(|v| v.parse().ok()).unwrap_or(d);
    let (warm, ticks) = (n("FS_WARM", 600), n("FS_TICKS", 1200));
    let cases = std::env::var("FS_CASES").unwrap_or_else(|_| "exact,fast".into());
    for c in cases.split(',') { bench_case(&w, c, c == "fast", warm, ticks); }
}
